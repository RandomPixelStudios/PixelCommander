#![recursion_limit = "512"]
#![cfg_attr(windows, windows_subsystem = "windows")]
//! PixelCommander – two-panel file manager in the style of Total Commander, built on pixelui.
mod app;
mod archive;
mod clip;
mod cmds;
mod commands;
mod config;
mod dialogs;
mod fileops;
mod i18n;
mod icon_data;
mod icons;
mod panel;
mod remote;
mod settings;
mod updater;
mod util;
mod vfs;
mod windows;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect();
    if std::env::args().any(|a| a == "--version") { println!("PixelCommander {}", env!("CARGO_PKG_VERSION")); return; }
    i18n::set_language(&config::s("language"));
    let (w, h) = (config::get("window_size").get(0).and_then(|v| v.as_f64()).unwrap_or(1150.0) as f32, config::get("window_size").get(1).and_then(|v| v.as_f64()).unwrap_or(740.0) as f32);
    let mut spec = pixelui::WindowSpec::new("PixelCommander", w, h).maximized(config::b("maximized"));
    if let Some((iw, ih, rgba)) = icons::app_icon() { spec = spec.icon(iw, ih, rgba); }
    let theme = match config::s("theme").as_str() { "dark" => pixelui::Theme::dark(), "light" => pixelui::Theme::light(), _ => pixelui::Theme::system() };
    let first_start = !config::b("setup_done") && !config::config_file().exists();
    pixelui::run(spec, theme, move |waker| {
        let mut app = app::PixelApp::new(waker, &args);
        if first_start { app.dialogs.push(dialogs::Dialog::setup_wizard()); }
        app
    });
}
