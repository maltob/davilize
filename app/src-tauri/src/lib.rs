//! Davilize desktop app: a Tauri shell over `dv-engine` (queries) and
//! `dv-render` (charts and exports). The same crates back the `davilize` CLI.

pub mod commands;
pub mod credentials;
pub mod error;
pub mod service;
pub mod state;

use std::sync::Arc;

/// Starts the desktop window.
pub fn run() {
    let state = match state::AppState::new() {
        Ok(state) => Arc::new(state),
        Err(err) => {
            eprintln!("cannot start the query engine: {err}");
            std::process::exit(1);
        }
    };
    // Connection secrets and Microsoft sign-ins come from the keychain when the environment
    // does not set them.
    dv_engine::set_secret_store(credentials::secret);
    dv_engine::web::set_token_provider(credentials::token);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::add_data_files,
            commands::open_report,
            commands::import_report,
            commands::save_report,
            commands::create_sample_report,
            commands::preview_dataset,
            commands::search_dataset,
            commands::column_values,
            commands::profile_dataset,
            commands::render_visual,
            commands::render_dashboard_visual,
            commands::export_report,
            commands::validate_calculated_field,
            commands::register_calculated_fields,
            commands::cancel_query,
            commands::add_web_source,
            commands::refresh_report,
            commands::connect_database,
            commands::database_connections,
            commands::add_database_tables,
            commands::save_credential,
            commands::forget_credential,
            commands::start_microsoft_sign_in,
            commands::finish_microsoft_sign_in,
            commands::cancel_microsoft_sign_in,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Davilize app");
}
