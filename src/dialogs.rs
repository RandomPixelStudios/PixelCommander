//! Dialogs as state on a stack; the top one is drawn modally each frame.
use crate::{app::PixelApp, archive, config, fileops::{Answer, Ask, Op, Step}, i18n::tr, remote, trf, util, vfs::Entry};
use pixelui::*;
use std::io::{Read, Write};

pub type Cb = Box<dyn FnOnce(&mut PixelApp, &mut Ui)>;
pub type CbS = Box<dyn FnOnce(&mut PixelApp, &mut Ui, String)>;

pub type LoginCb = Box<dyn FnOnce(&mut PixelApp, crate::net::Login)>;

pub struct Dialog { pub id: Id, pub title: String, pub w: f32, pub h: f32, pub kind: Kind, shown: bool }

pub enum Kind {
    Message { text: String },
    Confirm { text: String, warn: bool, cb: Option<Cb> },
    RunNow(Option<Cb>),
    Input { label: String, text: String, hist: String, cb: Option<CbS>, first: bool },
    Copy { mv: bool, what: String, target: String, mask: String, entries: Vec<Entry>, first: bool },
    Drop { paths: Vec<String>, dest: String },
    Link { src: String, dst: String, symlink: bool },
    Attributes { entries: Vec<Entry>, bits: [bool; 12], old_bits: [bool; 12], recursive: bool, date: String, old_date: String },
    Properties { entries: Vec<Entry>, local: bool, size: Option<(u64, usize, usize)>, rx: Option<std::sync::mpsc::Receiver<(u64, usize, usize)>> },
    OpenWith { paths: Vec<String>, apps: Vec<(String, String)>, st: TableState, custom: String },
    Pack { sources: Vec<String>, base: String, archive: String, fmt: usize, mv: bool, each: bool, level: usize, password: String },
    Unpack { archives: Vec<String>, dest: String, separate: bool, mask: String, inner: Option<(Vec<String>, String)> },
    Checksum { files: Vec<String>, algo: usize, single: bool, name: String, output: String },
    Split { path: String, dest: String, size: String, crc: bool },
    SelectGroup { select: bool, mask: String, first: bool },
    Hotlist { items: Vec<(String, String)>, st: TableState, name: String, path: String },
    /// `edit`: number of the button that is changed, otherwise a new one is put at `at`.
    Button { edit: Option<usize>, at: usize, cmd: String, icon: String, tip: String, files: Option<FileDialog> },
    /// Icon for a button: name and value of all, the drawings of PixelCommander first. The installed ones come from a thread.
    Icon { all: Vec<(String, String)>, rx: Option<std::sync::mpsc::Receiver<Vec<(String, String)>>>, cur: String, search: String, file: Option<FileDialog>, cb: Option<CbS> },
    Network { proto: usize, host: String, port: String, user: String, password: String, path: String, st: TableState, trust: Option<String>, wait: Option<Connecting> },
    /// Name and password for a share.
    Login { text: String, user: String, password: String, cb: Option<LoginCb> },
    Settings(Box<crate::settings::Settings>),
    Wizard(Box<crate::settings::Wizard>),
    Keyboard { st: TableState },
    About,
    Update { ver: String, url: String, never: bool },
    ConfirmExit,
    Unsaved { text: String },
}

impl Dialog {
    fn new(title: &str, w: f32, h: f32, kind: Kind) -> Self {
        thread_local! { static N: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
        let n = N.with(|c| { c.set(c.get() + 1); c.get() });
        Dialog { id: Id::new(("dlg", n)), title: title.to_string(), w, h, kind, shown: false }
    }
    pub fn message(title: &str, text: &str) -> Self {
        let lines = text.lines().count().max(1) as f32;
        let w = text.lines().map(|l| text_width(FontId::Sans, 13.0, l)).fold(300.0f32, f32::max).min(720.0) + 60.0;
        Self::new(title, w, (100.0 + lines * 20.0).min(560.0), Kind::Message { text: text.to_string() })
    }
    pub fn confirm(title: &str, text: &str, warn: bool, cb: impl FnOnce(&mut PixelApp, &mut Ui) + 'static) -> Self {
        let mut d = Self::message(title, text); d.kind = Kind::Confirm { text: text.to_string(), warn, cb: Some(Box::new(cb)) }; d
    }
    pub fn run_now(cb: Cb) -> Self { Self::new("", 10.0, 10.0, Kind::RunNow(Some(cb))) }
    pub fn input(title: &str, label: &str, text: &str, hist: &str, cb: impl FnOnce(&mut PixelApp, &mut Ui, String) + 'static) -> Self {
        Self::new(title, 520.0, 150.0, Kind::Input { label: label.into(), text: text.into(), hist: hist.into(), cb: Some(Box::new(cb)), first: true })
    }
    pub fn copy(mv: bool, what: &str, target: &str, entries: Vec<Entry>) -> Self {
        Self::new(&tr(if mv { "Move/rename" } else { "Copy" }), 600.0, 210.0, Kind::Copy { mv, what: what.into(), target: target.into(), mask: "*.*".into(), entries, first: true })
    }
    pub fn drop_choice(paths: Vec<String>, dest: String) -> Self { Self::new(&tr("Drop"), 460.0, 150.0, Kind::Drop { paths, dest }) }
    pub fn link(src: &str, dst: &str) -> Self { Self::new(&tr("Create link"), 600.0, 200.0, Kind::Link { src: src.into(), dst: dst.into(), symlink: true }) }
    pub fn attributes(entries: Vec<Entry>) -> Self {
        let m = entries[0].mode.unwrap_or(0o644);
        let mut bits = [false; 12];
        for (i, b) in bits.iter_mut().enumerate() { *b = m & (1 << (11 - i)) != 0; }
        let date = chrono::DateTime::from_timestamp(entries[0].mtime.unwrap_or(0), 0).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
        Self::new(&tr("Change attributes"), 480.0, 380.0, Kind::Attributes { entries, bits, old_bits: bits, recursive: false, old_date: date.clone(), date })
    }
    pub fn properties(entries: Vec<Entry>, local: bool) -> Self {
        let rx = local.then(|| {
            let paths: Vec<(String, bool)> = entries.iter().map(|e| (e.path.clone(), e.is_dir && !e.is_link)).collect();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (mut size, mut files, mut dirs) = (0u64, 0usize, 0usize);
                for (p, d) in paths {
                    if !d { size += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0); files += 1; continue; }
                    dirs += 1;
                    let mut st = vec![p];
                    while let Some(x) = st.pop() { if let Ok(rd) = std::fs::read_dir(&x) { for e in rd.flatten() { if let Ok(m) = e.metadata() { if m.is_dir() { dirs += 1; st.push(e.path().to_string_lossy().into_owned()); } else { files += 1; size += m.len(); } } } } }
                }
                let _ = tx.send((size, files, dirs));
            });
            rx
        });
        Self::new(&tr("Properties"), 520.0, 400.0, Kind::Properties { entries, local, size: None, rx })
    }
    pub fn open_with(paths: Vec<String>) -> Self { let apps = apps_for(&paths[0]); Self::new(&tr("Open with"), 460.0, 500.0, Kind::OpenWith { paths, apps, st: TableState::default(), custom: String::new() }) }
    pub fn pack(sources: Vec<String>, base: &str, archive_: &str) -> Self {
        Self::new(&tr("Pack files"), 600.0, 330.0, Kind::Pack { sources, base: base.into(), archive: format!("{archive_}.zip"), fmt: 0, mv: false, each: false, level: 6, password: String::new() })
    }
    pub fn unpack(archives: Vec<String>, dest: &str, inner: Option<(Vec<String>, String)>) -> Self {
        Self::new(&tr("Unpack files"), 600.0, 240.0, Kind::Unpack { archives, dest: dest.into(), separate: false, mask: "*.*".into(), inner })
    }
    pub fn checksum_create(files: Vec<String>) -> Self {
        let name = util::join(&util::parent_dir(&files[0]), &util::basename(&util::parent_dir(&files[0])));
        Self::new(&tr("Create checksums (CRC32, MD5, SHA)"), 640.0, 440.0, Kind::Checksum { files, algo: 1, single: false, name, output: String::new() })
    }
    pub fn split(path: &str, dest: &str) -> Self { Self::new(&tr("Split file"), 560.0, 220.0, Kind::Split { path: path.into(), dest: dest.into(), size: "100M".into(), crc: true }) }
    pub fn select_group(select: bool) -> Self {
        Self::new(&tr(if select { "Mark group" } else { "Unmark group" }), 440.0, 150.0, Kind::SelectGroup { select, mask: config::strings("select_history").first().cloned().unwrap_or("*.*".into()), first: true })
    }
    pub fn hotlist() -> Self {
        let items = config::get("hotlist").as_array().map(|a| a.iter().filter_map(|x| { let v = x.as_array()?; Some((v.first()?.as_str()?.to_string(), v.get(1)?.as_str()?.to_string())) }).collect()).unwrap_or_default();
        Self::new(&tr("Configure hotlist"), 620.0, 440.0, Kind::Hotlist { items, st: TableState::default(), name: String::new(), path: String::new() })
    }
    pub fn button(edit: Option<usize>, at: usize, b: crate::buttonbar::Button) -> Self {
        Self::new(&tr(if edit.is_some() { "Change button" } else { "New button" }), 640.0, 230.0, Kind::Button { edit, at, cmd: b.0, icon: b.1, tip: b.2, files: None })
    }
    pub fn icon(cur: &str, cb: impl FnOnce(&mut PixelApp, &mut Ui, String) + 'static) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let home = util::home_str();
        std::thread::spawn(move || { let _ = tx.send(crate::buttonbar::installed_icons(std::path::Path::new(&home))); });
        Self::new(&tr("Choose icon"), 720.0, 520.0, Kind::Icon { all: crate::buttonbar::own_icons(), rx: Some(rx), cur: cur.to_string(), search: String::new(), file: None, cb: Some(Box::new(cb)) })
    }
    pub fn network() -> Self {
        Self::new(&tr("Network connection"), 560.0, 420.0, Kind::Network { proto: 0, host: String::new(), port: String::new(), user: String::new(), password: String::new(), path: "/".into(), st: TableState::default(), trust: None, wait: None })
    }
    pub fn login(text: &str, user: &str, cb: impl FnOnce(&mut PixelApp, crate::net::Login) + 'static) -> Self {
        Self::new(&tr("Log in"), 480.0, 220.0, Kind::Login { text: text.into(), user: user.into(), password: String::new(), cb: Some(Box::new(cb)) })
    }
    pub fn settings(tab: usize) -> Self { Self::new(&tr("Settings"), 980.0, 700.0, Kind::Settings(Box::new(crate::settings::Settings::new(tab)))) }
    pub fn setup_wizard() -> Self { Self::new(&tr("Welcome to PixelCommander"), 640.0, 460.0, Kind::Wizard(Box::default())) }
    pub fn keyboard() -> Self { Self::new(&tr("Keyboard shortcuts"), 640.0, 560.0, Kind::Keyboard { st: TableState::default() }) }
    pub fn about() -> Self { Self::new(&tr("About PixelCommander"), 540.0, 320.0, Kind::About) }
    pub fn update_available(ver: &str, url: &str) -> Self { Self::new(&tr("Update available"), 520.0, 200.0, Kind::Update { ver: ver.into(), url: url.into(), never: false }) }
    pub fn confirm_exit() -> Self { Self::new(&tr("Exit"), 360.0, 130.0, Kind::ConfirmExit) }
    pub fn unsaved(text: &str) -> Self { let mut d = Self::message(&tr("Exit"), text); d.kind = Kind::Unsaved { text: text.to_string() }; d }
    pub fn is_unsaved(&self) -> bool { matches!(self.kind, Kind::Unsaved { .. }) }
    pub fn is_exit_confirm(&self) -> bool { matches!(self.kind, Kind::ConfirmExit) }
}

/// A connection being made in the background.
pub struct Connecting { rx: std::sync::mpsc::Receiver<Result<remote::Conn, String>>, spec: remote::RemoteSpec, url: String, shown: String }

/// A form row: label left, widget rect right.
pub fn row(ui: &mut Ui, label: &str, lw: f32) -> Rect {
    let rh = ui.row_height() + 4.0;
    let r = ui.take_top(rh);
    ui.take_top(4.0);
    let (l, w) = r.cut_left(lw);
    if !label.is_empty() { ui.label(l, label); }
    w
}
/// Preview, path and "Choose…" for the icon of a button; true if the icon dialog is wanted.
pub fn icon_row(ui: &mut Ui, id: &'static str, cmd: &str, icon: &mut String) -> bool {
    let r = row(ui, &tr("Icon:"), 120.0);
    let label = tr("Choose…");
    let (pick, r) = { let w = ui.button_width(&label) + 6.0; r.cut_right(w) };
    let (pic, r) = r.cut_left(34.0);
    let img = crate::buttonbar::icon_of(cmd, icon, 40, ui);
    let clicked = ui.tool_button(Rect::new(pic.x, pic.y, 30.0, pic.h), img.as_ref(), "", false, "").clicked;
    path_keys(ui, Id::new(id), icon);
    ui.text_edit_ex(Id::new(id), r, icon, &tr("empty = automatic"), false);
    ui.button(Rect::new(pick.x + 6.0, pick.y, pick.w - 6.0, pick.h), &label).clicked || clicked
}
pub fn check(ui: &mut Ui, v: &mut bool, text: &str) -> bool { let r = ui.take_top(ui.row_height() + 2.0); ui.checkbox(r, v, text) }
/// Wrapped text with a scroll bar if it is longer than `r`.
fn long_text(ui: &mut Ui, r: Rect, text: &str, c: Color) {
    ui.scroll_area(Id::new(("long-text", text.len())), r, |ui| { let h = ui.label_wrapped(ui.rect, text, c); ui.take_top(h); });
}
/// F5 / F6 in a field with a path select its parts one after the other: name, name with extension, everything, folder.
#[derive(Default)]
struct PathSel { id: Option<Id>, text: String, step: usize }

fn path_parts(text: &str) -> Vec<(usize, usize)> {
    let c: Vec<char> = text.chars().collect();
    let sep = |c: &char| *c == '/' || (cfg!(windows) && *c == '\\');
    // "/a/b/": b is the name
    let end = c.iter().rposition(|x| !sep(x)).map_or(0, |i| i + 1);
    let from = c[..end].iter().rposition(sep).map_or(0, |i| i + 1);
    let name: String = c[from..end].iter().collect();
    let stem = from + util::split_ext(&name, false).0.chars().count();
    // the folder without the separator behind it, except for "/" and "C:\"
    let dir = if from > 1 && !(cfg!(windows) && c[from - 2] == ':') { from - 1 } else { from };
    let mut v = Vec::new();
    for p in [(from, stem), (from, end), (0, c.len()), (0, dir)] { if p.0 < p.1 && !v.contains(&p) { v.push(p); } }
    v
}
/// Call before drawing the field `id`.
pub fn path_keys(ui: &mut Ui, id: Id, text: &str) { part_keys(ui, id, text, path_parts) }
/// The same for a name without a folder: name, extension, everything.
pub fn name_keys(ui: &mut Ui, id: Id, text: &str, is_dir: bool) { part_keys(ui, id, text, |t| name_parts(t, is_dir)) }
/// Select the first part of a name; F5 / F6 go on from there.
pub fn select_name(ui: &mut Ui, id: Id, text: &str, is_dir: bool) {
    *ui.state::<PathSel>(Id::new("path-sel")) = PathSel { id: Some(id), text: text.to_string(), step: 0 };
    if let Some((a, b)) = name_parts(text, is_dir).first() { ui.text_edit_select(id, *a, *b); }
}
fn name_parts(text: &str, is_dir: bool) -> Vec<(usize, usize)> {
    let n = text.chars().count();
    let stem = if is_dir { n } else { util::split_ext(text, false).0.chars().count() };
    let mut v = Vec::new();
    // the extension without its dot
    for p in [(0, stem), (stem + 1, n), (0, n)] { if p.0 < p.1 && !v.contains(&p) { v.push(p); } }
    v
}
fn part_keys(ui: &mut Ui, id: Id, text: &str, parts: impl Fn(&str) -> Vec<(usize, usize)>) {
    if !ui.has_focus(id) || !(ui.key(Key::F(5), Mods::NONE) || ui.key(Key::F(6), Mods::NONE)) { return; }
    let parts = parts(text);
    if parts.is_empty() { return; }
    let st = ui.state::<PathSel>(Id::new("path-sel"));
    st.step = if st.id == Some(id) && st.text == text { (st.step + 1) % parts.len() } else { 0 };
    st.id = Some(id); st.text = text.to_string();
    let (a, b) = parts[st.step];
    ui.text_edit_select(id, a, b);
}
fn path_field(ui: &mut Ui, id: Id, r: Rect, text: &mut String) -> EditResponse { path_keys(ui, id, text); ui.text_edit(id, r, text) }
/// Do the keys belong to the list of a dialog? Not while one of its text fields is used.
pub fn list_keys(ui: &Ui, fields: &[Id]) -> bool { ui.focused_id().is_none_or(|f| !fields.contains(&f)) }
fn buttons(ui: &mut Ui, labels: &[&str]) -> Option<usize> {
    let r = ui.take_bottom(ui.row_height() + 10.0);
    let l: Vec<String> = labels.iter().map(|s| tr(s)).collect();
    let refs: Vec<&str> = l.iter().map(|s| s.as_str()).collect();
    ui.dialog_buttons(r, &refs)
}

pub fn file_hash(path: &str, algo: &str, step: Step) -> Result<String, String> {
    use md5::Digest;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let name = util::basename(path);
    let mut buf = vec![0u8; 1 << 20];
    let mut each = |upd: &mut dyn FnMut(&[u8])| -> Result<(), String> {
        loop { let n = f.read(&mut buf).map_err(|e| e.to_string())?; step(&name, n as u64)?; if n == 0 { return Ok(()); } upd(&buf[..n]); }
    };
    macro_rules! dig { ($h:expr) => {{ let mut h = $h; each(&mut |b| h.update(b))?; h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() }}; }
    Ok(match algo {
        "crc32" => { let mut h = crc32fast::Hasher::new(); each(&mut |b| h.update(b))?; format!("{:08X}", h.finalize()) }
        "md5" => dig!(md5::Md5::new()), "sha1" => dig!(sha1::Sha1::new()), "sha256" => dig!(sha2::Sha256::new()), _ => dig!(sha2::Sha512::new()),
    })
}

/// Algorithm of a checksum file and its lines (file name, checksum).
fn checksum_lines(path: &str) -> Result<(&'static str, Vec<(String, String)>), String> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let algo = match ext.as_str() { "md5" => "md5", "sha1" | "sha" => "sha1", "sha256" => "sha256", "sha512" => "sha512", "sfv" => "crc32", _ => return Err(tr("Unknown checksum file type.")) };
    let text = String::from_utf8_lossy(&std::fs::read(path).map_err(|e| e.to_string())?).into_owned();
    Ok((algo, text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(';') && !l.starts_with('#')).map(|line| {
        if algo == "crc32" { let (n, h) = line.rsplit_once(' ').unwrap_or((line, "")); (n.trim_end().to_string(), h.to_string()) }
        else { let (h, n) = line.split_once(' ').unwrap_or((line, "")); (n.trim_start_matches([' ', '*']).to_string(), h.to_string()) }
    }).collect()))
}

/// Bytes to read for [`verify_checksum_file`].
pub fn checksum_total(path: &str) -> u64 {
    let base = util::parent_dir(path);
    checksum_lines(path).map_or(0, |l| l.1.iter().filter_map(|(n, _)| std::fs::metadata(util::join(&base, n)).ok()).map(|m| m.len()).sum())
}

pub fn verify_checksum_file(path: &str, step: Step) -> Result<String, String> {
    let (algo, lines) = checksum_lines(path)?;
    let base = util::parent_dir(path);
    let (mut ok, mut bad, mut missing) = (0, 0, 0);
    let mut out = Vec::new();
    for (name, h) in lines {
        let fp = util::join(&base, &name);
        if !std::path::Path::new(&fp).is_file() { out.push(format!("MISSING {name}")); missing += 1; continue; }
        match file_hash(&fp, algo, step) {
            Ok(a) if a.eq_ignore_ascii_case(&h) => { out.push(format!("OK      {name}")); ok += 1; }
            Ok(_) => { out.push(format!("WRONG   {name}")); bad += 1; }
            Err(e) if e == "Cancelled" => return Err(e),
            Err(e) => { out.push(format!("ERROR   {name}: {e}")); bad += 1; }
        }
    }
    // the summary first: with many files the window only shows the beginning
    out.insert(0, format!("{ok} OK, {bad} bad, {missing} missing\n"));
    Ok(out.join("\n"))
}

/// Write checksum files for `files`: one called `single`, or one next to each file. Returns the text to show.
fn create_checksums(files: &[String], algo: &str, single: Option<&str>, step: Step) -> Result<String, String> {
    let ext = if algo == "crc32" { "sfv" } else { algo };
    let base = util::parent_dir(&files[0]);
    let line = |name: &str, h: &str| if algo == "crc32" { format!("{name} {h}\n") } else { format!("{h} *{name}\n") };
    let (mut output, mut all) = (String::new(), String::new());
    for f in files {
        match file_hash(f, algo, step) {
            Ok(h) => {
                let l = line(&std::path::Path::new(f).strip_prefix(&base).map(|r| r.to_string_lossy().into_owned()).unwrap_or(util::basename(f)), &h);
                output.push_str(&l); all.push_str(&l);
                if single.is_none() { std::fs::write(format!("{f}.{ext}"), line(&util::basename(f), &h)).map_err(|e| format!("{f}.{ext}: {e}"))?; }
            }
            Err(e) if e == "Cancelled" => return Err(e),
            Err(e) => output.push_str(&format!("ERROR {f}: {e}\n")),
        }
    }
    if let Some(name) = single { std::fs::write(format!("{name}.{ext}"), all).map_err(|e| format!("{name}.{ext}: {e}"))?; }
    Ok(output)
}

fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_uppercase().replace(' ', "");
    let (num, mul) = match s.chars().last()? { 'K' => (&s[..s.len() - 1], 1u64 << 10), 'M' => (&s[..s.len() - 1], 1 << 20), 'G' => (&s[..s.len() - 1], 1 << 30), _ => (&s[..], 1) };
    num.replace(',', ".").parse::<f64>().ok().map(|n| (n * mul as f64) as u64).filter(|n| *n > 0)
}

/// Copy up to `max` bytes, adding them to the checksum.
fn pump(fi: &mut std::fs::File, fo: &mut std::fs::File, max: u64, crc: &mut crc32fast::Hasher, buf: &mut [u8], name: &str, step: Step) -> Result<(), String> {
    let mut rem = max;
    while rem > 0 {
        let k = fi.read(&mut buf[..rem.min(1 << 20) as usize]).map_err(|e| e.to_string())?;
        if k == 0 { break; }
        crc.update(&buf[..k]); fo.write_all(&buf[..k]).map_err(|e| e.to_string())?; rem -= k as u64;
        step(name, k as u64)?;
    }
    Ok(())
}

/// Existing files are never replaced; after an error or a cancel the new parts are removed.
pub fn split_file(path: &str, dest: &str, part: u64, write_crc: bool, step: Step) -> Result<usize, String> {
    let total = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let n = total.div_ceil(part).max(1) as usize;
    if n > 9999 { return Err(trf!("That would be %d parts. Please choose a larger part size.", n)); }
    let base = util::join(dest, &util::basename(path));
    let mut made = Vec::new();
    let r = (|| {
        let mut fi = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut crc = crc32fast::Hasher::new();
        let mut buf = vec![0u8; 1 << 20];
        for i in 0..n {
            let p = format!("{base}.{:03}", i + 1);
            let mut fo = std::fs::File::create_new(&p).map_err(|e| format!("{p}: {e}"))?;
            made.push(p.clone());
            pump(&mut fi, &mut fo, part, &mut crc, &mut buf, &util::basename(&p), step)?;
        }
        // a part of an older, longer series would be taken for the next one when combining
        let next = format!("{base}.{:03}", n + 1);
        if std::path::Path::new(&next).exists() { return Err(format!("{next}: {}", std::io::Error::from(std::io::ErrorKind::AlreadyExists))); }
        if write_crc { std::fs::write(format!("{base}.crc"), format!("filename={}\nsize={total}\ncrc32={:08X}\n", util::basename(path), crc.finalize())).map_err(|e| e.to_string())?; }
        Ok(n)
    })();
    if r.is_err() { for p in &made { let _ = std::fs::remove_file(p); } }
    r
}

/// Name without ".001" and the existing parts.
pub fn parts_of(first: &str) -> (String, Vec<String>) {
    let b = first.as_bytes();
    let stem = if b.len() > 4 && b[b.len() - 4] == b'.' && b[b.len() - 3..].iter().all(u8::is_ascii_digit) { first[..first.len() - 4].to_string() } else { first.to_string() };
    let parts = (1..).map(|i| format!("{stem}.{i:03}")).take_while(|p| std::path::Path::new(p).exists()).collect();
    (stem, parts)
}

pub fn combine_files(first: &str, dest: &str, step: Step) -> Result<String, String> {
    let (stem, parts) = parts_of(first);
    if parts.is_empty() { return Err(tr("No part files (*.001, *.002…) found.")); }
    let (mut out_name, mut expected) = (util::basename(&stem), None);
    if let Ok(t) = std::fs::read_to_string(format!("{stem}.crc")) {
        for l in t.lines() { match l.trim_start_matches('\u{feff}').split_once('=') { Some(("filename", v)) if !v.trim().is_empty() => { let n = util::basename(v.trim_end_matches(['/', '\\'])); if !n.is_empty() && n != ".." && n != "." && !n.contains(['/', '\\']) { out_name = n; } } Some(("crc32", v)) => expected = Some(v.trim().to_uppercase()), _ => {} } }
    }
    let target = util::join(dest, &out_name);
    if std::path::Path::new(&target).exists() { return Err(trf!("%s exists. Overwrite?", target)); }
    let mut fo = std::fs::File::create_new(&target).map_err(|e| e.to_string())?;
    let mut crc = crc32fast::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    let r = parts.iter().try_for_each(|p| { let mut fi = std::fs::File::open(p).map_err(|e| format!("{p}: {e}"))?; pump(&mut fi, &mut fo, u64::MAX, &mut crc, &mut buf, &util::basename(p), step) });
    if let Err(e) = r { drop(fo); let _ = std::fs::remove_file(&target); return Err(e); }
    let got = format!("{:08X}", crc.finalize());
    Ok(match expected { Some(e) if e != got => tr("CRC error! The file is corrupt."), Some(_) => format!("{}\n{target}", tr("Done – CRC correct.")), None => target })
}

/// Desktop applications: (name, Exec), the ones for the file's mime type first.
pub fn apps_for(path: &str) -> Vec<(String, String)> {
    if cfg!(windows) { return vec![("Notepad".into(), "notepad".into()), ("Paint".into(), "mspaint".into()), ("WordPad".into(), "write".into())]; }
    let mime = util::mime_for(path);
    let home = util::home_str();
    let dirs = util::desktop_dirs(&home);
    let lang = crate::i18n::language();
    let (mut res, mut other) = (Vec::new(), Vec::new());
    let mut seen = std::collections::HashSet::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect(); files.sort();
        for f in files {
            let fname = f.file_name().unwrap().to_string_lossy().into_owned();
            if !fname.ends_with(".desktop") || !seen.insert(fname.clone()) { continue; }
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let info = util::desktop_entry(&text);
            if info.get("NoDisplay").map(|s| s == "true").unwrap_or(false) || info.get("Type").map(|s| s.as_str()) != Some("Application") || !info.contains_key("Exec") { continue; }
            let name = info.get(&format!("Name[{lang}]")).or(info.get("Name")).cloned().unwrap_or(fname);
            let item = (name, info["Exec"].clone());
            if info.get("MimeType").is_some_and(|m| m.split(';').any(|x| x == mime)) { res.push(item); } else { other.push(item); }
        }
    }
    other.sort();
    res.extend(other);
    res
}

impl PixelApp {
    pub fn draw_dialogs(&mut self, ui: &mut Ui) {
        self.draw_hotlist_menu(ui);
        // the progress window lies above the dialogs that were open before, below those that came later
        // (a new name for an existing file is asked while the job waits for it)
        let open = self.dialogs.len();
        for j in &mut self.jobs { j.0.below = j.0.below.min(open); }
        if self.jobs.last().is_some_and(|j| open <= j.0.below) && self.draw_jobs(ui) { return; }
        let Some(mut d) = self.dialogs.pop() else { return };
        let place = self.dialogs.len();
        if let Kind::RunNow(cb) = &mut d.kind { if let Some(cb) = cb.take() { cb(self, ui); } return; }
        let (id, title, w, h) = (d.id, d.title.clone(), d.w, d.h);
        let mut after: Option<Cb> = None;
        if !std::mem::replace(&mut d.shown, true) {
            *ui.state::<PathSel>(Id::new("path-sel")) = PathSel::default();
            // the keyboard goes to the field that is changed most often (the other dialogs do this themselves)
            let field = match &d.kind {
                Kind::Pack { archive, .. } => Some(("pack-target", archive, false)), Kind::Unpack { dest, .. } => Some(("unpack-dest", dest, false)),
                Kind::Link { dst, .. } => Some(("link-dst", dst, false)), Kind::Split { size, .. } => Some(("split-size", size, true)),
                Kind::Network { host, .. } => Some(("net-host", host, true)), Kind::Login { user, .. } => Some(("login-user", user, true)), Kind::Button { cmd, .. } => Some(("btn-cmd", cmd, true)), Kind::Icon { search, .. } => Some(("icon-search", search, true)), _ => None,
            };
            if let Some((id, text, all)) = field {
                let (id, n) = (Id::new(id), text.chars().count());
                ui.request_focus(id); ui.text_edit_select(id, if all { 0 } else { n }, n);
            }
        }
        let keep = ui.modal(id, &title, w, h, |ui| self.dialog_body(ui, &mut d.kind, &mut after));
        // messages that came up meanwhile stay above it
        if keep { self.dialogs.insert(place, d); }
        if let Some(cb) = after { cb(self, ui); }
    }

    fn draw_hotlist_menu(&mut self, ui: &mut Ui) {
        let items: Vec<(String, String)> = config::get("hotlist").as_array().map(|a| a.iter().filter_map(|x| { let v = x.as_array()?; Some((v.first()?.as_str()?.to_string(), v.get(1)?.as_str()?.to_string())) }).collect()).unwrap_or_default();
        let mut go = None; let mut add = false; let mut cfg = false; let mut edit = false;
        ui.popup_menu(Id::new("hotlist-menu"), |m| {
            for (i, (n, p)) in items.iter().enumerate() { let key = if i < 9 { format!("{}", i + 1) } else { String::new() }; if m.item(&n.to_string(), &key) || (i < 9 && m.key(Key::Char((b'1' + i as u8) as char))) { go = Some(p.clone()); } }
            if !items.is_empty() { m.separator(); }
            if m.item(&tr("Add current folder"), "") { add = true; }
            if m.item(&tr("Configure hotlist…"), "") { cfg = true; }
            m.separator();
            if m.item(&tr("Edit path…"), "") { edit = true; }
        });
        if let Some(p) = go { let a = self.active; if let Err(e) = self.set_location_checked(a, &p) { self.error(&e); } }
        if add {
            let loc = self.ap().location();
            let name = util::basename(&loc);
            let name = if name.is_empty() { loc.clone() } else { name };
            self.dialogs.push(Dialog::input(&tr("Add to hotlist"), &tr("Name:"), &name.clone(), "", move |_, _, n| {
                let mut arr = config::get("hotlist").as_array().cloned().unwrap_or_default();
                arr.push(serde_json::json!([if n.trim().is_empty() { name } else { n.trim().to_string() }, loc]));
                config::set("hotlist", serde_json::Value::Array(arr)); config::save();
            }));
        }
        if cfg { self.dialogs.push(Dialog::hotlist()); }
        if edit { let p = self.ap_mut(); p.path_edit = Some(p.location_text()); }
    }

    /// Progress window or question of the newest job. False if there is nothing to show (yet).
    fn draw_jobs(&mut self, ui: &mut Ui) -> bool {
        let Some(idx) = self.jobs.len().checked_sub(1) else { return false };
        let st = self.jobs[idx].0.state();
        // no flashing window for work that is done at once
        if st.ask.is_none() && self.jobs[idx].0.started.elapsed().as_millis() < 200 { return false; }
        let title = self.jobs[idx].0.title.clone();
        let paused = self.jobs[idx].0.is_paused();
        let mut answer = None; let mut cancel = false; let mut pause = false; let mut newname: Option<String> = None;
        let id = Id::new(("job", idx));
        let h = if matches!(st.ask, Some(Ask::Overwrite { .. })) { 330.0 } else if st.ask.is_some() { 260.0 } else { 220.0 };
        ui.modal(id, &title, 600.0, h, |ui| {
            match &st.ask {
                Some(Ask::Overwrite { src, dst }) => {
                    let info = |p: &str| std::fs::metadata(p).map(|m| format!("{} bytes, {}", util::group_thousands(m.len()), util::format_time(m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)))).unwrap_or("?".into());
                    let r = ui.take_top(120.0);
                    ui.label_wrapped(r, &format!("{}: {dst}\n{}\n\n{}: {src}\n{}", tr("Overwrite"), info(dst), tr("with"), info(src)), ui.theme().window_text);
                    let labels = [("Overwrite", Answer::Overwrite), ("Overwrite all", Answer::All), ("Skip", Answer::Skip), ("Skip all", Answer::SkipAll),
                        ("Overwrite older", Answer::OlderAll), ("Rename…", Answer::NewName(String::new())), ("Rename automatically", Answer::RenameAll), ("Cancel", Answer::Cancel)];
                    for pair in labels.chunks(2) {
                        let r = ui.take_top(ui.row_height() + 6.0); ui.take_top(4.0);
                        let c = r.split_h(&[Len::Fill(1.0), Len::Fill(1.0)], 8.0);
                        for (i, (l, a)) in pair.iter().enumerate() {
                            let resp = if i == 0 && *l == "Overwrite" { ui.button_default(c[i], &tr(l)) } else { ui.button(c[i], &tr(l)) };
                            if resp.clicked { if let Answer::NewName(_) = a { newname = Some(util::basename(dst)); } else { answer = Some(a.clone()); } }
                        }
                    }
                    if ui.key(Key::Enter, Mods::NONE) { answer = Some(Answer::Overwrite); }
                    if ui.key(Key::Escape, Mods::NONE) { answer = Some(Answer::Cancel); }
                }
                Some(Ask::Error { text }) => {
                    let r = ui.take_top(140.0);
                    ui.label_wrapped(r, text, ui.theme().window_text);
                    match buttons(ui, &["Retry", "Skip", "Skip all", "Cancel"]) { Some(0) => answer = Some(Answer::Retry), Some(1) => answer = Some(Answer::Skip), Some(2) => answer = Some(Answer::SkipAll), Some(3) => answer = Some(Answer::Cancel), _ => {} }
                }
                None => {
                    let r = ui.take_top(48.0);
                    ui.label_wrapped(r, &st.line, ui.theme().window_text);
                    let r = ui.take_top(ui.row_height()); ui.label(r, &st.name);
                    ui.take_top(4.0);
                    let r = ui.take_top(20.0); ui.progress(r, st.fpct as f32 / 100.0, &format!("{}%", st.fpct));
                    ui.take_top(6.0);
                    let r = ui.take_top(20.0); ui.progress(r, st.tpct as f32 / 100.0, &format!("{} {}%", tr("Total"), st.tpct));
                    match buttons(ui, &[if paused { "Continue" } else { "Pause" }, "Cancel"]) { Some(0) => pause = true, Some(1) => cancel = true, _ => {} }
                }
            }
        });
        let job = &self.jobs[idx].0;
        if let Some(a) = answer { job.answer(a); }
        if cancel { job.cancel(); }
        if pause { job.toggle_pause(); }
        if let Some(n) = newname {
            self.dialogs.push(Dialog::input(&tr("Rename"), &tr("New name:"), &n, "", move |app, _ui, name| {
                if let Some(j) = app.jobs.last() { j.0.answer(if name.is_empty() { Answer::Skip } else { Answer::NewName(name) }); }
            }));
        }
        true
    }

    /// Returns false when the dialog closes.
    fn dialog_body(&mut self, ui: &mut Ui, kind: &mut Kind, after: &mut Option<Cb>) -> bool {
        let fg = ui.theme().window_text;
        match kind {
            Kind::RunNow(_) => false,
            Kind::Message { text } => {
                let r = ui.rect; let (_, body) = r.cut_bottom(ui.row_height() + 14.0);
                long_text(ui, body, text, fg);
                if ui.key(Key::Char('c'), Mods { ctrl: true, ..Mods::NONE }) { set_clipboard(text); }
                buttons(ui, &["OK"]).is_none()
            }
            Kind::Confirm { text, warn, cb } => {
                let r = ui.rect; let (_, body) = r.cut_bottom(ui.row_height() + 14.0);
                long_text(ui, body, text, if *warn { Color::rgb(200, 40, 40).mix(fg, 0.3) } else { fg });
                match buttons(ui, &["Yes", "No"]) { Some(0) => { *after = cb.take(); false } Some(_) => false, None => true }
            }
            Kind::Input { label, text, hist, cb, first } => {
                let r = ui.take_top(ui.row_height() + 2.0); ui.label(r, label);
                ui.take_top(4.0);
                let r = ui.take_top(ui.row_height() + 6.0);
                let eid = Id::new(("input", label.as_str()));
                if *first { ui.request_focus(eid); ui.text_edit_select_all(eid, text); *first = false; }
                path_keys(ui, eid, text);
                let resp = if hist.is_empty() { ui.text_edit(eid, r, text) } else { let h = config::strings(hist); ui.combo_edit(eid, r, text, &h) };
                let b = buttons(ui, &["OK", "Cancel"]);
                if resp.submitted || b == Some(0) {
                    if !hist.is_empty() { config::push_history(hist, text, 30); config::save(); }
                    let (cb, t) = (cb.take(), text.clone());
                    if let Some(cb) = cb { *after = Some(Box::new(move |app, ui| cb(app, ui, t))); }
                    return false;
                }
                b.is_none()
            }
            Kind::Copy { mv, what, target, mask, entries, first } => {
                let r = ui.take_top(ui.row_height()); ui.label(r, &format!("{} {} {}", tr(if *mv { "Move/rename" } else { "Copy" }), what, tr("to:")));
                ui.take_top(4.0);
                let r = ui.take_top(ui.row_height() + 6.0);
                let eid = Id::new("copy-target");
                if *first {
                    ui.request_focus(eid);
                    let n = target.chars().count();
                    let base = util::basename(target);
                    let stem = util::split_ext(&base, false).0.chars().count();
                    if entries.len() == 1 && !entries[0].is_dir && !target.ends_with(util::sep()) { ui.text_edit_select(eid, n - base.chars().count(), n - base.chars().count() + stem); } else { ui.text_edit_select(eid, n, n); }
                    *first = false;
                }
                let resp = path_field(ui, eid, r, target);
                ui.take_top(8.0);
                let r = row(ui, &tr("Only files of this type:"), 200.0);
                ui.text_edit(Id::new("copy-mask"), r, mask);
                let b = buttons(ui, &["OK", "Cancel"]);
                if resp.submitted || b == Some(0) {
                    let (m, e, t, k) = (*mv, entries.clone(), target.clone(), mask.clone());
                    *after = Some(Box::new(move |app, _| app.do_copy(m, e, t, k)));
                    return false;
                }
                b.is_none()
            }
            Kind::Drop { paths, dest } => {
                let r = ui.take_top(50.0);
                ui.label_wrapped(r, &trf!("%d object(s) to\n%s", paths.len(), dest), fg);
                match buttons(ui, &["Copy here", "Move here", "Cancel"]) {
                    Some(i) if i < 2 => {
                        let (p, d) = (paths.clone(), dest.clone());
                        *after = Some(Box::new(move |app, _| app.start_job(if i == 1 { "Move" } else { "Copy" }, crate::fileops::Op::Copy { sources: p, dest: d, new_name: None, mask: None, mv: i == 1 }, |app, _, _| app.refresh_all())));
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Link { src, dst, symlink } => {
                let r = row(ui, &tr("Link to:"), 120.0); ui.label(r, src);
                let r = row(ui, &tr("Link name:"), 120.0); path_field(ui, Id::new("link-dst"), r, dst);
                let r = ui.take_top(ui.row_height() + 2.0);
                let c = r.split_h(&[Len::Fill(1.0), Len::Fill(1.0)], 8.0);
                if ui.radio(c[0], *symlink, &tr("Symbolic link")) { *symlink = true; }
                if ui.radio(c[1], !*symlink, &tr("Hard link")) { *symlink = false; }
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => {
                        let r = if *symlink {
                            #[cfg(unix)] { std::os::unix::fs::symlink(&*src, &*dst) }
                            #[cfg(windows)] { if std::path::Path::new(src).is_dir() { std::os::windows::fs::symlink_dir(&*src, &*dst) } else { std::os::windows::fs::symlink_file(&*src, &*dst) } }
                        } else { std::fs::hard_link(&*src, &*dst) };
                        let msg = r.err().map(|e| e.to_string());
                        *after = Some(Box::new(move |app, _| { if let Some(m) = msg { app.error(&m); } app.refresh_all(); }));
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Attributes { entries, bits, old_bits, recursive, date, old_date } => {
                let r = ui.take_top(ui.row_height()); ui.label(r, &crate::cmds::what(entries));
                ui.take_top(6.0);
                if cfg!(unix) {
                    let names = ["Set UID", "Set GID", "Sticky", "Owner read", "Owner write", "Owner execute", "Group read", "Group write", "Group execute", "Others read", "Others write", "Others execute"];
                    for chunk in 0..4 {
                        let r = ui.take_top(ui.row_height() + 4.0);
                        let c = r.split_h(&[Len::Fill(1.0), Len::Fill(1.0), Len::Fill(1.0)], 6.0);
                        for j in 0..3 { let i = chunk * 3 + j; ui.checkbox(c[j], &mut bits[i], &tr(names[i])); }
                    }
                    let m: u32 = bits.iter().enumerate().map(|(i, b)| if *b { 1 << (11 - i) } else { 0 }).sum();
                    let r = ui.take_top(ui.row_height()); ui.label(r, &format!("{:04o}  {}", m, util::format_mode(Some(m | 0o100000)).get(1..).unwrap_or("")));
                } else {
                    let r = ui.take_top(ui.row_height() + 4.0);
                    let mut ro = !bits[4]; if ui.checkbox(r, &mut ro, &tr("Read-only")) { bits[4] = !ro; }
                }
                ui.take_top(6.0);
                let r = row(ui, &tr("Date/time:"), 120.0); ui.text_edit(Id::new("attr-date"), r, date);
                check(ui, recursive, &tr("Also process subfolders"));
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => {
                        let m: u32 = bits.iter().enumerate().map(|(i, b)| if *b { 1 << (11 - i) } else { 0 }).sum();
                        // untouched: every file keeps its own date
                        let mt = if date == old_date { None } else { chrono::NaiveDateTime::parse_from_str(date.trim(), "%Y-%m-%d %H:%M:%S").ok().and_then(|n| n.and_local_timezone(chrono::Local).earliest()).map(|t| t.timestamp()) };
                        if mt.is_none() && date != old_date { self.dialogs.push(Dialog::message(&tr("Change attributes"), &trf!("Not a valid date (YYYY-MM-DD hh:mm:ss): %s", date))); return true; }
                        // only what was changed here: other files may have had other attributes
                        let changed: u32 = bits.iter().zip(old_bits.iter()).enumerate().map(|(i, (a, b))| if a != b { 1 << (11 - i) } else { 0 }).sum();
                        let mut errs = Vec::new();
                        let mut paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
                        if *recursive { let mut more = Vec::new(); for p in &paths { if std::path::Path::new(p).is_dir() { let mut st = vec![p.clone()]; while let Some(x) = st.pop() { if let Ok(rd) = std::fs::read_dir(&x) { for e in rd.flatten() { if e.file_type().is_ok_and(|t| t.is_symlink()) { continue; } let s = e.path().to_string_lossy().into_owned(); if e.file_type().is_ok_and(|t| t.is_dir()) { st.push(s.clone()); } more.push(s); } } } } } paths.extend(more); }
                        // contents first: a folder that becomes read-only or closed cannot be entered afterwards
                        for p in paths.iter().rev() {
                            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let (is_dir, old) = std::fs::metadata(p).map_or((false, m), |x| (x.is_dir(), x.permissions().mode() & 0o7777)); let mut mm = (old & !changed) | (m & changed); if is_dir && *recursive { mm |= (m & changed & 0o444) >> 2; } if mm != old && let Err(e) = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mm)) { errs.push(format!("{p}: {e}")); } }
                            #[cfg(windows)] { if changed != 0 && let Ok(md) = std::fs::metadata(p) { let mut pm = md.permissions(); pm.set_readonly(m & 0o200 == 0); let _ = std::fs::set_permissions(p, pm); } }
                            if let Some(t) = mt && let Err(e) = util::set_mtime_secs(p, t) { errs.push(format!("{p}: {e}")); }
                        }
                        *after = Some(Box::new(move |app, _| { if !errs.is_empty() { app.error(&errs.join("\n")); } app.refresh_all(); }));
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Properties { entries, local, size, rx } => {
                if let Some(r) = rx { match r.try_recv() { Ok(v) => { *size = Some(v); *rx = None; } Err(std::sync::mpsc::TryRecvError::Empty) => ui.repaint_after(std::time::Duration::from_millis(100)), Err(_) => { *local = false; *rx = None; } } }
                let e = &entries[0];
                let mut rows: Vec<(String, String)> = Vec::new();
                if entries.len() == 1 {
                    rows.push((tr("Name:"), e.name.clone()));
                    rows.push((tr("Location:"), util::parent_dir(&e.path)));
                    rows.push((tr("Type:"), if e.is_dir { tr("Folder") } else if e.is_link { tr("Link") } else { util::mime_for(&e.path) }));
                    if let Some(t) = &e.link_target { rows.push((tr("Link to:"), t.clone())); }
                } else { rows.push((tr("Selection:"), crate::cmds::what(entries))); }
                let sz = match size { Some((s, f, d)) => format!("{} ({} bytes), {} {}, {} {}", util::human_size(*s), util::group_thousands(*s), f, tr("files"), d, tr("folders")), None if *local => tr("calculating…"), None => util::format_size(e.size) };
                rows.push((tr("Size:"), sz));
                rows.push((tr("Modified:"), util::format_time(e.mtime)));
                rows.push((tr("Attributes:"), format!("{} ({:o})", util::format_mode(e.mode), e.mode.unwrap_or(0) & 0o7777)));
                #[cfg(unix)] if *local && entries.len() == 1 {
                    use std::os::unix::fs::MetadataExt;
                    if let Ok(m) = std::fs::symlink_metadata(&e.path) {
                        rows.push((tr("Owner:"), format!("{} / {}", user_name(m.uid()), group_name(m.gid()))));
                        rows.push((tr("Accessed:"), util::format_time(Some(m.atime()))));
                        rows.push((tr("Changed:"), util::format_time(Some(m.ctime()))));
                        rows.push((tr("Inode / links:"), format!("{} / {}", m.ino(), m.nlink())));
                    }
                }
                if *local && let Some((free, total)) = util::disk_free(&e.path) { rows.push((tr("Disk:"), crate::trf!("%s of %s free", util::human_size(free), util::human_size(total)))); }
                for (k, v) in rows { let r = row(ui, &k, 130.0); ui.label(r, &elide(FontId::Sans, ui.font_size(), &v, r.w)); }
                buttons(ui, &["Close"]).is_none()
            }
            Kind::OpenWith { paths, apps, st, custom } => {
                let (lr, rest) = ui.rect.cut_bottom(ui.row_height() * 2.0 + 30.0); ui.rect = rest;
                let names: Vec<String> = apps.iter().map(|a| a.0.clone()).collect();
                let keys = list_keys(ui, &[Id::new("ow-cmd")]);
                let resp = ui.list_box(Id::new("ow-list"), ui.rect, &names, st, keys);
                ui.rect = lr;
                let r = ui.take_top(ui.row_height() + 6.0);
                ui.text_edit_ex(Id::new("ow-cmd"), r, custom, &tr("or own command (e.g. gimp)"), false);
                let b = buttons(ui, &["OK", "Cancel"]);
                if b == Some(0) || resp.double_clicked.is_some() || resp.activated.is_some() {
                    let cmd = if custom.trim().is_empty() { apps.get(st.cursor).map(|a| a.1.clone()).unwrap_or_default() } else { custom.trim().to_string() };
                    if !cmd.is_empty() {
                        let mut parts: Vec<String> = util::split_command(&cmd).into_iter().filter(|x| !(x.starts_with('%') && x.len() == 2)).collect();
                        parts.extend(paths.iter().cloned());
                        let cwd = util::parent_dir(&paths[0]);
                        let _ = util::spawn_detached(&parts, Some(&cwd));
                    }
                    return false;
                }
                b.is_none()
            }
            Kind::Pack { sources, base, archive: arc, fmt, mv, each, level, password } => {
                let r = ui.take_top(ui.row_height()); ui.label(r, &trf!("Pack %d object(s) to:", sources.len()));
                let r = ui.take_top(ui.row_height() + 6.0); path_field(ui, Id::new("pack-target"), r, arc);
                ui.take_top(6.0);
                let fmts: Vec<String> = archive::PACK_FORMATS.iter().map(|s| s.to_string()).collect();
                let r = row(ui, &tr("Format:"), 160.0);
                let old = *fmt;
                if ui.combo(Id::new("pack-fmt"), Rect::new(r.x, r.y, 160.0, r.h), fmt, &fmts) && old != *fmt {
                    let stem = archive::strip_archive_ext(arc);
                    *arc = format!("{stem}.{}", archive::PACK_FORMATS[*fmt]);
                }
                let levels: Vec<String> = (0..=9).map(|i| i.to_string()).collect();
                let r = row(ui, &tr("Compression level:"), 160.0);
                ui.combo(Id::new("pack-level"), Rect::new(r.x, r.y, 80.0, r.h), level, &levels);
                if archive::PACK_FORMATS[*fmt] == "7z" { let r = row(ui, &tr("Password (7z):"), 160.0); ui.password_edit(Id::new("pack-pw"), r, password); }
                check(ui, mv, &tr("Delete files after packing (move)"));
                check(ui, each, &tr("Pack each file into its own archive"));
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => {
                        let (s, b, a, f, m, e, l, p) = (sources.clone(), base.clone(), arc.clone(), archive::PACK_FORMATS[*fmt].to_string(), *mv, *each, *level as u32, (!password.is_empty()).then(|| password.clone()));
                        *after = Some(Box::new(move |app, _| {
                            if e { let dir = util::parent_dir(&a); app.do_pack_each(s.into_iter().map(|src| Op::Pack { archive: util::join(&dir, &format!("{}.{f}", util::basename(&src))), sources: vec![src], base: b.clone(), fmt: f.clone(), mv: m, level: l, password: p.clone() }).collect()); }
                            else { app.do_pack(s, b, a, f, m, l, p); }
                        }));
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Unpack { archives, dest, separate, mask, inner } => {
                let r = ui.take_top(ui.row_height()); ui.label(r, &trf!("Unpack %d archive(s) to:", archives.len()));
                let r = ui.take_top(ui.row_height() + 6.0); path_field(ui, Id::new("unpack-dest"), r, dest);
                ui.take_top(6.0);
                if inner.is_none() {
                    let r = row(ui, &tr("Only files of this type:"), 200.0); ui.text_edit(Id::new("unpack-mask"), r, mask);
                    check(ui, separate, &tr("Each archive into its own subfolder (archive name)"));
                }
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => {
                        let (a, d, s, m, i) = (archives.clone(), dest.clone(), *separate, (!util::Mask::new(mask).is_all()).then(|| mask.clone()), inner.clone());
                        *after = Some(Box::new(move |app, _| app.do_unpack(a, d, s, m, i)));
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Checksum { files, algo, single, name, output } => {
                let algos = ["crc32", "md5", "sha1", "sha256", "sha512"];
                let r = ui.take_top(ui.row_height()); ui.label(r, &trf!("%d file(s)", files.len()));
                let r = ui.take_top(ui.row_height() + 4.0);
                let c = r.split_h(&[Len::Fill(1.0); 5], 4.0);
                for (i, a) in algos.iter().enumerate() { if ui.radio(c[i], *algo == i, &if *a == "crc32" { "CRC32 (SFV)".to_string() } else { a.to_uppercase() }) { *algo = i; } }
                check(ui, single, &tr("One checksum file for all files"));
                if *single { let r = row(ui, &tr("File name:"), 120.0); path_field(ui, Id::new("ck-name"), r, name); }
                let (b, rest) = ui.rect.cut_bottom(ui.row_height() + 14.0); ui.rect = rest;
                ui.frame_sunken(ui.rect, false);
                let inner = ui.rect.shrink(4.0);
                long_text(ui, inner, output, fg);
                ui.rect = b;
                match buttons(ui, &["Create", "Close"]) {
                    Some(0) => {
                        let (a, f, one) = (algos[*algo], files.clone(), single.then(|| name.clone()));
                        *after = Some(Box::new(move |app, _| {
                            let total = f.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
                            app.start_task("Create checksums (CRC32, MD5, SHA)", total, move |step| create_checksums(&f, a, one.as_deref(), step), |app, text| {
                                if let Some(Kind::Checksum { output, .. }) = app.dialogs.last_mut().map(|d| &mut d.kind) { *output = format!("{text}\n{}", tr("Done.")); }
                                app.refresh_all();
                            });
                        }));
                        true
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Split { path, dest, size, crc } => {
                let r = row(ui, &tr("File:"), 140.0); ui.label(r, path);
                let r = row(ui, &tr("Target folder:"), 140.0); path_field(ui, Id::new("split-dest"), r, dest);
                let r = row(ui, &tr("Part size:"), 140.0);
                let presets = ["1.44M", "10M", "100M", "650M", "700M", "1G", "4095M"].map(String::from).to_vec();
                ui.combo_edit(Id::new("split-size"), Rect::new(r.x, r.y, 160.0, r.h), size, &presets);
                check(ui, crc, &tr("Create CRC32 file for combining"));
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => {
                        let Some(n) = parse_size(size) else { self.dialogs.push(Dialog::message(&tr("Split file"), &trf!("Not a valid size: %s", size))); return true; };
                        let (p, d, c) = (path.clone(), dest.clone(), *crc);
                        *after = Some(Box::new(move |app, _| {
                            let total = std::fs::metadata(&p).map_or(0, |m| m.len());
                            app.start_task("Split file", total, move |step| split_file(&p, &d, n, c, step).map(|k| trf!("%d part(s) created.", k)), |app, m| { app.message(&tr("Split file"), m); app.refresh_all(); });
                        }));
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::SelectGroup { select, mask, first } => {
                let r = ui.take_top(ui.row_height()); ui.label(r, &tr("Mask (e.g. *.txt *.md | *.bak):"));
                let r = ui.take_top(ui.row_height() + 6.0);
                let eid = Id::new("sel-mask");
                if *first { ui.request_focus(eid); ui.text_edit_select_all(eid, mask); *first = false; }
                let h = config::strings("select_history");
                let resp = ui.combo_edit(eid, r, mask, &h);
                let b = buttons(ui, &["OK", "Cancel"]);
                if resp.submitted || b == Some(0) {
                    config::push_history("select_history", mask, 30); config::save();
                    let (m, s) = (mask.clone(), *select);
                    *after = Some(Box::new(move |app, _| { let d = config::b("select_group_dirs"); app.ap_mut().mark_mask(&m, s, d); }));
                    return false;
                }
                b.is_none()
            }
            Kind::Hotlist { items, st, name, path } => {
                let (bot, rest) = ui.rect.cut_bottom(ui.row_height() * 3.0 + 40.0); ui.rect = rest;
                let (side, list) = ui.rect.cut_right(120.0);
                let labels: Vec<String> = items.iter().map(|(n, p)| format!("{n}  —  {p}")).collect();
                let keys = list_keys(ui, &[Id::new("hot-name"), Id::new("hot-path")]);
                let resp = ui.list_box(Id::new("hot-list"), list, &labels, st, keys);
                if resp.activated.is_some() { ui.submit(); }
                if (resp.cursor_moved || resp.clicked.is_some()) && let Some((n, p)) = items.get(st.cursor) { *name = n.clone(); *path = p.clone(); }
                let mut sr = side.shrink2(6.0, 0.0);
                let mut sb = |ui: &mut Ui, t: &str| { let (b, r) = sr.cut_top(ui.row_height() + 6.0); sr = r.cut_top(4.0).1; ui.button(b, &tr(t)).clicked };
                if sb(ui, "Add") && !path.trim().is_empty() { if name.trim().is_empty() { *name = util::basename(path); } items.push((name.clone(), path.clone())); st.cursor = items.len() - 1; }
                if sb(ui, "Remove") && st.cursor < items.len() { items.remove(st.cursor); }
                if sb(ui, "Up") && st.cursor > 0 && st.cursor < items.len() { items.swap(st.cursor, st.cursor - 1); st.cursor -= 1; }
                if sb(ui, "Down") && st.cursor + 1 < items.len() { items.swap(st.cursor, st.cursor + 1); st.cursor += 1; }
                if sb(ui, "Change") && st.cursor < items.len() { items[st.cursor] = (name.clone(), path.clone()); }
                ui.rect = bot;
                ui.take_top(6.0);
                let r = row(ui, &tr("Name:"), 80.0); ui.text_edit(Id::new("hot-name"), r, name);
                let r = row(ui, &tr("Folder:"), 80.0); path_field(ui, Id::new("hot-path"), r, path);
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => { config::set("hotlist", serde_json::Value::Array(items.iter().map(|(n, p)| serde_json::json!([n, p])).collect())); config::save(); false }
                    Some(_) => false, None => true,
                }
            }
            Kind::Button { edit, at, cmd, icon, tip, files } => {
                if let Some(f) = files {
                    if let Some(r) = f.show(ui) {
                        if let Some(p) = r {
                            let b = crate::buttonbar::button_for(&p.to_string_lossy());
                            *cmd = b.0; *icon = b.1; if tip.is_empty() { *tip = b.2; }
                        }
                        *files = None;
                    }
                    return true;
                }
                let start = self.ap().cwd();
                let bw = |ui: &Ui, t: &str| ui.button_width(&tr(t)) + 6.0;
                let r = row(ui, &tr("Command:"), 120.0);
                let (r, fo) = { let w = bw(ui, "Folder…"); let c = r.cut_right(w); (c.1, c.0) };
                let (r, pr) = { let w = bw(ui, "File…"); let c = r.cut_right(w); (c.1, c.0) };
                let cmds: Vec<String> = crate::commands::COMMANDS.iter().map(|c| c.0.to_string()).collect();
                let id = Id::new("btn-cmd");
                path_keys(ui, id, cmd);
                ui.combo_edit(id, r, cmd, &cmds);
                let inset = |r: Rect| Rect::new(r.x + 6.0, r.y, r.w - 6.0, r.h);
                if ui.button(inset(pr), &tr("File…")).clicked { *files = Some(FileDialog::open(&tr("Program or file")).dir(&start)); }
                if ui.button(inset(fo), &tr("Folder…")).clicked { *files = Some(FileDialog::folder(&tr("Folder")).dir(&start)); }
                if icon_row(ui, "btn-icon", cmd, icon) {
                    self.dialogs.push(Dialog::icon(icon, |app, _, i| if let Some(Kind::Button { icon, .. }) = app.dialogs.last_mut().map(|d| &mut d.kind) { *icon = i; }));
                }
                let r = row(ui, &tr("Tooltip:"), 120.0); ui.text_edit(Id::new("btn-tip"), r, tip);
                match buttons(ui, &["OK", "Cancel"]) {
                    Some(0) => {
                        if cmd.trim().is_empty() { return true; }
                        let mut all = crate::buttonbar::load();
                        let b = (cmd.trim().to_string(), icon.trim().to_string(), tip.trim().to_string());
                        match *edit { Some(i) if i < all.len() => all[i] = b, _ => { let i = (*at).min(all.len()); all.insert(i, b); } }
                        crate::buttonbar::store(&all); config::save();
                        false
                    }
                    Some(_) => false, None => true,
                }
            }
            Kind::Icon { all, rx, cur, search, file, cb } => {
                let mut chosen = None;
                if let Some(f) = file {
                    match f.show(ui) { None => return true, Some(None) => { *file = None; return true; } Some(Some(p)) => chosen = Some(p.to_string_lossy().into_owned()) }
                } else {
                    match rx.as_ref().map(|r| r.try_recv()) {
                        Some(Ok(more)) => { all.extend(more); *rx = None; }
                        Some(Err(std::sync::mpsc::TryRecvError::Empty)) => ui.repaint_after(std::time::Duration::from_millis(50)),
                        _ => *rx = None,
                    }
                    let r = row(ui, &tr("Search:"), 90.0);
                    ui.text_edit(Id::new("icon-search"), r, search);
                    let b = buttons(ui, &["Image file…", "Automatic", "Cancel"]);
                    let want = search.trim().to_lowercase();
                    let shown: Vec<&(String, String)> = all.iter().filter(|i| i.0.to_lowercase().contains(&want)).collect();
                    let area = ui.rect; ui.take_top(area.h);
                    let (cw, ch) = (100.0, 78.0);
                    let cols = (((area.w - 14.0) / cw) as usize).max(1);
                    let t = ui.theme().clone();
                    ui.scroll_area(Id::new("icon-list"), Rect::new(area.x, area.y, area.w, area.h - 6.0), |ui| {
                        let view = ui.clip_rect();
                        for line in shown.chunks(cols) {
                            let l = ui.take_top(ch);
                            if l.bottom() < view.y || l.y > view.bottom() { continue; }
                            for (k, (name, icon)) in line.iter().map(|x| (&x.0, &x.1)).enumerate() {
                                let c = Rect::new(l.x + k as f32 * cw, l.y, cw - 4.0, ch - 4.0);
                                let resp = ui.interact(c, Id::new(("icon", icon.as_str())));
                                if icon == cur { ui.fill_rounded(c, t.mid, t.radius); } else if resp.hovered { ui.fill_rounded(c, t.mid.with_alpha(130), t.radius); }
                                let img = if icon.starts_with("tool:") { crate::buttonbar::chosen_icon(icon, 64) } else { crate::icons::thumb(icon, None, ui).flatten() };
                                if let Some(i) = img { ui.image(Rect::new(c.x + (c.w - 36.0) / 2.0, c.y + 8.0, 36.0, 36.0), &i); }
                                ui.text_in(Rect::new(c.x + 3.0, c.y + 50.0, c.w - 6.0, 20.0), &elide(FontId::Sans, t.font_size - 1.0, name, c.w - 6.0), FontId::Sans, t.font_size - 1.0, t.text, 0.5);
                                ui.tooltip(&resp, Id::new(("icon-tip", icon.as_str())), name);
                                if resp.clicked { chosen = Some(icon.clone()); }
                            }
                        }
                    });
                    match b {
                        Some(0) => {
                            let dir = if util::is_abs(cur) { util::parent_dir(cur) } else { self.ap().cwd() };
                            let pats: Vec<String> = crate::icons::IMAGE_EXT.iter().flat_map(|e| [format!("*.{e}"), format!("*.{}", e.to_uppercase())]).collect();
                            let mut f = FileDialog::open(&tr("Choose icon")).dir(dir);
                            f.filters = vec![(tr("Images"), pats)];
                            *file = Some(f);
                        }
                        Some(1) => chosen = Some(String::new()),
                        Some(_) => return false,
                        None => {}
                    }
                }
                let Some(i) = chosen else { return true };
                if let Some(cb) = cb.take() { *after = Some(Box::new(move |app, ui| cb(app, ui, i))); }
                false
            }
            Kind::Network { proto, host, port, user, password, path, st, trust, wait } => {
                if let Some(c) = wait {
                    let r = ui.take_top(60.0);
                    ui.label_wrapped(r, &format!("{} {} …", tr("Connect"), c.shown), fg);
                    if buttons(ui, &["Cancel"]).is_some() || ui.key(Key::Escape, Mods::NONE) { *wait = None; return true; }
                    let res = match c.rx.try_recv() { Ok(r) => r, Err(std::sync::mpsc::TryRecvError::Empty) => return true, Err(_) => Err(tr("Connection failed")) };
                    let c = wait.take().unwrap();
                    let a = self.active;
                    return match res.and_then(|conn| { remote::register(c.spec, conn); self.set_location_checked(a, &c.url) }) {
                        Ok(()) => { config::push_history("net_history", &c.shown, 20); config::save(); false }
                        Err(e) if e.starts_with(remote::UNKNOWN_HOST) => { *trust = Some(e[remote::UNKNOWN_HOST.len()..].to_string()); true }
                        Err(e) => { self.dialogs.push(Dialog::message(&tr("Connection failed"), &e)); true }
                    };
                }
                if let Some(fp) = trust.clone() {
                    let r = ui.take_top(120.0);
                    ui.label_wrapped(r, &format!("{}\n\nSHA256: {fp}\n\n{}", tr("The server is unknown (not in ~/.ssh/known_hosts)."), tr("Trust this server and save its key?")), fg);
                    return match buttons(ui, &["Yes", "No"]) {
                        Some(0) => {
                            let spec = remote::RemoteSpec { kind: remote::Kind::Sftp, host: host.clone(), port: port.parse().unwrap_or(22), user: user.clone(), password: password.clone() };
                            if let Err(e) = spec.trust_host_key() { let m = e; *after = Some(Box::new(move |app, _| app.error(&m))); return false; }
                            *trust = None; true
                        }
                        Some(_) => { *trust = None; true }
                        None => true,
                    };
                }
                let protos = ["SFTP (SSH)", "FTP", "FTPS (TLS)"].map(String::from).to_vec();
                let hist = config::strings("net_history");
                let (hist_r, rest) = ui.rect.cut_bottom(130.0 + ui.row_height() + 14.0); ui.rect = rest;
                let r = row(ui, &tr("Protocol:"), 120.0); ui.combo(Id::new("net-proto"), Rect::new(r.x, r.y, 180.0, r.h), proto, &protos);
                let r = row(ui, &tr("Server:"), 120.0); ui.text_edit_ex(Id::new("net-host"), r, host, "example.com", false);
                let r = row(ui, &tr("Port:"), 120.0); ui.text_edit_ex(Id::new("net-port"), Rect::new(r.x, r.y, 90.0, r.h), port, if *proto == 0 { "22" } else { "21" }, false);
                let r = row(ui, &tr("User:"), 120.0); ui.text_edit_ex(Id::new("net-user"), r, user, if *proto == 0 { "" } else { "anonymous" }, false);
                let r = row(ui, &tr("Password:"), 120.0); let pw = ui.password_edit(Id::new("net-pw"), r, password);
                let r = row(ui, &tr("Folder:"), 120.0); path_field(ui, Id::new("net-path"), r, path);
                ui.rect = hist_r;
                let r = ui.take_top(ui.row_height()); ui.label(r, &tr("Recent connections:"));
                let (lb, rest) = ui.rect.cut_top(120.0); ui.rect = rest;
                let lresp = ui.list_box(Id::new("net-hist"), lb, &hist, st, false);
                if (lresp.clicked.is_some() || lresp.double_clicked.is_some())
                    && let Some(u) = hist.get(st.cursor) && let Ok((s, inner)) = remote::parse_url(u) { *proto = match s.kind { remote::Kind::Sftp => 0, remote::Kind::Ftp => 1, remote::Kind::Ftps => 2 }; *host = s.host; *port = s.port.to_string(); *user = s.user; *path = inner; }
                let b = buttons(ui, &["Connect", "Cancel"]);
                if b == Some(0) || pw.submitted || lresp.double_clicked.is_some() {
                    if host.trim().is_empty() { return true; }
                    let scheme = ["sftp", "ftp", "ftps"][*proto];
                    let u = if user.is_empty() { String::new() } else { format!("{}{}@", remote::percent_encode(user, false), if password.is_empty() { String::new() } else { format!(":{}", remote::percent_encode(password, false)) }) };
                    let p = if port.trim().is_empty() { String::new() } else { format!(":{}", port.trim()) };
                    let pth = if path.starts_with('/') { path.clone() } else { format!("/{path}") };
                    let url = format!("{scheme}://{u}{}{p}{}", host.trim(), remote::percent_encode(&pth, true));
                    let shown = format!("{scheme}://{}{}{p}{}", if user.is_empty() { String::new() } else { format!("{}@", remote::percent_encode(user, false)) }, host.trim(), pth);
                    let spec = match remote::parse_url(&url) { Ok(x) => x.0, Err(e) => { self.dialogs.push(Dialog::message(&tr("Connection failed"), &e)); return true; } };
                    // connecting may take long: the window stays usable
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (s2, w) = (spec.clone(), self.waker.clone());
                    std::thread::spawn(move || { let _ = tx.send(s2.connect()); w.wake(); });
                    *wait = Some(Connecting { rx, spec, url, shown });
                    return true;
                }
                b.is_none()
            }
            Kind::Login { text, user, password, cb } => {
                let r = ui.take_top(ui.row_height() * 1.5); ui.label(r, text);
                let r = row(ui, &tr("User:"), 120.0); let u = ui.text_edit_ex(Id::new("login-user"), r, user, "DOMAIN\\user", false);
                let r = row(ui, &tr("Password:"), 120.0); let pw = ui.password_edit(Id::new("login-pw"), r, password);
                let b = buttons(ui, &["Connect", "Cancel"]);
                if (b == Some(0) || u.submitted || pw.submitted) && !user.trim().is_empty() {
                    let (cb, l) = (cb.take(), crate::net::Login { user: user.trim().to_string(), password: std::mem::take(password) });
                    *after = Some(Box::new(move |app, _| if let Some(cb) = cb { cb(app, l) }));
                    return false;
                }
                b.is_none_or(|b| b == 0)
            }
            Kind::Settings(s) => {
                let r = s.draw(ui);
                if let Some(i) = s.want_icon.take() {
                    self.dialogs.push(Dialog::icon(&i, |app, _, i| if let Some(Kind::Settings(s)) = app.dialogs.last_mut().map(|d| &mut d.kind) { s.set_icon(i); }));
                }
                if r == Some(true) { self.theme_applied.clear(); crate::i18n::set_language(&config::s("language")); for side in 0..2 { for p in self.sides[side].tabs.iter_mut() { p.apply(); } } self.refresh_all(); }
                r.is_none()
            }
            Kind::Wizard(w) => { let r = w.draw(ui); if r.is_some() { self.theme_applied.clear(); } r.is_none() }
            Kind::Keyboard { st } => {
                let (b, rest) = ui.rect.cut_bottom(ui.row_height() + 14.0); ui.rect = rest;
                let rows: Vec<(String, String)> = crate::commands::COMMANDS.iter().map(|c| (crate::commands::shortcut(c.0), tr(c.1))).filter(|x| !x.0.is_empty()).collect();
                let mut cols = [Column::new(tr("Key"), 170.0), Column::new(tr("Command"), 400.0)];
                let opts = TableOpts { header: true, row_height: ui.row_height(), focused: true, show_cursor: true, alt_rows: true, grid: false, sort: None, keyboard: true };
                let rr = &rows;
                let resp = ui.table(Id::new("kbd"), ui.rect, &mut cols, rows.len(), st, &opts, &mut |ui, r, c, cr, sel| {
                    let t = ui.theme().clone(); let fs = ui.font_size();
                    ui.text_in(cr.shrink2(4.0, 0.0), if c == 0 { &rr[r].0 } else { &rr[r].1 }, if c == 0 { FontId::Bold } else { FontId::Sans }, fs, if sel { t.selection_text } else { t.text }, 0.0);
                });
                if let Some(r) = resp.clicked { st.cursor = r; }
                if resp.activated.is_some() { ui.submit(); }
                ui.rect = b;
                buttons(ui, &["Close"]).is_none()
            }
            Kind::About => {
                if let Some((w, h, rgba)) = crate::icons::app_icon() && let Some(img) = Image::from_rgba(w, h, &rgba) { let r = ui.take_top(72.0); ui.image(r.centered(64.0, 64.0), &img); }
                let r = ui.take_top(28.0); ui.text_in(r, &format!("PixelCommander {}  ({})", env!("CARGO_PKG_VERSION"), trf!("released on %s", env!("PC_RELEASE_DATE"))), FontId::Bold, ui.font_size() + 5.0, fg, 0.5);
                for line in [tr("Fast two-panel file manager."), tr("Written in Rust with pixelui."), format!("{} {}", tr("Display:"), pixelui::backend_name())] { let r = ui.take_top(ui.row_height() + 2.0); ui.text_in(r, &line, FontId::Sans, ui.font_size(), fg, 0.5); }
                ui.take_top(12.0);
                let r = ui.take_top(24.0); if ui.link(r.centered(ui.text_width(crate::updater::GITHUB_URL) + 4.0, 22.0), crate::updater::GITHUB_URL) { util::open_default(crate::updater::GITHUB_URL); }
                buttons(ui, &["OK"]).is_none()
            }
            Kind::Update { ver, url, never } => {
                let r = ui.take_top(48.0);
                ui.label_wrapped(r, &trf!("PixelCommander %s is available (installed: %s).", ver, env!("CARGO_PKG_VERSION")), fg);
                check(ui, never, &tr("Don't check for updates at startup any more"));
                let choice = buttons(ui, &["Download", "Skip this version", "Later"]);
                if choice.is_some() {
                    if *never { config::set("check_updates_on_start", false); }
                    if choice == Some(1) { config::set("skip_update_version", ver.as_str()); }
                    config::save();
                }
                match choice { Some(0) => { util::open_default(url); false } Some(_) => false, None => true }
            }
            Kind::Unsaved { text } => {
                let r = ui.rect; let (_, body) = r.cut_bottom(ui.row_height() + 14.0);
                ui.label_wrapped(body, text, fg);
                match buttons(ui, &["Yes", "No"]) { Some(0) => { self.save_state(); ui.quit(); false } Some(_) => false, None => true }
            }
            Kind::ConfirmExit => {
                let r = ui.take_top(40.0); ui.label(r, &tr("Exit PixelCommander?"));
                match buttons(ui, &["Yes", "No"]) { Some(0) => { config::set("confirm_exit", config::b("confirm_exit")); self.save_state(); ui.quit(); false } Some(_) => false, None => true }
            }
        }
    }
}

#[cfg(unix)]
fn user_name(uid: u32) -> String { std::fs::read_to_string("/etc/passwd").ok().and_then(|t| t.lines().find_map(|l| { let p: Vec<&str> = l.split(':').collect(); (p.len() > 2 && p[2] == uid.to_string()).then(|| p[0].to_string()) })).unwrap_or_else(|| uid.to_string()) }
#[cfg(unix)]
fn group_name(gid: u32) -> String { std::fs::read_to_string("/etc/group").ok().and_then(|t| t.lines().find_map(|l| { let p: Vec<&str> = l.split(':').collect(); (p.len() > 2 && p[2] == gid.to_string()).then(|| p[0].to_string()) })).unwrap_or_else(|| gid.to_string()) }
