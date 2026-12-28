#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod controller;
mod engine;
mod i18n;
mod ipc;
mod model;
mod monitor;
mod netif;
mod policy;
mod sockets;
mod ui;

use std::{path::Path, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        // Internal mode, started by the interface with administrator rights.
        [mode, flag, session] if mode == "engine" && flag == "--session" => engine::run(Path::new(session)),
        _ => {
            i18n::set(i18n::Language::of_system());
            ui::run()
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("NetPick: {e:#}");
            ExitCode::FAILURE
        }
    }
}
