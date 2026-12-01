mod commands;
mod db;
mod protocol;
mod types;

use std::sync::Mutex;

use commands::AppState;
use tauri::Manager;

use std::io;

#[cfg(not(mobile))]
use directories::ProjectDirs;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // `mut` is only needed on mobile, where the camera plugin is added below.
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());

    #[cfg(mobile)]
    {
        builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    }

    builder
        .setup(|app| {
            #[cfg(mobile)]
            let dir = app.path().app_data_dir()?;
            #[cfg(not(mobile))]
            // Keep the legacy qualifier: changing it would move existing
            // users' settings to a new directory.
            let dir = ProjectDirs::from("com", "stride", "companion")
                .map(|dirs| dirs.data_dir().to_path_buf())
                .ok_or_else(|| io::Error::other("no data directory for this platform"))?;
            std::fs::create_dir_all(&dir)?;
            let db = db::Db::open(&dir).map_err(|error| {
                io::Error::other(format!("could not open the companion database: {error}"))
            })?;
            app.manage(AppState { db: Mutex::new(db) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::get_catalog,
            commands::get_sales,
            commands::record_sale,
            commands::pair,
            commands::sync_now,
            commands::send_scan,
            commands::platform,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Zedko Companion");
}
