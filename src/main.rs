#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;
mod storage;
mod terminal;
mod ui;
mod win32;

use ui::main_window::{AppRuntime, MainWindow};
use windows_reactor::{App, WindowPolicy};

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");
    let handle = AppRuntime(runtime.handle().clone());

    let policy = WindowPolicy::new()
        .title("rsterm")
        .client_size(1280.0, 760.0)
        .minimum_client_size(820.0, 480.0);

    if let Err(err) = App::run_component_with_policy::<MainWindow>(handle, policy) {
        eprintln!("Application error: {err:?}");
    }
}

