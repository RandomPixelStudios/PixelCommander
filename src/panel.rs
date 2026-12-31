//! One file panel (one tab): listing, views, marking, sorting, quick search, history.
use crate::{config, i18n::tr, icons, util, vfs::{self, Entry, Fs}};
use pixelui::*;
use std::{collections::HashSet, sync::mpsc, time::{Duration, Instant}};

pub const COL_NAME: usize = 0;
pub const COL_EXT: usize = 1;
pub const COL_SIZE: usize = 2;
pub const COL_DATE: usize = 3;
pub const COL_ATTR: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode { Full, Brief, Thumbs, Tree }

impl Mode {
    pub fn name(&self) -> &'static str { match self { Mode::Full => "full", Mode::Brief => "brief", Mode::Thumbs => "thumbs", Mode::Tree => "tree" } }
    pub fn from_name(s: &str) -> Mode { match s { "brief" => Mode::Brief, "thumbs" => Mode::Thumbs, "tree" => Mode::Tree, _ => Mode::Full } }
}

#[derive(Clone, Debug, PartialEq)]
pub enum UserFilter { All, Exec, Mask(String) }

#[derive(Default)]
pub struct QuickSearch { pub open: bool, pub text: String, pub filter: bool, pub focus: bool }

/// What the panel wants the main window to do.
#[derive(Debug, Clone)]
pub enum PanelEvent {
    Focus,
    Open(usize),
    /// Enter in the folder tree: nothing to open there, but the command line may have something to run.
    TreeEnter,
    Context(Option<usize>),
    DragStart,
    PathEntered(String),
    HistoryMenu,
    HotlistMenu,
    Rename(Entry, String),
    GoUp,
    GoRoot,
    /// Another folder was chosen in the panel (path bar, tree).
    GoTo(String),
}

pub struct Panel {
    pub id: Id,
    pub fs: Fs,
    pub inner: String,
    pub all: Vec<Entry>,
    pub entries: Vec<Entry>,
    pub marked: HashSet<String>,
    pub sort_col: usize,
    pub sort_desc: bool,
    pub filter_fn_pat: Option<(String, String)>, // (pattern, kind) of the quick filter
    pub user_filter: UserFilter,
    pub mode: Mode,
    pub table: TableState,
    pub history: Vec<String>,
    pub hist_pos: usize,
    pub locked: bool,
    pub lock_nav: bool,
    /// Folder the tab was locked in: it is shown again when the tab is opened again.
    pub lock_dir: String,
    /// Name given by the user, empty: the name of the folder.
    pub title: String,
    pub qs: QuickSearch,
    pub qs_buffer: String,
    pub path_edit: Option<String>,
    pub renaming: Option<(String, String)>,
    pub saved_selection: Vec<String>,
    /// Marking with Shift and the cursor keys that is still going on.
    shift_marks: Option<ShiftMarks>,
    pub columns: Vec<Column>,
    /// Folder sizes being computed; several can run at the same time.
    sizes_rx: Vec<mpsc::Receiver<(String, u64)>>,
    sizes_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The folder shown in the tree view: commands work on it there.
    tree_entry: Option<Entry>,
    /// Looking at the visible files takes long here (network drive), so it is not done.
    slow_drive: bool,
    /// Place of the list in the window (last frame).
    pub list_rect: Rect,
    last_check: Instant,
    dir_mtime: Option<std::time::SystemTime>,
    tree_open: HashSet<String>,
    tree_state: TableState,
    pub brief_cols: usize,
    pub brief_rows: usize,
    /// Row under the mouse pointer (drop target), updated every frame.
    pub hover_row: Option<usize>,
    /// Something is being dragged: outline the folder under the pointer.
    pub drop_hint: bool,
    /// Rows that fit into the full view (last frame).
    pub full_rows: usize,
    /// (cursor, unit, lines) of the last brief/thumbnail frame: the view follows the cursor only when this changes.
    brief_seen: (usize, usize, usize),
}

/// `from`: name of the row it began at, `cursor`: where it is now; the marks before it began and after the last step.
struct ShiftMarks { from: String, cursor: String, before: HashSet<String>, after: HashSet<String> }

/// Short name of a location for a tab.
fn location_name(loc: &str) -> String {
    if loc == util::home_str() { return "~".into(); }
    if let Ok((spec, inner)) = crate::remote::parse_url(loc) { return format!("{}:{}", spec.host, inner.trim_end_matches('/').rsplit('/').next().filter(|x| !x.is_empty()).unwrap_or("/")); }
    util::basename(loc)
}

fn mtime_of(p: &str) -> Option<std::time::SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() }

impl Panel {
    pub fn new(key: impl std::hash::Hash) -> Self {
        let w: Vec<f32> = config::get("columns").as_array().map(|a| a.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect()).unwrap_or_default();
        let wd = |i: usize, d: f32| w.get(i).copied().filter(|x| *x > 20.0).unwrap_or(d);
        let columns = vec![Column::new(tr("Name"), wd(0, 260.0)), Column::new(tr("Ext."), wd(1, 60.0)), Column::new(tr("Size"), wd(2, 100.0)).right(),
            Column::new(tr("Date"), wd(3, 130.0)), Column::new(tr("Attr."), wd(4, 90.0))];
        Panel { id: Id::new(("panel", key)), fs: Fs::Local, inner: String::new(), all: vec![], entries: vec![], marked: HashSet::new(), sort_col: COL_NAME,
            sort_desc: false, filter_fn_pat: None, user_filter: UserFilter::All, mode: Mode::Full, table: TableState::default(), history: vec![], hist_pos: 0,
            locked: false, lock_nav: false, lock_dir: String::new(), title: String::new(), qs: QuickSearch::default(), qs_buffer: String::new(), path_edit: None, renaming: None, saved_selection: vec![], shift_marks: None,
            columns, sizes_rx: Vec::new(), sizes_stop: None, tree_entry: None, slow_drive: false, list_rect: Rect::default(), last_check: Instant::now(), dir_mtime: None, tree_open: HashSet::new(), tree_state: TableState::default(),
            brief_cols: 1, brief_rows: 1, hover_row: None, drop_hint: false, full_rows: 20, brief_seen: (0, 0, 0) }
    }

    // ------------------------------------------------------------ location
    pub fn location(&self) -> String { vfs::location_of(&self.fs, &self.inner) }
    pub fn location_text(&self) -> String { self.fs.display(&self.inner) }
    pub fn local_dir(&self) -> Option<String> { matches!(self.fs, Fs::Local).then(|| self.inner.clone()) }
    pub fn cwd(&self) -> String { self.local_dir().unwrap_or_else(util::home_str) }

    fn up_entry(&self) -> Option<Entry> {
        if !config::b("show_dotdot") { return None; }
        match &self.fs {
            Fs::Local => (!util::is_root(&self.inner) || crate::net::above(&self.inner).is_some()).then(|| Entry::up(&self.fs.parent(&self.inner))),
            Fs::Remote(_) if self.inner == "/" => None,
            Fs::Network if self.inner.is_empty() => None,
            _ => Some(Entry::up("")),
        }
    }

    /// Change folder. Err(message) if it cannot be read.
    pub fn set_location(&mut self, location: &str, select: Option<&str>, add_history: bool, keep_marks: bool) -> Result<(), String> {
        let mut location = util::expand_user(&util::expand_drive(location.trim()));
        // "cd public" and "cd .." in the lists of computers and shares
        if matches!(self.fs, Fs::Network) && !location.is_empty() && !util::is_abs(&location) && !vfs::is_url(&location) && !location.starts_with("results://") && crate::net::parse(&location).is_none() {
            location = if location == ".." { crate::net::ROOT.to_string() } else { format!("{}/{location}", self.location()) };
        }
        if let Some(p) = crate::net::parse(&location) { location = p.location(); }
        else if !location.is_empty() && !util::is_abs(&location) && !location.starts_with("results://") && !vfs::is_url(&location) && !self.history.is_empty() {
            let base = if matches!(self.fs, Fs::Results(_)) { util::home_str() } else { self.location_text() };
            location = util::normpath(&util::join(&base, &location));
        }
        let (fs, inner) = vfs::resolve(&location)?;
        let entries = fs.list(&inner, config::b("show_hidden")).map_err(|e| format!("{}\n\n{}", tr("Cannot read folder:"), e).replace(":\n\n", &format!(":\n{location}\n\n")))?;
        let old = self.location();
        if !keep_marks { self.marked.clear(); self.filter_fn_pat = None; self.qs = QuickSearch::default(); self.qs_buffer.clear(); }
        self.stop_sizes();
        self.fs = fs; self.inner = inner;
        self.slow_drive = false;
        self.all = entries;
        self.apply();
        let mut select = select.map(|s| s.to_string());
        if select.is_none() && !old.is_empty() && add_history {
            let base = self.location().trim_end_matches(['/', '\\']).to_string();
            if old.len() > base.len() + 1 && old.starts_with(&base) && matches!(old.as_bytes()[base.len()], b'/' | b'\\') {
                select = old[base.len() + 1..].split(['/', '\\']).next().map(|s| s.to_string()).filter(|s| !s.is_empty());
            }
        }
        match select { Some(s) => self.select_name(&s), None => self.select_row(0) }
        if add_history && !matches!(self.fs, Fs::Results(_)) {
            let loc = self.location();
            if self.history.get(self.hist_pos) != Some(&loc) {
                self.history.truncate(if self.history.is_empty() { 0 } else { self.hist_pos + 1 });
                self.history.push(loc);
                if self.history.len() > 100 { self.history.remove(0); }
                self.hist_pos = self.history.len() - 1;
            }
        }
        if let Fs::Local = self.fs { self.dir_mtime = mtime_of(&self.inner); }
        self.path_edit = None;
        self.renaming = None;
        self.update_tree_entry();
        Ok(())
    }

    pub fn refresh(&mut self) {
        let name = self.current().map(|e| e.name.clone());
        let row = self.table.cursor;
        let sizes: Vec<(String, u64)> = self.all.iter().filter_map(|e| e.dir_size.map(|s| (e.name.clone(), s))).collect();
        if let Fs::Local = self.fs
            && !std::path::Path::new(&self.inner).is_dir() {
                let mut p = self.inner.clone();
                while !util::is_root(&p) && !std::path::Path::new(&p).is_dir() { p = util::parent_dir(&p); }
                let _ = self.set_location(&p, None, true, false);
                return;
            }
        let Ok(mut entries) = self.fs.list(&self.inner, config::b("show_hidden")) else { return };
        if !sizes.is_empty() { let sizes: std::collections::HashMap<String, u64> = sizes.into_iter().collect(); for e in entries.iter_mut() { e.dir_size = sizes.get(&e.name).copied(); } }
        self.all = entries;
        if !self.marked.is_empty() { let names: HashSet<&str> = self.all.iter().map(|e| e.name.as_str()).collect(); self.marked.retain(|m| names.contains(m.as_str())); }
        self.apply();
        match name.and_then(|n| self.row_of(&n)) {
            // nothing moved: leave the scroll position alone, the user may be looking at another part of the list
            Some(r) if r == row => self.table.cursor = r,
            Some(r) => self.select_row(r),
            None => self.select_row(row.min(self.entries.len().saturating_sub(1))),
        }
        if let Fs::Local = self.fs { self.dir_mtime = mtime_of(&self.inner); }
        self.update_tree_entry();
    }
    fn in_tree(&self) -> bool { self.mode == Mode::Tree && matches!(self.fs, Fs::Local) }
    fn update_tree_entry(&mut self) { self.tree_entry = if self.in_tree() && !util::is_root(&self.inner) { vfs::local_entry(&self.inner, None) } else { None }; }

    /// Location of the folder above and the name to select there. None at the top.
    pub fn up_target(&self) -> Option<(String, Option<String>)> {
        match &self.fs {
            Fs::Local if let Some((shares, name)) = crate::net::above(&self.inner) => Some((shares, Some(name))),
            Fs::Local if util::is_root(&self.inner) => None,
            Fs::Network => (!self.inner.is_empty()).then(|| (crate::net::ROOT.to_string(), Some(self.inner.clone()))),
            Fs::Remote(_) if self.inner == "/" => None,
            Fs::Archive(a) if self.inner.is_empty() => Some((util::parent_dir(&a.archive), Some(util::basename(&a.archive)))),
            Fs::Results(r) => Some((r.base.clone(), None)),
            _ => Some((vfs::location_of(&self.fs, &self.fs.parent(&self.inner)), None)),
        }
    }
    pub fn root_target(&self) -> Option<String> {
        match &self.fs {
            Fs::Local => { let mut p = self.inner.clone(); while !util::is_root(&p) { p = util::parent_dir(&p); } Some(p) }
            Fs::Archive(_) => Some(vfs::location_of(&self.fs, "")),
            Fs::Remote(_) => Some(vfs::location_of(&self.fs, "/")),
            Fs::Network => Some(crate::net::ROOT.to_string()),
            Fs::Results(_) => None,
        }
    }
    pub fn hist_jump(&mut self, i: usize) -> Result<(), String> {
        let Some(l) = self.history.get(i).cloned() else { return Ok(()) };
        // the position only moves if the folder still exists
        self.set_location(&l, None, false, false)?;
        self.hist_pos = i;
        Ok(())
    }

    // ------------------------------------------------------------ model
    pub fn apply(&mut self) {
        let mut ents: Vec<Entry> = self.all.clone();
        if let Some((pat, kind)) = &self.filter_fn_pat {
            ents.retain(|e| (kind == "files" && e.is_dir) || (kind == "dirs" && !e.is_dir) || quick_match(e, pat, kind));
        }
        match &self.user_filter {
            UserFilter::All => {}
            UserFilter::Exec => ents.retain(|e| e.is_dir || e.is_exec() || (cfg!(windows) && [".exe", ".bat", ".cmd", ".com"].iter().any(|x| e.name.to_lowercase().ends_with(x)))),
            UserFilter::Mask(m) => { let m = util::Mask::new(m); ents.retain(|e| e.is_dir || m.matches(&e.name, false)); }
        }
        self.sort_list(&mut ents);
        self.entries = self.up_entry().into_iter().chain(ents).collect();
        if self.table.cursor >= self.entries.len() { self.table.cursor = self.entries.len().saturating_sub(1); }
    }

    fn sort_list(&self, ents: &mut Vec<Entry>) {
        use std::cmp::Ordering;
        struct Keys { ext: String, stem: String }
        let (col, rev) = (self.sort_col, self.sort_desc);
        let ns = util::NameSort::new();
        let dirs_first = config::b("dirs_first");
        // one key per entry instead of new strings for every comparison
        let keys: Vec<Keys> = ents.iter().map(|e| {
            let (stem, ext) = util::split_ext(&e.name, e.is_dir);
            Keys { ext: ns.key(ext), stem: ns.key(stem) }
        }).collect();
        let size = |e: &Entry| if e.is_dir { e.dir_size.map(|x| x as i128).unwrap_or(-1) } else { e.size as i128 };
        // the name without its extension first ("a.txt" before "a b.txt"), the exact name last so that the order never depends on the disk
        let by_name = |a: usize, b: usize| ns.cmp(&keys[a].stem, &keys[b].stem).then_with(|| ns.cmp(&keys[a].ext, &keys[b].ext)).then_with(|| ents[a].name.cmp(&ents[b].name));
        let cmp = |a: usize, b: usize, c: usize| -> Ordering {
            let (ea, eb) = (&ents[a], &ents[b]);
            let by = match c {
                COL_EXT => keys[a].ext.cmp(&keys[b].ext),
                COL_SIZE => size(ea).cmp(&size(eb)),
                COL_DATE => ea.mtime.unwrap_or(0).cmp(&eb.mtime.unwrap_or(0)),
                COL_ATTR => ea.mode.unwrap_or(0).cmp(&eb.mode.unwrap_or(0)),
                _ => Ordering::Equal,
            };
            by.then_with(|| by_name(a, b))
        };
        let dir_by_col = matches!(col, COL_NAME | COL_DATE | COL_SIZE);
        let flip = |o: Ordering, r: bool| if r { o.reverse() } else { o };
        let mut order: Vec<usize> = (0..ents.len()).collect();
        order.sort_by(|&a, &b| {
            if !dirs_first { return flip(cmp(a, b, col), rev); }
            ents[b].is_dir.cmp(&ents[a].is_dir).then_with(|| if ents[a].is_dir && !dir_by_col { cmp(a, b, COL_NAME) } else { flip(cmp(a, b, col), rev) })
        });
        let sorted = order.into_iter().map(|i| std::mem::take(&mut ents[i])).collect();
        *ents = sorted;
    }

    pub fn sort_by(&mut self, col: usize, toggle: bool) {
        if toggle && self.sort_col == col { self.sort_desc = !self.sort_desc; } else if toggle { self.sort_desc = false; }
        self.sort_col = col;
        let name = self.current().map(|e| e.name.clone());
        self.apply();
        if let Some(n) = name { self.select_name(&n); }
    }

    /// The folder under the mouse pointer, as a drop target (not "..", not one of `except`).
    pub fn drop_folder(&self, except: &[String]) -> Option<String> {
        let e = self.entries.get(self.hover_row?)?;
        (e.is_dir && !e.is_up() && !except.contains(&e.path) && self.fs.is_local() && !matches!(self.fs, Fs::Results(_))).then(|| e.path.clone())
    }
    pub fn current(&self) -> Option<&Entry> { if self.in_tree() { return self.tree_entry.as_ref(); } self.entries.get(self.table.cursor) }
    pub fn row_of(&self, name: &str) -> Option<usize> { self.entries.iter().position(|e| e.name == name) }
    pub fn select_row(&mut self, r: usize) { self.table.cursor = r.min(self.entries.len().saturating_sub(1)); self.show_cursor(); }
    pub fn select_name(&mut self, n: &str) { if let Some(r) = self.row_of(n) { self.select_row(r); } }
    /// Scroll so that the cursor is visible. `table.scroll` counts rows in the full view, columns in the brief view
    /// and lines of pictures in the thumbnail view.
    fn show_cursor(&mut self) {
        match self.mode {
            Mode::Full | Mode::Tree => self.table.ensure_visible(self.full_rows),
            Mode::Brief | Mode::Thumbs => {
                let (unit, lines) = if self.mode == Mode::Thumbs { (self.brief_cols, self.brief_rows) } else { (self.brief_rows, self.brief_cols) };
                let line = self.table.cursor / unit.max(1);
                self.table.scroll = self.table.scroll.clamp((line + 1).saturating_sub(lines.max(1)), line);
            }
        }
    }

    /// Marked entries, or the one under the cursor.
    pub fn selected(&self, allow_up: bool) -> Vec<Entry> {
        if self.in_tree() { return self.tree_entry.iter().cloned().collect(); }
        let m: Vec<Entry> = self.entries.iter().filter(|e| self.marked.contains(&e.name)).cloned().collect();
        if !m.is_empty() { return m; }
        self.current().filter(|e| allow_up || !e.is_up()).cloned().into_iter().collect()
    }
    pub fn selected_paths(&self) -> Vec<String> { self.selected(false).into_iter().map(|e| e.path).collect() }
    pub fn marked_entries(&self) -> Vec<Entry> { self.entries.iter().filter(|e| self.marked.contains(&e.name)).cloned().collect() }

    pub fn toggle_mark(&mut self, row: usize, state: Option<bool>) {
        if self.in_tree() { return; }
        let Some(e) = self.entries.get(row) else { return };
        if e.is_up() { return; }
        let on = state.unwrap_or(!self.marked.contains(&e.name));
        if on { self.marked.insert(e.name.clone()); } else { self.marked.remove(&e.name); }
    }
    /// Shift and a cursor key: mark everything from the row where it began to `target`, both included.
    /// Going back takes the marks away again, except those that were there before.
    pub fn mark_to(&mut self, target: usize) {
        if self.in_tree() || self.entries.is_empty() { return; }
        let target = target.min(self.entries.len() - 1);
        let row = self.table.cursor.min(self.entries.len() - 1);
        // it goes on if the cursor and the marks are still as the last step left them
        let old = self.shift_marks.take().filter(|s| s.cursor == self.entries[row].name && s.after == self.marked);
        let (from, before) = match old { Some(s) => (s.from, s.before), None => (self.entries[row].name.clone(), self.marked.clone()) };
        let start = self.row_of(&from).unwrap_or(row);
        self.marked = before.clone();
        for r in start.min(target)..=start.max(target) { self.toggle_mark(r, Some(true)); }
        self.select_row(target);
        self.shift_marks = Some(ShiftMarks { from, cursor: self.entries[target].name.clone(), before, after: self.marked.clone() });
    }
    pub fn mark_where(&mut self, pred: impl Fn(&Entry) -> bool, state: bool) {
        for e in &self.entries { if e.is_up() || !pred(e) { continue; } if state { self.marked.insert(e.name.clone()); } else { self.marked.remove(&e.name); } }
    }
    pub fn invert_marks(&mut self, files_only: bool) {
        for e in &self.entries {
            if e.is_up() || (files_only && e.is_dir) { continue; }
            if !self.marked.remove(&e.name) { self.marked.insert(e.name.clone()); }
        }
    }
    pub fn mark_mask(&mut self, mask: &str, state: bool, dirs: bool) {
        let m = util::Mask::new(mask);
        self.mark_where(|e| (dirs || !e.is_dir) && m.matches(&e.name, e.is_dir), state);
    }
    pub fn select_same_ext(&mut self, state: bool) {
        let Some(e) = self.current().cloned() else { return };
        if e.is_dir { return; }
        let x = util::split_ext(&e.name, false).1.to_lowercase();
        self.mark_where(|o| !o.is_dir && util::split_ext(&o.name, false).1.to_lowercase() == x, state);
    }

    pub fn stats(&self) -> (u64, u64, usize, usize, usize, usize) {
        let (mut size, mut msize, mut files, mut dirs, mut mf, mut md) = (0, 0, 0, 0, 0, 0);
        for e in self.entries.iter().filter(|e| !e.is_up()) {
            let s = if e.is_dir { e.dir_size.unwrap_or(0) } else { e.size };
            let m = !self.marked.is_empty() && self.marked.contains(&e.name);
            size += s; if m { msize += s; }
            if e.is_dir { dirs += 1; if m { md += 1; } } else { files += 1; if m { mf += 1; } }
        }
        (msize, size, mf, files, md, dirs)
    }
    pub fn status_text(&self) -> String {
        let (ms, s, mf, f, md, d) = self.stats();
        let extra = if !self.qs_buffer.is_empty() { format!("{}: {}   |   ", tr("Quick search"), self.qs_buffer) }
            else if self.filter_fn_pat.is_some() && !self.qs.open { format!("{}   |   ", crate::trf!("Filter: %s (Esc clears)", self.qs.text)) } else { String::new() };
        extra + &crate::trf!("%s / %s in %d / %d file(s), %d / %d dir(s)", util::human_size(ms), util::human_size(s), mf, f, md, d)
    }

    /// Locked with folder changes allowed, and another folder than its own is shown.
    fn is_away(&self) -> bool { self.locked && self.lock_nav && !self.lock_dir.is_empty() && self.lock_dir != self.location() }
    /// The tab with its lock mark. A locked tab keeps the name of its folder, whatever is shown in it; "+*"
    /// tells that it is another one (in front, because long names are cut off at the end).
    pub fn tab_title(&self) -> String {
        let t = self.tab_name();
        if self.locked && (!self.title.is_empty() || !matches!(self.fs, Fs::Results(_))) { format!("{}{}", if self.is_away() { "+* " } else if self.lock_nav { "+ " } else { "* " }, t) } else { t }
    }
    pub fn tab_name(&self) -> String {
        if !self.title.is_empty() { return self.title.clone(); }
        if self.locked && !self.lock_dir.is_empty() && self.lock_dir != self.location() { return location_name(&self.lock_dir); }
        match &self.fs {
            Fs::Results(r) => r.title.clone(),
            Fs::Archive(a) => format!("{}{}", util::basename(&a.archive), if self.inner.is_empty() { String::new() } else { format!("/{}", self.inner) }),
            Fs::Remote(r) => format!("{}:{}", r.spec.host, { let x = self.inner.trim_end_matches('/').rsplit('/').next().unwrap_or(""); if x.is_empty() { "/" } else { x } }),
            Fs::Network => if self.inner.is_empty() { tr("Network") } else { self.inner.clone() },
            Fs::Local => if self.inner == util::home_str() { "~".into() } else { util::basename(&self.inner) },
        }
    }

    // ------------------------------------------------------------ folder sizes
    pub fn calc_dir_sizes(&mut self, names: Vec<String>) {
        let items: Vec<(String, String)> = self.entries.iter().filter(|e| e.is_dir && !e.is_up() && names.contains(&e.name)).map(|e| (e.name.clone(), e.path.clone())).collect();
        if items.is_empty() { return; }
        let spec = match &self.fs { Fs::Local | Fs::Results(_) => None, Fs::Remote(r) => Some(r.spec.clone()), _ => return };
        let (tx, rx) = mpsc::channel();
        let st = self.sizes_stop.get_or_insert_default().clone();
        std::thread::spawn(move || {
            let stopped = || st.load(std::sync::atomic::Ordering::Relaxed);
            let mut conn = spec.as_ref().and_then(|s| s.connect().ok());
            for (name, path) in items {
                if stopped() { return; }
                let size = match conn.as_mut() {
                    Some(c) => { let mut v = Vec::new(); if c.walk(&path, &mut v, &stopped).is_err() { continue; } v.iter().filter(|e| !e.is_dir).map(|e| e.size).sum() }
                    None => tree_size(&path, &stopped),
                };
                if tx.send((name, size)).is_err() { return; }
            }
            if let Some(c) = conn { c.quit(); }
        });
        self.sizes_rx.push(rx);
    }
    fn stop_sizes(&mut self) { if let Some(s) = self.sizes_stop.take() { s.store(true, std::sync::atomic::Ordering::Relaxed); } self.sizes_rx.clear(); }

    /// Background work: folder sizes, change detection. Returns true if something changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if !self.sizes_rx.is_empty() {
            let mut new: std::collections::HashMap<String, u64> = Default::default();
            self.sizes_rx.retain(|rx| loop { match rx.try_recv() { Ok((n, s)) => { new.insert(n, s); } Err(e) => break e == mpsc::TryRecvError::Empty } });
            if !new.is_empty() {
                for e in self.all.iter_mut().chain(self.entries.iter_mut()) { if e.is_dir && let Some(s) = new.get(&e.name) { e.dir_size = Some(*s); } }
                changed = true;
            }
        }
        if self.last_check.elapsed() > Duration::from_millis(1500) {
            self.last_check = Instant::now();
            if let Fs::Local = self.fs {
                let m = mtime_of(&self.inner);
                if m != self.dir_mtime || m.is_none() || self.visible_changed() { self.refresh(); changed = true; }
            }
        }
        changed
    }

    /// Did a file on the screen get another size or date? The date of the folder does not tell that.
    fn visible_changed(&mut self) -> bool {
        if self.slow_drive { return false; }
        let t = Instant::now();
        let r = self.any_visible_changed();
        self.slow_drive = t.elapsed() > Duration::from_millis(20);
        r
    }
    fn any_visible_changed(&self) -> bool {
        let (from, n) = match self.mode {
            Mode::Full => (self.table.scroll, self.full_rows),
            Mode::Brief => (self.table.scroll * self.brief_rows, self.brief_rows * self.brief_cols),
            Mode::Thumbs => (self.table.scroll * self.brief_cols, self.brief_rows * self.brief_cols),
            Mode::Tree => return false,
        };
        self.entries.iter().skip(from).take(n.min(200)).filter(|e| !e.is_dir && !e.is_link)
            .any(|e| vfs::local_entry(&e.path, None).is_some_and(|x| (x.size, x.mtime, x.mode) != (e.size, e.mtime, e.mode)))
    }

    // ------------------------------------------------------------ quick search
    pub fn qs_options(&self) -> (bool, bool, String) { (config::b("qs_match_begin"), config::b("qs_match_end"), { let k = config::s("qs_kind"); if k.is_empty() { "both".into() } else { k } }) }
    pub fn quick_pattern(&self, text: &str) -> String {
        let (begin, end, _) = self.qs_options();
        let mut t = text.to_lowercase();
        if !begin && !t.starts_with('*') { t = format!("*{t}"); }
        if !end && !t.ends_with('*') { t.push('*'); }
        t
    }
    pub fn quick_has_match(&self, text: &str) -> bool { let p = self.quick_pattern(text); let k = self.qs_options().2; self.all.iter().any(|e| quick_match(e, &p, &k)) }
    pub fn quick_find(&mut self, text: &str, forward: bool, skip_current: bool) -> bool {
        if text.is_empty() { return false; }
        let pat = self.quick_pattern(text); let kind = self.qs_options().2;
        let n = self.entries.len(); if n == 0 { return false; }
        let start = self.table.cursor;
        let order: Vec<usize> = if forward { let first = if skip_current { start + 1 } else { start }; (first..n).chain(0..first.min(n)).collect() }
            else { (0..start).rev().chain((start + 1..n).rev()).collect() };
        for r in order { if quick_match(&self.entries[r], &pat, &kind) { self.select_row(r); return true; } }
        false
    }
    pub fn quick_changed(&mut self) {
        let text = self.qs.text.clone();
        if self.qs.open && self.qs.filter && !text.is_empty() {
            let pat = self.quick_pattern(&text); let kind = self.qs_options().2;
            let cur = self.current().map(|e| e.name.clone());
            self.filter_fn_pat = Some((pat.clone(), kind.clone()));
            self.apply();
            match cur.and_then(|c| self.row_of(&c).filter(|r| quick_match(&self.entries[*r], &pat, &kind))) { Some(r) => self.select_row(r), None => { self.quick_find(&text, true, false); } }
        } else {
            if self.filter_fn_pat.is_some() { self.clear_quick_filter(); }
            if !text.is_empty() { self.quick_find(&text, true, false); }
        }
    }
    pub fn clear_quick_filter(&mut self) {
        if self.filter_fn_pat.is_none() { return; }
        let cur = self.current().map(|e| e.name.clone());
        self.filter_fn_pat = None;
        self.apply();
        if let Some(c) = cur { self.select_name(&c); }
    }
    pub fn quick_invisible(&mut self, ch: &str) {
        let new = format!("{}{}", self.qs_buffer, ch);
        if self.quick_has_match(&new) { self.qs_buffer = new.clone(); self.quick_find(&new, true, false); }
        else if !self.qs_buffer.is_empty() && self.qs_buffer.to_lowercase().ends_with(&ch.to_lowercase()) { let b = self.qs_buffer.clone(); self.quick_find(&b, true, true); }
    }
    pub fn open_quick(&mut self, text: &str, filter: Option<bool>) {
        self.qs.open = true; self.qs.text = text.to_string(); self.qs.focus = true;
        self.qs.filter = filter.unwrap_or(config::b("qs_filter"));
        self.quick_changed();
    }
    pub fn close_quick(&mut self, clear_filter: bool) { self.qs.open = false; if clear_filter { self.clear_quick_filter(); } }

    pub fn set_mode(&mut self, m: Mode) { if self.mode != m { self.mode = m; self.table.scroll = 0; self.brief_seen = (0, 0, 0); self.update_tree_entry(); } self.show_cursor(); }

    // ------------------------------------------------------------ drawing
    /// Draw the panel (path bar, list, quick search, status line).
    pub fn draw(&mut self, ui: &mut Ui, r: Rect, active: bool, list_focus: bool, quick_view: Option<&mut dyn FnMut(&mut Ui, Rect)>) -> Vec<PanelEvent> {
        let mut ev = Vec::new();
        let t = ui.theme().clone();
        let rh = ui.row_height();
        let (path_r, rest) = r.cut_top(rh + 6.0);
        let (status_r, rest) = rest.cut_bottom(rh + 2.0);
        let (list_r, qs_r) = if self.qs.open { let (a, b) = rest.cut_bottom(rh + 8.0); (b, Some(a)) } else { (rest, None) };
        self.list_rect = list_r;

        // path bar: [history ▾] [path …] [* ~ .. ]
        let mut pr = Rect::new(path_r.x, path_r.y, path_r.w, path_r.h - 6.0);
        let btn = |ui: &mut Ui, pr: &mut Rect, icon: &str, tip: &str, id: Id| -> bool {
            let (b, rest) = pr.cut_right(28.0); *pr = rest;
            let img = icons::line(icon, 34);
            let resp = ui.tool_button(b, img.as_ref(), "", false, "");
            ui.tooltip(&resp, id, tip);
            resp.clicked
        };
        if btn(ui, &mut pr, "nav_up", &tr("Parent folder"), self.id.with("up")) { ev.push(PanelEvent::Focus); ev.push(PanelEvent::GoUp); }
        if btn(ui, &mut pr, "nav_home", &tr("Home folder"), self.id.with("home")) { ev.push(PanelEvent::Focus); ev.push(PanelEvent::GoTo(util::home_str())); }
        if btn(ui, &mut pr, "nav_root", &tr("Root folder"), self.id.with("root")) { ev.push(PanelEvent::Focus); ev.push(PanelEvent::GoRoot); }
        if btn(ui, &mut pr, "nav_history", &tr("History"), self.id.with("hist")) { ev.push(PanelEvent::HistoryMenu); }
        pr.w -= 4.0;
        let pid = self.id.with("path");
        if let Some(mut txt) = self.path_edit.take() {
            if !ui.has_focus(pid) { ui.request_focus(pid); ui.text_edit_select_all(pid, &txt); }
            crate::dialogs::path_keys(ui, pid, &txt);
            let resp = ui.text_edit(pid, pr, &mut txt);
            if resp.submitted { ev.push(PanelEvent::PathEntered(txt)); }
            else if ui.key(Key::Escape, Mods::NONE) || (resp.lost_focus && !resp.gained_focus) { ev.push(PanelEvent::Focus); }
            else { self.path_edit = Some(txt); }
        } else {
            ui.fill_rounded(pr, if active { t.selection } else { t.mid.with_alpha(120) }, t.radius);
            let fs = ui.font_size();
            let inner = pr.shrink2(9.0, 0.0);
            let resp = ui.interact(pr, pid.with("click"));
            let fg = if active { t.selection_text } else { t.window_text };
            // the parts of the path; a click opens that folder
            let mut parts: Vec<(String, String)> = Vec::new();
            if self.local_dir().is_some() {
                let mut p = self.inner.clone();
                loop {
                    if util::is_root(&p) { parts.push((p.clone(), p)); break; }
                    parts.push((util::basename(&p), p.clone()));
                    let up = util::parent_dir(&p);
                    if up == p { break; }
                    p = up;
                }
                parts.reverse();
            }
            let gap = 16.0;
            let last_w = parts.last().map_or(0.0, |x| text_width(FontId::Bold, fs, &x.0));
            let mut on_part = None;
            if parts.is_empty() || last_w > inner.w {
                let s = elide(FontId::Bold, fs, &self.location_text(), inner.w);
                ui.text_in(inner, &s, FontId::Bold, fs, fg, 0.0);
            } else {
                // as many parents as fit, the nearest ones first
                let (mut first, mut w) = (parts.len() - 1, last_w);
                while first > 0 {
                    let pw = text_width(FontId::Sans, fs, &parts[first - 1].0) + gap;
                    if w + pw + if first > 1 { gap + 10.0 } else { 0.0 } > inner.w { break; }
                    w += pw; first -= 1;
                }
                let mut x = inner.x;
                let sep = |ui: &mut Ui, x: f32| { let y = inner.y + inner.h / 2.0; let c = t.muted.with_alpha(170); ui.line((x - 2.0, y - 3.5), (x + 1.5, y), c, 1.3); ui.line((x + 1.5, y), (x - 2.0, y + 3.5), c, 1.3); };
                if first > 0 { ui.text_in(Rect::new(x, inner.y, 14.0, inner.h), "…", FontId::Sans, fs, t.muted, 0.0); x += 10.0 + gap; sep(ui, x - gap / 2.0); }
                for (i, (name, path)) in parts.iter().enumerate().skip(first) {
                    let last = i + 1 == parts.len();
                    let w = text_width(if last { FontId::Bold } else { FontId::Sans }, fs, name);
                    let pr = Rect::new(x, inner.y, w + 1.0, inner.h);
                    if last { ui.text_in(pr, name, FontId::Bold, fs, fg, 0.0); break; }
                    let hit = ui.interact(Rect::new(x - 4.0, pr.y, w + 8.0, pr.h), pid.with(("part", i)));
                    if hit.hovered { on_part = Some(None); }
                    if hit.clicked { on_part = Some(Some(path.clone())); }
                    ui.text_in(pr, name, FontId::Sans, fs, if hit.hovered { t.highlight } else { t.muted }, 0.0);
                    x += w + gap; sep(ui, x - gap / 2.0);
                }
            }
            match on_part {
                Some(Some(p)) => { ev.push(PanelEvent::Focus); ev.push(PanelEvent::GoTo(p)); }
                Some(None) => {}
                None if resp.double_clicked => { ev.push(PanelEvent::Focus); ev.push(PanelEvent::HotlistMenu); }
                None => if resp.clicked { ev.push(PanelEvent::Focus); },
            }
            ui.tooltip(&resp, pid.with("tip"), &self.location_text());
        }

        // listing
        if let Some(qv) = quick_view {
            ui.frame_sunken(list_r, false);
            qv(ui, list_r.shrink(2.0));
        } else {
            match self.mode {
                Mode::Full => self.draw_full(ui, list_r, active && list_focus, &mut ev),
                Mode::Brief | Mode::Thumbs => self.draw_brief(ui, list_r, active && list_focus, &mut ev),
                Mode::Tree => self.draw_tree(ui, list_r, active && list_focus, &mut ev),
            }
        }

        // quick search bar
        if let Some(q) = qs_r {
            let q = q.shrink2(2.0, 3.0);
            let cells = q.split_h(&[Len::Px(ui.text_width(&tr("Quick search")) + 12.0), Len::Fill(1.0), Len::Px(ui.checkbox_width(&tr("Filter")) + 6.0), Len::Px(24.0)], 4.0);
            ui.label(cells[0], &tr("Quick search"));
            let qid = self.id.with("qs");
            if self.qs.focus { ui.request_focus(qid); let n = self.qs.text.chars().count(); ui.text_edit_select(qid, n, n); self.qs.focus = false; }
            let before = self.qs.text.clone();
            let has = self.qs.text.is_empty() || self.quick_has_match(&self.qs.text);
            let resp = ui.text_edit(qid, cells[1], &mut self.qs.text);
            if !has { ui.stroke_rounded(cells[1], Color::rgb(220, 60, 60), 1.5, 3.0); }
            if resp.changed && self.qs.text != before { self.quick_changed(); }
            let mut f = self.qs.filter;
            if ui.checkbox(cells[2], &mut f, &tr("Filter")) { self.qs.filter = f; config::set("qs_filter", f); self.quick_changed(); ui.request_focus(qid); }
            if ui.tool_button(cells[3], None, "✕", false, "").clicked { self.close_quick(true); ev.push(PanelEvent::Focus); }
            if ui.has_focus(qid) {
                for (i, k, m) in ui.pending_keys() {
                    match (k, m.ctrl || m.alt) {
                        (Key::Down, false) => { ui.consume_key(i); let t = self.qs.text.clone(); self.quick_find(&t, true, true); }
                        (Key::Up, false) => { ui.consume_key(i); let t = self.qs.text.clone(); self.quick_find(&t, false, false); }
                        (Key::Escape, _) => { ui.consume_key(i); self.close_quick(true); ev.push(PanelEvent::Focus); }
                        (Key::Enter, false) => { ui.consume_key(i); let keep = self.qs.filter; self.close_quick(!keep); ev.push(PanelEvent::Focus); ev.push(PanelEvent::Open(self.table.cursor)); }
                        (Key::Tab, _) => { ui.consume_key(i); self.close_quick(false); ev.push(PanelEvent::Focus); }
                        _ => {}
                    }
                }
            }
        }

        // status line
        ui.fill(status_r, t.window);
        let fs = ui.font_size() - 1.0;
        let s = elide(FontId::Sans, fs, &self.status_text(), status_r.w - 8.0);
        ui.text_in(status_r.shrink2(6.0, 0.0), &s, FontId::Sans, fs, t.muted, 0.0);
        ev
    }

    fn entry_colors(&self, ui: &Ui, e: &Entry, sel: bool) -> (Color, FontId) {
        let t = ui.theme();
        let custom = |k: &str| config::with(|c| c.get(k).as_str().and_then(Color::from_hex));
        let marked = self.marked.contains(&e.name);
        let c = if marked { custom("color_mark").unwrap_or(if t.dark_mode { Color::rgb(255, 122, 133) } else { Color::rgb(214, 36, 58) }) }
            else if sel { custom("color_cursor_text").unwrap_or(t.selection_text) }
            else if e.is_link && e.broken { Color::rgb(160, 80, 0) }
            else if e.name.starts_with('.') && !e.is_up() { t.muted }
            else { custom("color_text").unwrap_or(t.text) };
        (c, FontId::Sans)
    }

    fn icon_for(&self, e: &Entry, size: u32) -> Option<Image> {
        if !config::b("show_icons") { return None; }
        if e.is_up() { return icons::folder(size); }
        if e.is_dir { return if matches!(self.fs, Fs::Remote(_)) && false { icons::folder_remote(size) } else { icons::folder(size) }; }
        if e.is_exec() && util::split_ext(&e.name, false).1.is_empty() { return icons::exe(size); }
        icons::for_name(&e.name, false, size)
    }

    fn handle_list_response(&mut self, ui: &mut Ui, resp: &TableResponse, ev: &mut Vec<PanelEvent>) {
        self.hover_row = resp.row_under_mouse;
        if resp.response.pressed || resp.clicked.is_some() || resp.right_clicked.is_some() { ev.push(PanelEvent::Focus); }
        if let Some(r) = resp.clicked {
            let m = resp.mods;
            if m.ctrl { self.toggle_mark(r, None); }
            else if m.shift { let a = self.table.cursor.min(r); let b = self.table.cursor.max(r); for i in a..=b { self.toggle_mark(i, Some(true)); } }
            self.table.cursor = r;
            self.qs_buffer.clear();
        }
        if let Some(r) = resp.double_clicked { ev.push(PanelEvent::Open(r)); }
        else if resp.response.double_clicked && resp.row_under_mouse.is_none() && config::b("dblclick_up") { ev.push(PanelEvent::GoUp); }
        if let Some(r) = resp.activated { ev.push(PanelEvent::Open(r)); }
        if let Some(r) = resp.right_clicked {
            if config::b("mark_with_right_mouse") { if let Some(r) = r { self.toggle_mark(r, None); } } else { ev.push(PanelEvent::Context(r)); }
        }
        if let Some(c) = resp.header_clicked { self.sort_by(c, true); }
        if resp.drag_started.is_some() { ev.push(PanelEvent::DragStart); }
        if resp.response.rect.w > 0.0 && resp.right_clicked.is_none() && resp.response.right_clicked && !config::b("mark_with_right_mouse") { ev.push(PanelEvent::Context(None)); }
        let _ = ui;
    }

    fn draw_full(&mut self, ui: &mut Ui, r: Rect, focused: bool, ev: &mut Vec<PanelEvent>) {
        let flags = [true, config::b("col_ext"), config::b("col_size"), config::b("col_date"), config::b("col_attr")];
        let idx: Vec<usize> = (0..5).filter(|i| flags[*i]).collect();
        let mut cols: Vec<Column> = idx.iter().map(|i| self.columns[*i].clone()).collect();
        let rh = ui.row_height();
        let sort_vis = idx.iter().position(|i| *i == self.sort_col).map(|p| (p, self.sort_desc));
        let opts = TableOpts { header: true, row_height: rh, focused, show_cursor: true, alt_rows: config::b("alt_rows"), grid: false, sort: sort_vis, keyboard: focused };
        let entries = &self.entries;
        let me = &*self;
        let isz = (rh - 8.0).max(12.0) as u32;
        let renaming = self.renaming.as_ref().map(|x| x.0.clone());
        let hint = if self.drop_hint { self.hover_row } else { None };
        let mut cell = |ui: &mut Ui, row: usize, col: usize, cr: Rect, sel: bool| {
            let e = &entries[row];
            if col == 0 && hint == Some(row) && e.is_dir && !e.is_up() { let c = ui.theme().highlight; ui.stroke_rounded(cr.shrink(1.0), c, 2.0, 3.0); }
            let (c, font) = me.entry_colors(ui, e, sel);
            let fs = ui.font_size();
            let real = idx[col];
            let txt = match real {
                COL_NAME => {
                    if renaming.as_deref() == Some(&e.name) { return; }
                    let mut x = cr;
                    if let Some(img) = me.icon_for(e, isz) { let (a, b) = x.cut_left(isz as f32 + 12.0); ui.image(Rect::new(a.x + 4.0, a.y + (a.h - isz as f32) / 2.0, isz as f32, isz as f32), &img); x = b; }
                    let n = if e.is_up() { "..".to_string() } else if e.is_dir { e.name.clone() } else if flags[COL_EXT] { util::split_ext(&e.name, false).0.to_string() } else { e.name.clone() };
                    let n = elide(font, fs, &n, x.w - 4.0);
                    ui.text_in(x, &n, font, fs, c, 0.0);
                    if e.is_link { let w = text_width(font, fs, &n); ui.hline(x.x, x.x + w, x.y + x.h - 4.0, c.with_alpha(110)); }
                    return;
                }
                COL_EXT => if e.is_dir { String::new() } else { util::split_ext(&e.name, false).1.to_string() },
                COL_SIZE => if e.is_up() { String::new() } else if e.is_dir { e.dir_size.map(util::format_size).unwrap_or_else(|| "<DIR>".into()) } else if e.is_link && e.broken { "<LINK>".into() } else { util::format_size(e.size) },
                COL_DATE => util::format_time(e.mtime),
                _ => util::format_mode(e.mode),
            };
            let c = if !sel && c == ui.theme().text { ui.theme().muted } else { c };
            let s = elide(font, fs, &txt, cr.w - 12.0);
            ui.text_in(cr.shrink2(6.0, 0.0), &s, font, fs, c, if real == COL_SIZE { 1.0 } else { 0.0 });
        };
        let mut table = self.table.clone();
        let custom = |k: &str| config::with(|c| c.get(k).as_str().and_then(Color::from_hex));
        let mut th = ui.theme().clone();
        if let Some(c) = custom("color_bg") { th.base = c; }
        if let Some(c) = custom("color_cursor") { th.selection = c; }
        let resp = ui.with_theme(th, |ui| ui.table(self.id.with("full"), r, &mut cols, self.entries.len(), &mut table, &opts, &mut cell));
        self.table = table;
        self.full_rows = resp.rows_visible.max(1);
        if resp.columns_changed { for (j, i) in idx.iter().enumerate() { self.columns[*i].width = cols[j].width; } }
        if resp.header_clicked.is_some() {
            let vis = resp.header_clicked.unwrap();
            let mut r2 = resp.clone(); r2.header_clicked = Some(idx[vis]);
            self.handle_list_response(ui, &r2, ev);
        } else { let r2 = resp.clone(); self.handle_list_response(ui, &r2, ev); }
        // inline rename editor
        if let Some((name, mut text)) = self.renaming.take()
            && let Some(row) = self.row_of(&name)
                && row >= self.table.scroll && row < self.table.scroll + resp.rows_visible {
                    let y = r.y + 5.0 + rh + (row - self.table.scroll) as f32 * rh;
                    let x0 = r.x + 1.0 + pixelui::TABLE_PAD + isz as f32 + 6.0;
                    let w = cols.first().map(|c| c.width).unwrap_or(200.0) - isz as f32 - 6.0;
                    let er = Rect::new(x0, y, w.max(120.0), rh);
                    self.rename_editor(ui, er, name, &mut text, ev);
                }
    }

    fn rename_editor(&mut self, ui: &mut Ui, er: Rect, name: String, text: &mut String, ev: &mut Vec<PanelEvent>) {
        let rid = self.id.with("rename");
        let first = !ui.has_focus(rid);
        let is_dir = self.entries.iter().any(|e| e.name == name && e.is_dir);
        if first {
            ui.request_focus(rid);
            crate::dialogs::select_name(ui, rid, text, is_dir);
        }
        // not "copy" and "move" while a name is typed
        crate::dialogs::name_keys(ui, rid, text, is_dir);
        let resp = ui.text_edit(rid, er, text);
        if resp.submitted {
            if let Some(e) = self.entries.iter().find(|e| e.name == name).cloned() && *text != name && !text.is_empty() { ev.push(PanelEvent::Rename(e, text.clone())); }
            ev.push(PanelEvent::Focus);
        } else if ui.key(Key::Escape, Mods::NONE) || (resp.lost_focus && !first) { ev.push(PanelEvent::Focus); }
        else { self.renaming = Some((name, std::mem::take(text))); }
    }

    fn draw_brief(&mut self, ui: &mut Ui, r: Rect, focused: bool, ev: &mut Vec<PanelEvent>) {
        let t = ui.theme().clone();
        ui.frame_sunken(r, false);
        let bg = Color::from_hex(&config::s("color_bg")).unwrap_or(t.base);
        ui.fill_rounded(r.shrink(1.0), bg, t.radius - 1.0);
        if focused { ui.stroke_rounded(r, t.highlight, 1.0, t.radius); }
        let inner = r.shrink(5.0);
        let thumbs = self.mode == Mode::Thumbs;
        let fs = ui.font_size();
        let (cw, ch) = if thumbs { (120.0f32, 120.0f32) } else {
            let w = self.entries.iter().take(400).map(|e| text_width(FontId::Sans, fs, &e.name)).fold(80.0f32, f32::max).min(280.0) + 30.0;
            (w, ui.row_height())
        };
        let (sb_r, area) = inner.cut_bottom(if thumbs { 0.0 } else { 12.0 });
        let (vsb_r, area) = if thumbs { area.cut_right(12.0) } else { (Rect::new(0.0, 0.0, 0.0, 0.0), area) };
        let n = self.entries.len();
        let (rows, cols) = if thumbs { (((area.h / ch) as usize).max(1), ((area.w / cw) as usize).max(1)) } else { (((area.h / ch) as usize).max(1), ((area.w / cw) as usize).max(1)) };
        self.brief_rows = rows; self.brief_cols = cols;
        // keyboard
        if focused && n > 0 {
            let page = rows * cols;
            for (i, k, m) in ui.pending_keys() {
                if m.ctrl || m.alt { continue; }
                let c = self.table.cursor;
                let new = if thumbs { match k {
                    Key::Up => Some(c.saturating_sub(cols)), Key::Down => Some((c + cols).min(n - 1)), Key::Left => Some(c.saturating_sub(1)), Key::Right => Some((c + 1).min(n - 1)),
                    Key::PageUp => Some(c.saturating_sub(page)), Key::PageDown => Some((c + page).min(n - 1)), Key::Home => Some(0), Key::End => Some(n - 1), _ => None } }
                else { match k {
                    Key::Up => Some(c.saturating_sub(1)), Key::Down => Some((c + 1).min(n - 1)), Key::Left => Some(c.saturating_sub(rows)), Key::Right => Some((c + rows).min(n - 1)),
                    Key::PageUp => Some(c.saturating_sub(page.saturating_sub(1).max(1))), Key::PageDown => Some((c + page.saturating_sub(1).max(1)).min(n - 1)),
                    Key::Home => Some(0), Key::End => Some(n - 1), _ => None } };
                if let Some(nc) = new { if !m.shift { self.table.cursor = nc; ui.consume_key(i); } }
                else if k == Key::Enter && m == Mods::NONE { ui.consume_key(i); ev.push(PanelEvent::Open(c)); }
            }
        }
        // scrolling: table.scroll is the first visible column (brief) / row (thumbs)
        let (unit, per) = if thumbs { (cols, rows) } else { (rows, cols) };
        // follow the cursor when it moved or the layout changed, otherwise the wheel could not scroll away from it
        let seen = (self.table.cursor, unit, per);
        if seen != self.brief_seen { self.brief_seen = seen; self.show_cursor(); }
        let lines = n.div_ceil(unit);
        self.table.scroll = self.table.scroll.min(lines.saturating_sub(per));
        let (wx, wy) = ui.take_wheel(r);
        let wheel = if thumbs { wy } else if wx != 0.0 { wx } else { wy };
        if wheel != 0.0 { let d = if wheel > 0.0 { -1 } else { 1 } * if thumbs { 1 } else { 1 }; self.table.scroll = (self.table.scroll as i64 + d).clamp(0, lines.saturating_sub(per) as i64) as usize; }
        let mut off = self.table.scroll as f32;
        if thumbs { if ui.scrollbar_v(self.id.with("vsb"), vsb_r, &mut off, lines as f32, per as f32) { self.table.scroll = off as usize; } }
        else if ui.scrollbar_h(self.id.with("hsb"), sb_r, &mut off, lines as f32, per as f32) { self.table.scroll = off as usize; }
        let resp = ui.interact(area, self.id.with("brief"));
        let mut tr_ = TableResponse { response: resp, ..Default::default() };
        let hit = |mx: f32, my: f32, scroll: usize| -> Option<usize> {
            if !area.contains(mx, my) { return None; }
            let cx = ((mx - area.x) / cw) as usize; let cy = ((my - area.y) / ch) as usize;
            if cx >= cols || cy >= rows { return None; }
            let i = if thumbs { (scroll + cy) * cols + cx } else { (scroll + cx) * rows + cy };
            (i < n).then_some(i)
        };
        if let Some((mx, my)) = ui.mouse() {
            let h = hit(mx, my, self.table.scroll);
            if resp.pressed && let Some(i) = h { tr_.clicked = Some(i); tr_.mods = resp.mods; }
            if resp.double_clicked { tr_.double_clicked = h; }
            if resp.right_clicked { tr_.right_clicked = Some(h); if let Some(i) = h { self.table.cursor = i; } }
            if resp.dragging && h.is_some() && resp.drag_delta != (0.0, 0.0) { tr_.drag_started = h; }
            tr_.row_under_mouse = h;
        }
        if let Some(i) = tr_.clicked && !(tr_.mods.ctrl || tr_.mods.shift) { self.table.cursor = i; }
        let prev_cursor = self.table.cursor;
        self.handle_list_response(ui, &tr_, ev);
        if let Some(i) = tr_.clicked && (tr_.mods.ctrl || tr_.mods.shift) { self.table.cursor = i; }
        let _ = prev_cursor;
        // paint
        let isz = if thumbs { 88 } else { (ch - 4.0).max(12.0) as u32 };
        for vi in 0..rows * cols {
            let (cx, cy) = if thumbs { (vi % cols, vi / cols) } else { (vi / rows, vi % rows) };
            let i = if thumbs { (self.table.scroll + cy) * cols + cx } else { (self.table.scroll + cx) * rows + cy };
            if i >= n { continue; }
            let cell = Rect::new(area.x + cx as f32 * cw, area.y + cy as f32 * ch, cw - 2.0, ch);
            let sel = i == self.table.cursor;
            let e = self.entries[i].clone();
            if sel {
                let cc = Color::from_hex(&config::s("color_cursor")).unwrap_or(t.selection);
                if focused { ui.fill_rounded(cell, cc, t.radius - 2.0); } else { ui.stroke_rounded(cell.shrink(0.5), t.dark.with_alpha(150), 1.0, t.radius - 2.0); }
            }
            let (c, font) = self.entry_colors(ui, &e, sel && focused);
            if thumbs {
                let img = if (icons::is_image(&e.name) || crate::model::is_model(&e.name)) && !e.is_dir && self.fs.is_local() { icons::thumb(&e.path, e.mtime, ui).flatten() } else { None }.or_else(|| self.icon_for(&e, 64));
                if let Some(img) = img {
                    let (w, h) = img.fit(isz as f32, isz as f32, 1.0);
                    ui.image(Rect::new(cell.x + (cell.w - w) / 2.0, cell.y + 4.0 + (isz as f32 - h) / 2.0, w, h), &img);
                }
                let label = elide(font, fs - 1.0, if e.is_up() { ".." } else { &e.name }, cell.w - 4.0);
                ui.text_in(Rect::new(cell.x, cell.y + isz as f32 + 6.0, cell.w, ch - isz as f32 - 8.0), &label, font, fs - 1.0, c, 0.5);
            } else {
                let mut x = cell;
                if let Some(img) = self.icon_for(&e, isz) { let (a, b) = x.cut_left(isz as f32 + 6.0); ui.image(Rect::new(a.x + 2.0, a.y + (a.h - isz as f32) / 2.0, isz as f32, isz as f32), &img); x = b; }
                let s = elide(font, fs, if e.is_up() { ".." } else { &e.name }, x.w - 2.0);
                ui.text_in(x, &s, font, fs, c, 0.0);
            }
        }
        // inline rename
        if let Some((name, mut text)) = self.renaming.take()
            && let Some(i) = self.row_of(&name) {
                let (cx, cy) = if thumbs { (i % cols, i / cols) } else { (i / rows, i % rows) };
                let (cx, cy) = if thumbs { (cx, cy.saturating_sub(self.table.scroll)) } else { (cx.saturating_sub(self.table.scroll), cy) };
                let er = Rect::new(area.x + cx as f32 * cw + if thumbs { 0.0 } else { isz as f32 + 6.0 }, area.y + cy as f32 * ch + if thumbs { isz as f32 + 4.0 } else { 0.0 }, cw.max(160.0), ui.row_height());
                self.rename_editor(ui, er, name, &mut text, ev);
            }
    }

    fn draw_tree(&mut self, ui: &mut Ui, r: Rect, focused: bool, ev: &mut Vec<PanelEvent>) {
        // folder tree of the local file system; the current folder and its parents are open
        let Fs::Local = self.fs else { return self.draw_full(ui, r, focused, ev) };
        let mut p = self.inner.clone();
        loop { self.tree_open.insert(p.clone()); if util::is_root(&p) { break; } p = util::parent_dir(&p); }
        let root = p;
        let mut rows: Vec<(String, usize, bool)> = Vec::new();
        let show_hidden = config::b("show_hidden");
        fn walk(p: &str, depth: usize, open: &HashSet<String>, hidden: bool, out: &mut Vec<(String, usize, bool)>) {
            let is_open = open.contains(p);
            out.push((p.to_string(), depth, is_open));
            if !is_open || out.len() > 5000 { return; }
            for s in subfolders(p, hidden).iter() { walk(&crate::util::join(p, s), depth + 1, open, hidden, out); }
        }
        walk(&root, 0, &self.tree_open, show_hidden, &mut rows);
        if let Some(i) = rows.iter().position(|x| x.0 == self.inner) && self.tree_state.cursor != i && !ui.any_active() { self.tree_state.cursor = i; self.tree_state.ensure_visible(((r.h / ui.row_height()) as usize).max(1)); }
        let rh = ui.row_height();
        let mut cols = [Column::new(tr("Folder"), r.w)];
        let opts = TableOpts { header: false, row_height: rh, focused, show_cursor: true, alt_rows: false, grid: false, sort: None, keyboard: focused };
        let isz = (rh - 4.0) as u32;
        let rr = &rows;
        let mut toggles: Vec<String> = Vec::new();
        let mut cell = |ui: &mut Ui, row: usize, _c: usize, cr: Rect, sel: bool| {
            let (p, d, open) = &rr[row];
            let x = cr.x + 4.0 + *d as f32 * 16.0;
            let t = ui.theme().clone();
            let fg = if sel { t.selection_text } else { t.text };
            let fs = ui.font_size();
            ui.text_in(Rect::new(x, cr.y, 14.0, cr.h), if *open { "▾" } else { "▸" }, FontId::Sans, fs, fg, 0.5);
            if ui.interact(Rect::new(x, cr.y, 14.0, cr.h), Id::new(("tree-tog", p)) ).clicked { toggles.push(p.clone()); }
            if let Some(img) = icons::folder(isz) { ui.image(Rect::new(x + 16.0, cr.y + 2.0, isz as f32, isz as f32), &img); }
            let name = if util::is_root(p) { p.clone() } else { util::basename(p) };
            ui.text_in(Rect::new(x + 22.0 + isz as f32, cr.y, cr.right() - x - 22.0 - isz as f32, cr.h), &name, FontId::Sans, fs, fg, 0.0);
        };
        let resp = ui.table(self.id.with("tree"), r, &mut cols, rows.len(), &mut self.tree_state, &opts, &mut cell);
        for p in toggles { if !self.tree_open.remove(&p) { self.tree_open.insert(p); } }
        if resp.response.pressed { ev.push(PanelEvent::Focus); }
        if focused {
            if ui.key(Key::Right, Mods::NONE) && let Some(x) = rows.get(self.tree_state.cursor) { self.tree_open.insert(x.0.clone()); }
            if ui.key(Key::Left, Mods::NONE) && let Some(x) = rows.get(self.tree_state.cursor) && !self.tree_open.remove(&x.0) { ev.push(PanelEvent::GoTo(util::parent_dir(&x.0))); }
        }
        if (resp.cursor_moved || resp.clicked.is_some())
            && let Some(x) = rows.get(self.tree_state.cursor) && x.0 != self.inner { ev.push(PanelEvent::GoTo(x.0.clone())); }
        if resp.activated.is_some() { ev.push(PanelEvent::TreeEnter); }
        if let Some(r) = resp.right_clicked { let _ = r; ev.push(PanelEvent::Context(None)); }
    }
}

/// Names of the folders in `dir`, sorted. Kept for two seconds: the tree asks for all open folders in every frame.
fn subfolders(dir: &str, hidden: bool) -> std::rc::Rc<Vec<String>> {
    type Known = std::collections::HashMap<(String, bool), (Instant, std::rc::Rc<Vec<String>>)>;
    thread_local! { static CACHE: std::cell::RefCell<Known> = Default::default(); }
    let key = (dir.to_string(), hidden);
    if let Some(v) = CACHE.with(|c| c.borrow().get(&key).filter(|x| x.0.elapsed() < Duration::from_secs(2)).map(|x| x.1.clone())) { return v; }
    let ns = util::NameSort::new();
    let mut subs: Vec<(String, String)> = std::fs::read_dir(dir).map(|rd| rd.flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        if !hidden && n.starts_with('.') { return None; }
        // only links need another call
        let t = e.file_type().ok()?;
        (t.is_dir() || (t.is_symlink() && e.path().is_dir())).then(|| (ns.key(&n), n))
    }).collect()).unwrap_or_default();
    subs.sort_by(|a, b| ns.cmp(&a.0, &b.0));
    let v = std::rc::Rc::new(subs.into_iter().map(|x| x.1).collect::<Vec<_>>());
    CACHE.with(|c| { let mut c = c.borrow_mut(); if c.len() > 500 { c.clear(); } c.insert(key, (Instant::now(), v.clone())); });
    v
}

pub fn quick_match(e: &Entry, pat: &str, kind: &str) -> bool {
    if e.is_up() || (kind == "files" && e.is_dir) || (kind == "dirs" && !e.is_dir) { return false; }
    util::fnmatch(&e.name.to_lowercase(), pat)
}

pub fn tree_size(path: &str, stop: &dyn Fn() -> bool) -> u64 {
    let mut total = 0;
    let mut stack = vec![path.to_string()];
    while let Some(d) = stack.pop() {
        if stop() { return total; }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() { stack.push(e.path().to_string_lossy().into_owned()); } else { total += m.len(); }
        }
    }
    total
}
