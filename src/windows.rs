//! Separate OS windows: Lister (F3), image viewer, editor (F4), find files, multi-rename, compare, synchronize; quick view.
use crate::{app::PixelApp, config, i18n::tr, icons, imageview::ImageWin, lister::{self, Lister}, trf, util, vfs::{self, Entry, Fs}};
use pixelui::*;
use std::{sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc}, time::Duration};

#[derive(Default)]
pub struct Windows { pub list: Vec<Win>, next: u64 }

pub enum Win { Lister(Lister), Image(ImageWin), Editor(Editor), Search(Search), Rename(MultiRename), Compare(Compare), Sync(Sync) }

pub enum WinAction { GoTo(String), Feed(Vec<String>, String), Refresh, View(String, Vec<String>), Edit(String), Compare(String, String) }

impl Windows {
    fn id(&mut self) -> u64 { self.next += 1; self.next }
    pub fn open_lister(&mut self, path: &str, siblings: Vec<String>) { let id = self.id(); self.list.push(Win::Lister(Lister::new(id, path, siblings))); }
    pub fn open_image(&mut self, path: &str, siblings: Vec<String>) { let id = self.id(); self.list.push(Win::Image(ImageWin::new(id, path, siblings))); }
    pub fn open_editor(&mut self, path: &str) {
        if self.list.iter().any(|w| matches!(w, Win::Editor(e) if e.path == path)) { return; }
        let id = self.id(); self.list.push(Win::Editor(Editor::new(id, path)));
    }
    /// Files with unsaved changes.
    pub fn unsaved(&self) -> Vec<String> { self.list.iter().filter_map(|w| match w { Win::Editor(e) if e.buf.modified => Some(e.path.clone()), _ => None }).collect() }
    pub fn open_search(&mut self, start: &str) { let id = self.id(); self.list.push(Win::Search(Search::new(id, start))); }
    pub fn open_multirename(&mut self, files: Vec<String>) { let id = self.id(); self.list.push(Win::Rename(MultiRename::new(id, files))); }
    pub fn open_compare(&mut self, a: &str, b: &str) { let id = self.id(); self.list.push(Win::Compare(Compare::new(id, a, b))); }
    pub fn open_sync(&mut self, a: &str, b: &str) { let id = self.id(); self.list.push(Win::Sync(Sync::new(id, a, b))); }
}

impl PixelApp {
    pub fn draw_windows(&mut self, ui: &mut Ui) {
        if self.win.list.is_empty() { return; }
        let mut actions = Vec::new();
        let icon = icons::app_icon();
        self.win.list.retain_mut(|w| {
            let (key, title, size) = match w {
                Win::Lister(l) => (l.id, format!("Lister – {}", l.path), (900.0, 700.0)),
                Win::Image(i) => (i.id, format!("{} – {}", util::basename(&i.files[i.idx]), tr("Image viewer")), (900.0, 700.0)),
                Win::Editor(e) => (e.id, format!("{}{} – {}", if e.buf.modified { "*" } else { "" }, util::basename(&e.path), tr("Editor")), (900.0, 700.0)),
                Win::Search(s) => (s.id, tr("Find files"), (760.0, 620.0)),
                Win::Rename(r) => (r.id, tr("Multi-rename"), (900.0, 640.0)),
                Win::Compare(c) => (c.id, format!("{} – {} ↔ {}", tr("Compare files"), util::basename(&c.a), util::basename(&c.b)), (1100.0, 720.0)),
                Win::Sync(s) => (s.id, tr("Synchronize folders"), (1000.0, 680.0)),
            };
            let mut spec = WindowSpec::new(title, size.0, size.1).app_id("pixelcommander");
            if let Some((iw, ih, rgba)) = &icon { spec = spec.icon(*iw, *ih, rgba.clone()); }
            let mut open = true;
            let shown = ui.window(key, spec, |ui| {
                let t = ui.theme().clone(); ui.fill(ui.rect, t.window);
                open = match w {
                    Win::Lister(l) => l.draw(ui, &mut actions), Win::Image(i) => i.draw(ui, &mut actions), Win::Editor(e) => e.draw(ui),
                    Win::Search(s) => s.draw(ui, &mut actions), Win::Rename(r) => r.draw(ui, &mut actions),
                    Win::Compare(c) => c.draw(ui), Win::Sync(s) => s.draw(ui, &mut actions),
                };
            });
            open && shown
        });
        for a in actions {
            match a {
                WinAction::GoTo(p) => {
                    let s = self.active;
                    let (dir, name) = (util::parent_dir(&p), util::basename(&p));
                    let target = if std::path::Path::new(&p).is_dir() { p.clone() } else { dir };
                    if let Err(e) = self.set_location_select(s, &target, Some(&name)) { self.error(&e); }
                }
                WinAction::Feed(paths, base) => {
                    let loc = vfs::register_results(paths, &base, &tr("Search results"));
                    let s = self.active;
                    if let Err(e) = self.add_tab(s, &loc, true) { self.error(&e); }
                }
                WinAction::Refresh => self.refresh_all(),
                WinAction::View(p, s) => self.view_file(&p, s),
                WinAction::Edit(p) => self.open_editor(&p),
                WinAction::Compare(a, b) => self.win.open_compare(&a, &b),
            }
        }
    }
}

pub fn close_key(ui: &mut Ui) -> bool { ui.close_requested() || ui.key(Key::Escape, Mods::NONE) }

// ---------------------------------------------------------------- text helpers

pub fn read_text(path: &str, limit: usize) -> (String, &'static str, bool) {
    read_text_checked(path, limit).unwrap_or_else(|_| (String::new(), "UTF-8", false))
}

/// Like [`read_text`] but tells when the file cannot be read.
pub fn read_text_checked(path: &str, limit: usize) -> std::io::Result<(String, &'static str, bool)> {
    use std::io::Read;
    let f = std::fs::File::open(path)?;
    let mut data = Vec::with_capacity(f.metadata().map_or(0, |m| m.len()).min(limit as u64).min(1 << 30) as usize);
    f.take(limit as u64).read_to_end(&mut data)?;
    let mut data = &data[..];
    // don't let the size limit cut a UTF-8 sequence in half (which would force the 1252 fallback)
    if data.len() == limit && let Err(e) = std::str::from_utf8(data) && e.error_len().is_none() && data.len() - e.valid_up_to() < 4 { data = &data[..e.valid_up_to()]; }
    let crlf = data.windows(2).any(|w| w == b"\r\n");
    let (text, enc) = match std::str::from_utf8(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)) {
        Ok(s) => (s.to_string(), "UTF-8"),
        Err(_) => { let (c, _, _) = encoding_rs::WINDOWS_1252.decode(data); (c.into_owned(), "Windows-1252") }
    };
    Ok((if crlf { text.replace("\r\n", "\n") } else { text }, enc, crlf))
}

pub fn hexdump(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 5 + 80);
    for (i, chunk) in data.chunks(16).enumerate() {
        use std::fmt::Write;
        let _ = write!(out, "{:08X}  ", i * 16);
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        for j in 0..16 { if let Some(b) = chunk.get(j) { out.push(HEX[(b >> 4) as usize] as char); out.push(HEX[(b & 15) as usize] as char); out.push(' '); } else { out += "   "; } if j == 7 { out.push(' '); } }
        out += " ";
        for b in chunk { out.push(if (32..127).contains(b) { *b as char } else { '.' }); }
        out.push('\n');
    }
    out
}

fn find_bar(ui: &mut Ui, id: Id, buf: &mut TextBuffer, text: &mut String, replace: Option<&mut String>, case: &mut bool) -> bool {
    let rh = ui.row_height();
    let r = ui.take_bottom(rh + 10.0).shrink2(6.0, 4.0);
    let mut cells = vec![Len::Px(70.0), Len::Px(220.0), Len::Px(28.0), Len::Px(28.0), Len::Px(ui.checkbox_width(&tr("Case")) + 4.0)];
    if replace.is_some() { cells.extend([Len::Px(90.0), Len::Px(200.0), Len::Px(90.0), Len::Px(110.0)]); }
    cells.push(Len::Fill(1.0)); cells.push(Len::Px(26.0));
    let c = r.split_h(&cells, 4.0);
    ui.label(c[0], &tr("Find:"));
    let resp = ui.text_edit(id.with("find"), c[1], text);
    if resp.submitted || ui.button(c[3], "▼").clicked { buf.find(text, *case, false, false); }
    if ui.button(c[2], "▲").clicked { buf.find(text, *case, false, true); }
    ui.checkbox(c[4], case, &tr("Case"));
    let mut close = false;
    if let Some(rep) = replace {
        ui.label(c[5], &tr("Replace:"));
        ui.text_edit(id.with("rep"), c[6], rep);
        if ui.button(c[7], &tr("Replace")).clicked { buf.replace_next(text, rep, *case, false); }
        if ui.button(c[8], &tr("Replace all")).clicked { buf.replace_all(text, rep, *case, false); }
    }
    if ui.tool_button(*c.last().unwrap(), None, "✕", false, "").clicked { close = true; }
    if ui.key(Key::Escape, Mods::NONE) { close = true; }
    let shift = Mods { shift: true, ..Mods::NONE };
    if ui.key(Key::F(3), Mods::NONE) { buf.find(text, *case, false, false); }
    if ui.key(Key::F(3), shift) { buf.find(text, *case, false, true); }
    close
}

// ---------------------------------------------------------------- editor

pub struct Editor { id: u64, pub path: String, buf: TextBuffer, enc: &'static str, crlf: bool, find: Option<String>, last: String, replace: Option<String>, case: bool, goto: Option<String>, msg: String, ask_close: bool, bom: bool,
    /// The file exists but could not be read: saving would replace it with an empty one.
    unreadable: bool }

impl Editor {
    fn new(id: u64, path: &str) -> Self {
        let (mut msg, mut unreadable) = (String::new(), false);
        let (text, enc, crlf) = match read_text_checked(path, usize::MAX) {
            Ok(t) => t,
            Err(e) => { if e.kind() != std::io::ErrorKind::NotFound { unreadable = true; msg = e.to_string(); } (String::new(), "UTF-8", cfg!(windows)) }
        };
        let bom = enc == "UTF-8" && std::fs::File::open(path).and_then(|mut f| { use std::io::Read; let mut b = [0u8; 3]; f.read_exact(&mut b).map(|_| b == *b"\xef\xbb\xbf") }).unwrap_or(false);
        let mut buf = TextBuffer::new(&text);
        buf.wrap = config::b("editor_wrap"); buf.line_numbers = config::b("editor_line_numbers");
        buf.tab_width = { let t = config::i("editor_tab_width"); if t > 0 { t.min(32) as usize } else { 4 } };
        buf.font = FontId::Mono; buf.read_only = unreadable;
        if config::i("editor_font_size") > 0 { buf.font_size = config::i("editor_font_size").min(60) as f32 + 3.0; }
        Editor { id, path: path.to_string(), buf, enc, crlf, find: None, last: String::new(), replace: None, case: false, goto: None, msg, ask_close: false, bom, unreadable }
    }
    fn save(&mut self) -> bool {
        if self.unreadable { return false; }
        let mut t = self.buf.text();
        if self.crlf { t = t.replace('\n', "\r\n"); }
        if self.enc != "UTF-8" {
            let (b, _, lost) = encoding_rs::WINDOWS_1252.encode(&t);
            // characters this encoding does not have would become "&#8364;": save as UTF-8 instead
            if lost { self.enc = "UTF-8"; } else { return self.write(&b); }
        }
        let mut bytes = if self.bom { b"\xef\xbb\xbf".to_vec() } else { Vec::new() };
        bytes.extend_from_slice(t.as_bytes());
        self.write(&bytes)
    }
    fn write(&mut self, bytes: &[u8]) -> bool {
        // a link stays a link: write the file it points to
        let path = std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone().into());
        // atomic: write a temp file beside the target, then rename over it
        let mut tmp = path.clone().into_os_string();
        tmp.push(".pc-save");
        let r = match std::fs::write(&tmp, bytes) {
            Ok(()) => {
                if let Ok(m) = std::fs::metadata(&path) { let _ = std::fs::set_permissions(&tmp, m.permissions()); }
                std::fs::rename(&tmp, &path)
            }
            // no new files allowed in this folder, but maybe changing this one
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && path.exists() => std::fs::write(&path, bytes),
            Err(e) => Err(e),
        };
        if r.is_err() { let _ = std::fs::remove_file(&tmp); }
        match r { Ok(()) => { self.buf.modified = false; self.msg = tr("Saved."); true } Err(e) => { self.msg = e.to_string(); false } }
    }
    fn draw(&mut self, ui: &mut Ui) -> bool {
        let rh = ui.row_height();
        let mut act: Option<&str> = None;
        let menu = ui.take_top(rh + 2.0);
        let (wrap, ln, cr) = (self.buf.wrap, self.buf.line_numbers, self.crlf);
        ui.menu_bar(Id::new(("ed-menu", self.id)), menu, |bar| {
            bar.menu(&tr("File"), |m| {
                if m.item(&tr("Save"), "Ctrl+S") { act = Some("save"); }
                if m.item(&tr("Reload"), "") { act = Some("reload"); }
                m.separator();
                if m.item(&tr("Close"), "Esc") { act = Some("close"); }
            });
            bar.menu(&tr("Edit"), |m| {
                if m.item(&tr("Undo"), "Ctrl+Z") { act = Some("undo"); }
                if m.item(&tr("Redo"), "Ctrl+Y") { act = Some("redo"); }
                m.separator();
                if m.item(&tr("Cut"), "Ctrl+X") { act = Some("cut"); }
                if m.item(&tr("Copy"), "Ctrl+C") { act = Some("copy"); }
                if m.item(&tr("Paste"), "Ctrl+V") { act = Some("paste"); }
                if m.item(&tr("Select all"), "Ctrl+A") { act = Some("all"); }
                m.separator();
                if m.item(&tr("Find…"), "Ctrl+F") { act = Some("find"); }
                if m.item(&tr("Replace…"), "Ctrl+H") { act = Some("replace"); }
                if m.item(&tr("Find next"), "F3") { act = Some("findnext"); }
                if m.item(&tr("Go to line…"), "Ctrl+G") { act = Some("goto"); }
            });
            bar.menu(&tr("View"), |m| {
                if m.item_ex(&tr("Word wrap"), "", true, Some(wrap)) { act = Some("wrap"); }
                if m.item_ex(&tr("Line numbers"), "", true, Some(ln)) { act = Some("ln"); }
                if m.item_ex(&tr("Windows line endings (CRLF)"), "", true, Some(cr)) { act = Some("crlf"); }
            });
        });
        let status = ui.take_bottom(rh + 2.0);
        let (l, c) = self.buf.cursor;
        ui.label(status.shrink2(6.0, 0.0), &format!("{}   {} {}, {} {}   {}   {}   {}", self.path, tr("Line"), l + 1, tr("Col"), c + 1, self.enc, if self.crlf { "CRLF" } else { "LF" }, self.msg));
        if let Some(mut g) = self.goto.take() {
            let r = ui.take_bottom(rh + 10.0).shrink2(6.0, 4.0);
            let cc = r.split_h(&[Len::Px(110.0), Len::Px(120.0), Len::Fill(1.0)], 6.0);
            ui.label(cc[0], &tr("Go to line:"));
            let gid = Id::new(("ed-goto", self.id));
            ui.request_focus(gid);
            let resp = ui.text_edit(gid, cc[1], &mut g);
            if resp.submitted { if let Ok(n) = g.trim().parse::<usize>() { self.buf.goto_line(n); } ui.request_focus(Id::new(("ed", self.id))); }
            else if !ui.key(Key::Escape, Mods::NONE) { self.goto = Some(g); } else { ui.request_focus(Id::new(("ed", self.id))); }
        }
        if let Some(mut f) = self.find.take() {
            let mut c = self.case;
            let closed = find_bar(ui, Id::new(("efind", self.id)), &mut self.buf, &mut f, self.replace.as_mut(), &mut c);
            self.case = c;
            if !closed { self.find = Some(f); } else { self.last = f; self.replace = None; ui.request_focus(Id::new(("ed", self.id))); }
        }
        if self.ask_close {
            let mut res = None;
            ui.modal(Id::new(("ed-ask", self.id)), &tr("Editor"), 420.0, 140.0, |ui| {
                let r = ui.take_top(50.0); ui.label_wrapped(r, &trf!("Save changes to %s?", util::basename(&self.path)), ui.theme().window_text);
                let b = ui.take_bottom(ui.row_height() + 10.0);
                let l = [tr("Save"), tr("Discard"), tr("Cancel")];
                res = ui.dialog_buttons(b, &[&l[0], &l[1], &l[2]]);
            });
            match res { Some(0) => { if self.save() { return false; } self.ask_close = false; } Some(1) => return false, Some(_) => self.ask_close = false, None => {} }
        }
        let body = ui.rect;
        let eid = Id::new(("ed", self.id));
        if ui.focused_id().is_none() { ui.request_focus(eid); }
        ui.text_area(eid, body, &mut self.buf);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        if ui.key(Key::Char('s'), ctrl) { act = Some("save"); }
        if ui.key(Key::Char('f'), ctrl) { act = Some("find"); }
        if ui.key(Key::Char('h'), ctrl) || ui.key(Key::Char('r'), ctrl) { act = Some("replace"); }
        if ui.key(Key::Char('g'), ctrl) { act = Some("goto"); }
        if ui.key(Key::F(3), Mods::NONE) { act = Some("findnext"); }
        if ui.key(Key::F(2), Mods::NONE) { act = Some("save"); }
        let esc = (self.find.is_none() && self.goto.is_none() && ui.key(Key::Escape, Mods::NONE)) || ui.close_requested();
        match act {
            Some("save") => { self.save(); }
            Some("reload") if self.buf.modified => { self.msg = tr("Unsaved changes – save or undo them before reloading."); }
            Some("reload") => { let p = self.path.clone(); let id = self.id; *self = Editor::new(id, &p); }
            Some("close") => { if self.buf.modified { self.ask_close = true; } else { return false; } }
            Some("undo") => self.buf.undo(), Some("redo") => self.buf.redo(), Some("cut") => self.buf.cut(), Some("copy") => self.buf.copy(),
            Some("paste") => self.buf.paste(), Some("all") => self.buf.select_all(),
            Some("find") => { if self.find.is_none() { self.find = Some(self.buf.selected_text()); } ui.request_focus(Id::new(("efind", self.id)).with("find")); }
            Some("replace") => { if self.find.is_none() { self.find = Some(self.buf.selected_text()); } if self.replace.is_none() { self.replace = Some(String::new()); } ui.request_focus(Id::new(("efind", self.id)).with("find")); }
            Some("findnext") => {
                let f = self.find.clone().unwrap_or_else(|| self.last.clone());
                if f.is_empty() { if self.find.is_none() { self.find = Some(String::new()); } ui.request_focus(Id::new(("efind", self.id)).with("find")); }
                else { self.buf.find(&f, self.case, false, false); }
            }
            Some("goto") => self.goto = Some(String::new()),
            Some("wrap") => { self.buf.wrap = !self.buf.wrap; config::set("editor_wrap", self.buf.wrap); }
            Some("ln") => { self.buf.line_numbers = !self.buf.line_numbers; config::set("editor_line_numbers", self.buf.line_numbers); }
            Some("crlf") => { self.crlf = !self.crlf; self.buf.modified = true; }
            _ => {}
        }
        if esc { if self.buf.modified { self.ask_close = true; } else { return false; } }
        true
    }
}

// ---------------------------------------------------------------- find files

pub struct Search { id: u64, mask: String, dir: String, text: String, case: bool, regex: bool, subdirs: bool, hidden: bool,
    results: Vec<String>, st: TableState, running: Option<(mpsc::Receiver<SMsg>, Arc<AtomicBool>)>, status: String, first: bool }

enum SMsg { Found(String), Dir(String), Done(usize) }

impl Search {
    fn new(id: u64, start: &str) -> Self {
        Search { id, mask: config::strings("search_history").first().cloned().unwrap_or("*".into()), dir: start.into(), text: String::new(), case: false, regex: false,
            subdirs: true, hidden: config::b("show_hidden"), results: vec![], st: TableState::default(), running: None, status: String::new(), first: true }
    }
    fn start(&mut self, waker_ui: &mut Ui) {
        self.results.clear(); self.st = TableState::default();
        let d = util::expand_user(self.dir.trim());
        if !std::path::Path::new(&d).is_dir() { self.status = format!("{} {d}", tr("Cannot read folder:")); return; }
        config::push_history("search_history", &self.mask, 30); config::save();
        let mask = util::Mask::new(&self.mask);
        let (dir, text, case, regex, subdirs, hidden) = (d, self.text.clone(), self.case, self.regex, self.subdirs, self.hidden);
        let re = if text.is_empty() { None } else if regex { match regex::bytes::RegexBuilder::new(&text).case_insensitive(!case).build() { Ok(r) => Some(r), Err(e) => { self.status = e.to_string(); return; } } }
            else { regex::bytes::RegexBuilder::new(&regex::escape(&text)).case_insensitive(!case).build().ok() };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        std::thread::spawn(move || {
            let n = std::sync::atomic::AtomicUsize::new(0);
            // file contents are searched by several threads while this one walks through the folders
            let workers = if re.is_some() { std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 6) } else { 0 };
            let (jobs, queue) = mpsc::sync_channel::<String>(1024);
            let queue = std::sync::Mutex::new(queue);
            std::thread::scope(|scope| {
            for _ in 0..workers {
                let (tx, re, n, queue, st) = (tx.clone(), re.as_ref().unwrap(), &n, &queue, &st);
                scope.spawn(move || {
                    let mut buf = Vec::new();
                    loop {
                        let Ok(p) = queue.lock().unwrap_or_else(|e| e.into_inner()).recv() else { return };
                        if !st.load(Ordering::Relaxed) && file_matches(&p, re, &mut buf, st) { n.fetch_add(1, Ordering::Relaxed); let _ = tx.send(SMsg::Found(p)); }
                    }
                });
            }
            let mut stack = vec![dir];
            let mut last = std::time::Instant::now();
            while let Some(d) = stack.pop() {
                if st.load(Ordering::Relaxed) { break; }
                if last.elapsed() > Duration::from_millis(100) { let _ = tx.send(SMsg::Dir(d.clone())); last = std::time::Instant::now(); }
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                let mut ents: Vec<_> = rd.flatten().collect();
                ents.sort_by_key(|e| e.file_name());
                for e in ents.into_iter().rev() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if !hidden && name.starts_with('.') { continue; }
                    let p = e.path().to_string_lossy().into_owned();
                    let ft = e.file_type().ok();
                    let is_dir = ft.is_some_and(|f| f.is_dir());
                    if is_dir && subdirs { stack.push(p.clone()); }
                    if !mask.matches(&name, is_dir) || (is_dir && !mask.include.iter().any(|x| x.0 != "*") && re.is_some()) { continue; }
                    if re.is_some() { if !is_dir { let _ = jobs.send(p); } continue; }
                    n.fetch_add(1, Ordering::Relaxed);
                    if tx.send(SMsg::Found(p)).is_err() { return; }
                }
            }
            drop(jobs);
            });
            let _ = tx.send(SMsg::Done(n.into_inner()));
        });
        self.running = Some((rx, stop));
        self.status = tr("Searching…");
        waker_ui.repaint();
    }
    fn draw(&mut self, ui: &mut Ui, actions: &mut Vec<WinAction>) -> bool {
        let rh = ui.row_height();
        if let Some((rx, _)) = &self.running {
            let mut done = None;
            while let Ok(m) = rx.try_recv() { match m { SMsg::Found(p) => self.results.push(p), SMsg::Dir(d) => self.status = d, SMsg::Done(n) => done = Some(n) } }
            if let Some(n) = done { if !self.text.is_empty() { self.results.sort(); } self.running = None; self.status = trf!("%d file(s) found.", n); if !self.results.is_empty() { ui.request_focus(Id::new(("s-res", self.id))); } } else { ui.repaint_after(Duration::from_millis(80)); }
        }
        ui.rect = ui.rect.shrink(8.0);
        let lw = 160.0;
        let r = crate::dialogs::row(ui, &tr("Search for:"), lw);
        let h = config::strings("search_history");
        if std::mem::take(&mut self.first) { let id = Id::new(("s-mask", self.id)); ui.request_focus(id); ui.text_edit_select_all(id, &self.mask); }
        // in the list Enter goes to the file
        let list_id = Id::new(("s-res", self.id));
        let in_list = ui.focused_id() == Some(list_id) && !self.results.is_empty();
        let r1 = ui.combo_edit(Id::new(("s-mask", self.id)), r, &mut self.mask, &h);
        let r = crate::dialogs::row(ui, &tr("Search in:"), lw);
        crate::dialogs::path_keys(ui, Id::new(("s-dir", self.id)), &self.dir);
        let r2 = ui.text_edit(Id::new(("s-dir", self.id)), r, &mut self.dir);
        let r = crate::dialogs::row(ui, &tr("Containing text:"), lw);
        let r3 = ui.text_edit(Id::new(("s-text", self.id)), r, &mut self.text);
        let r = ui.take_top(rh + 4.0);
        let c = r.split_h(&[Len::Fill(1.0); 4], 6.0);
        ui.checkbox(c[0], &mut self.subdirs, &tr("Subfolders"));
        ui.checkbox(c[1], &mut self.case, &tr("Case"));
        ui.checkbox(c[2], &mut self.regex, &tr("RegEx"));
        ui.checkbox(c[3], &mut self.hidden, &tr("Hidden files"));
        ui.take_top(6.0);
        let r = ui.take_top(rh + 8.0);
        let c = r.split_h(&[Len::Px(130.0), Len::Px(130.0), Len::Px(130.0), Len::Px(130.0), Len::Px(150.0), Len::Fill(1.0)], 6.0);
        let running = self.running.is_some();
        if (ui.button_default(c[0], &tr(if running { "Stop" } else { "Start search" })).clicked) || ((r1.submitted || r2.submitted || r3.submitted || (!in_list && ui.key(Key::Enter, Mods::NONE))) && !running) {
            if running { if let Some((_, s)) = &self.running { s.store(true, Ordering::Relaxed); } } else { self.start(ui); }
        }
        let cur = self.results.get(self.st.cursor).cloned();
        if ui.button(c[1], &tr("Go to file")).clicked && let Some(p) = &cur { actions.push(WinAction::GoTo(p.clone())); }
        if ui.button(c[2], &tr("View (F3)")).clicked && let Some(p) = &cur { actions.push(WinAction::View(p.clone(), self.results.clone())); }
        if ui.button(c[3], &tr("Edit (F4)")).clicked && let Some(p) = &cur { actions.push(WinAction::Edit(p.clone())); }
        if ui.button(c[4], &tr("Feed to listbox")).clicked && !self.results.is_empty() { actions.push(WinAction::Feed(self.results.clone(), util::expand_user(&self.dir))); }
        ui.take_top(6.0);
        let status = ui.take_bottom(rh + 4.0);
        ui.label(status, &elide(FontId::Sans, ui.font_size(), &self.status, status.w));
        if !in_list { ui.focusable(list_id); }
        let resp = ui.list_box(list_id, ui.rect, &self.results, &mut self.st, in_list);
        if (resp.double_clicked.is_some() || resp.activated.is_some()) && let Some(p) = self.results.get(self.st.cursor) { actions.push(WinAction::GoTo(p.clone())); }
        if ui.key(Key::F(3), Mods::NONE) && let Some(p) = &cur { actions.push(WinAction::View(p.clone(), self.results.clone())); }
        if ui.key(Key::F(4), Mods::NONE) && let Some(p) = &cur { actions.push(WinAction::Edit(p.clone())); }
        let close = close_key(ui);
        if close && let Some((_, s)) = &self.running { s.store(true, Ordering::Relaxed); }
        !close
    }
}

/// Does the file contain the text? Read in blocks so that huge files do not fill the memory.
fn file_matches(path: &str, re: &regex::bytes::Regex, buf: &mut Vec<u8>, stop: &AtomicBool) -> bool {
    use std::io::Read;
    const BLOCK: usize = 8 << 20;
    const OVERLAP: usize = 64 << 10;
    // a named pipe or device would never end
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) { return false; }
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    buf.clear();
    loop {
        let Ok(n) = f.by_ref().take(BLOCK as u64).read_to_end(buf) else { return false };
        if re.is_match(buf) { return true; }
        if n < BLOCK || stop.load(Ordering::Relaxed) { return false; }
        // keep the end: the text may continue in the next block
        let from = buf.len() - OVERLAP;
        buf.drain(..from);
    }
}

// ---------------------------------------------------------------- multi-rename

fn slice(s: &str, spec: &str) -> String {
    let c: Vec<char> = s.chars().collect(); let n = c.len() as i64;
    let sub = |a: i64, b: i64| -> String { let a = a.clamp(0, n) as usize; let b = b.clamp(0, n) as usize; if a < b { c[a..b].iter().collect() } else { String::new() } };
    let start = |a: i64| if a > 0 { a - 1 } else { n + a };
    if spec.is_empty() { return s.into(); }
    let p = |x: &str| x.trim().parse::<i64>().ok();
    if let Some((a, l)) = spec.split_once(',') { if let (Some(a), Some(l)) = (p(a), p(l)) { let st = start(a); return sub(st, st + l); } return s.into(); }
    if let Some((a, b)) = spec.split_once('-') {
        if a.is_empty() { return p(b).map(|b| sub(n - b, n)).unwrap_or(s.into()); }
        let Some(a) = p(a) else { return s.into() };
        let st = start(a);
        if b.is_empty() { return sub(st, n); }
        return p(b).map(|b| sub(st, if b > 0 { b } else { n + b + 1 })).unwrap_or(s.into());
    }
    match p(spec) { Some(a) if a > 0 => sub(a - 1, a), Some(a) => sub(n + a, n + a + 1), None => s.into() }
}

pub fn apply_mask(mask: &str, name: &str, ext: &str, path: &str, counter: &str, mtime: Option<i64>) -> String {
    let lt: chrono::DateTime<chrono::Local> = chrono::DateTime::from_timestamp(mtime.unwrap_or(0), 0).unwrap_or_default().into();
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\[([NEPCYMDhmsdtULFn])([^\]]*)\]").unwrap());
    let mut out: Vec<(String, Option<char>)> = Vec::new();
    let mut case = None; let mut pos = 0;
    for m in re.captures_iter(mask) {
        let whole = m.get(0).unwrap();
        out.push((mask[pos..whole.start()].to_string(), case));
        pos = whole.end();
        let t = m[1].chars().next().unwrap(); let arg = &m[2];
        let v = match t {
            'N' => slice(name, arg), 'E' => slice(ext, arg), 'P' => util::basename(&util::parent_dir(path)), 'C' => counter.into(),
            'Y' => lt.format("%Y").to_string(), 'M' => lt.format("%m").to_string(), 'D' => lt.format("%d").to_string(), 'h' => lt.format("%H").to_string(),
            'm' => lt.format("%M").to_string(), 's' => lt.format("%S").to_string(), 'd' => lt.format("%Y%m%d").to_string(), 't' => lt.format("%H%M%S").to_string(),
            'U' | 'L' | 'F' => { case = Some(t); continue; } _ => { case = None; continue; }
        };
        out.push((v, case));
    }
    out.push((mask[pos..].to_string(), case));
    out.into_iter().map(|(s, c)| match c { Some('U') => s.to_uppercase(), Some('L') => s.to_lowercase(),
        Some('F') => { let mut ch = s.chars(); ch.next().map(|f| f.to_uppercase().collect::<String>() + &ch.as_str().to_lowercase()).unwrap_or_default() } _ => s }).collect()
}

/// A plain name, not a path and nothing that Windows refuses.
fn valid_file_name(n: &str) -> bool {
    if n.is_empty() || n == "." || n == ".." || n.contains(['/', '\0']) { return false; }
    !cfg!(windows) || !(n.contains(['\\', ':', '*', '?', '"', '<', '>', '|']) || n.ends_with([' ', '.']))
}

pub struct MultiRename { id: u64, files: Vec<String>, name_mask: String, ext_mask: String, search: String, replace: String, regex: bool, case: bool, first_only: bool, incl_ext: bool,
    start: String, step: String, digits: usize, case_mode: usize, st: TableState, undo: Vec<(String, String)>, msg: String,
    /// New names for the settings (as text) they were computed with.
    #[allow(clippy::type_complexity)]
    names: Option<(String, std::rc::Rc<Vec<Result<String, String>>>)> }

impl MultiRename {
    fn new(id: u64, files: Vec<String>) -> Self {
        MultiRename { id, files, name_mask: "[N]".into(), ext_mask: "[E]".into(), search: String::new(), replace: String::new(), regex: false, case: false, first_only: false, incl_ext: false,
            start: "1".into(), step: "1".into(), digits: 0, case_mode: 0, st: TableState::default(), undo: vec![], msg: String::new(), names: None }
    }
    fn new_names(&self) -> Vec<Result<String, String>> {
        let start: i64 = self.start.trim().parse().unwrap_or(1); let step: i64 = self.step.trim().parse().unwrap_or(1);
        let re = if self.search.is_empty() { None } else {
            let pat = if self.regex { self.search.clone() } else { regex::escape(&self.search) };
            match regex::RegexBuilder::new(&pat).case_insensitive(!self.case).build() { Ok(r) => Some(r), Err(e) => return self.files.iter().map(|_| Err(e.to_string())).collect() }
        };
        self.files.iter().enumerate().map(|(i, p)| {
            let is_dir = std::path::Path::new(p).is_dir();
            let full = util::basename(p);
            let (n, e) = util::split_ext(&full, is_dir);
            let mt = std::fs::metadata(p).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
            let c = start + step * i as i64;
            let cs = format!("{:0w$}", c, w = self.digits);
            let mut name = apply_mask(&self.name_mask, n, e, p, &cs, mt);
            let mut ext = apply_mask(&self.ext_mask, n, e, p, &cs, mt);
            if let Some(re) = &re {
                let rep = if self.regex { self.replace.clone() } else { self.replace.replace('$', "$$") };
                let apply = |s: &str| if self.first_only { re.replace(s, rep.as_str()).into_owned() } else { re.replace_all(s, rep.as_str()).into_owned() };
                if self.incl_ext { let whole = if ext.is_empty() { name.clone() } else { format!("{name}.{ext}") }; let r = apply(&whole); let (a, b) = util::split_ext(&r, false); name = a.into(); ext = b.into(); }
                else { name = apply(&name); }
            }
            let mut out = if ext.is_empty() { name } else { format!("{name}.{ext}") };
            out = match self.case_mode { 1 => out.to_lowercase(), 2 => out.to_uppercase(), 3 => { let mut ch = out.chars(); ch.next().map(|f| f.to_uppercase().collect::<String>() + &ch.as_str().to_lowercase()).unwrap_or_default() }
                4 => out.split(' ').map(|w| { let mut ch = w.chars(); ch.next().map(|f| f.to_uppercase().collect::<String>() + &ch.as_str().to_lowercase()).unwrap_or_default() }).collect::<Vec<_>>().join(" "), _ => out };
            if !valid_file_name(&out) { Err(tr("invalid name")) } else { Ok(out) }
        }).collect()
    }
    fn draw(&mut self, ui: &mut Ui, actions: &mut Vec<WinAction>) -> bool {
        let rh = ui.row_height();
        ui.rect = ui.rect.shrink(8.0);
        let top = ui.take_top(rh * 5.0 + 50.0);
        let cols = top.split_h(&[Len::Fill(1.0), Len::Fill(1.0), Len::Fill(1.0)], 10.0);
        // masks
        let g = ui.group_box(cols[0], &tr("Rename mask: file name"));
        let mut c = ui.child(g);
        let r = c.take_top(rh + 6.0); c.text_edit(Id::new(("mr-n", self.id)), r, &mut self.name_mask);
        let r = c.take_top(rh + 6.0); let bb = r.split_h(&[Len::Fill(1.0); 5], 3.0);
        for (i, (t, ins)) in [("[N]", "[N]"), ("[N#-#]", "[N1-8]"), ("[C]", "[C]"), ("[Y M D]", "[Y]-[M]-[D]"), ("[P]", "[P]")].iter().enumerate() { if c.button(bb[i], t).clicked { self.name_mask.push_str(ins); } }
        c.take_top(4.0);
        let r = c.take_top(rh); c.label(r, &tr("Extension"));
        let r = c.take_top(rh + 6.0); c.text_edit(Id::new(("mr-e", self.id)), r, &mut self.ext_mask);
        drop(c);
        let g = ui.group_box(cols[1], &tr("Find && replace").replace("&&", "&"));
        let mut c = ui.child(g);
        let r = crate::dialogs::row(&mut c, &tr("Search for:"), 100.0); c.text_edit(Id::new(("mr-s", self.id)), r, &mut self.search);
        let r = crate::dialogs::row(&mut c, &tr("Replace with:"), 100.0); c.text_edit(Id::new(("mr-r", self.id)), r, &mut self.replace);
        let r = c.take_top(rh + 2.0); let h = r.split_h(&[Len::Fill(1.0), Len::Fill(1.0)], 4.0);
        c.checkbox(h[0], &mut self.regex, &tr("RegEx")); c.checkbox(h[1], &mut self.case, &tr("Case"));
        let r = c.take_top(rh + 2.0); let h = r.split_h(&[Len::Fill(1.0), Len::Fill(1.0)], 4.0);
        c.checkbox(h[0], &mut self.first_only, &tr("First match only")); c.checkbox(h[1], &mut self.incl_ext, &tr("incl. extension"));
        drop(c);
        let g = ui.group_box(cols[2], &tr("Counter / case"));
        let mut c = ui.child(g);
        let r = crate::dialogs::row(&mut c, &tr("Start at:"), 100.0); c.text_edit(Id::new(("mr-c0", self.id)), Rect::new(r.x, r.y, 80.0, r.h), &mut self.start);
        let r = crate::dialogs::row(&mut c, &tr("Step by:"), 100.0); c.text_edit(Id::new(("mr-c1", self.id)), Rect::new(r.x, r.y, 80.0, r.h), &mut self.step);
        let r = crate::dialogs::row(&mut c, &tr("Digits:"), 100.0); let d: Vec<String> = (0..=8).map(|i| i.to_string()).collect(); c.combo(Id::new(("mr-c2", self.id)), Rect::new(r.x, r.y, 80.0, r.h), &mut self.digits, &d);
        let r = crate::dialogs::row(&mut c, &tr("Case:"), 100.0);
        let cm: Vec<String> = ["unchanged", "lowercase", "UPPERCASE", "First letter upper", "Every Word Upper"].iter().map(|s| tr(s)).collect();
        c.combo(Id::new(("mr-c3", self.id)), r, &mut self.case_mode, &cm);
        drop(c);
        ui.take_top(6.0);
        let bot = ui.take_bottom(rh + 12.0);
        // computed again only when a setting changes (every file is asked for its date)
        let key = format!("{:?}", (&self.name_mask, &self.ext_mask, &self.search, &self.replace, self.regex, self.case, self.first_only, self.incl_ext, &self.start, &self.step, self.digits, self.case_mode));
        let names = match &self.names { Some((k, n)) if *k == key => n.clone(), _ => { let n = std::rc::Rc::new(self.new_names()); self.names = Some((key, n.clone())); n } };
        let mut tcols = [Column::new(tr("Old name"), 380.0), Column::new(tr("New name"), 380.0)];
        let opts = TableOpts { header: true, row_height: rh, focused: true, show_cursor: true, alt_rows: true, grid: false, sort: None, keyboard: true };
        let (files, nn) = (&self.files, &names);
        let resp = ui.table(Id::new(("mr-t", self.id)), ui.rect, &mut tcols, files.len(), &mut self.st, &opts, &mut |ui, r, c, cr, sel| {
            let t = ui.theme().clone();
            let (s, col) = if c == 0 { (util::basename(&files[r]), if sel { t.selection_text } else { t.text }) } else { match &nn[r] { Ok(n) => (n.clone(), if sel { t.selection_text } else if *n != util::basename(&files[r]) { Color::rgb(30, 130, 60) } else { t.text }), Err(e) => (e.clone(), Color::rgb(210, 50, 50)) } };
            ui.text_in(cr.shrink2(4.0, 0.0), &s, FontId::Sans, ui.font_size(), col, 0.0);
        });
        if let Some(r) = resp.clicked { self.st.cursor = r; }
        let b = bot.split_h(&[Len::Px(140.0), Len::Px(140.0), Len::Fill(1.0), Len::Px(120.0)], 8.0);
        if ui.button_default(b[0], &tr("Start!")).clicked {
            let mut errs = Vec::new(); let mut undo = Vec::new();
            // phase 1: decide which renames are safe. A target may only exist if it is one of the files being
            // renamed away (swaps, rotations) or the file itself (case change); two files may not get the same name.
            let mut jobs: Vec<(usize, String)> = Vec::new();
            let mut taken: std::collections::HashSet<String> = Default::default();
            let fold = |s: &str| if cfg!(any(windows, target_os = "macos")) { s.to_lowercase() } else { s.to_string() };
            let moving: Vec<&String> = self.files.iter().zip(names.iter()).filter(|(p, n)| n.as_ref().is_ok_and(|n| *n != util::basename(p))).map(|(p, _)| p).collect();
            let leaving: std::collections::HashSet<String> = moving.iter().map(|m| fold(m)).collect();
            for (i, (p, n)) in self.files.iter().zip(names.iter()).enumerate() {
                let Ok(n) = n else { continue };
                if *n == util::basename(p) { continue; }
                let dst = util::join(&util::parent_dir(p), n);
                if taken.contains(&fold(&dst)) { errs.push(trf!("%s exists. Overwrite?", n)); continue; }
                if std::fs::symlink_metadata(&dst).is_ok() && !util::same_file(&dst, p) && !leaving.contains(&fold(&dst)) && !moving.iter().any(|m| util::same_file(m, &dst)) { errs.push(trf!("%s exists. Overwrite?", n)); continue; }
                taken.insert(fold(&dst)); jobs.push((i, dst));
            }
            // phase 2: move every file to a temporary name, phase 3: to its final name
            let mut tmp: Vec<(usize, String, String)> = Vec::new();
            for (k, (i, dst)) in jobs.into_iter().enumerate() {
                let p = self.files[i].clone();
                let t = util::join(&util::parent_dir(&p), &format!(".pc-rename-{}-{k}", std::process::id()));
                match std::fs::rename(&p, &t) { Ok(()) => tmp.push((i, t, dst)), Err(e) => errs.push(format!("{}: {e}", util::basename(&p))) }
            }
            for (i, t, dst) in tmp {
                let p = self.files[i].clone();
                let ok = !std::path::Path::new(&dst).exists() || util::same_file(&dst, &t);
                match if ok { std::fs::rename(&t, &dst) } else { Err(std::io::Error::other("exists")) } {
                    Ok(()) => { undo.push((dst.clone(), p)); self.files[i] = dst; }
                    Err(e) => { let _ = std::fs::rename(&t, &p); errs.push(format!("{}: {e}", util::basename(&dst))); }
                }
            }
            self.undo = undo; self.names = None;
            self.msg = if errs.is_empty() { trf!("%d file(s) renamed.", self.undo.len()) } else { errs.join("; ") };
            actions.push(WinAction::Refresh);
        }
        if ui.button(b[1], &tr("Undo")).clicked && !self.undo.is_empty() {
            // two phases as well, so undoing a swap never renames onto a file that is still there
            let mut tmp = Vec::new();
            for (k, (from, to)) in self.undo.drain(..).enumerate() {
                let t = util::join(&util::parent_dir(&from), &format!(".pc-undo-{}-{k}", std::process::id()));
                if std::fs::rename(&from, &t).is_ok() { tmp.push((from, t, to)); }
            }
            for (from, t, to) in tmp {
                let back = if std::fs::symlink_metadata(&to).is_ok() { &from } else { &to };
                if std::fs::rename(&t, back).is_ok() && let Some(f) = self.files.iter_mut().find(|f| **f == from) { *f = back.clone(); }
            }
            self.names = None; self.msg = tr("Undone."); actions.push(WinAction::Refresh);
        }
        ui.label(b[2], &self.msg);
        if ui.button(b[3], &tr("Close")).clicked { return false; }
        !close_key(ui)
    }
}

// ---------------------------------------------------------------- compare files

pub struct Compare { id: u64, a: String, b: String, rows: Vec<CompareRow>, st: TableState, ndiff: usize, binary: bool, loading: Option<mpsc::Receiver<Compared>>, loaded: bool }

type CompareRow = (Option<usize>, String, Option<usize>, String, u8);
/// Rows, number of differences, whether the files are binary.
type Compared = (Vec<CompareRow>, usize, bool);

pub fn compare_files(a: &str, b: &str) -> Compared {
    let binary = !util::is_text_file(a) || !util::is_text_file(b);
    let get = |p: &str| if binary { let mut d = Vec::new(); use std::io::Read; let _ = std::fs::File::open(p).and_then(|f| f.take(4 << 20).read_to_end(&mut d)); hexdump(&d) } else { read_text(p, 32 << 20).0 };
    let (ta, tb) = (get(a), get(b));
    // after this time the rest is compared less exactly
    let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_secs(3)).diff_lines(&ta, &tb);
    let (mut rows, mut ndiff): (Vec<CompareRow>, usize) = (Vec::new(), 0);
    let mut prev_eq = true;
    // deleted lines of this difference that have no new line beside them yet
    let mut open = 0;
    for op in diff.ops() {
        for ch in diff.iter_changes(op) {
            let line = ch.value().trim_end_matches('\n').to_string();
            if ch.tag() == similar::ChangeTag::Equal { rows.push((ch.old_index(), line.clone(), ch.new_index(), line, 0)); prev_eq = true; continue; }
            if prev_eq { ndiff += 1; open = rows.len(); }
            prev_eq = false;
            if ch.tag() == similar::ChangeTag::Delete { rows.push((ch.old_index(), line, None, String::new(), 1)); continue; }
            while open < rows.len() && rows[open].4 != 1 { open += 1; }
            match rows.get_mut(open) {
                Some(r) => { r.2 = ch.new_index(); r.3 = line; r.4 = 3; }
                None => rows.push((None, String::new(), ch.new_index(), line, 2)),
            }
        }
    }
    (rows, ndiff, binary)
}

impl Compare {
    fn new(id: u64, a: &str, b: &str) -> Self { Compare { id, a: a.into(), b: b.into(), rows: vec![], st: TableState::default(), ndiff: 0, binary: false, loading: None, loaded: false } }
    /// Compares in the background: with large or very different files that takes a while.
    fn load(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (a, b) = (self.a.clone(), self.b.clone());
        std::thread::spawn(move || { let _ = tx.send(compare_files(&a, &b)); });
        self.loading = Some(rx); self.loaded = true;
    }
    fn draw(&mut self, ui: &mut Ui) -> bool {
        if !self.loaded { self.load(); }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok((rows, n, bin)) => { self.rows = rows; self.ndiff = n; self.binary = bin; self.loading = None; }
                Err(mpsc::TryRecvError::Disconnected) => self.loading = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let rh = ui.row_height();
        let bar = ui.take_top(rh + 10.0).shrink2(6.0, 4.0);
        let c = bar.split_h(&[Len::Px(150.0), Len::Px(150.0), Len::Px(110.0), Len::Fill(1.0)], 6.0);
        let mut jump: i32 = 0;
        if ui.button(c[0], &tr("Previous difference")).clicked { jump = -1; }
        if ui.button(c[1], &tr("Next difference")).clicked { jump = 1; }
        if ui.button(c[2], &tr("Reload")).clicked { self.load(); }
        if self.loading.is_some() { ui.label(c[3], &tr("Comparing…")); ui.repaint_after(std::time::Duration::from_millis(30)); }
        else { ui.label(c[3], &format!("{}   {}", trf!("%d difference(s)", self.ndiff), if self.binary { "(hex)" } else { "" })); }
        if ui.key(Key::F(8), Mods::NONE) || ui.key(Key::Char('n'), Mods::NONE) { jump = 1; }
        if ui.key(Key::F(7), Mods::NONE) || ui.key(Key::Char('p'), Mods::NONE) { jump = -1; }
        if jump != 0 && !self.rows.is_empty() {
            let mut i = self.st.cursor as i64;
            let n = self.rows.len() as i64;
            // skip the current block first
            while i >= 0 && i < n && self.rows[i as usize].4 != 0 { i += jump as i64; }
            while i >= 0 && i < n && self.rows[i as usize].4 == 0 { i += jump as i64; }
            if jump < 0 { while i > 0 && self.rows[(i - 1) as usize].4 != 0 { i -= 1; } }
            if i >= 0 && i < n { self.st.cursor = i as usize; self.st.ensure_visible(((ui.rect.h / rh) as usize).saturating_sub(4).max(1)); }
        }
        let w = (ui.rect.w - 20.0) / 2.0;
        let mut cols = [Column::new(util::basename(&self.a), 50.0), Column::new("", w - 50.0), Column::new(util::basename(&self.b), 50.0), Column::new("", w - 50.0)];
        let opts = TableOpts { header: true, row_height: rh, focused: true, show_cursor: true, alt_rows: false, grid: true, sort: None, keyboard: true };
        let rows = &self.rows;
        let dark = ui.theme().dark_mode;
        let resp = ui.table(Id::new(("cmp", self.id)), ui.rect, &mut cols, rows.len(), &mut self.st, &opts, &mut |ui, r, c, cr, sel| {
            let (ia, ta, ib, tb, k) = &rows[r];
            let bg = match (k, c < 2) { (1, true) | (3, true) => Some(if dark { Color::rgb(90, 40, 40) } else { Color::rgb(255, 220, 220) }), (2, false) | (3, false) => Some(if dark { Color::rgb(35, 80, 45) } else { Color::rgb(215, 245, 215) }), (1, false) | (2, true) => Some(if dark { Color::rgb(50, 50, 50) } else { Color::rgb(238, 238, 238) }), _ => None };
            if let Some(b) = bg && !sel { ui.fill(cr, b); }
            let t = ui.theme().clone();
            let fg = if sel { t.selection_text } else { t.text };
            let s = match c { 0 => ia.map(|i| (i + 1).to_string()).unwrap_or_default(), 1 => ta.replace('\t', "    "), 2 => ib.map(|i| (i + 1).to_string()).unwrap_or_default(), _ => tb.replace('\t', "    ") };
            ui.text_in(cr.shrink2(4.0, 0.0), &s, FontId::Mono, ui.font_size() - 1.0, if c % 2 == 0 { fg.with_alpha(150) } else { fg }, if c % 2 == 0 { 1.0 } else { 0.0 });
        });
        if let Some(r) = resp.clicked { self.st.cursor = r; }
        !close_key(ui)
    }
}

// ---------------------------------------------------------------- synchronize folders

#[derive(Clone)]
struct SyncRow { rel: String, l: Option<(u64, i64)>, r: Option<(u64, i64)>, kind: usize, action: i8 } // -1 ←, 0 nothing, 1 →

/// Kinds of differences, for the filter; `SyncRow::kind` is the place in this list.
const KINDS: [&str; 6] = ["Left newer", "Right newer", "Only left", "Only right", "Same date, different", "Equal"];
const EQUAL: usize = 5;

pub struct Sync { id: u64, left: String, right: String, subdirs: bool, content: bool, rows: Vec<SyncRow>, st: TableState, show: [bool; KINDS.len()], msg: String,
    /// The rows are the result of a comparison; `again`: the settings were changed after it.
    compared: bool, again: bool,
    /// A comparison or synchronization is running.
    busy: Option<mpsc::Receiver<SyncDone>> }

/// Result of the background work: new rows and, after copying, the number of copied files and the errors.
struct SyncDone { left: String, right: String, rows: Vec<SyncRow>, copied: Option<(usize, Vec<String>)> }

fn scan(base: &str, sub: bool) -> std::collections::BTreeMap<String, (u64, i64)> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(util::join(base, &rel)) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            // never descend through symlinked directories (loops, escaping the tree)
            if e.file_type().is_ok_and(|t| t.is_symlink()) && std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()) { continue; }
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() { if sub { stack.push(r); } continue; }
            let mt = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            out.insert(r, (m.len(), mt));
        }
    }
    out
}

impl Sync {
    fn new(id: u64, a: &str, b: &str) -> Self { Sync { id, left: a.into(), right: b.into(), subdirs: config::b("sync_subfolders"), content: false, rows: vec![], st: TableState::default(), show: std::array::from_fn(|k| k != EQUAL), msg: String::new(), compared: false, again: false, busy: None } }
    fn compare(left: &str, right: &str, subdirs: bool, content: bool) -> Vec<SyncRow> {
        let (l, r) = std::thread::scope(|s| { let l = s.spawn(|| scan(left, subdirs)); let r = scan(right, subdirs); (l.join().unwrap_or_default(), r) });
        let mut keys: Vec<&String> = l.keys().chain(r.keys()).collect(); keys.sort(); keys.dedup();
        keys.into_iter().map(|k| {
            let (a, b) = (l.get(k).copied(), r.get(k).copied());
            let (kind, action) = match (a, b) {
                (Some(_), None) => (2, 1), (None, Some(_)) => (3, -1),
                (Some(x), Some(y)) => {
                    let same = if content && x.0 == y.0 { files_equal(&util::join(left, k), &util::join(right, k)) } else { x.0 == y.0 && (x.1 - y.1).abs() <= 2 };
                    // differing files with (nearly) the same time: the newer one cannot be told, prefer the larger
                    if same { (EQUAL, 0) } else if x.1 > y.1 + 2 { (0, 1) } else if y.1 > x.1 + 2 { (1, -1) } else if x.0 >= y.0 { (4, 1) } else { (4, -1) }
                }
                _ => (EQUAL, 0),
            };
            SyncRow { rel: k.clone(), l: a, r: b, kind, action }
        }).collect()
    }
    /// Compare on a thread; with `copy` the files are copied first, only those the filter shows.
    fn start(&mut self, copy: bool, ui: &mut Ui) {
        // a typing mistake would otherwise look like an empty folder and everything would be copied there
        let mut bad = None;
        for p in [&mut self.left, &mut self.right] {
            *p = util::expand_user(p.trim());
            if !util::is_abs(p) || !std::path::Path::new(p.as_str()).is_dir() { bad = Some(p.clone()); break; }
        }
        if let Some(p) = bad { self.msg = format!("{} {p}", tr("Cannot read folder:")); self.forget(); return; }
        let (tx, rx) = mpsc::channel();
        let (left, right, subdirs, content) = (self.left.clone(), self.right.clone(), self.subdirs, self.content);
        let mut rows = if copy { std::mem::take(&mut self.rows) } else { Vec::new() };
        rows.retain(|r| self.show[r.kind]);
        std::thread::spawn(move || {
            let (mut n, mut errs) = (0, Vec::new());
            for r in &rows {
                let (src, dst) = match r.action { 1 => (util::join(&left, &r.rel), util::join(&right, &r.rel)), -1 => (util::join(&right, &r.rel), util::join(&left, &r.rel)), _ => continue };
                match crate::fileops::copy_one(&src, &dst) { Ok(()) => n += 1, Err(e) => errs.push(format!("{}: {e}", r.rel)) }
            }
            let rows = Self::compare(&left, &right, subdirs, content);
            let _ = tx.send(SyncDone { left, right, rows, copied: copy.then_some((n, errs)) });
        });
        self.busy = Some(rx);
        self.msg = tr("Searching…");
        ui.repaint();
    }
    /// The rows do not belong to the folders any more.
    fn forget(&mut self) { self.rows.clear(); self.compared = false; self.again = false; }
    fn draw(&mut self, ui: &mut Ui, actions: &mut Vec<WinAction>) -> bool {
        let rh = ui.row_height();
        ui.rect = ui.rect.shrink(8.0);
        let r = ui.take_top(rh + 6.0);
        let c = r.split_h(&[Len::Fill(1.0), Len::Px(30.0), Len::Fill(1.0)], 6.0);
        if let Some(rx) = &self.busy {
            match rx.try_recv() {
                Ok(d) => {
                    self.busy = None;
                    // other folders were typed in meanwhile: never copy by this list
                    self.compared = (&d.left, &d.right) == (&self.left, &self.right);
                    self.rows = if self.compared { d.rows } else { Vec::new() };
                    if d.copied.is_some() { actions.push(WinAction::Refresh); }
                    self.msg = match d.copied {
                        None => trf!("%d difference(s)", self.rows.iter().filter(|r| r.action != 0).count()),
                        Some((n, errs)) if errs.is_empty() => trf!("%d file(s) copied.", n),
                        Some((_, errs)) => errs.join("; "),
                    };
                }
                Err(mpsc::TryRecvError::Disconnected) => { self.busy = None; self.msg.clear(); }
                Err(_) => ui.repaint_after(Duration::from_millis(80)),
            }
        }
        let (old_l, old_r) = (self.left.clone(), self.right.clone());
        for (n, t) in [("sy-l", &self.left), ("sy-r", &self.right)] { crate::dialogs::path_keys(ui, Id::new((n, self.id)), t); }
        ui.text_edit(Id::new(("sy-l", self.id)), c[0], &mut self.left);
        if ui.button(c[1], "⇄").clicked && self.busy.is_none() { std::mem::swap(&mut self.left, &mut self.right); self.forget(); }
        ui.text_edit(Id::new(("sy-r", self.id)), c[2], &mut self.right);
        // the list belongs to other folders now: never copy by it
        if (&old_l, &old_r) != (&self.left, &self.right) { self.forget(); }
        ui.take_top(6.0);
        let r = ui.take_top(rh + 8.0);
        let (sub_t, con_t) = (tr("Include subfolders"), tr("By content"));
        let (sub_w, con_w) = (ui.checkbox_width(&sub_t) + 8.0, ui.checkbox_width(&con_t) + 8.0);
        let c = r.split_h(&[Len::Px(120.0), Len::Px(sub_w), Len::Px(con_w), Len::Fill(1.0), Len::Px(160.0)], 8.0);
        if ui.button_default(c[0], &tr("Compare")).clicked && self.busy.is_none() { self.start(false, ui); }
        let mut changed = false;
        if ui.checkbox(c[1], &mut self.subdirs, &sub_t) { config::set("sync_subfolders", self.subdirs); config::save(); changed = true; }
        changed |= ui.checkbox(c[2], &mut self.content, &con_t);
        // the list was made with the old settings: compare again
        if changed && (self.compared || self.busy.is_some()) { self.again = true; }
        if self.again && self.busy.is_none() { self.again = false; self.start(false, ui); }
        ui.label(c[3], &self.msg);
        let sync_clicked = ui.button(c[4], &tr("Synchronize")).clicked;
        ui.take_top(4.0);
        // filter by the kind of difference
        let mut r = ui.take_top(rh + 4.0);
        let show_t = tr("Show:");
        let (a, rest) = r.cut_left(ui.text_width(&show_t) + 12.0);
        ui.label(a, &show_t); r = rest;
        for (k, name) in KINDS.iter().enumerate() {
            let text = format!("{} ({})", tr(name), self.rows.iter().filter(|r| r.kind == k).count());
            let (a, rest) = r.cut_left(ui.checkbox_width(&text) + 12.0);
            ui.checkbox(a, &mut self.show[k], &text); r = rest;
        }
        ui.take_top(4.0);
        let vis: Vec<usize> = (0..self.rows.len()).filter(|i| self.show[self.rows[*i].kind]).collect();
        let w = ui.rect.w;
        let mut cols = [Column::new(tr("Name"), w * 0.34), Column::new(tr("Size"), 90.0).right(), Column::new(tr("Date"), 130.0), Column::new("", 40.0), Column::new(tr("Size"), 90.0).right(), Column::new(tr("Date"), 130.0)];
        let opts = TableOpts { header: true, row_height: rh, focused: true, show_cursor: true, alt_rows: true, grid: false, sort: None, keyboard: true };
        let typing = ui.has_focus(Id::new(("sy-l", self.id))) || ui.has_focus(Id::new(("sy-r", self.id)));
        let rows = &self.rows; let v = &vis;
        let mut arrows = None;
        let resp = ui.table(Id::new(("sy-t", self.id)), ui.rect, &mut cols, vis.len(), &mut self.st, &opts, &mut |ui, i, c, cr, sel| {
            let row = &rows[v[i]];
            if c == 3 { arrows = Some((cr.x, cr.right())); }
            let t = ui.theme().clone();
            let fg = if sel { t.selection_text } else { t.text };
            let s = match c {
                0 => row.rel.clone(), 1 => row.l.map(|x| util::format_size(x.0)).unwrap_or_default(), 2 => row.l.map(|x| util::format_time(Some(x.1))).unwrap_or_default(),
                3 => match row.action { 1 => "→".into(), -1 => "←".into(), _ => if row.kind == EQUAL { "=".into() } else if row.l.is_some() && row.r.is_some() { "≠".into() } else { String::new() } },
                4 => row.r.map(|x| util::format_size(x.0)).unwrap_or_default(), _ => row.r.map(|x| util::format_time(Some(x.1))).unwrap_or_default(),
            };
            let col = if c == 3 && !sel { match row.action { 1 => Color::rgb(30, 110, 210), -1 => Color::rgb(30, 150, 70), _ => fg } } else { fg };
            ui.text_in(cr.shrink2(4.0, 0.0), &s, if c == 3 { FontId::Bold } else { FontId::Sans }, ui.font_size(), col, if c == 1 || c == 4 { 1.0 } else if c == 3 { 0.5 } else { 0.0 });
        });
        if let Some(i) = resp.clicked { self.st.cursor = i; }
        let on_arrow = ui.mouse().zip(arrows).is_some_and(|(m, a)| m.0 >= a.0 && m.0 < a.1);
        // double click or Enter: what is different in the files
        if let Some(row) = resp.double_clicked.filter(|_| !on_arrow).or(resp.activated.filter(|_| !typing)).and_then(|i| vis.get(i)).map(|i| &self.rows[*i]) {
            let (a, b) = (util::join(&self.left, &row.rel), util::join(&self.right, &row.rel));
            actions.push(match (row.l, row.r) { (Some(_), Some(_)) => WinAction::Compare(a, b), (Some(_), None) => WinAction::View(a.clone(), vec![a]), _ => WinAction::View(b.clone(), vec![b]) });
        }
        // click on the arrow or Space: cycle the action → ← nothing
        let space = !typing && ui.key(Key::Space, Mods::NONE);
        if let Some(i) = resp.clicked.filter(|_| on_arrow).or(space.then_some(self.st.cursor)) {
            if let Some(&ri) = vis.get(i) { let r = &mut self.rows[ri]; r.action = match r.action { 1 if r.r.is_some() => -1, 1 => 0, -1 => 0, _ => if r.l.is_some() { 1 } else { -1 } }; }
        }
        if sync_clicked && self.busy.is_none() && self.rows.iter().any(|r| r.action != 0 && self.show[r.kind]) { self.start(true, ui); }
        !close_key(ui)
    }
}

fn files_equal(a: &str, b: &str) -> bool {
    use std::io::Read;
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        // fill the whole buffer (read may return short counts); a read error never counts as "equal"
        let fill = |f: &mut std::fs::File, b: &mut [u8]| -> Option<usize> { let mut n = 0; while n < b.len() { match f.read(&mut b[n..]) { Ok(0) => break, Ok(k) => n += k, Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}, Err(_) => return None } } Some(n) };
        let (Some(na), Some(nb)) = (fill(&mut fa, &mut ba), fill(&mut fb, &mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] { return false; }
        if na == 0 { return true; }
    }
}

// ---------------------------------------------------------------- quick view (Ctrl+Q)

pub fn quick_view(ui: &mut Ui, r: Rect, e: Option<&Entry>, fs: &Fs) {
    thread_local! { static QV: std::cell::RefCell<Option<((String, Option<i64>), TextBuffer)>> = const { std::cell::RefCell::new(None) }; }
    let t = ui.theme().clone();
    ui.fill(r, t.base);
    let Some(e) = e.filter(|e| !e.is_up() && fs.is_local()) else { ui.text_in(r, &tr("Quick view"), FontId::Sans, ui.font_size(), t.mid, 0.5); return };
    if e.is_dir {
        thread_local! { static COUNT: std::cell::RefCell<(String, Option<i64>, usize)> = const { std::cell::RefCell::new((String::new(), None, 0)) }; }
        let n = COUNT.with(|c| {
            let mut c = c.borrow_mut();
            if c.0 != e.path || c.1 != e.mtime { *c = (e.path.clone(), e.mtime, std::fs::read_dir(&e.path).map(|r| r.count()).unwrap_or(0)); }
            c.2
        });
        ui.text_in(r, &format!("{}\n{} {}", e.name, n, tr("objects")), FontId::Sans, ui.font_size(), t.text, 0.5);
        return;
    }
    if icons::is_image(&e.name) {
        // loaded in the background, so the cursor never waits for a large photo
        thread_local! { static LAST: std::cell::RefCell<Option<(Image, std::time::Instant)>> = const { std::cell::RefCell::new(None) }; }
        let show = |ui: &mut Ui, img: &Image| { let (w, h) = img.fit(r.w, r.h, 1.0); ui.image(r.centered(w, h), img); };
        match icons::preview(&e.path, e.mtime, ui) {
            Some(Some(img)) => { show(ui, &img); LAST.with(|l| *l.borrow_mut() = Some((img, std::time::Instant::now()))); return; }
            None => {
                // the picture before stays for a moment instead of flashing white; after that it would only be misleading
                LAST.with(|l| match &*l.borrow() { Some((img, t0)) if t0.elapsed().as_millis() < 120 => show(ui, img), _ => ui.text_in(r, "…", FontId::Sans, ui.font_size(), t.mid, 0.5) });
                return;
            }
            Some(None) => {} // not readable as a picture: shown as text below
        }
    }
    if crate::model::is_model(&e.name) {
        use crate::model::ModelView;
        type Shown = ((String, Option<i64>), ModelView);
        thread_local! { static MODEL: std::cell::RefCell<Option<Shown>> = const { std::cell::RefCell::new(None) }; }
        let shown = MODEL.with(|m| {
            let mut m = m.borrow_mut();
            if m.as_ref().is_none_or(|x| x.0.0 != e.path || x.0.1 != e.mtime) { *m = Some(((e.path.clone(), e.mtime), ModelView::new(Id::new("quickview-model"), &e.path))); }
            let v = &mut m.as_mut().unwrap().1;
            if v.failed().is_none() { v.draw(ui, r); }
            v.failed().is_none()
        });
        if shown { return; }
        // not readable as a model (.obj is also used by compilers): shown as text below
        ui.fill(r, t.base);
    }
    QV.with(|q| {
        let mut q = q.borrow_mut();
        if q.as_ref().is_none_or(|x| x.0.0 != e.path || x.0.1 != e.mtime) {
            let text = if lister::is_text(&e.path) { lister::read_start(&e.path, 1 << 20) } else { let mut d = Vec::new(); use std::io::Read; let _ = std::fs::File::open(&e.path).and_then(|f| f.take(64 << 10).read_to_end(&mut d)); hexdump(&d) };
            let mut b = TextBuffer::new(&text); b.read_only = true; b.wrap = true; b.line_numbers = false;
            *q = Some(((e.path.clone(), e.mtime), b));
        }
        let (_, buf) = q.as_mut().unwrap();
        ui.text_area(Id::new("quickview"), r, buf);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("pc-win-{}-{name}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn text_is_found_across_blocks() {
        let d = dir("find");
        let p = d.join("big.txt");
        let mut data = vec![b'x'; (8 << 20) - 3];
        data.extend_from_slice("Nädel".as_bytes()); data.extend_from_slice(&[b'y'; 5000]);
        std::fs::write(&p, &data).unwrap();
        let re = |s: &str| regex::bytes::RegexBuilder::new(s).case_insensitive(true).build().unwrap();
        let (stop, mut buf) = (AtomicBool::new(false), Vec::new());
        let p = p.to_string_lossy();
        assert!(file_matches(&p, &re("NÄDEL"), &mut buf, &stop));
        assert!(!file_matches(&p, &re("missing"), &mut buf, &stop));
        let _ = std::fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn editor_keeps_links_and_unreadable_files() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("editor");
        let (file, link) = (d.join("real.txt"), d.join("link.txt"));
        std::fs::write(&file, "one\r\ntwo").unwrap();
        std::os::unix::fs::symlink("real.txt", &link).unwrap();
        let mut e = Editor::new(1, &link.to_string_lossy());
        e.buf.insert("X");
        assert!(e.save());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Xone\r\ntwo");
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        // Windows-1252 has no "→": the file becomes UTF-8 instead of getting "&#8594;"
        std::fs::write(&file, b"caf\xe9").unwrap();
        let mut e = Editor::new(2, &file.to_string_lossy());
        e.buf.insert("→");
        assert!(e.save());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "→café");
        if unsafe { libc::getuid() } != 0 {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
            let mut e = Editor::new(3, &file.to_string_lossy());
            assert!(!e.msg.is_empty() && !e.save());
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "→café");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_moved_picture_stays_in_sight() {
        assert_eq!(crate::imageview::keep_visible(50.0, 400.0, 800.0), 50.0);
        for (size, window) in [(400.0, 800.0), (4000.0, 800.0), (10.0, 800.0), (400.0, 50.0)] {
            for pan in [-1e9, 1e9] {
                let left = (window - size) / 2.0 + crate::imageview::keep_visible(pan, size, window);
                assert!(left < window.max(1.0) && left + size > 0.0, "{size} {window} {pan}");
            }
        }
    }
    #[test]
    fn sync_finds_and_copies_differences() {
        let d = dir("sync");
        let p = |s: &str| d.join(s).to_string_lossy().into_owned();
        for (f, t) in [("l/a", "1"), ("l/s/b", "22"), ("r/a", "1"), ("r/c", "333")] { let f = p(f); std::fs::create_dir_all(util::parent_dir(&f)).unwrap(); std::fs::write(f, t).unwrap(); }
        let rows = Sync::compare(&p("l"), &p("r"), true, true);
        assert_eq!(rows.iter().map(|r| (r.rel.as_str(), KINDS[r.kind], r.action)).collect::<Vec<_>>(), [("a", "Equal", 0), ("c", "Only right", -1), ("s/b", "Only left", 1)]);
        assert_eq!(Sync::compare(&p("l"), &p("r"), false, true).len(), 2);
        crate::fileops::copy_one(&p("l/s/b"), &p("r/s/b")).unwrap();
        assert_eq!(std::fs::read_to_string(p("r/s/b")).unwrap(), "22");
        let _ = std::fs::remove_dir_all(d);
    }
}
