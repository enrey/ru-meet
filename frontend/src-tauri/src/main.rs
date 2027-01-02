#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use log;

fn main() {
    if std::env::var_os("RUST_LOG").is_none() {
        std::env::set_var("RUST_LOG", "info,ort::logging=warn");
    }
    app_lib::logging::init();
    app_lib::run_background_worker();
    app_lib::run_tts_server();
    app_lib::run_mcp_server();

    log::info!("Starting application...");
    app_lib::run();
}
