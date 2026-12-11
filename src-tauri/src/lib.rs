pub mod cache;
pub mod commands;
pub mod config;
pub mod daily;
pub mod db;
pub mod explore_qa;
pub mod media;
pub mod models;
pub mod poi;
pub mod regions;
pub mod routes;
pub mod state;

mod location_plan;

#[cfg(target_os = "macos")]
mod macos_location;

use state::AppState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    crate::poi::configure_from_cli_args();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            app.manage(AppState::new(app.handle().clone())?);
            let handle = app.handle().clone();
            allow_geolocation(&handle);
            tauri::async_runtime::spawn(async move {
                match crate::poi::ensure_amap_status(&handle).await {
                    Ok(status) => {
                        if !status.reachable {
                            eprintln!(
                                "[amap] startup probe unreachable: {}",
                                status.reason.unwrap_or_default()
                            );
                        }
                    }
                    Err(err) => {
                        eprintln!("[amap] startup probe failed: {err:#}");
                    }
                }
            });
            let llm_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match crate::explore_qa::ensure_llm_status(&llm_handle).await {
                    Ok(status) => {
                        if !status.reachable {
                            eprintln!(
                                "[llm] startup probe unreachable: {}",
                                status.reason.unwrap_or_default()
                            );
                        }
                    }
                    Err(err) => {
                        eprintln!("[llm] startup probe failed: {err}");
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_setup_status,
            commands::default_storage_directory,
            commands::pick_storage_directory,
            commands::initialize_storage,
            commands::get_config,
            commands::save_config,
            commands::check_amap_status,
            commands::check_llm_status,
            commands::get_regions,
            commands::get_cached_regions,
            commands::locate_current_province,
            commands::get_device_location,
            commands::get_pois_by_city,
            commands::get_pois_in_bounds,
            commands::get_city_center,
            commands::get_city_districts,
            commands::get_district_streets,
            commands::resolve_location,
            commands::ensure_city_poi,
            commands::ensure_poi_prefetch,
            commands::start_poi_prefetch,
            commands::get_daily_spot,
            commands::search_routes,
            commands::get_route_detail,
            commands::get_two_bulu_session_status,
            commands::import_two_bulu_cookies,
            commands::toggle_spot_favorite,
            commands::toggle_spot_visited,
            commands::toggle_route_favorite,
            commands::toggle_route_visited,
            commands::get_spot_records,
            commands::get_route_records,
            commands::add_note,
            commands::get_notes,
            commands::upload_spot_media,
            commands::upload_route_media,
            commands::get_media,
            commands::clear_route_cache,
            commands::change_storage_root,
            commands::complete_onboarding,
            commands::get_media_absolute_path,
            commands::llm_chat,
            commands::resolve_explore_candidates,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn allow_geolocation(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.with_webview(|webview| {
        #[cfg(windows)]
        attach_geolocation_permission(webview);
        #[cfg(not(windows))]
        let _ = webview;
    });
}

#[cfg(windows)]
fn attach_geolocation_permission(webview: tauri::webview::PlatformWebview) {
    use webview2_com::{
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
            COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        },
        PermissionRequestedEventHandler,
    };

    let controller = webview.controller();
    unsafe {
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let handler = PermissionRequestedEventHandler::create(Box::new(|_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
            args.PermissionKind(&mut kind)?;
            if kind == COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION {
                args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
            }
            Ok(())
        }));
        let mut token = 0_i64;
        let _ = core.add_PermissionRequested(&handler, &mut token);
    }
}
