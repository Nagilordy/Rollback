#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Rollback for the PC: a Jellyfin client that opens at once and never makes you wait.

// Drawing takes many small facts: bundling them up would only hide them.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]

mod api;
mod app;
mod check;
mod images;
mod model;
mod mpv;
mod pages;
mod player;
mod rules;
mod settings;
mod signin;
mod store;
mod ui;
mod window;

/// (The build with big picture is an app of its own, next to the PC app.)
const NAME: &str = if cfg!(feature = "bigpicture") { "Rollback Big Picture" } else { "Rollback" };
const APP_ID: &str = if cfg!(feature = "bigpicture") { "rollback-bigpicture" } else { "rollback" };

fn main() -> eframe::Result {
    // Windows gives a program with a window no console: answers in a terminal need the terminal's.
    #[cfg(windows)]
    if std::env::args().len() > 1 {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(process: u32) -> i32;
        }
        unsafe { AttachConsole(u32::MAX) };
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("{NAME} {}", api::VERSION);
            return Ok(());
        }
        Some("--check-engine") => std::process::exit(if mpv::check_engine() { 0 } else { 1 }),
        Some("--check-server") => std::process::exit(if check::run(&args[1..]) { 0 } else { 1 }),
        _ => {}
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(NAME)
            .with_app_id(APP_ID)
            .with_icon(icon)
            // Rollback draws up to the top itself (window.rs).
            .with_decorations(false)
            // For its round corners.
            .with_transparent(true)
            .with_inner_size([1600.0, 900.0])
            .with_min_inner_size([1000.0, 600.0]),
        renderer: eframe::Renderer::Glow,
        // Shapes are smoothed as they're drawn; a multisampled window would only slow video down.
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        persist_window: true,
        persistence_path: Some(store::dir("config").join("window.ron")),
        ..Default::default()
    };
    eframe::run_native(NAME, options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
