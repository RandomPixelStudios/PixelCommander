//! Persistent configuration, stored as JSON in the same file the Python version used
//! (~/.config/pixelcommander/config.json, %APPDATA%\pixelcommander on Windows, next to the .exe when portable).
use serde_json::{json, Map, Value};
use std::{cell::RefCell, path::PathBuf};


fn exe_dir() -> Option<PathBuf> { std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf()) }

pub fn portable() -> bool { cfg!(windows) && exe_dir().is_some_and(|d| d.join("portable").exists()) }

/// Settings of a test: always below the temporary folder, one per test thread, never those of the user.
#[cfg(test)]
pub fn config_dir() -> PathBuf {
    std::env::temp_dir().join(format!("pc-test-{}-config", std::process::id())).join(format!("{:?}", std::thread::current().id())).join("pixelcommander")
}

#[cfg(not(test))]
pub fn config_dir() -> PathBuf {
    if portable() { return exe_dir().unwrap().join("settings"); }
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home).join("pixelcommander");
    }
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("pixelcommander")
}

pub fn home() -> PathBuf { dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")) }

pub fn config_file() -> PathBuf { config_dir().join("config.json") }

fn buttons(list: &[(&str, &str)]) -> Value {
    Value::Array(list.iter().map(|(c, t)| json!([c, "", t])).collect())
}

pub fn default_buttons() -> Value {
    buttons(&[
        ("cm_RereadSource", "Refresh"), ("-", ""), ("cm_BriefView", "Brief view"), ("cm_FullView", "Full view"),
        ("cm_ThumbnailsView", "Thumbnails"), ("cm_TreeView", "Folder tree"), ("cm_QuickView", "Quick view"), ("-", ""),
        ("cm_View", "View"), ("cm_Edit", "Edit"), ("cm_Copy", "Copy"), ("cm_RenMov", "Move/rename"), ("cm_MkDir", "New folder"),
        ("cm_Delete", "Delete"), ("-", ""), ("cm_SelectAll", "Mark all"), ("cm_InvertSelection", "Invert selection"),
        ("cm_CopyNamesToClip", "Copy file names"), ("-", ""), ("cm_PackFiles", "Pack"), ("cm_UnpackFiles", "Unpack"), ("-", ""),
        ("cm_SearchFor", "Find files"), ("cm_MultiRenameFiles", "Multi-rename"), ("cm_CompareDirs", "Compare folders"),
        ("cm_SyncDirs", "Synchronize folders"), ("cm_CompareFilesByContent", "Compare by content"),
        ("cm_CalcSpace", "Calculate occupied space"), ("-", ""), ("cm_DirHotlist", "Folder hotlist"), ("cm_SwapPanels", "Swap panels"),
        ("cm_TargetEqualSource", "Target = source"), ("cm_OpenNewTab", "New tab"), ("-", ""),
        ("cm_ConnectNetwork", "FTP/network connection"), ("cm_DisconnectNetwork", "Disconnect"), ("-", ""),
        ("cm_OpenTerminal", "Open terminal"), ("cm_ConfigShowHidden", "Hidden files"), ("cm_Config", "Settings"),
    ])
}

fn defaults() -> Map<String, Value> {
    let v = json!({
        "show_hidden": false, "dirs_first": true, "confirm_delete": true, "use_trash": true, "confirm_overwrite": true,
        "quicksearch_mode": "alt", "editor": "", "viewer": "", "terminal": "", "font_family": "", "font_size": 0,
        "date_format": "yyyy-MM-dd HH:mm", "size_format": "bytes", "show_buttonbar": true, "show_drivebar": true,
        "show_cmdline": true, "show_fkeys": true, "show_tabs_always": false, "show_icons": true, "mark_with_right_mouse": false,
        "geometry": null, "splitter": null, "left": {"tabs": [], "active": 0}, "right": {"tabs": [], "active": 0},
        "active_panel": "left", "hotlist": [], "cmd_history": [], "search_history": [], "rename_history": [],
        "buttons": default_buttons(), "user_hotkeys": {}, "columns": [190, 50, 84, 130, 80],
        "show_drivebuttons": true, "show_dotdot": true, "natural_sort": true, "case_sensitive_sort": false, "alt_rows": false,
        "col_ext": true, "col_size": true, "col_date": true, "col_attr": true, "theme": "system", "color_mark": "",
        "color_text": "", "color_bg": "", "color_cursor": "", "color_cursor_text": "", "confirm_exit": false,
        "check_updates_on_start": true, "confirm_drop": true, "dblclick_up": true, "space_moves_down": false,
        "use_internal_editor": true, "editor_wrap": false, "editor_line_numbers": true, "editor_tab_width": 4,
        "editor_font_size": 0, "lister_wrap": true, "lister_line_numbers": false, "lister_font_size": 0,
        "image_strip": false, "image_info": false, "image_enlarge": false, "slideshow_seconds": 5, "start_left": "", "start_right": "", "drive_letters": {},
        "qs_mode_v2": false, "qs_show_dialog": true, "qs_match_begin": true, "qs_match_end": false, "qs_filter": false,
        "qs_kind": "both", "select_all_dirs": true, "select_group_dirs": false, "plusminus_main": true,
        "internal_image_viewer": true, "enter_opens_archives": true, "language": "", "net_history": [], "net_servers": [], "sync_subfolders": true, "select_history": [],
    });
    match v { Value::Object(m) => m, _ => unreachable!() }
}

/// `dirty`: settings changed since they were read or saved. Only these are written, so that two open windows
/// do not take each other's changes back (tabs, locks, hotlist).
pub struct Config { data: Map<String, Value>, dirty: std::collections::HashSet<String> }

fn read_map(p: &std::path::Path) -> Option<Map<String, Value>> {
    match serde_json::from_str(&std::fs::read_to_string(p).ok()?) { Ok(Value::Object(m)) => Some(m), _ => None }
}
fn backup_file() -> PathBuf { config_dir().join("config.json.bak") }

thread_local! { static CFG: RefCell<Config> = RefCell::new(Config::load()); }

fn first_installed(cands: &[&str], fallback: &str) -> String {
    cands.iter().find(|c| which(c.split(' ').next().unwrap()).is_some()).map(|s| s.to_string()).unwrap_or_else(|| fallback.to_string())
}

/// Find a program on PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(name);
    if p.is_absolute() { return p.is_file().then_some(p); }
    let exts: Vec<String> = if cfg!(windows) { std::env::var("PATHEXT").unwrap_or(".EXE;.BAT;.CMD;.COM".into()).split(';').map(|s| s.to_lowercase()).collect() } else { vec![String::new()] };
    for dir in std::env::split_paths(&std::env::var_os("PATH")?) {
        for e in &exts {
            let c = dir.join(format!("{name}{e}"));
            if c.is_file() { return Some(c); }
        }
        if cfg!(windows) { let c = dir.join(name); if c.is_file() { return Some(c); } }
    }
    None
}

impl Config {
    pub fn reload() -> Self { Self::load() }
    fn load() -> Self {
        let mut data = defaults();
        if config_file().exists() {
            // damaged (crash or power failure while saving): the last good one
            if let Some(m) = read_map(&config_file()).or_else(|| read_map(&backup_file())) { data.extend(m); }
        } else {
            // renamed from SpeedCommander: take over the old settings once
            let old = config_dir().parent().map(|p| p.join("speedcommander").join("config.json"));
            if let Some(Ok(s)) = old.map(std::fs::read_to_string)
                && let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&s) { for (k, v) in m { data.insert(k, v); } }
        }
        let mut c = Config { data, dirty: Default::default() };
        if !c.b("qs_alt_only") { c.set("quicksearch_mode", "alt"); c.set("qs_alt_only", true); }
        if !c.b("qs_tc_dialog") { c.set("qs_show_dialog", true); c.set("qs_tc_dialog", true); }
        // it was on for everybody and is stored in every old file
        if !c.b("space_stays") { c.set("space_moves_down", false); c.set("space_stays", true); }
        if cfg!(windows) {
            if c.s("editor").is_empty() { c.set("editor", "notepad"); }
            if c.s("terminal").is_empty() { c.set("terminal", "cmd"); }
        }
        if c.s("editor").is_empty() {
            let e = first_installed(&["gnome-text-editor", "gedit", "kate", "kwrite", "mousepad", "xed", "pluma", "featherpad", "geany", "code"], "xdg-open");
            c.set("editor", e);
        }
        if c.s("terminal").is_empty() {
            let t = first_installed(&["x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "mate-terminal", "tilix", "kitty", "alacritty", "lxterminal", "xterm"], "xterm");
            c.set("terminal", t);
        }
        c
    }
    pub fn get(&self, k: &str) -> &Value { self.data.get(k).unwrap_or(&Value::Null) }
    pub fn b(&self, k: &str) -> bool { match self.get(k) { Value::Bool(b) => *b, Value::Number(n) => n.as_i64() != Some(0), Value::String(s) => !s.is_empty(), _ => false } }
    pub fn s(&self, k: &str) -> String { match self.get(k) { Value::String(s) => s.clone(), Value::Null => String::new(), v => v.to_string() } }
    pub fn i(&self, k: &str) -> i64 { self.get(k).as_i64().or_else(|| self.get(k).as_f64().map(|f| f as i64)).unwrap_or(0) }
    pub fn set(&mut self, k: &str, v: impl Into<Value>) {
        let v = v.into();
        if self.data.get(k) != Some(&v) { self.dirty.insert(k.to_string()); self.data.insert(k.to_string(), v); }
    }
    pub fn save(&mut self) {
        let dir = config_dir();
        let _ = std::fs::create_dir_all(&dir);
        let out = match read_map(&config_file()) {
            Some(mut disk) => {
                if self.dirty.is_empty() { return; }
                for k in &self.dirty { if let Some(v) = self.data.get(k) { disk.insert(k.clone(), v.clone()); } }
                let _ = std::fs::copy(config_file(), backup_file());
                disk
            }
            None => self.data.clone(),
        };
        let tmp = dir.join(format!("config.json.{}.tmp", std::process::id()));
        let write = |s: String| -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(s.as_bytes())?;
            // on the disk before it replaces the old file, otherwise a power failure can leave an empty one
            f.sync_all()?; drop(f);
            std::fs::rename(&tmp, config_file())
        };
        if let Ok(s) = serde_json::to_string_pretty(&Value::Object(out)) && write(s).is_ok() { self.dirty.clear(); }
    }
    pub fn push_history(&mut self, k: &str, v: &str, limit: usize) {
        if v.is_empty() { return; }
        let mut h: Vec<Value> = self.get(k).as_array().cloned().unwrap_or_default();
        h.retain(|x| x.as_str() != Some(v));
        h.insert(0, Value::String(v.to_string()));
        h.truncate(limit);
        self.set(k, Value::Array(h));
    }
    pub fn strings(&self, k: &str) -> Vec<String> {
        self.get(k).as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
    }
}

/// Read access to the configuration.
pub fn with<R>(f: impl FnOnce(&Config) -> R) -> R { CFG.with(|c| f(&c.borrow())) }
/// Write access to the configuration.
pub fn with_mut<R>(f: impl FnOnce(&mut Config) -> R) -> R { CFG.with(|c| f(&mut c.borrow_mut())) }
pub fn b(k: &str) -> bool { with(|c| c.b(k)) }
pub fn s(k: &str) -> String { with(|c| c.s(k)) }
pub fn i(k: &str) -> i64 { with(|c| c.i(k)) }
pub fn get(k: &str) -> Value { with(|c| c.get(k).clone()) }
pub fn set(k: &str, v: impl Into<Value>) { with_mut(|c| c.set(k, v)) }
pub fn save() { with_mut(|c| c.save()) }
pub fn push_history(k: &str, v: &str, limit: usize) { with_mut(|c| c.push_history(k, v, limit)) }
pub fn strings(k: &str) -> Vec<String> { with(|c| c.strings(k)) }
