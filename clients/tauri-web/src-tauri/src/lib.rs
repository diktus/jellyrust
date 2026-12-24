mod commands;
mod state;

use state::TauriSessionState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(TauriSessionState::default())
        .invoke_handler(tauri::generate_handler![
            commands::probe_server,
            commands::register_user,
            commands::login_user,
            commands::logout_user,
            commands::list_libraries,
            commands::create_library,
            commands::scan_library,
            commands::list_items,
            commands::get_resume_items,
            commands::list_shows,
            commands::get_show_detail,
            commands::refresh_item_artwork,
            commands::refresh_show_artwork,
            commands::get_playback_info,
            commands::report_progress,
        ])
        .run(tauri::generate_context!())
        .expect("error while running JellyRust Tauri application");
}
