use std::path::Path;
use std::time::Duration;

pub const NATIVE_LOCATION_TIMEOUT: Duration = Duration::from_secs(10);

pub const PERMISSION_HINT: &str =
    "未获得定位权限。请在「系统设置 → 隐私与安全性 → 定位服务」中允许 mounting 访问位置，或手动勾选省份。";
pub const SERVICES_OFF_HINT: &str =
    "系统定位服务未开启。请在「系统设置 → 隐私与安全性 → 定位服务」中打开后重试，或手动勾选省份。";
pub const UNBUNDLED_HINT: &str =
    "当前是开发模式，macOS 不会弹出定位权限。请打开打包后的 mounting.app，或直接手动勾选省份。";

pub const AUTH_NOT_DETERMINED: i32 = 0;
pub const AUTH_RESTRICTED: i32 = 1;
pub const AUTH_DENIED: i32 = 2;
pub const AUTH_AUTHORIZED_ALWAYS: i32 = 3;
pub const AUTH_AUTHORIZED_WHEN_IN_USE: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthStatus {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
    Other(i32),
}

impl AuthStatus {
    pub fn from_code(code: i32) -> Self {
        match code {
            AUTH_NOT_DETERMINED => Self::NotDetermined,
            AUTH_RESTRICTED => Self::Restricted,
            AUTH_DENIED => Self::Denied,
            AUTH_AUTHORIZED_ALWAYS | AUTH_AUTHORIZED_WHEN_IN_USE => Self::Authorized,
            other => Self::Other(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocationStartPlan {
    pub request_when_in_use: bool,
    pub start_updating: bool,
    pub abort_message: Option<&'static str>,
}

/// macOS will not show a location TCC prompt if we only call
/// `requestWhenInUseAuthorization`. The dialog appears after `startUpdatingLocation`.
pub fn location_start_plan(status: AuthStatus) -> LocationStartPlan {
    match status {
        AuthStatus::Denied | AuthStatus::Restricted => LocationStartPlan {
            request_when_in_use: false,
            start_updating: false,
            abort_message: Some(PERMISSION_HINT),
        },
        AuthStatus::NotDetermined => LocationStartPlan {
            request_when_in_use: true,
            start_updating: true,
            abort_message: None,
        },
        AuthStatus::Authorized | AuthStatus::Other(_) => LocationStartPlan {
            request_when_in_use: false,
            start_updating: true,
            abort_message: None,
        },
    }
}

/// macOS TCC only prompts for a real `.app` bundle. `tauri dev` runs a bare binary.
pub fn is_bundled_macos_app(executable: &Path) -> bool {
    let macos_dir = match executable.parent() {
        Some(path) => path,
        None => return false,
    };
    if macos_dir.file_name().and_then(|name| name.to_str()) != Some("MacOS") {
        return false;
    }
    let contents = match macos_dir.parent() {
        Some(path) => path,
        None => return false,
    };
    if contents.file_name().and_then(|name| name.to_str()) != Some("Contents") {
        return false;
    }
    contents
        .parent()
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .map(|name| name.ends_with(".app"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_determined_must_start_updates_or_macos_shows_no_prompt() {
        let plan = location_start_plan(AuthStatus::NotDetermined);
        assert!(
            plan.request_when_in_use,
            "should request when-in-use authorization"
        );
        assert!(
            plan.start_updating,
            "macOS only shows the location permission dialog after startUpdatingLocation"
        );
        assert!(plan.abort_message.is_none());
    }

    #[test]
    fn authorized_starts_updates_without_reprompt() {
        let plan = location_start_plan(AuthStatus::Authorized);
        assert!(!plan.request_when_in_use);
        assert!(plan.start_updating);
        assert!(plan.abort_message.is_none());
    }

    #[test]
    fn denied_does_not_start_updates() {
        let plan = location_start_plan(AuthStatus::Denied);
        assert!(!plan.request_when_in_use);
        assert!(!plan.start_updating);
        assert_eq!(plan.abort_message, Some(PERMISSION_HINT));
    }

    #[test]
    fn unknown_status_still_starts_updates() {
        let plan = location_start_plan(AuthStatus::Other(99));
        assert!(plan.start_updating);
        assert!(plan.abort_message.is_none());
    }

    #[test]
    fn native_timeout_is_short_enough_that_the_button_cannot_look_stuck() {
        assert!(
            NATIVE_LOCATION_TIMEOUT <= Duration::from_secs(12),
            "native location timeout {:?} is too long; the UI will sit on 定位中",
            NATIVE_LOCATION_TIMEOUT
        );
        assert!(NATIVE_LOCATION_TIMEOUT >= Duration::from_secs(5));
    }

    #[test]
    fn info_plist_declares_location_usage_or_macos_silently_skips_the_prompt() {
        let plist = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Info.plist"));
        for key in [
            "NSLocationWhenInUseUsageDescription",
            "NSLocationUsageDescription",
            "NSLocationAlwaysAndWhenInUseUsageDescription",
        ] {
            assert!(
                plist.contains(key),
                "Info.plist missing {key}; CoreLocation will not show a permission prompt"
            );
            let after = plist.split(key).nth(1).unwrap_or("");
            assert!(
                after.contains("<string>") && !after.contains("<string></string>"),
                "{key} must have a non-empty usage string"
            );
        }
    }

    #[test]
    fn bundled_app_path_is_detected() {
        use std::path::Path;
        assert!(is_bundled_macos_app(Path::new(
            "/tmp/mounting.app/Contents/MacOS/mounting"
        )));
        assert!(!is_bundled_macos_app(Path::new(
            "/Users/luna/Documents/projects/mounting/src-tauri/target/debug/mounting"
        )));
        assert!(!is_bundled_macos_app(Path::new("mounting")));
    }

    #[test]
    fn unbundled_binary_aborts_before_waiting_for_corelocation() {
        use std::path::Path;
        assert!(UNBUNDLED_HINT.contains("开发模式"));
        assert!(UNBUNDLED_HINT.contains("mounting.app"));
        let unbundled = location_start_plan(AuthStatus::NotDetermined);
        assert!(unbundled.abort_message.is_none());
        assert!(
            !is_bundled_macos_app(Path::new("target/debug/mounting")),
            "tauri dev binary must be treated as unbundled so we abort immediately"
        );
    }

    #[test]
    fn entitlements_allow_location_and_webview_jit() {
        let entitlements = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Entitlements.plist"));
        assert!(
            entitlements.contains("com.apple.security.personal-information.location"),
            "hardened runtime without location entitlement silently blocks CoreLocation"
        );
        assert!(
            entitlements.contains("com.apple.security.cs.allow-jit"),
            "custom entitlements replace Tauri defaults; WKWebView needs allow-jit"
        );
    }
}
