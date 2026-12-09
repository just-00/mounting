//! macOS CoreLocation: Wi-Fi / 系统定位，不依赖出口 IP。
//! WKWebView 不会转发网页地理定位权限；权限弹窗要靠 startUpdatingLocation。

use crate::location_plan::{
    is_bundled_macos_app, location_start_plan, AuthStatus, NATIVE_LOCATION_TIMEOUT,
    PERMISSION_HINT, SERVICES_OFF_HINT, UNBUNDLED_HINT,
};
use objc2::encode::{Encode, Encoding};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use std::sync::{Mutex, OnceLock};
use tauri::AppHandle;
use tokio::sync::oneshot;

#[link(name = "CoreLocation", kind = "framework")]
extern "C" {}

const CACHED_LOCATION_MAX_AGE_SECS: f64 = 600.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct Coordinate {
    latitude: f64,
    longitude: f64,
}

unsafe impl Encode for Coordinate {
    const ENCODING: Encoding =
        Encoding::Struct("CLLocationCoordinate2D", &[f64::ENCODING, f64::ENCODING]);
}

struct DelegateIvars {
    tx: Mutex<Option<oneshot::Sender<Result<(f64, f64), String>>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MountingLocationDelegate"]
    #[ivars = DelegateIvars]
    struct LocationDelegate;

    impl LocationDelegate {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn did_update(&self, manager: *mut AnyObject, locations: *mut AnyObject) {
            if let Some(manager) = unsafe { manager.as_ref() } {
                stop_updates(manager);
            }
            if let Some(coord) = read_last_coordinate(locations) {
                self.complete(Ok((coord.longitude, coord.latitude)));
            } else {
                self.complete(Err("系统定位未返回有效坐标".into()));
            }
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn did_fail(&self, manager: *mut AnyObject, error: *mut AnyObject) {
            if let Some(manager) = unsafe { manager.as_ref() } {
                stop_updates(manager);
            }
            self.complete(Err(map_location_error(error)));
        }

        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn did_change_authorization(&self, manager: *mut AnyObject) {
            let status = unsafe { manager.as_ref() }
                .map(authorization_status)
                .unwrap_or(AuthStatus::NotDetermined);
            handle_authorization(self, manager, status);
        }

        #[unsafe(method(locationManager:didChangeAuthorizationStatus:))]
        fn did_change_authorization_status(&self, manager: *mut AnyObject, status: i32) {
            handle_authorization(self, manager, AuthStatus::from_code(status));
        }
    }
);

impl LocationDelegate {
    fn new(tx: oneshot::Sender<Result<(f64, f64), String>>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(DelegateIvars {
            tx: Mutex::new(Some(tx)),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn complete(&self, result: Result<(f64, f64), String>) {
        if let Some(tx) = self
            .ivars()
            .tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(result);
        }
    }
}

struct LiveRequest {
    manager: Retained<AnyObject>,
    _delegate: Retained<LocationDelegate>,
}

// Only touched on the AppKit main thread (start + CoreLocation callbacks).
unsafe impl Send for LiveRequest {}
unsafe impl Sync for LiveRequest {}

static LIVE: OnceLock<Mutex<Option<LiveRequest>>> = OnceLock::new();

fn live() -> &'static Mutex<Option<LiveRequest>> {
    LIVE.get_or_init(|| Mutex::new(None))
}

pub async fn request_location(app: &AppHandle) -> Result<(f64, f64), String> {
    let executable = std::env::current_exe().map_err(|err| err.to_string())?;
    if !is_bundled_macos_app(&executable) {
        return Err(UNBUNDLED_HINT.into());
    }
    let (tx, rx) = oneshot::channel();
    app.run_on_main_thread(move || start_on_main_thread(tx))
        .map_err(|e| e.to_string())?;
    let result = match tokio::time::timeout(NATIVE_LOCATION_TIMEOUT, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("定位已取消".into()),
        Err(_) => Err(
            "系统定位超时。请确认已开启定位服务并允许走山访问位置，或手动勾选省份。".into(),
        ),
    };
    if result.is_err() {
        let app = app.clone();
        let _ = app.run_on_main_thread(stop_live_request);
    }
    result
}

fn start_on_main_thread(tx: oneshot::Sender<Result<(f64, f64), String>>) {
    if let Err((tx, message)) = try_start(tx) {
        let _ = tx.send(Err(message));
    }
}

fn try_start(
    tx: oneshot::Sender<Result<(f64, f64), String>>,
) -> Result<(), (oneshot::Sender<Result<(f64, f64), String>>, String)> {
    let cls = match AnyClass::get(c"CLLocationManager") {
        Some(cls) => cls,
        None => return Err((tx, "当前系统缺少定位服务".into())),
    };
    let enabled: bool = unsafe { msg_send![cls, locationServicesEnabled] };
    if !enabled {
        return Err((tx, SERVICES_OFF_HINT.into()));
    }

    stop_live_request();

    let manager: Retained<AnyObject> = unsafe { msg_send![cls, new] };
    unsafe {
        let _: () = msg_send![&*manager, setDesiredAccuracy: 1000.0_f64];
    }

    let status = authorization_status(&*manager);
    let plan = location_start_plan(status);
    eprintln!("[locate] corelocation auth={status:?} plan={plan:?}");
    if let Some(message) = plan.abort_message {
        return Err((tx, message.into()));
    }

    if let Some(coord) = cached_coordinate(&*manager) {
        let _ = tx.send(Ok((coord.longitude, coord.latitude)));
        return Ok(());
    }

    let delegate = LocationDelegate::new(tx);
    unsafe {
        let _: () = msg_send![&*manager, setDelegate: &*delegate];
    }

    // Retain before starting updates so a synchronous callback cannot drop us.
    *live().lock().unwrap_or_else(|e| e.into_inner()) = Some(LiveRequest {
        manager: manager.clone(),
        _delegate: delegate,
    });

    if plan.request_when_in_use {
        unsafe {
            let _: () = msg_send![&*manager, requestWhenInUseAuthorization];
        }
    }
    if plan.start_updating {
        start_updates(&*manager);
    }
    Ok(())
}

fn handle_authorization(delegate: &LocationDelegate, manager: *mut AnyObject, status: AuthStatus) {
    let Some(manager_ref) = (unsafe { manager.as_ref() }) else {
        return;
    };
    let plan = location_start_plan(status);
    if let Some(message) = plan.abort_message {
        stop_updates(manager_ref);
        delegate.complete(Err(message.into()));
        return;
    }
    if status == AuthStatus::Authorized {
        if let Some(coord) = cached_coordinate(manager_ref) {
            stop_updates(manager_ref);
            delegate.complete(Ok((coord.longitude, coord.latitude)));
            return;
        }
        if plan.start_updating {
            start_updates(manager_ref);
        }
    }
}

fn start_updates(manager: &AnyObject) {
    unsafe {
        let _: () = msg_send![manager, startUpdatingLocation];
    }
}

fn stop_updates(manager: &AnyObject) {
    unsafe {
        let _: () = msg_send![manager, stopUpdatingLocation];
    }
}

fn stop_live_request() {
    let previous = live().lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(previous) = previous {
        unsafe {
            let _: () = msg_send![&*previous.manager, stopUpdatingLocation];
            let _: () = msg_send![&*previous.manager, setDelegate: std::ptr::null::<AnyObject>()];
        }
    }
}

fn authorization_status(manager: &AnyObject) -> AuthStatus {
    let code: i32 = unsafe { msg_send![manager, authorizationStatus] };
    AuthStatus::from_code(code)
}

fn cached_coordinate(manager: &AnyObject) -> Option<Coordinate> {
    let loc: Option<Retained<AnyObject>> = unsafe { msg_send![manager, location] };
    let loc = loc?;
    let timestamp: Option<Retained<AnyObject>> = unsafe { msg_send![&*loc, timestamp] };
    if let Some(timestamp) = timestamp {
        let interval: f64 = unsafe { msg_send![&*timestamp, timeIntervalSinceNow] };
        if interval < -CACHED_LOCATION_MAX_AGE_SECS {
            return None;
        }
    }
    read_coordinate(&*loc)
}

fn read_last_coordinate(locations: *mut AnyObject) -> Option<Coordinate> {
    if locations.is_null() {
        return None;
    }
    let last: Option<Retained<AnyObject>> = unsafe { msg_send![locations, lastObject] };
    last.as_deref().and_then(read_coordinate)
}

fn read_coordinate(location: &AnyObject) -> Option<Coordinate> {
    let coord: Coordinate = unsafe { msg_send![location, coordinate] };
    if !coord.latitude.is_finite() || !coord.longitude.is_finite() {
        return None;
    }
    if coord.latitude.abs() < f64::EPSILON && coord.longitude.abs() < f64::EPSILON {
        return None;
    }
    Some(coord)
}

fn map_location_error(error: *mut AnyObject) -> String {
    if error.is_null() {
        return "系统定位失败".into();
    }
    let code: isize = unsafe { msg_send![error, code] };
    match code {
        1 => PERMISSION_HINT.into(),
        0 => "暂时无法获取位置，请稍后重试或手动勾选省份。".into(),
        2 => "定位网络失败。请检查网络后重试，或手动勾选省份。".into(),
        _ => format!("系统定位失败（错误码 {code}）"),
    }
}
