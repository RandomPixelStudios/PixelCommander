//! The button bar: commands, programs (also AppImages), files and folders ("cd /path"), and the icons they get by themselves.
use crate::{app::PixelApp, commands, config, dialogs::Dialog, i18n::tr, icons, panel::Mode, util};
use pixelui::*;
use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, sync::mpsc};

/// Command, icon file (empty: found automatically), tooltip.
pub type Button = (String, String, String);

pub fn load() -> Vec<Button> {
    config::get("buttons").as_array().map(|a| a.iter().filter_map(|b| {
        let s = |i: usize| b.get(i).and_then(|x| x.as_str()).unwrap_or("").to_string();
        b.as_array()?.first()?.as_str()?;
        Some((s(0), s(1), s(2)))
    }).collect()).unwrap_or_default()
}
pub fn store(b: &[Button]) { config::set("buttons", serde_json::Value::Array(b.iter().map(|(c, i, t)| serde_json::json!([c, i, t])).collect())); }

const BTN: f32 = 32.0;
const ROW: f32 = 34.0;
fn is_sep(b: &Button) -> bool { b.0 == "-" || b.0.is_empty() }

/// Places of the buttons below each other in as many rows as needed: x, row, width.
fn layout(b: &[Button], w: f32) -> Vec<(f32, usize, f32)> {
    let (mut x, mut row) = (0.0, 0);
    b.iter().map(|b| {
        let bw = if is_sep(b) { 10.0 } else { BTN };
        if x + bw > w && x > 0.0 { x = 0.0; row += 1; }
        let p = (x, row, bw); x += bw + 2.0; p
    }).collect()
}

/// The folder of a "cd …" button.
pub fn cd_target(cmd: &str) -> Option<String> {
    let p = cmd.strip_prefix("cd ")?.trim();
    // with quotes, or as it is ("cd /my folder")
    let p = if Path::new(p).is_dir() { p.to_string() } else { util::split_command(p).into_iter().next()? };
    Some(util::expand_user(&p))
}
/// A button may stand for a document: that is opened, not started.
pub fn document(cmd: &str) -> Option<String> {
    let p = util::expand_user(&util::split_command(cmd).into_iter().next()?);
    (Path::new(&p).is_file() && !util::is_executable_file(&p) && !is_appimage(&p)).then_some(p)
}
fn is_appimage(p: &str) -> bool { p.to_lowercase().ends_with(".appimage") }

/// The file, folder or program behind a button.
fn target(cmd: &str) -> Option<String> {
    if cmd.starts_with("cm_") { return None; }
    if let Some(d) = cd_target(cmd) { return Path::new(&d).exists().then_some(d); }
    let p = util::expand_user(&util::split_command(cmd).into_iter().next()?);
    if p.is_empty() { None } else if Path::new(&p).is_absolute() { Path::new(&p).exists().then_some(p) } else { config::which(&p).map(|p| p.to_string_lossy().into_owned()) }
}

/// The button for a file or folder that was dropped on the bar.
pub fn button_for(path: &str) -> Button {
    let name = util::basename(path);
    if Path::new(path).is_dir() { return (format!("cd {}", util::shell_quote(path)), String::new(), name); }
    if name.ends_with(".desktop") && let Ok(t) = std::fs::read_to_string(path) {
        let mut d = util::desktop_entry(&t);
        if let Some(cmd) = d.remove("Exec").and_then(|e| exec_command(&e)) {
            let icon = d.get("Icon").and_then(|i| find_icon(i, Path::new(&util::home_str()))).unwrap_or_default();
            let tip = d.remove(&format!("Name[{}]", crate::i18n::language())).or(d.remove("Name")).unwrap_or(name);
            return (cmd, icon, tip);
        }
    }
    (util::shell_quote(path), String::new(), util::split_ext(&name, false).0.to_string())
}
/// Exec line of a .desktop file without its placeholders (%U, %f…).
fn exec_command(e: &str) -> Option<String> {
    let v: Vec<String> = util::split_command(e).into_iter().filter(|x| !(x.len() == 2 && x.starts_with('%'))).map(|x| util::shell_quote(&x.replace("%%", "%"))).collect();
    (!v.is_empty()).then(|| v.join(" "))
}

// ---------------------------------------------------------------- icons

/// Drawings of PixelCommander that can be chosen besides the ones of the commands.
const OTHER: [&str; 5] = ["folder", "exe", "home", "drive", "usb"];
/// The icon chosen for a button: "tool:name" is one of PixelCommander, everything else a file.
pub fn chosen_icon(icon: &str, size: u32) -> Option<Image> {
    match icon.strip_prefix("tool:") {
        Some("folder") => icons::folder(size), Some("exe") => icons::exe(size), Some("home") => icons::drive("user-home", size),
        Some("drive") => icons::drive("", size), Some("usb") => icons::drive("drive-removable-media", size),
        Some(n) => icons::line(n, size),
        None => if icon.is_empty() { None } else { icons::from_file(icon, size) },
    }
}
/// The chosen icon, or the one that is found automatically.
pub fn icon_of(cmd: &str, icon: &str, size: u32, ui: &mut Ui) -> Option<Image> { chosen_icon(icon, size).or_else(|| if cmd.trim().is_empty() { None } else { auto_icon(cmd, size, ui) }) }

/// Name and icon value of everything the icon dialog offers.
pub fn own_icons() -> Vec<(String, String)> { OTHER.iter().copied().chain(icons::line_names()).map(|n| (n.replace('_', " "), format!("tool:{n}"))).collect() }
/// The icons of installed programs, by name.
pub fn installed_icons(home: &Path) -> Vec<(String, String)> {
    let mut all = std::collections::BTreeMap::new();
    let mut add = |d: PathBuf| for f in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
        if f.extension().is_some_and(|x| x == "svg" || x == "png") && let Some(n) = f.file_stem() { all.entry(n.to_string_lossy().into_owned()).or_insert_with(|| f.to_string_lossy().into_owned()); }
    };
    if cfg!(unix) {
        // the best sizes first: later ones do not replace them
        for s in SIZES { for b in icon_bases(home) { add(b.join("hicolor").join(s).join("apps")); } }
        add("/usr/share/pixmaps".into());
    }
    all.into_iter().collect()
}

const SIZES: [&str; 11] = ["scalable", "512x512", "256x256", "128x128", "96x96", "64x64", "48x48", "32x32", "64", "48", "32"];
fn icon_bases(home: &Path) -> [PathBuf; 6] {
    [home.join(".local/share/icons"), home.join(".icons"), "/usr/local/share/icons".into(), "/usr/share/icons".into(),
        "/var/lib/flatpak/exports/share/icons".into(), home.join(".local/share/flatpak/exports/share/icons")]
}

/// The icon of a button without its own icon file. Programs are looked up in the background.
pub fn auto_icon(cmd: &str, size: u32, ui: &mut Ui) -> Option<Image> {
    if let Some(i) = icons::tool(cmd, size) { return Some(i); }
    if cmd.starts_with("cm_") { return None; }
    if cmd.starts_with("cd ") { return icons::folder(size); }
    type Found = (String, Option<String>);
    type Known = (HashMap<String, Option<Option<String>>>, (mpsc::Sender<Found>, mpsc::Receiver<Found>));
    thread_local! { static ICONS: RefCell<Known> = RefCell::new((HashMap::new(), mpsc::channel())); }
    let found = ICONS.with(|k| {
        let (known, (tx, rx)) = &mut *k.borrow_mut();
        for (c, r) in rx.try_iter() { known.insert(c, Some(r)); }
        if let Some(r) = known.get(cmd) { return r.clone(); }
        known.insert(cmd.to_string(), None);
        let (tx, cmd, store, home) = (tx.clone(), cmd.to_string(), config::config_dir().join("icons"), util::home_str());
        std::thread::spawn(move || {
            let exe = util::split_command(&cmd).into_iter().next().unwrap_or_default();
            let _ = tx.send((cmd, program_icon(&exe, &store, Path::new(&home))));
        });
        None
    });
    if found.is_none() { ui.repaint_after(std::time::Duration::from_millis(100)); }
    found.flatten().and_then(|p| icons::from_file(&p, size)).or_else(|| match document(cmd) { Some(d) => icons::for_name(&d, false, size), None => icons::exe(size) })
}

/// Picture file for a program: out of the AppImage, from its menu entry, or an icon with its name.
fn program_icon(exe: &str, store: &Path, home: &Path) -> Option<String> {
    if exe.is_empty() || cfg!(windows) { return None; }
    if let Some(i) = appimage_icon(exe, store) { return Some(i); }
    let name = util::basename(exe);
    for d in util::desktop_dirs(&home.to_string_lossy()) {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for f in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "desktop")) {
            let Ok(t) = std::fs::read_to_string(&f) else { continue };
            let e = util::desktop_entry(&t);
            let Some(prog) = e.get("Exec").and_then(|x| util::split_command(x).into_iter().next()) else { continue };
            // "gimp" and "/usr/bin/gimp" are the same, two different paths are not
            let same = prog == exe || (!(prog.contains('/') && exe.contains('/')) && util::basename(&prog) == name);
            if same && let Some(i) = e.get("Icon").and_then(|i| find_icon(i, home)) { return Some(i); }
        }
    }
    find_icon(&name, home)
}

/// Icon file for a name from a .desktop file, the largest one of the installed themes.
fn find_icon(name: &str, home: &Path) -> Option<String> {
    if name.is_empty() { return None; }
    if util::is_abs(name) { return Path::new(name).is_file().then(|| name.to_string()); }
    let bases = icon_bases(home);
    let file = |d: PathBuf| ["svg", "png"].iter().map(|x| d.join(format!("{name}.{x}"))).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned());
    let theme = |t: PathBuf| SIZES.iter()
        .find_map(|s| file(t.join(s).join("apps")).or_else(|| file(t.join("apps").join(s))));
    bases.iter().find_map(|b| theme(b.join("hicolor")))
        .or_else(|| file("/usr/share/pixmaps".into()))
        .or_else(|| bases.iter().filter_map(|b| std::fs::read_dir(b).ok()).flat_map(|r| r.flatten()).find_map(|t| theme(t.path())))
}

/// The icon inside an AppImage, kept in `store`. Only type 2 is asked for it: that one unpacks single files without starting the program.
fn appimage_icon(path: &str, store: &Path) -> Option<String> {
    use std::io::Read;
    let mut h = [0u8; 11];
    std::fs::File::open(path).ok()?.read_exact(&mut h).ok()?;
    if &h[..4] != b"\x7fELF" || &h[8..] != b"AI\x02" { return None; }
    let md = std::fs::metadata(path).ok()?;
    let key = format!("{:08x}", crc32fast::hash(format!("{path}|{}|{:?}", md.len(), md.modified().ok()).as_bytes()));
    let kept = |x: &str| store.join(format!("{key}.{x}"));
    if let Some(p) = ["svg", "png"].iter().map(|x| kept(x)).find(|p| p.is_file()) { return Some(p.to_string_lossy().into_owned()); }
    let tmp = store.join(format!("tmp-{key}-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok()?;
    let data = extract_icon(path, &tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    let data = data?;
    let svg = String::from_utf8_lossy(&data[..data.len().min(200)]).trim_start_matches('\u{feff}').trim_start().starts_with('<');
    let out = kept(if svg { "svg" } else { "png" });
    std::fs::write(&out, data).ok()?;
    Some(out.to_string_lossy().into_owned())
}
fn extract_icon(app: &str, tmp: &Path) -> Option<Vec<u8>> {
    let root = tmp.join("squashfs-root");
    let mut name = PathBuf::from(".DirIcon");
    for _ in 0..5 {
        if !run_for_a_while(app, &["--appimage-extract", &name.to_string_lossy()], tmp) { return None; }
        let p = root.join(&name);
        let md = std::fs::symlink_metadata(&p).ok()?;
        if md.is_symlink() {
            // often a link to the real picture, which has to be unpacked too
            let to = util::normpath(&name.parent()?.join(std::fs::read_link(&p).ok()?).to_string_lossy());
            if to.starts_with(['/', '.']) { return None; }
            name = to.into();
            continue;
        }
        // never a file outside of the unpacked folder
        if !md.is_file() || md.len() > 20 << 20 || !p.canonicalize().ok()?.starts_with(root.canonicalize().ok()?) { return None; }
        return std::fs::read(&p).ok();
    }
    None
}
/// Run a program without output, at most 20 seconds.
fn run_for_a_while(exe: &str, args: &[&str], cwd: &Path) -> bool {
    use std::process::{Command, Stdio};
    let Ok(mut c) = Command::new(exe).args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    let t = std::time::Instant::now();
    loop {
        match c.try_wait() { Ok(Some(s)) => return s.success(), Ok(None) => {} Err(_) => return false }
        if t.elapsed().as_secs() >= 20 { let _ = c.kill(); let _ = c.wait(); return false; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

// ---------------------------------------------------------------- the bar

impl PixelApp {
    pub fn buttonbar_height(&self, w: f32) -> f32 { layout(&load(), w - 16.0).last().map_or(0, |p| p.1) as f32 * ROW + 38.0 }

    pub fn draw_buttonbar(&mut self, ui: &mut Ui, r: Rect) {
        let t = ui.theme().clone();
        ui.fill(r, t.window);
        let buttons = load();
        let mode = self.ap().mode;
        let mut chosen = None;
        self.bar = (r, layout(&buttons, r.w - 16.0).into_iter().map(|(x, row, w)| Rect::new(r.x + 8.0 + x, r.y + 3.0 + row as f32 * ROW, w, BTN)).collect());
        for (i, b) in buttons.iter().enumerate() {
            let br = self.bar.1[i];
            if is_sep(b) { ui.vline(br.x + 5.0, br.y + 7.0, br.bottom() - 7.0, t.dark.with_alpha(110)); continue; }
            let (cmd, icon, tip) = b;
            let tip = Some(tip).filter(|s| !s.is_empty()).map(|s| tr(s)).or_else(|| commands::label(cmd).map(tr)).unwrap_or(cmd.clone());
            let img = icon_of(cmd, icon, 40, ui);
            let abbr = commands::BUTTON_ABBR.iter().find(|x| x.0 == cmd).map(|x| x.1).unwrap_or("?");
            let checked = match cmd.as_str() { "cm_BriefView" => mode == Mode::Brief, "cm_FullView" => mode == Mode::Full, "cm_ThumbnailsView" => mode == Mode::Thumbs,
                "cm_TreeView" => mode == Mode::Tree, "cm_QuickView" => self.quick_view, "cm_ConfigShowHidden" => config::b("show_hidden"), _ => false };
            let resp = ui.tool_button(br, img.as_ref(), if img.is_some() { "" } else { abbr }, checked, "");
            ui.tooltip(&resp, Id::new(("btn-tip", i)), &tip);
            if resp.clicked { chosen = Some(cmd.clone()); }
        }
        let over = ui.mouse().is_some_and(|(x, y)| r.contains(x, y));
        if over && ui.input().is_pressed(pixelui::Button::Right) && ui.hover_allowed(r) {
            self.bar_menu = ui.mouse().and_then(|(x, y)| self.bar.1.iter().position(|q| q.contains(x, y)));
            ui.open_popup_at_mouse(Id::new("btn-menu"));
        }
        // files and folders dropped here become buttons
        if over && (self.drag.is_some() || ui.input().hovered_files) { ui.stroke_rounded(r.shrink(1.0), t.highlight, 2.0, 8.0); }
        if over {
            let files = ui.take_dropped();
            if !files.is_empty() { let at = self.bar_place(ui.mouse()); self.add_buttons(files.into_iter().map(|p| p.to_string_lossy().into_owned()).collect(), at); }
        }
        let at = self.bar_menu;
        let mut act = "";
        let go = if ui.popup_open(Id::new("btn-menu")) { at.and_then(|i| target(&buttons.get(i)?.0)) } else { None };
        ui.popup_menu(Id::new("btn-menu"), |m| {
            if at.is_some() {
                if m.item_ex(&tr("Go to its folder"), "", go.is_some(), None) { act = "go"; }
                m.separator();
                if m.item(&tr("Change button…"), "") { act = "edit"; }
                if m.item(&tr("Choose icon…"), "") { act = "icon"; }
                if m.item(&tr("Remove button"), "") { act = "remove"; }
                m.separator();
            }
            if m.item(&tr("New button…"), "") { act = "new"; }
            if m.item(&tr("Add separator"), "") { act = "sep"; }
            m.separator();
            if m.item(&tr("Change button bar…"), "") { act = "all"; }
        });
        let next = at.map_or(buttons.len(), |i| i + 1);
        match act {
            "edit" => if let Some((i, b)) = at.and_then(|i| Some((i, buttons.get(i)?))) { self.dialogs.push(Dialog::button(Some(i), i, b.clone())); },
            "go" => if let Some(p) = go {
                let (a, name) = (self.active, util::basename(&p));
                if let Err(e) = self.set_location_select(a, &util::parent_dir(&p), Some(&name)) { self.error(&e); }
                self.focus_list(ui);
            },
            "icon" => if let Some((i, b)) = at.and_then(|i| Some((i, buttons.get(i)?.clone()))) {
                self.dialogs.push(Dialog::icon(&b.1, move |_, _, icon| {
                    let mut all = load();
                    if let Some(x) = all.get_mut(i).filter(|x| x.0 == b.0) { x.1 = icon; store(&all); config::save(); }
                }));
            },
            "new" => self.dialogs.push(Dialog::button(None, next, Default::default())),
            "remove" | "sep" => {
                let mut b = buttons;
                if act == "sep" { b.insert(next.min(b.len()), ("-".into(), String::new(), String::new())); } else if let Some(i) = at && i < b.len() { b.remove(i); }
                store(&b); config::save();
            }
            "all" => self.dialogs.push(Dialog::settings(5)),
            _ => {}
        }
        if let Some(c) = chosen { self.run_cmd(ui, &c); }
    }

    /// Where a new button goes that was dropped at this position.
    pub fn bar_place(&self, mouse: Option<(f32, f32)>) -> usize {
        let r = &self.bar.1;
        let Some((x, y)) = mouse else { return r.len() };
        r.iter().position(|q| y < q.y || (y < q.y + ROW && x < q.center().0)).unwrap_or(r.len())
    }
    pub fn add_buttons(&mut self, paths: Vec<String>, at: usize) {
        let mut b = load();
        for (i, p) in paths.iter().enumerate() { b.insert((at + i).min(b.len()), button_for(p)); }
        store(&b); config::save();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn buttons_for_files() {
        let d = std::env::temp_dir().join(format!("pc-test-{}-btn", std::process::id()));
        std::fs::create_dir_all(d.join("my dir")).unwrap();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        std::fs::write(d.join("a.desktop"), "[Desktop Entry]\nName=My App\nExec=\"/opt/my app/run\" --x %U\nIcon=none-such\n[Desktop Action y]\nExec=no\n").unwrap();
        std::fs::write(d.join("doc.txt"), "x").unwrap();
        let b = button_for(&p("my dir"));
        assert_eq!((cd_target(&b.0), b.2.as_str()), (Some(p("my dir")), "my dir"));
        assert_eq!(cd_target(&format!("cd {}", p("my dir"))), Some(p("my dir")), "without quotes");
        assert_eq!(button_for(&p("a.desktop")), ("'/opt/my app/run' --x".into(), String::new(), "My App".into()));
        assert_eq!(document(&button_for(&p("doc.txt")).0), Some(p("doc.txt")));
        // the icon of the menu entry of a program
        let apps = d.join(".local/share/applications"); let ic = d.join(".local/share/icons/hicolor/64x64/apps");
        std::fs::create_dir_all(&apps).unwrap(); std::fs::create_dir_all(&ic).unwrap();
        std::fs::write(ic.join("tool-icon.png"), "").unwrap();
        std::fs::write(apps.join("t.desktop"), "[Desktop Entry]\nExec=/x/pc-test-tool %f\nIcon=tool-icon\n").unwrap();
        let want = Some(ic.join("tool-icon.png").to_string_lossy().into_owned());
        for exe in ["pc-test-tool", "/x/pc-test-tool"] { assert_eq!(program_icon(exe, &d, &d), want, "{exe}"); }
        assert_eq!(program_icon("/other/pc-test-tool", &d, &d), None);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn many_buttons_use_more_rows() {
        let b = vec![("x".to_string(), String::new(), String::new()); 10];
        let rows: Vec<usize> = layout(&b, 150.0).iter().map(|p| p.1).collect();
        assert_eq!(rows, [0, 0, 0, 0, 1, 1, 1, 1, 2, 2]);
    }
}
