#![recursion_limit = "512"]
#![cfg_attr(windows, windows_subsystem = "windows")]
//! PixelCommander – fast two-panel file manager, built on pixelui.
mod app;
mod archive;
mod buttonbar;
mod clip;
mod cmds;
mod commands;
mod config;
mod dialogs;
mod fileops;
mod i18n;
mod icon_data;
mod front;
mod icons;
mod imageview;
mod lister;
mod menu;
mod model;
mod net;
mod panel;
mod remote;
mod settings;
mod shell;
mod updater;
mod util;
mod vfs;
mod windows;
#[cfg(test)]
mod tests;
// the tests expect Linux programs and paths
#[cfg(all(test, unix))]
mod gui_tests;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect();
    if std::env::args().any(|a| a == "--version") { println!("PixelCommander {} ({})", env!("CARGO_PKG_VERSION"), env!("PC_RELEASE_DATE")); return; }
    #[cfg(windows)]
    {
        // No "There is no disk in the drive" message boxes when a panel or the drive bar touches an empty drive.
        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
        unsafe { SetErrorMode(0x0001 | 0x8000); } // SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX
    }
    if std::env::args().any(|a| a == "--self-test") { std::process::exit(self_test()); }
    i18n::set_language(&config::s("language"));
    let (w, h) = (config::get("window_size").get(0).and_then(|v| v.as_f64()).unwrap_or(1150.0) as f32, config::get("window_size").get(1).and_then(|v| v.as_f64()).unwrap_or(740.0) as f32);
    let mut spec = pixelui::WindowSpec::new("PixelCommander", w, h).app_id("pixelcommander").maximized(config::b("maximized"));
    if let Some((iw, ih, rgba)) = icons::app_icon() { spec = spec.icon(iw, ih, rgba); }
    let theme = match config::s("theme").as_str() { "dark" => pixelui::Theme::dark(), "light" => pixelui::Theme::light(), _ => pixelui::Theme::system() };
    std::thread::spawn(|| archive::clean_temp(&std::env::temp_dir(), 7));
    let first_start = !config::b("setup_done") && !config::config_file().exists();
    pixelui::run(spec, theme, move |waker| {
        let mut app = app::PixelApp::new(waker, &args);
        if first_start { app.dialogs.push(dialogs::Dialog::setup_wizard()); }
        app
    });
}

/// Non-GUI check used by the installer tests: config, translations, drives, folder listing, icons.
fn self_test() -> i32 {
    println!("PixelCommander {} self-test", env!("CARGO_PKG_VERSION"));
    println!("config: {} (portable: {})", config::config_file().display(), config::portable());
    i18n::set_language("de");
    println!("i18n: Copy -> {}", i18n::tr("Copy"));
    let drives = util::drive_letters();
    println!("drives: {}", drives.iter().map(|d| d.path.clone()).collect::<Vec<_>>().join(" "));
    let home = config::home();
    let n = match std::fs::read_dir(&home) { Ok(r) => r.count(), Err(e) => { eprintln!("cannot list {}: {e}", home.display()); return 1; } };
    println!("home: {} ({n} entries)", home.display());
    // must come back even where the network search of the system hangs
    #[cfg(windows)] {
        let t = std::time::Instant::now();
        let n = match net::fetch(&net::Place::default(), None) { Ok(net::Found::Names(v)) => v.len(), _ => 0 };
        println!("network: {n} computer(s) in {:.1} s", t.elapsed().as_secs_f32());
        if t.elapsed().as_secs() > 15 { eprintln!("network search takes too long"); return 1; }
    }
    if icons::app_icon().is_none() { eprintln!("app icon missing"); return 1; }
    println!("self-test ok");
    0
}
