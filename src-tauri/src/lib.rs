pub mod cache;
pub mod commands;
pub mod config;
pub mod daily;
pub mod db;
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
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            app.manage(AppState::new(app.handle().clone())?);
            let handle = app.handle().clone();
            if let Err(err) = crate::poi::maybe_start_prefetch(handle) {
                eprintln!("[poi] startup prefetch check failed: {err:#}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_setup_status,
            commands::default_storage_directory,
            commands::pick_storage_directory,
            commands::initialize_storage,
            commands::get_config,
            commands::save_config,
            commands::get_regions,
            commands::locate_current_province,
            commands::get_device_location,
            commands::get_pois_by_city,
            commands::get_city_center,
            commands::get_city_districts,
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
            commands::rebuild_city_poi_cache,
            commands::change_storage_root,
            commands::complete_onboarding,
            commands::get_media_absolute_path,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
