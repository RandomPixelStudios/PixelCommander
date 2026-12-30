//! Main window: menu, button bar, drive bars, two tabbed panels, command line, F-key bar.
use crate::{commands::{self, FKEYS}, config, dialogs::Dialog, fileops::Job, i18n::tr, icons,
    panel::{Mode, Panel, PanelEvent}, util, vfs::{Entry, Fs}, windows::Windows};
use pixelui::*;
use std::time::Duration;

pub struct Side { pub tabs: Vec<Panel>, pub active: usize, pub key: &'static str,
    /// The tab of the last frame, to notice that another one was opened.
    pub shown: Option<Id> }

impl Side {
    pub fn cur(&self) -> &Panel { &self.tabs[self.active] }
    pub fn cur_mut(&mut self) -> &mut Panel { &mut self.tabs[self.active] }
}

pub struct PixelApp {
    pub waker: Waker,
    pub sides: [Side; 2],
    pub active: usize,
    pub cmdline: String,
    pub cmd_focus: bool,
    pub dialogs: Vec<Dialog>,
    pub jobs: Vec<(Job, Box<dyn FnMut(&mut PixelApp, bool, &str)>)>,
    pub quick_view: bool,
    pub splitter: f32,
    pub win: Windows,
    pub clipboard_cut: Option<Vec<String>>,
    pub drag: Option<(usize, Vec<Entry>)>,
    /// The current drag was handed to other programs.
    pub ext_drag: bool,
    /// Tab under the pointer this frame (side, index): a drop target.
    pub tab_hover: Option<(usize, usize)>,
    pub next_tab_id: u64,
    pub drives: Vec<util::Drive>,
    pub drives_at: std::time::Instant,
    /// Look for drives in this frame.
    pub drives_now: bool,
    #[allow(clippy::type_complexity)]
    drives_rx: Option<std::sync::mpsc::Receiver<Vec<(String, String, &'static str)>>>,
    pub update_check: Option<std::sync::mpsc::Receiver<Result<(String, String), String>>>,
    pub update_manual: bool,
    pub theme_applied: String,
    /// Last saved tab layout, to save again as soon as it changes.
    pub saved_tabs: String,
    pub saved_at: std::time::Instant,
    /// Open the list of earlier commands in the next frame.
    pub cmd_history: bool,
    /// Size of the window when it is not maximized, and whether it is.
    pub win_size: (f32, f32), pub maximized: bool,
    pub menu: crate::menu::MenuBar,
    /// Place of the button bar and of its buttons (last frame).
    pub bar: (Rect, Vec<Rect>),
    /// Button the menu of the bar was opened on.
    pub bar_menu: Option<usize>,
    /// Files no program could be found for.
    pub open_failed: (std::sync::mpsc::Sender<String>, std::sync::mpsc::Receiver<String>),
    /// Entries the system has no properties window for: the own one is shown.
    pub no_properties: (std::sync::mpsc::Sender<Vec<Entry>>, std::sync::mpsc::Receiver<Vec<Entry>>),
    /// Messages of programs that could not be started, from other threads.
    pub errors: (std::sync::mpsc::Sender<String>, std::sync::mpsc::Receiver<String>),
}

pub const LIST_ID: Id = Id(0x5ce1_1157);
pub const CMD_ID: Id = Id(0xc0ff_ee11);

const READING: &str = "Reading folder…";

/// `PC_DEBUG` is set (looked up once, not in every frame).
fn debug() -> bool { static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *D.get_or_init(|| std::env::var_os("PC_DEBUG").is_some()) }

impl PixelApp {
    pub fn new(waker: Waker, args: &[String]) -> Self {
        let mut app = PixelApp { waker, sides: [Side { tabs: vec![], active: 0, key: "left", shown: None }, Side { tabs: vec![], active: 0, key: "right", shown: None }], active: 0,
            cmdline: String::new(), cmd_focus: false, dialogs: vec![], jobs: vec![], quick_view: false, splitter: 0.5, win: Windows::default(),
            clipboard_cut: None, drag: None, ext_drag: false, tab_hover: None, next_tab_id: 1, drives: util::drive_letters(), drives_at: std::time::Instant::now(), drives_now: false, drives_rx: None, update_check: None,
            update_manual: false, theme_applied: String::new(), saved_tabs: String::new(), saved_at: std::time::Instant::now(), cmd_history: false, win_size: (0.0, 0.0), maximized: false,
            menu: Default::default(), bar: Default::default(), bar_menu: None, open_failed: std::sync::mpsc::channel(), no_properties: std::sync::mpsc::channel(), errors: std::sync::mpsc::channel() };
        if let Some(s) = config::get("splitter").as_f64() && s > 0.05 && s < 0.95 { app.splitter = s as f32; }
        for s in 0..2 {
            let key = app.sides[s].key;
            let st = config::get(key);
            let mut tabs: Vec<serde_json::Value> = st.get("tabs").and_then(|t| t.as_array()).cloned().unwrap_or_default();
            let start = config::s(if s == 0 { "start_left" } else { "start_right" });
            let mut active = st.get("active").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let start = args.get(s).cloned().or((!start.is_empty()).then_some(start));
            if let Some(start) = start {
                // the locked tabs stay, the folder asked for is shown next to them, viewed and sorted as before
                let mut tab = tabs.get(active).map(|t| serde_json::json!({"mode": t["mode"], "sort": t["sort"]})).unwrap_or_else(|| serde_json::json!({}));
                tabs.retain(|t| t["locked"] == true);
                active = tabs.iter().position(|t| t["location"] == start.as_str()).unwrap_or_else(|| { tab["location"] = start.into(); tabs.push(tab); tabs.len() - 1 });
            }
            for t in &tabs {
                let mut loc = t.get("location").and_then(|v| v.as_str()).unwrap_or("").to_string();
                // looking for computers takes too long for the start
                if crate::net::parse(&loc).is_some_and(|p| p.share.is_empty()) { loc = util::home_str(); }
                let mut p = app.new_panel();
                let text = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                p.locked = t["locked"] == true;
                p.lock_nav = t["lock_nav"] == true;
                p.title = text("title");
                // kept even if the folder cannot be reached now (drive not mounted): it is there again next time
                if p.locked { p.lock_dir = Some(text("lock_dir")).filter(|d| !d.is_empty()).unwrap_or(loc.clone()); }
                // a folder that is gone (or a connection that fails) must not drop the tab with its lock
                if p.set_location(&loc, None, true, false).is_err() {
                    let mut up = loc.clone();
                    while !util::is_abs(&up) || !std::path::Path::new(&up).is_dir() { if util::is_root(&up) || !util::is_abs(&up) { up = util::home_str(); break; } up = util::parent_dir(&up); }
                    if p.set_location(&up, None, true, false).is_err() { continue; }
                }
                if let Some(m) = t.get("mode").and_then(|v| v.as_str()) { p.set_mode(Mode::from_name(m)); }
                if let Some(c) = t.get("sort").and_then(|v| v.as_array()) {
                    p.sort_col = c.first().and_then(|x| x.as_u64()).unwrap_or(0) as usize; p.sort_desc = c.get(1).and_then(|x| x.as_bool()).unwrap_or(false); p.apply();
                }
                app.sides[s].tabs.push(p);
            }
            if app.sides[s].tabs.is_empty() {
                let mut p = app.new_panel();
                let _ = p.set_location(&util::home_str(), None, true, false);
                app.sides[s].tabs.push(p);
            }
            app.sides[s].active = active.min(app.sides[s].tabs.len() - 1);
        }
        app.active = if config::s("active_panel") == "right" { 1 } else { 0 };
        app.saved_tabs = app.tabs_state().to_string();
        if config::b("check_updates_on_start") { app.start_update_check(false); }
        app
    }

    pub fn new_panel(&mut self) -> Panel { self.next_tab_id += 1; Panel::new(self.next_tab_id) }
    pub fn ap(&self) -> &Panel { self.sides[self.active].cur() }
    pub fn ap_mut(&mut self) -> &mut Panel { self.sides[self.active].cur_mut() }
    pub fn op(&self) -> &Panel { self.sides[1 - self.active].cur() }

    /// Tabs of both sides as stored in the configuration.
    pub fn tabs_state(&self) -> serde_json::Value {
        let side = |s: &Side| {
            let tabs: Vec<serde_json::Value> = s.tabs.iter().filter(|p| !matches!(p.fs, Fs::Results(_))).map(|p| serde_json::json!({
                "location": if p.locked && !p.lock_nav && !p.lock_dir.is_empty() { p.lock_dir.clone() } else { p.location() }, "title": p.title, "mode": p.mode.name(), "locked": p.locked, "lock_nav": p.lock_nav, "lock_dir": p.lock_dir, "sort": [p.sort_col, p.sort_desc] })).collect();
            // search results are not saved, the tabs behind them move up
            let active = s.tabs[..s.active].iter().filter(|p| !matches!(p.fs, Fs::Results(_))).count().min(tabs.len().saturating_sub(1));
            serde_json::json!({"tabs": tabs, "active": active})
        };
        serde_json::json!([side(&self.sides[0]), side(&self.sides[1])])
    }

    /// Save the tabs as soon as they change, so they survive a crash or a logout without a clean exit.
    fn autosave_tabs(&mut self) {
        if self.saved_at.elapsed() < Duration::from_secs(2) { return; }
        self.saved_at = std::time::Instant::now();
        let st = self.tabs_state().to_string();
        if st != self.saved_tabs { self.save_state(); }
    }

    pub fn save_state(&mut self) {
        let st = self.tabs_state();
        let text = st.to_string();
        // unchanged: another window may have saved its tabs meanwhile
        let changed = text != self.saved_tabs;
        self.saved_tabs = text;
        config::with_mut(|c| {
            if changed { for (i, s) in self.sides.iter().enumerate() { c.set(s.key, st[i].clone()); } }
            c.set("active_panel", if self.active == 0 { "left" } else { "right" });
            c.set("splitter", self.splitter as f64);
            if self.win_size.0 > 0.0 { c.set("window_size", serde_json::json!([self.win_size.0.round(), self.win_size.1.round()])); }
            c.set("maximized", self.maximized);
            let p = self.ap();
            c.set("columns", serde_json::Value::Array(p.columns.iter().map(|x| serde_json::json!(x.width)).collect()));
            c.save();
        });
    }

    pub fn message(&mut self, title: &str, text: &str) { self.dialogs.push(Dialog::message(title, text)); }
    pub fn error(&mut self, text: &str) { self.message(&tr("Error"), text); }

    pub fn refresh_all(&mut self) {
        for s in 0..2 { let a = self.sides[s].active; self.sides[s].tabs[a].refresh(); }
    }

    pub fn focus_list(&mut self, ui: &mut Ui) { ui.request_focus(LIST_ID); self.cmd_focus = false; }

    fn apply_theme(&mut self, ui: &mut Ui) {
        let key = format!("{}|{}|{}", config::s("theme"), config::i("font_size"), config::s("font_family"));
        if key == self.theme_applied { return; }
        self.theme_applied = key;
        let mut t = match config::s("theme").as_str() { "dark" => Theme::dark(), "light" => Theme::light(), _ => Theme::system() };
        let fs = config::i("font_size").min(60);
        if fs > 0 { t.font_size = fs as f32 + 3.0; t.row_height = (t.font_size * 2.0).round(); }
        icons::set_dark(t.dark_mode);
        ui.set_theme(t);
    }

    /// Look for new or removed drives every five seconds, on a thread: a dead network drive must not block the window.
    fn poll_drives(&mut self) {
        if let Some(rx) = &self.drives_rx {
            match rx.try_recv() {
                Ok(d) => { self.drives_rx = None; let d = util::letters_for(d); if d != self.drives { self.drives = d; } }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.drives_rx = None,
                Err(_) => {}
            }
        } else if std::mem::take(&mut self.drives_now) || self.drives_at.elapsed() > Duration::from_secs(5) {
            self.drives_at = std::time::Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            let w = self.waker.clone();
            std::thread::spawn(move || { let _ = tx.send(util::list_drives()); w.wake(); });
            self.drives_rx = Some(rx);
        }
    }

    // ------------------------------------------------------------ frame
    pub fn frame(&mut self, ui: &mut Ui) {
        if debug() { eprintln!("{:?} frame keys={} dialogs={}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 100000, ui.input().keys.len(), self.dialogs.len()); }
        self.apply_theme(ui);
        self.maximized = ui.is_maximized();
        if !self.maximized { let r = ui.window_rect(); self.win_size = (r.w, r.h); }
        // before poll_jobs: a job that ends there was still open for the user until now
        let was_open = !self.dialogs.is_empty() || !self.jobs.is_empty();
        self.poll_jobs(ui);
        self.poll_update(ui);
        while let Ok(p) = self.open_failed.1.try_recv() {
            self.dialogs.push(Dialog::confirm(&tr("Open"), &crate::trf!("No program is set up for this file type:\n%s\n\nChoose a program?", p), false, move |app, _| app.dialogs.push(Dialog::open_with(vec![p]))));
        }
        while let Ok(e) = self.no_properties.1.try_recv() { self.dialogs.push(Dialog::properties(e, true)); }
        while let Ok(m) = self.errors.1.try_recv() { self.error(&m); }
        for s in 0..2 { if self.sides[s].cur_mut().poll() { ui.repaint(); } }
        self.poll_drives();
        ui.repaint_after(Duration::from_millis(1000));

        let t = ui.theme().clone();
        ui.fill(ui.rect, t.window);
        let rh = ui.row_height();
        let menu_r = ui.take_top(rh + 6.0).shrink2(6.0, 2.0);
        // logo in front of the menus
        let (logo_r, menu_r) = menu_r.cut_left(34.0);
        if let Some(img) = icons::logo() { ui.image(Rect::new(logo_r.x + 4.0, logo_r.y + (logo_r.h - 24.0) / 2.0, 24.0, 24.0), &img); }
        self.draw_menu(ui, menu_r);
        if config::b("show_buttonbar") { let h = self.buttonbar_height(ui.rect.w); let r = ui.take_top(h); self.draw_buttonbar(ui, r); } else { self.bar = Default::default(); }
        if config::b("show_fkeys") { let r = ui.take_bottom(rh + 14.0); self.draw_fkeys(ui, r); }
        // also when it is switched off, as long as something is typed there
        if config::b("show_cmdline") || self.cmd_focus || self.cmd_history || !self.cmdline.is_empty() || ui.focused_id() == Some(CMD_ID) { let r = ui.take_bottom(rh + 10.0); self.draw_cmdline(ui, r); }
        self.tab_hover = None;
        let body = ui.rect.shrink2(8.0, 4.0);
        let mut ratio = self.splitter;
        let (l, r) = ui.splitter(Id::new("main-split"), body, &mut ratio, true, 10.0);
        if (ratio - self.splitter).abs() > 1e-4 { self.splitter = ratio; }
        self.draw_side(ui, 0, l);
        self.draw_side(ui, 1, r);
        // dropped from another program but the pointer was not over a panel (X11 reports no position during a drop)
        let dropped = ui.take_dropped();
        if !dropped.is_empty() { self.drop_files(ui, dropped.into_iter().map(|p| p.to_string_lossy().into_owned()).collect()); }

        let dialog_open = !self.dialogs.is_empty() || !self.jobs.is_empty();
        self.draw_dialogs(ui);
        // a dialog or progress window just closed: give the file list its focus back
        if (dialog_open || was_open) && self.dialogs.is_empty() && self.jobs.is_empty() && !self.cmd_focus { self.focus_list(ui); }
        self.draw_windows(ui);
        if !dialog_open { self.handle_keys(ui); }
        if ui.close_requested() { self.save_state(); }
        self.autosave_tabs();
    }

    // ------------------------------------------------------------ panels
    fn draw_side(&mut self, ui: &mut Ui, s: usize, r: Rect) {
        let rh = ui.row_height();
        let t = ui.theme().clone();
        let mut r = r;
        // drives, list of all drives, free space
        let (show_buttons, show_space) = (config::b("show_drivebuttons"), config::b("show_drivebar"));
        if show_buttons || show_space {
            let (br, rest) = r.cut_top(rh + 6.0); r = rest;
            let br = Rect::new(br.x, br.y + 1.0, br.w, br.h - 5.0);
            let cur = self.sides[s].cur().inner.clone();
            let drives = self.drives.clone();
            let here = drives.iter().filter(|d| cur == d.path || cur.starts_with(&format!("{}{}", d.path.trim_end_matches(['/', '\\']), util::sep()))).max_by_key(|d| d.path.len()).cloned();
            let mut free_r = br;
            if show_space {
                let (b, _) = br.cut_right(26.0);
                free_r.w -= 30.0;
                let resp = ui.tool_button(b, None, "", false, "");
                let (cx, cy) = b.center(); let c = t.muted;
                ui.line((cx - 4.0, cy - 2.0), (cx, cy + 2.0), c, 1.6); ui.line((cx, cy + 2.0), (cx + 4.0, cy - 2.0), c, 1.6);
                ui.tooltip(&resp, Id::new(("drv-all", s)), &tr(if s == 0 { "Drive list left" } else { "Drive list right" }));
                if resp.clicked { self.active = s; let id = Id::new(("drive-menu", s)); ui.open_popup(id, b.x, b.bottom()); }
                if matches!(self.sides[s].cur().fs, Fs::Local) && let Some((free, total)) = util::disk_free(&cur) && total > 0 {
                    let fs = ui.font_size() - 1.0;
                    let text = crate::trf!("%s of %s free", util::human_size(free), util::human_size(total));
                    let w = pixelui::text_width(FontId::Sans, fs, &text) + 4.0;
                    if w + 60.0 < free_r.w {
                        let (tx, rest) = free_r.cut_right(w); free_r = rest;
                        ui.text_in(tx, &text, FontId::Sans, fs, t.muted, 1.0);
                        if free_r.w > 220.0 {
                            let (bar, rest) = free_r.cut_right(70.0); free_r = rest;
                            let used = 1.0 - free as f32 / total as f32;
                            let bar = Rect::new(bar.x, bar.y + (bar.h - 5.0) / 2.0, 62.0, 5.0);
                            ui.fill_rounded(bar, t.mid, 2.5);
                            let c = if used > 0.92 { pixelui::Color::rgb(240, 82, 95) } else { t.highlight };
                            ui.fill_rounded(Rect::new(bar.x, bar.y, (bar.w * used).max(5.0), bar.h), c, 2.5);
                        }
                    }
                }
            }
            if show_buttons {
                // letter and name if there is room, otherwise the letters
                let short: Vec<String> = drives.iter().map(|d| if d.letter.is_empty() { String::new() } else { format!("{}:", d.letter.to_uppercase()) }).collect();
                let long: Vec<String> = drives.iter().zip(&short).map(|(d, l)| {
                    let name = elide(FontId::Sans, ui.font_size(), &d.label, 110.0);
                    if l.is_empty() || name == *l { name } else { format!("{l} {name}") }
                }).collect();
                let names_fit = long.iter().map(|l| ui.text_width(l) + 42.0).sum::<f32>() < free_r.w;
                let mut x = br.x;
                for (i, d) in drives.iter().enumerate() {
                    let label = if names_fit || d.letter.is_empty() { &long[i] } else { &short[i] };
                    let w = ui.text_width(label) + 40.0;
                    if x + w > free_r.right() { break; }
                    let img = icons::drive(d.icon, 32);
                    let resp = ui.tool_button(Rect::new(x, br.y, w, br.h), img.as_ref(), label, here.as_ref().is_some_and(|h| h.path == d.path), "");
                    ui.tooltip(&resp, Id::new(("drv", s, i)), &format!("{}  ({})", d.label, d.path));
                    if resp.clicked { self.active = s; self.go_drive(ui, s, &d.path); }
                    x += w + 2.0;
                }
            }
        }
        self.drive_menu(ui, s);
        // tabs
        let tabs_needed = self.sides[s].tabs.len() > 1 || config::b("show_tabs_always") || self.sides[s].tabs.iter().any(|p| !p.title.is_empty());
        if tabs_needed {
            let (tr_, rest) = r.cut_top(rh + 6.0); r = rest;
            let labels: Vec<String> = self.sides[s].tabs.iter().map(|p| p.tab_title()).collect();
            let resp = ui.tab_bar(Id::new(("tabs", s)), tr_, &labels, self.sides[s].active, true);
            if let Some(i) = resp.clicked { if debug() { eprintln!("tab clicked {i}"); } self.sides[s].active = i; self.active = s; }
            if let Some(i) = resp.double_clicked.or(resp.middle_clicked).or(resp.close_clicked) { self.close_tab(s, i, false); }
            if let Some(i) = resp.hovered { self.tab_hover = Some((s, i)); }
            if let Some((i, mx, _)) = resp.dropped_out {
                let to = if mx < ui.window_rect().w * self.splitter { 0 } else { 1 };
                if to != s { self.move_tab_to_side(s, i, to); }
            }
            if let Some((from, to)) = resp.moved {
                if debug() { eprintln!("tab moved {from} -> {to}"); }
                let side = &mut self.sides[s];
                let cur = side.active;
                let p = side.tabs.remove(from);
                side.tabs.insert(to, p);
                side.active = if cur == from { to } else if from < cur && to >= cur { cur - 1 } else if from > cur && to <= cur { cur + 1 } else { cur };
                self.active = s;
            }
            if resp.empty_double_clicked { self.active = s; self.run_cmd(ui, "cm_OpenNewTab"); }
            if let Some(i) = resp.right_clicked { self.sides[s].active = i; self.active = s; ui.open_popup_at_mouse(Id::new(("tab-menu", s))); }
            self.tab_menu(ui, s);
        }
        for p in self.sides[s].tabs.iter_mut() { p.drop_hint = self.drag.is_some() || ui.input().hovered_files; }
        let active = self.active == s;
        let list_focus = ui.focused_id() == Some(LIST_ID) || ui.focused_id().is_none();
        if active && ui.focused_id().is_none() { ui.request_focus(LIST_ID); }
        let qv = self.quick_view && !active;
        let evs = if qv {
            let e = self.ap().current().cloned();
            let fsr = self.ap().fs.clone();
            let mut draw = |ui: &mut Ui, r: Rect| crate::windows::quick_view(ui, r, e.as_ref(), &fsr);
            self.sides[s].cur_mut().draw(ui, r, active, list_focus, Some(&mut draw))
        } else { self.sides[s].cur_mut().draw(ui, r, active, list_focus, None) };
        if active { let _ = t; }
        // drop target for internal drag
        if let Some((from, _)) = &self.drag
            && *from != s && ui.mouse().is_some_and(|(x, y)| r.contains(x, y)) { ui.stroke_rounded(r.shrink(1.0), ui.theme().highlight, 2.0, 8.0); }
        for e in evs { self.panel_event(ui, s, e); }
        self.history_menu(ui, s);
        // dropped files from other programs
        if ui.mouse().is_some_and(|(x, y)| r.contains(x, y)) {
            let dropped = ui.take_dropped();
            if !dropped.is_empty() {
                self.active = s;
                let paths: Vec<String> = dropped.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
                match self.sides[s].cur().drop_folder(&paths) { Some(f) => { let mv = ui.mods().shift; self.drop_to(paths, f, mv) } None => self.drop_files(ui, paths) }
            }
        }
    }

    fn drive_menu(&mut self, ui: &mut Ui, s: usize) {
        let mut go = None;
        let drives = self.drives.clone();
        ui.popup_menu(Id::new(("drive-menu", s)), |m| {
            for d in &drives {
                let l = if d.letter.is_empty() { format!("   {}", d.label) } else { format!("[{}]  {}", d.letter, d.label) };
                if m.item(&l, &d.path) { go = Some(d.path.clone()); }
            }
            let conns = crate::remote::connections();
            if !conns.is_empty() { m.separator(); for c in conns { if m.item(&c.spec.base_url(), "") { go = Some(format!("{}/", c.spec.base_url())); } } }
        });
        if let Some(p) = go { self.go_drive(ui, s, &p); }
    }

    pub fn go_drive(&mut self, ui: &mut Ui, s: usize, path: &str) {
        if path == crate::net::ROOT { if let Err(e) = self.set_location_checked(s, path) { self.error(&e); } self.focus_list(ui); return; }
        // remember the last folder per drive and side
        thread_local! { static LAST: std::cell::RefCell<std::collections::HashMap<(usize, String), String>> = Default::default(); }
        let cur = self.sides[s].cur().local_dir().unwrap_or_default();
        let below = |d: &util::Drive| cur == d.path || cur.starts_with(&format!("{}{}", d.path.trim_end_matches(['/', '\\']), util::sep()));
        if let Some(d) = self.drives.iter().filter(|d| below(d)).max_by_key(|d| d.path.len()) { LAST.with(|l| l.borrow_mut().insert((s, d.path.clone()), cur.clone())); }
        // the other panel shows a folder of this drive: go there, and from there to the top of the drive
        let other = self.sides[1 - s].cur().local_dir().filter(|o| {
            let below = |d: &util::Drive| *o == d.path || o.starts_with(&format!("{}{}", d.path.trim_end_matches(['/', '\\']), util::sep()));
            self.drives.iter().filter(|d| below(d)).max_by_key(|d| d.path.len()).is_some_and(|d| d.path == path)
        });
        let target = match other {
            Some(o) if o == cur => path.to_string(),
            Some(o) => o,
            None => LAST.with(|l| l.borrow().get(&(s, path.to_string())).cloned()).filter(|p| std::path::Path::new(p).is_dir()).unwrap_or_else(|| path.to_string()),
        };
        if let Err(e) = self.set_location_checked(s, &target) { self.error(&e); }
        self.focus_list(ui);
    }

    fn tab_menu(&mut self, ui: &mut Ui, s: usize) {
        let mut act = None;
        let (locked, nav) = (self.sides[s].cur().locked, self.sides[s].cur().lock_nav);
        ui.popup_menu(Id::new(("tab-menu", s)), |m| {
            if m.item(&tr("New tab"), "Ctrl+T") { act = Some("cm_OpenNewTab"); }
            if m.item_ex(&tr("Lock / unlock tab"), "Ctrl+Shift+L", true, Some(locked && !nav)) { act = Some("cm_LockTab"); }
            if m.item_ex(&tr("Lock tab, folder changes allowed"), "", true, Some(locked && nav)) { act = Some("cm_LockTabNav"); }
            if m.item(&tr("Rename tab…"), "") { act = Some("cm_RenameTab"); }
            m.separator();
            if m.item(&tr("Close tab"), "Ctrl+W") { act = Some("cm_CloseCurrentTab"); }
            if m.item(&tr("Close all other tabs"), "Ctrl+Shift+W") { act = Some("cm_CloseAllTabs"); }
        });
        if let Some(a) = act { self.active = s; self.run_cmd(ui, a); }
    }

    pub fn close_tab(&mut self, s: usize, i: usize, force: bool) {
        let side = &mut self.sides[s];
        if side.tabs.len() <= 1 { return; }
        if side.tabs[i].locked && !force { self.message(&tr("Close tab"), &tr("This tab is locked.")); return; }
        side.tabs.remove(i);
        if side.active >= side.tabs.len() || side.active > i { side.active = side.active.saturating_sub(1).min(side.tabs.len() - 1); }
    }

    /// Move tab `i` of side `from` to the other side (a copy if it is the only tab there).
    pub fn move_tab_to_side(&mut self, from: usize, i: usize, to: usize) {
        if self.sides[from].tabs.len() > 1 {
            let p = self.sides[from].tabs.remove(i);
            let side = &mut self.sides[from];
            if side.active >= side.tabs.len() || side.active > i { side.active = side.active.saturating_sub(1).min(side.tabs.len() - 1); }
            let t = &mut self.sides[to];
            t.tabs.insert(t.active + 1, p);
            t.active += 1;
        } else {
            let loc = self.sides[from].tabs[i].location();
            if let Err(e) = self.add_tab(to, &loc, true) { self.error(&e); return; }
        }
        self.active = to;
    }

    pub fn add_tab(&mut self, s: usize, loc: &str, activate: bool) -> Result<(), String> {
        let mut p = self.new_panel();
        let cur = self.sides[s].cur();
        (p.mode, p.sort_col, p.sort_desc) = (cur.mode, cur.sort_col, cur.sort_desc);
        p.set_location(loc, None, true, false)?;
        let side = &mut self.sides[s];
        side.tabs.insert(side.active + 1, p);
        if activate { side.active += 1; }
        Ok(())
    }

    // ------------------------------------------------------------ panel events
    fn panel_event(&mut self, ui: &mut Ui, s: usize, e: PanelEvent) {
        match e {
            PanelEvent::Focus => { self.active = s; self.focus_list(ui); }
            PanelEvent::Open(row) => {
                // Enter runs what stands in the command line, only a double click opens the file then
                if !self.cmdline.trim().is_empty() && !ui.input().is_double() { self.run_cmdline(ui, false); return; }
                self.active = s; self.sides[s].cur_mut().select_row(row); self.open_current(ui); }
            PanelEvent::TreeEnter => if !self.cmdline.trim().is_empty() { self.run_cmdline(ui, false); },
            PanelEvent::Context(row) => {
                self.active = s;
                if let Some(r) = row { self.sides[s].cur_mut().select_row(r); }
                ui.open_popup_at_mouse(Id::new("ctx-menu"));
            }
            PanelEvent::DragStart => {
                let sel = self.sides[s].cur().selected(false);
                if !sel.is_empty() { self.drag = Some((s, sel)); self.ext_drag = false; }
            }
            PanelEvent::PathEntered(p) => {
                self.active = s;
                let p = p.trim().to_string();
                if let Err(e) = self.set_location_checked(s, &p) { self.error(&e); }
                self.focus_list(ui);
            }
            PanelEvent::HistoryMenu => { self.active = s; ui.open_popup_at_mouse(Id::new(("hist-menu", s))); }
            PanelEvent::HotlistMenu => { self.active = s; ui.open_popup_at_mouse(Id::new("hotlist-menu")); }
            PanelEvent::Rename(e, n) => self.rename_entry(ui, s, e, n),
            PanelEvent::GoUp => self.go_up(s),
            PanelEvent::GoRoot => self.go_root(s),
            PanelEvent::GoTo(p) => if let Err(e) = self.set_location_checked(s, &p) { self.error(&e); },
        }
    }

    fn history_menu(&mut self, ui: &mut Ui, s: usize) {
        let mut jump = None;
        let p = self.sides[s].cur();
        let (hist, pos) = (&p.history, p.hist_pos);
        ui.popup_menu(Id::new(("hist-menu", s)), |m| {
            for (i, h) in hist.iter().enumerate().rev() { if m.item_ex(h, "", true, Some(i == pos)) { jump = Some(i); } }
        });
        if let Some(i) = jump { self.hist_jump(s, i); }
    }

    /// A locked tab goes back to its folder when it is opened again.
    fn return_to_locked_folder(&mut self, ui: &mut Ui) {
        for s in 0..2 {
            let p = self.sides[s].cur();
            let (id, dir) = (p.id, p.lock_dir.clone());
            // without "folder changes allowed" it only shows another one while its own cannot be reached
            let back = p.locked && !dir.is_empty() && dir != p.location() && (p.lock_nav || std::path::Path::new(&dir).is_dir());
            let nav = p.lock_nav;
            let before = self.sides[s].shown.replace(id);
            if before.is_some_and(|b| b != id) && back {
                let r = if nav { self.set_location_checked(s, &dir) } else { self.sides[s].cur_mut().set_location(&dir, None, true, false) };
                if let Err(e) = r { self.error(&e); }
                ui.repaint();
            }
        }
    }
    /// Locked tabs open a new tab when the folder changes.
    pub fn set_location_checked(&mut self, s: usize, loc: &str) -> Result<(), String> { self.set_location_select(s, loc, None) }
    pub fn set_location_select(&mut self, s: usize, loc: &str, select: Option<&str>) -> Result<(), String> {
        if self.read_in_background(s, loc, select) { return Ok(()); }
        let p = self.sides[s].cur();
        if !p.locked || p.lock_nav || loc == p.location() { return self.sides[s].cur_mut().set_location(loc, select, true, false); }
        let cur = p.location();
        self.add_tab(s, &cur, true)?;
        let r = self.sides[s].cur_mut().set_location(loc, select, true, false);
        // no new tab for a folder that cannot be opened
        if r.is_err() { let side = &mut self.sides[s]; side.tabs.remove(side.active); side.active -= 1; }
        r
    }
    pub fn go_up(&mut self, s: usize) {
        if let Some((loc, sel)) = self.sides[s].cur().up_target() && let Err(e) = self.set_location_select(s, &loc, sel.as_deref()) { self.error(&e); }
    }
    pub fn go_root(&mut self, s: usize) {
        if let Some(loc) = self.sides[s].cur().root_target() && let Err(e) = self.set_location_checked(s, &loc) { self.error(&e); }
    }
    /// Folders on a server and large archives take long to read: that happens in the background with a progress window,
    /// the panel changes afterwards. False: can be opened right away.
    fn read_in_background(&mut self, s: usize, loc: &str, select: Option<&str>) -> bool {
        const TITLE: &str = READING;
        if let Some(p) = crate::net::parse(loc) {
            if crate::net::is_ready(&p) { return false; }
            self.read_network(s, p, select.map(String::from), None);
            return true;
        }
        let (spec, arc) = if crate::vfs::is_url(loc) { (crate::remote::parse_url(loc).ok(), None) } else { (None, crate::vfs::archive_in(loc)) };
        let arc = arc.filter(|a| std::fs::metadata(a).is_ok_and(|m| m.len() > 2_000_000) && !crate::archive::is_cached(a));
        let spec = spec.filter(|(sp, inner)| !crate::remote::is_ready(sp, inner));
        if spec.is_none() && arc.is_none() { return false; }
        // Enter pressed twice: one time is enough
        if self.jobs.iter().any(|j| j.0.title == tr(TITLE)) { return true; }
        let (loc, select) = (loc.to_string(), select.map(|x| x.to_string()));
        let open = move |app: &mut PixelApp| if let Err(e) = app.set_location_select(s, &loc, select.as_deref()) { app.error(&e); };
        if let Some((spec, inner)) = spec {
            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            let (out, conn, sp, dir) = (slot.clone(), crate::remote::take(&spec), spec.clone(), inner.clone());
            self.start_task(TITLE, 0, move |step| {
                step(&dir, 0)?;
                let mut c = match conn { Some(mut c) => if c.alive() { c } else { sp.connect()? }, None => sp.connect()? };
                let r = c.list(&dir);
                *out.lock().unwrap() = Some((c, r));
                Ok(String::new())
            }, move |app, _| {
                let Some((c, r)) = slot.lock().unwrap().take() else { return };
                match r {
                    Ok(v) => { crate::remote::give(&spec, c, &inner, v); open(app); }
                    Err(e) => { crate::remote::put_back(&spec, c); app.error(&format!("{}\n{inner}\n\n{e}", tr("Cannot read folder:"))); }
                }
            });
        } else if let Some(arc) = arc {
            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            let out = slot.clone();
            self.start_task(TITLE, 0, move |step| {
                step(&util::basename(&arc), 0)?;
                let mt = std::fs::metadata(&arc).ok().and_then(|m| m.modified().ok());
                *out.lock().unwrap() = Some((crate::archive::ArchiveFs::open(&arc)?, mt));
                Ok(String::new())
            }, move |app, _| if let Some((a, mt)) = slot.lock().unwrap().take() { crate::archive::put(a, mt); open(app); });
        }
        true
    }
    /// Ask the network for the computers, for the shares of a computer or for the folder of a share, then go there.
    fn read_network(&mut self, s: usize, p: crate::net::Place, select: Option<String>, login: Option<crate::net::Login>) {
        use crate::net::{self, NetError};
        if self.jobs.iter().any(|j| j.0.title == tr(READING)) { return; }
        let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (out, place, name) = (slot.clone(), p.clone(), p.name());
        self.start_task(READING, 0, move |step| {
            // a computer that does not answer takes long: "Cancel" does not wait for it
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || { let _ = tx.send(net::fetch(&place, login.as_ref())); });
            loop {
                step(&name, 0)?;
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(r) => { *out.lock().unwrap() = Some(r); return Ok(String::new()); }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
        }, move |app, _| {
            let Some(r) = slot.lock().unwrap().take() else { return };
            match r {
                Ok(found) => { net::give(&p, found); if let Err(e) = app.set_location_select(s, &p.location(), select.as_deref()) { app.error(&e); } }
                Err(NetError::Login) => {
                    let user = std::env::var("USER").unwrap_or_default();
                    app.dialogs.push(Dialog::login(&crate::trf!("Name and password for %s:", p.name()), &user, move |app, l| app.read_network(s, p, select, Some(l))));
                }
                Err(e) => { let m = net::error_text(&e); if !m.is_empty() { app.error(&format!("{}\n\n{m}", p.name())); } }
            }
        });
    }
    /// Go to an entry of the history of the active tab.
    pub fn hist_jump(&mut self, s: usize, i: usize) {
        let p = self.sides[s].cur();
        let r = if p.locked && !p.lock_nav { match p.history.get(i).cloned() { Some(l) => self.set_location_checked(s, &l), None => Ok(()) } } else { self.sides[s].cur_mut().hist_jump(i) };
        if let Err(e) = r { self.error(&e); }
    }
    /// Where a menu opened with the keyboard belongs: at the cursor in the list, or at the top of the list.
    pub fn menu_place(&self, s: usize, at_cursor: bool) -> (f32, f32) {
        let p = self.sides[s].cur();
        let r = p.list_rect;
        let row = if at_cursor && p.mode == Mode::Full { p.table.cursor.saturating_sub(p.table.scroll) + 2 } else { 1 };
        (r.x + 30.0, (r.y + row as f32 * 28.0).min(r.bottom()))
    }

    // ------------------------------------------------------------ command line
    fn draw_cmdline(&mut self, ui: &mut Ui, r: Rect) {
        let r = r.shrink2(8.0, 3.0);
        let path = self.ap().location_text();
        let prompt = format!("{} {}", elide(FontId::Sans, ui.font_size(), &path, r.w * 0.35), if cfg!(windows) { ">" } else { "$" });
        let (pr, er) = r.cut_left(ui.text_width(&prompt) + 10.0);
        let muted = ui.theme().muted;
        ui.text_in(pr, &prompt, FontId::Sans, ui.font_size(), muted, 0.4);
        let hist = config::strings("cmd_history");
        if self.cmd_focus { ui.request_focus(CMD_ID); let n = self.cmdline.chars().count(); ui.text_edit_select(CMD_ID, n, n); self.cmd_focus = false; }
        if std::mem::take(&mut self.cmd_history) && !hist.is_empty() { ui.request_focus(CMD_ID); ui.open_popup(CMD_ID.with("popup"), er.x, er.bottom()); }
        let resp = ui.combo_edit(CMD_ID, er, &mut self.cmdline, &hist);
        if resp.submitted { let shift = ui.mods().shift; self.run_cmdline(ui, shift); }
        if ui.has_focus(CMD_ID) {
            if ui.key(Key::Escape, Mods::NONE) { self.cmdline.clear(); self.focus_list(ui); }
            if ui.key(Key::Tab, Mods::NONE) { self.focus_list(ui); }
            if ui.key(Key::Up, Mods::NONE) || ui.key(Key::Down, Mods::NONE) { self.focus_list(ui); }
        }
    }

    pub fn run_cmdline(&mut self, ui: &mut Ui, in_terminal: bool) {
        let cmd = self.cmdline.trim().to_string();
        if cmd.is_empty() { return; }
        config::push_history("cmd_history", &cmd, 50);
        config::save();
        self.cmdline.clear();
        self.focus_list(ui);
        let cwd = self.ap().cwd();
        if let Some(folder) = crate::shell::cd_folder(&cmd) {
            let target = if folder.is_empty() { util::home_str() } else { folder };
            let a = self.active;
            if let Err(e) = self.set_location_checked(a, &target) { self.error(&e); }
            return;
        }
        if cmd.starts_with("cm_") && commands::label(&cmd).is_some() { self.run_cmd(ui, &cmd); return; }
        if in_terminal { util::open_terminal(&cwd, Some(&cmd), true); return; }
        if crate::net::parse(cmd.trim_matches('"')).is_some() { let a = self.active; if let Err(e) = self.set_location_checked(a, cmd.trim_matches('"')) { self.error(&e); } return; }
        // a folder name: go there
        let p = if util::is_abs(&util::expand_user(&cmd)) { util::expand_user(&cmd) } else { util::join(&cwd, &cmd) };
        if std::path::Path::new(&p).is_dir() { let a = self.active; if let Err(e) = self.set_location_checked(a, &p) { self.error(&e); } return; }
        if let Err(e) = crate::shell::run_typed(&cmd, &cwd) { self.error(&e); }
        ui.repaint_after(Duration::from_millis(400));
    }

    // ------------------------------------------------------------ F-key bar
    fn draw_fkeys(&mut self, ui: &mut Ui, r: Rect) {
        let cells = Rect::new(r.x + 8.0, r.y + 3.0, r.w - 16.0, r.h - 10.0).split_h(&vec![Len::Fill(1.0); FKEYS.len()], 6.0);
        let mut chosen = None;
        for (i, (k, label, cmd)) in FKEYS.iter().enumerate() {
            if ui.button(cells[i], "").clicked { chosen = Some(*cmd); }
            // key and name side by side in the middle
            let (t, fs, label) = (ui.theme().clone(), ui.font_size(), tr(label));
            let kw = pixelui::text_width(FontId::Bold, fs - 1.0, k) + 7.0;
            let all = (kw + ui.text_width(&label)).min(cells[i].w - 10.0);
            let c = cells[i].centered(all, cells[i].h);
            ui.text_in(c, k, FontId::Bold, fs - 1.0, t.highlight, 0.0);
            ui.text_in(Rect::new(c.x + kw, c.y, c.w - kw, c.h), &label, FontId::Sans, fs, t.button_text, 0.0);
        }
        if let Some(c) = chosen { self.run_cmd(ui, c); }
    }

    // ------------------------------------------------------------ keyboard
    fn handle_keys(&mut self, ui: &mut Ui) {
        // finish internal drag & drop
        if let Some((from, ents)) = self.drag.clone() {
            if !ui.input().down[0] {
                self.drag = None;
                // released outside the window: that drop belongs to another program
                if let Some((mx, my)) = ui.mouse() && ui.window_rect().contains(mx, my) {
                    let w = ui.window_rect().w;
                    let to = if mx < w * self.splitter { 0 } else { 1 };
                    let dragged: Vec<String> = ents.iter().map(|e| e.path.clone()).collect();
                    let src_dir = self.sides[from].cur().location();
                    let tab_target = self.tab_hover.and_then(|(ts, ti)| self.sides[ts].tabs.get(ti)).and_then(|p| p.local_dir()).filter(|d| *d != src_dir);
                    if self.bar.0.contains(mx, my) {
                        if self.sides[from].cur().fs.is_local() { let at = self.bar_place(Some((mx, my))); self.add_buttons(dragged, at); }
                    } else if self.sides[from].cur().fs.is_local() && let Some(folder) = tab_target {
                        // dropped on a tab: into that tab's folder
                        let mv = ui.mods().shift; self.drop_to(dragged, folder, mv);
                    } else if self.sides[from].cur().fs.is_local() && let Some(folder) = self.sides[to].cur().drop_folder(&dragged) {
                        // dropped on a folder in the list: copy or move into it
                        let mv = ui.mods().shift; self.drop_to(dragged, folder, mv);
                    } else if to != from && !config::b("confirm_drop") && self.sides[from].cur().fs.is_local() && let Some(folder) = self.sides[to].cur().local_dir() {
                        let mv = ui.mods().shift; self.drop_to(dragged, folder, mv);
                    } else if to != from {
                        let mv = ui.mods().shift;
                        self.active = from;
                        let names: std::collections::HashSet<String> = ents.iter().map(|e| e.name.clone()).collect();
                        let p = self.sides[from].cur_mut();
                        if p.marked.is_empty() && let Some(r) = p.entries.iter().position(|e| names.contains(&e.name)) { p.select_row(r); }
                        self.run_cmd(ui, if mv { "cm_RenMov" } else { "cm_Copy" });
                    }
                }
            } else {
                ui.set_cursor(Cursor::Move);
                // pointer left the window while dragging: hand the files to the desktop's drag & drop
                if !self.ext_drag && ui.mouse().is_some_and(|(x, y)| !ui.window_rect().contains(x, y)) && self.sides[from].cur().fs.is_local() {
                    self.ext_drag = true;
                    ui.start_file_drag(ents.iter().map(|e| std::path::PathBuf::from(&e.path)).collect());
                }
            }
        }
        let list_focused = ui.focused_id() == Some(LIST_ID);
        // global shortcuts from the command table (user hotkeys override)
        for (i, k, m) in ui.pending_keys() {
            // keys that the list needs only count when the list has focus
            let list_only = m == Mods::NONE && matches!(k, Key::Delete | Key::F(2)) || (m.ctrl && matches!(k, Key::Left | Key::Right | Key::Up | Key::Enter | Key::Char('c') | Key::Char('x') | Key::Char('v') | Key::Char('a')));
            if list_only && !list_focused { continue; }
            if let Some(c) = commands::for_key(Shortcut { mods: m, key: k }) { ui.consume_key(i); self.run_cmd(ui, c); return; }
        }
        if ui.key(Key::Tab, Mods::NONE) && list_focused { self.active = 1 - self.active; return; }
        if ui.key(Key::Tab, Mods { ctrl: true, ..Mods::NONE }) { self.run_cmd(ui, "cm_NextTab"); return; }
        if ui.key(Key::Tab, Mods { ctrl: true, shift: true, ..Mods::NONE }) { self.run_cmd(ui, "cm_PrevTab"); return; }
        if !list_focused { return; }
        self.panel_keys(ui);
    }

    fn panel_keys(&mut self, ui: &mut Ui) {
        let none = Mods::NONE;
        let shift = Mods { shift: true, ..none }; let ctrl = Mods { ctrl: true, ..none }; let alt = Mods { alt: true, ..none };
        let a = self.active;
        if ui.key(Key::Enter, none) {
            if !self.cmdline.trim().is_empty() { self.run_cmdline(ui, false); } else { self.open_current(ui); }
            return;
        }
        if ui.key(Key::Enter, shift) {
            if !self.cmdline.trim().is_empty() { self.run_cmdline(ui, true); return; }
            let e = self.ap().current().cloned();
            if let Some(e) = e && !e.is_dir && matches!(self.ap().fs, Fs::Local) { util::open_terminal(&self.ap().cwd(), Some(&util::shell_quote(&e.path)), true); }
            return;
        }
        if ui.key(Key::Backspace, none) { if !self.cmdline.is_empty() { self.cmdline.pop(); } else { self.go_up(a); } return; }
        if ui.key(Key::PageUp, ctrl) { self.go_up(a); return; }
        if ui.key(Key::PageDown, ctrl) { let e = self.ap().current().cloned(); if e.is_some_and(|e| e.is_dir || crate::archive::is_archive_name(&e.name)) { self.look_into_current(ui); } return; }
        if ui.key(Key::Char('\\'), ctrl) || ui.key(Key::Char('/'), ctrl) { self.go_root(a); return; }
        if ui.key(Key::Left, alt) { let i = self.ap().hist_pos; if i > 0 { self.hist_jump(a, i - 1); } return; }
        if ui.key(Key::Right, alt) { let i = self.ap().hist_pos + 1; self.hist_jump(a, i); return; }
        if ui.key(Key::Down, alt) { let (x, y) = self.menu_place(a, false); ui.open_popup(Id::new(("hist-menu", a)), x, y); return; }
        if ui.key(Key::Insert, none) { let p = self.ap_mut(); let r = p.table.cursor; p.toggle_mark(r, None); p.select_row(r + 1); return; }
        if self.cmdline.is_empty() && ui.key(Key::Space, none) {
            let p = self.ap_mut();
            if let Some(e) = p.current().cloned()
                && !e.is_up() {
                    // marking a folder tells its size, as it is now
                    if e.is_dir && (e.dir_size.is_none() || !p.marked.contains(&e.name)) && (p.fs.is_local() || matches!(p.fs, Fs::Remote(_))) { p.calc_dir_sizes(vec![e.name.clone()]); }
                    let r = p.table.cursor; p.toggle_mark(r, None);
                    if config::b("space_moves_down") { p.select_row(r + 1); }
                }
            return;
        }
        if self.ap().mode == Mode::Tree && self.ap().fs.is_local() && ui.pending_keys().iter().any(|(_, k, m)| m.shift && matches!(k, Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End)) { return; }
        // Shift+cursor / Ctrl+Shift+cursor marks
        for k in [Key::Up, Key::Down, Key::PageUp, Key::PageDown, Key::Home, Key::End] {
            let cs = Mods { ctrl: true, shift: true, ..none };
            // Shift takes marks back when the cursor returns, Ctrl+Shift only adds
            let all = ui.key(k, cs);
            if all || ui.key(k, shift) {
                let p = self.ap_mut();
                let n = p.entries.len(); if n == 0 { return; }
                let row = p.table.cursor;
                let thumbs = p.mode == Mode::Thumbs;
                let step = if thumbs { p.brief_cols.max(1) } else { 1 };
                // the same steps as without Shift
                let page = if p.mode == Mode::Full { p.full_rows.saturating_sub(1).max(1) } else { let n = p.brief_rows * p.brief_cols; if thumbs { n } else { n.saturating_sub(1) }.max(1) };
                let target = match k { Key::Up => row.saturating_sub(step), Key::Down => row + step, Key::Home => 0, Key::End => n - 1, Key::PageUp => row.saturating_sub(page), _ => row + page }.min(n - 1);
                if all { for r in row.min(target)..=row.max(target) { p.toggle_mark(r, Some(true)); } p.select_row(target); return; }
                p.mark_to(target);
                return;
            }
        }
        // + - * / selection
        let main_kb = config::b("plusminus_main") && self.cmdline.is_empty() && self.ap().qs_buffer.is_empty();
        // by the typed character: where + - * lie depends on the keyboard (German: * is Shift and +)
        let typed_op = if main_kb { match ui.peek_text() { "+" => Some("cm_SelectGroup"), "-" => Some("cm_UnselectGroup"), "*" => Some("cm_InvertSelection"), _ => None } } else { None };
        if let Some(c) = typed_op && !ui.pending_keys().iter().any(|(_, k, _)| matches!(k, Key::NumPlus | Key::NumMinus | Key::NumMul)) {
            for (i, _, _) in ui.pending_keys() { ui.consume_key(i); }
            let _ = ui.take_text(); self.run_cmd(ui, c); return;
        }
        if ui.key(Key::NumPlus, none) { self.run_cmd(ui, "cm_SelectGroup"); return; }
        if ui.key(Key::NumMinus, none) { self.run_cmd(ui, "cm_UnselectGroup"); return; }
        if ui.key(Key::NumPlus, ctrl) || ui.key(Key::Char('+'), ctrl) || ui.key(Key::Char('='), ctrl) { self.run_cmd(ui, "cm_SelectAll"); return; }
        if ui.key(Key::NumMinus, ctrl) || ui.key(Key::Char('-'), ctrl) { self.run_cmd(ui, "cm_ClearAll"); return; }
        if ui.key(Key::NumPlus, alt) { self.ap_mut().select_same_ext(true); return; }
        if ui.key(Key::NumMinus, alt) { self.ap_mut().select_same_ext(false); return; }
        if ui.key(Key::NumMul, none) { self.run_cmd(ui, "cm_InvertSelection"); return; }
        if ui.key(Key::NumMul, shift) { self.run_cmd(ui, "cm_ExchangeSelBoth"); return; }
        if ui.key(Key::NumDiv, none) { self.run_cmd(ui, "cm_RestoreSelection"); return; }
        if ui.key(Key::Menu, none) { let (x, y) = self.menu_place(a, true); ui.open_popup(Id::new("ctx-menu"), x, y); return; }
        if ui.key(Key::Escape, none) {
            let p = self.ap_mut();
            if !p.qs_buffer.is_empty() { p.qs_buffer.clear(); return; }
            if p.filter_fn_pat.is_some() { p.clear_quick_filter(); return; }
            if !p.marked.is_empty() && self.cmdline.is_empty() { self.ap_mut().marked.clear(); }
            self.cmdline.clear();
            return;
        }
        // letters: quick search (Alt / Ctrl+Alt / letters) or into the command line
        let mode = config::s("quicksearch_mode");
        for (i, k, m) in ui.pending_keys() {
            let Key::Char(c) = k else {
                if !matches!(k, Key::F(_)) && !self.ap().qs_buffer.is_empty() { self.ap_mut().qs_buffer.clear(); }
                continue;
            };
            let qs = (mode == "ctrlalt" && m.ctrl && m.alt) || (mode == "alt" && m.alt && !m.ctrl) || ((mode == "letters" || mode == "letters_dialog") && !m.alt && !m.ctrl);
            if qs {
                ui.consume_key(i);
                let ch = if m.shift { c.to_uppercase().to_string() } else { c.to_string() };
                if mode == "letters_dialog" || ((mode == "ctrlalt" || mode == "alt") && config::b("qs_show_dialog")) { self.ap_mut().open_quick(&ch, None); }
                else { self.ap_mut().quick_invisible(&ch); }
                let _ = ui.take_text();
                return;
            }
        }
        let typed = ui.take_text();
        let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() && !ui.mods().ctrl && !ui.mods().alt && (typed != " " || !self.cmdline.is_empty()) {
            self.ap_mut().qs_buffer.clear();
            self.cmdline.push_str(&typed);
            self.cmd_focus = true;
        }
    }
}

impl App for PixelApp {
    fn update(&mut self, ui: &mut Ui) {
        let had_input = !ui.input().keys.is_empty() || !ui.input().pressed.is_empty() || !ui.input().released.is_empty() || !ui.input().text.is_empty();
        self.frame(ui);
        self.return_to_locked_folder(ui);
        if had_input { ui.repaint(); }
        // context menu also when the key handler returned early
        self.context_menu(ui);
    }
    fn on_close(&mut self) -> bool {
        if !self.on_close_check() { return false; }
        if config::b("confirm_exit") && self.dialogs.iter().all(|d| !d.is_exit_confirm()) { self.dialogs.push(Dialog::confirm_exit()); return false; }
        for c in crate::remote::connections() { crate::remote::unregister(&c); }
        true
    }
    fn on_exit(&mut self) { self.save_state(); }
}
