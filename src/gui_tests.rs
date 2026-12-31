//! The whole app without a screen: keys and clicks go in, files and drawn text are checked.
use crate::{app::PixelApp, config, util, util::launched};
use pixelui::Headless;
use std::{fs, path::{Path, PathBuf}, time::{Duration, Instant}};

pub struct Gui { h: Headless<PixelApp>, dir: PathBuf }
impl std::ops::Deref for Gui { type Target = Headless<PixelApp>; fn deref(&self) -> &Self::Target { &self.h } }
impl std::ops::DerefMut for Gui { fn deref_mut(&mut self) -> &mut Self::Target { &mut self.h } }
impl Drop for Gui {
    fn drop(&mut self) {
        // only the folder made in `with`
        if self.dir.parent() == Some(std::env::temp_dir().as_path()) && self.dir.to_string_lossy().contains("pc-test-") { let _ = fs::remove_dir_all(&self.dir); }
    }
}

impl Gui {
    /// Left panel in `l`, right panel in `r`; `files` are (path, contents), a path ending in "/" is a folder.
    fn new(name: &str, files: &[(&str, &str)]) -> Gui { Self::with(name, files, || {}) }
    fn with(name: &str, files: &[(&str, &str)], setup: impl FnOnce()) -> Gui {
        // the time makes the name new, so nothing has to be deleted first
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pc-test-{}-{t}-{name}", std::process::id()));
        for d in ["l", "r"] { fs::create_dir_all(dir.join(d)).unwrap(); }
        for (p, t) in files {
            let q = dir.join(p);
            if p.ends_with('/') { fs::create_dir_all(q).unwrap(); } else { fs::create_dir_all(q.parent().unwrap()).unwrap(); fs::write(q, t).unwrap(); }
        }
        config::set("check_updates_on_start", false); config::set("setup_done", true);
        for (k, v) in [("language", "en"), ("theme", "light"), ("terminal", "xterm"), ("editor", "myedit")] { config::set(k, v); }
        crate::i18n::set_language("en");
        setup();
        let args = ["l", "r"].map(|d| dir.join(d).to_string_lossy().into_owned());
        let app = PixelApp::new(pixelui::Waker::dummy(), &args);
        Gui { h: Headless::new(app, 1150.0, 740.0), dir }
    }
    fn p(&self, rel: &str) -> String { self.dir.join(rel).to_string_lossy().into_owned() }
    fn read(&self, rel: &str) -> String { fs::read_to_string(self.dir.join(rel)).unwrap_or_else(|e| format!("<{e}>")) }
    fn exists(&self, rel: &str) -> bool { self.dir.join(rel).exists() }
    fn cur(&self) -> String { self.app.ap().current().map(|e| e.name.clone()).unwrap_or_default() }
    fn here(&self) -> String { self.app.ap().inner.clone() }
    fn marked(&self) -> Vec<String> { let mut v: Vec<String> = self.app.ap().marked.iter().cloned().collect(); v.sort(); v }
    fn select(&mut self, name: &str) { let a = self.app.active; self.h.app.sides[a].cur_mut().select_name(name); self.frame(); assert_eq!(self.cur(), name); }
    /// Type a command into the command line, as a user can do with every cm_ command.
    fn cmd(&mut self, c: &str) { self.h.app.cmdline = c.into(); self.key("Enter"); }
    /// Draw until `f` holds.
    fn wait(&mut self, what: &str, f: impl Fn(&Gui) -> bool) {
        let t = Instant::now();
        while !f(self) {
            assert!(t.elapsed() < Duration::from_secs(8), "timeout: {what}; on screen: {:?}", self.texts().iter().map(|t| t.0.clone()).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(3)); self.frame();
        }
        self.frame(); self.frame();
    }
    fn idle(&mut self) { self.wait("jobs", |g| g.app.jobs.is_empty()); }
    fn title(&self) -> String { self.app.dialogs.last().map(|d| d.title.clone()).unwrap_or_default() }
}

const EMPTY_ZIP: &str = "PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

// ------------------------------------------------------------ bugs found by using everything once

#[test]
fn rename_question_does_not_overwrite() {
    let mut g = Gui::new("ovr", &[("l/a.txt", "new"), ("r/a.txt", "old")]);
    g.select("a.txt"); g.key("F5"); g.key("Enter");
    g.wait("question", |g| g.shows("Rename…"));
    assert!(g.click("Rename…"));
    assert_eq!(g.title(), "Rename");
    g.key("Ctrl+A"); g.type_text("b.txt"); g.key("Enter");
    g.idle();
    assert_eq!((g.read("r/a.txt"), g.read("r/b.txt")), ("old".into(), "new".into()));
}

#[test]
fn enter_confirms_every_dialog() {
    let mut g = Gui::new("enter", &[("l/a.txt", "hello"), ("l/z.zip", EMPTY_ZIP)]);
    let mut bad = Vec::new();
    for c in ["cm_Copy", "cm_PackFiles", "cm_UnpackFiles", "cm_SplitFile", "cm_ConfigHotlist", "cm_MkDir", "cm_SelectGroup", "cm_UserFilter", "cm_Config", "cm_About", "cm_Keyboard", "cm_Properties", "cm_ChangeAttributes"] {
        g.select(if c == "cm_UnpackFiles" { "z.zip" } else { "a.txt" });
        g.cmd(c);
        assert_eq!(g.app.dialogs.len(), 1, "{c} opens");
        let t = g.title();
        g.key("Enter");
        // "Split file" is also the title of the message at the end
        if g.title() == t && g.message().is_empty() { bad.push(c); }
        g.idle(); while !g.app.dialogs.is_empty() { g.key("Esc"); }
    }
    fs::remove_file(g.p("r/a.txt")).unwrap(); g.select("a.txt"); g.cmd("cm_CreateLink"); g.key("Enter"); g.idle(); assert!(g.exists("r/a.txt"));
    // an Enter closes only the dialog it was pressed in, not the message that follows
    g.type_text("cd nowhere"); g.key("Enter"); assert!(!g.app.dialogs.is_empty() || !launched::take().is_empty()); while !g.app.dialogs.is_empty() { g.key("Esc"); }
    assert!(bad.is_empty(), "Enter does nothing in {bad:?}");
}

#[test]
fn connection_error_is_visible() {
    let mut g = Gui::new("neterr", &[]);
    g.cmd("cm_ConnectNetwork");
    g.type_text("127.0.0.1");
    assert!(g.click("22")); g.type_text("1"); g.key("Enter");
        g.wait("result", |g| g.app.dialogs.len() > 1);
    assert_eq!(g.title(), "Connection failed");
}

#[test]
fn double_click_on_empty_space_goes_up() {
    let mut g = Gui::new("dblup", &[("l/sub/x", "")]);
    g.select("sub"); g.key("Enter");
    assert_eq!(g.here(), g.p("l/sub"));
    g.double_click_at(300.0, 500.0);
    assert_eq!(g.here(), g.p("l"));
    config::set("dblclick_up", false);
    g.double_click_at(300.0, 500.0);
    assert_eq!(g.here(), g.p("l"));
}

#[test]
fn drop_without_question_when_switched_off() {
    let mut g = Gui::new("drop", &[("l/a", "1"), ("x/b", "2")]);
    config::set("confirm_drop", false);
    g.move_mouse(300.0, 500.0);
    let p = PathBuf::from(g.p("x/b"));
    g.drop_files(vec![p]);
    g.idle();
    assert!(g.app.dialogs.is_empty(), "{}", g.title());
    assert_eq!(g.read("l/b"), "2"); assert!(g.exists("x/b"));
}

#[test]
fn locked_tab_keeps_its_folder() {
    let mut bad = Vec::new();
    for how in ["Backspace", "Ctrl+PgUp", "Ctrl+/", "up", "home", "root", "path"] {
        let mut g = Gui::new("lock", &[("l/sub/x", "")]);
        g.select("sub"); g.key("Enter"); g.cmd("cm_LockTab");
        let loc = g.p("l/sub");
        match how {
            // buttons right of the path, from the right edge: up, home, root, history
            "up" | "home" | "root" => { let i = ["up", "home", "root"].iter().position(|x| *x == how).unwrap(); let (_, y) = g.find("sub").unwrap(); g.click_at(570.0 - 14.0 - 28.0 * i as f32, y); }
            "path" => assert!(g.click("l")),
            k => g.key(k),
        }
        let tabs = &g.app.sides[0].tabs;
        if tabs.len() != 2 || !tabs.iter().any(|t| t.locked && t.inner == loc) { bad.push((how, tabs.iter().map(|t| t.inner.clone()).collect::<Vec<_>>())); }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn locked_tab_returns_to_its_folder() {
    let mut g = Gui::new("lock-back", &[("l/sub/deep/x", ""), ("l/other/x", "")]);
    let (other, sub) = (g.p("l/other"), g.p("l/sub"));
    g.key("Ctrl+T"); g.key("Ctrl+Tab"); g.select("other"); g.key("Enter"); g.key("Ctrl+Tab"); g.select("sub"); g.key("Enter"); g.cmd("cm_LockTabNav");
    let here = |g: &Gui| g.app.sides[0].cur().inner.clone();
    // folder changes stay in the tab as long as it is open, also when the other panel is used
    g.select("deep"); g.key("Enter"); g.key("Tab"); g.key("Tab"); g.frame();
    assert_eq!((here(&g), g.tabs(0).len()), (g.p("l/sub/deep"), 2));
    // the tab shows that it is not in its folder, until it is back there
    assert!(g.find("+* sub").is_some()); g.key("Backspace"); g.frame(); assert!(g.find("+* sub").is_none() && g.find("+ sub").is_some());
    g.select("deep"); g.key("Enter"); g.frame();
    // with the keyboard
    g.key("Ctrl+Tab"); g.frame(); assert_eq!(here(&g), other);
    g.key("Ctrl+Tab"); g.frame(); assert_eq!(here(&g), sub);
    // with the mouse
    g.select("deep"); g.key("Enter"); g.frame(); assert!(g.click("other")); g.frame(); assert_eq!(here(&g), other);
    assert!(!g.shows("+ deep"), "the tab keeps the name of its folder"); assert!(g.click("+* sub")); g.frame(); assert_eq!(here(&g), sub);
    // it is saved together with the folder
    g.select("deep"); g.key("Enter");
    let t = &g.app.tabs_state()[0]["tabs"][1];
    assert_eq!((t["location"].as_str(), t["lock_dir"].as_str()), (Some(g.p("l/sub/deep").as_str()), Some(sub.as_str())));
    // swapping the panels is no change of the tab
    g.key("Ctrl+U"); g.frame(); assert_eq!(g.side(1), g.p("l/sub/deep")); g.key("Ctrl+U"); g.frame();
    // unlocked: stays where it is
    g.app.active = 0; g.cmd("cm_LockTabNav"); g.key("Ctrl+Tab"); g.key("Ctrl+Tab"); g.frame(); assert_eq!(here(&g), g.p("l/sub/deep"));
}

#[test]
fn exit_asks_when_wanted() {
    let mut g = Gui::new("exit", &[]);
    config::set("confirm_exit", true);
    g.key("Alt+F4");
    assert!(!g.quit_requested());
    assert_eq!(g.title(), "Exit");
    g.key("Enter");
    assert!(g.quit_requested());
}

#[test]
fn own_button_starts_a_program() {
    let mut g = Gui::with("button", &[("l/pic", "")], || config::set("buttons", serde_json::json!([["gimp %s", "", "Gimp"]])));
    g.select("pic");
    launched::take();
    g.click_at(24.0, 53.0);
    assert_eq!(launched::take(), [format!("gimp|{}", g.p("l/pic"))]);
}

#[test]
fn german_star_key_inverts() {
    let mut g = Gui::new("star", &[("l/a", ""), ("l/b", "")]);
    g.key_text("Shift++", "*");
    assert_eq!((g.title().as_str(), g.marked()), ("", vec!["a".to_string(), "b".into()]));
}

#[test]
fn space_goes_into_a_started_command() {
    let mut g = Gui::new("space", &[("l/a", "")]);
    g.type_text("ls"); g.key("Tab"); g.key("Space");
    assert_eq!(g.app.cmdline, "ls ");
}

#[test]
fn hidden_command_line_shows_what_is_typed() {
    let mut g = Gui::new("nocmd", &[("l/a", "")]);
    config::set("show_cmdline", false);
    g.type_text("cd sub");
    assert!(g.app.cmdline.is_empty() || g.shows("cd sub"), "typed blindly: {}", g.app.cmdline);
}

#[test]
fn sizes_of_two_folders() {
    let mut g = Gui::new("sizes", &[("l/a/f", "12345"), ("l/b/f", "123")]);
    for d in ["a", "b"] { g.h.app.ap_mut().calc_dir_sizes(vec![d.into()]); }
    g.wait("sizes", |g| g.app.ap().entries.iter().filter(|e| e.dir_size.is_some()).count() == 2);
}

#[test]
fn user_shortcut_wins_over_default() {
    let mut g = Gui::with("hotkey", &[("l/a", "")], || config::set("user_hotkeys", serde_json::json!({"cm_About": "F5"})));
    g.select("a"); g.key("F5");
    assert_eq!(g.title(), "About PixelCommander");
}

#[cfg(unix)]
#[test]
fn attributes_of_several_files_stay_different() {
    use std::os::unix::fs::PermissionsExt;
    let mut g = Gui::new("attr", &[("l/a.sh", ""), ("l/b.txt", "")]);
    for (f, m) in [("l/a.sh", 0o755), ("l/b.txt", 0o600)] { fs::set_permissions(g.p(f), fs::Permissions::from_mode(m)).unwrap(); }
    g.app.refresh_all();
    g.key("Ctrl+A"); g.cmd("cm_ChangeAttributes");
    assert!(g.click("Others write") && g.click("OK"));
    let mode = |f: &str| fs::metadata(g.p(f)).unwrap().permissions().mode() & 0o777;
    assert_eq!(format!("{:o} {:o}", mode("l/a.sh"), mode("l/b.txt")), "757 602");
}

#[test]
fn wrong_date_is_reported() {
    let mut g = Gui::new("date", &[("l/a", "")]);
    g.select("a"); g.cmd("cm_ChangeAttributes");
    let y = g.find("Date/time:").unwrap().1;
    g.click_at(600.0, y); g.key("Ctrl+A"); g.type_text("tomorrow");
    assert!(g.click("OK"));
    assert!(!g.app.dialogs.is_empty(), "a date that is not understood must not be ignored");
}

#[test]
fn tree_commands_use_the_folder_shown() {
    let mut g = Gui::new("tree", &[("l/keep/x", ""), ("l/sub/deep/x", "")]);
    g.select("sub"); g.key("Enter"); g.key("Backspace");
    assert_eq!(g.cur(), "sub");
    g.cmd("cm_TreeView"); g.key("F8");
    assert!(!g.shows("sub\" move"), "the tree shows the folder l, not sub");
}

#[test]
fn full_view_uses_the_chosen_colors() {
    let g = Gui::with("colors", &[("l/a", "")], || { config::set("color_bg", "#102030"); config::set("color_cursor", "#405060"); });
    let (w, h, px) = g.paint();
    let has = |c: [u8; 3]| px.chunks_exact(4).filter(|p| p[..3] == c).count();
    let (bg, cur) = (has([0x10, 0x20, 0x30]), has([0x40, 0x50, 0x60]));
    assert!(bg > (w * h / 4) as usize && cur > 2000, "background {bg}, cursor {cur}");
}

#[test]
fn page_marking_follows_the_window() {
    let files: Vec<String> = (0..100).map(|i| format!("l/f{i:03}")).collect();
    let mut g = Gui::new("page", &files.iter().map(|x| (x.as_str(), "")).collect::<Vec<_>>());
    g.key("PgDown"); let page = g.app.ap().table.cursor; g.key("Home"); g.key("Shift+PgDown");
    assert_eq!(g.app.ap().table.cursor, page);
    g.cmd("cm_ThumbnailsView"); g.key("Home"); g.key("Down"); let step = g.app.ap().table.cursor;
    g.key("Home"); g.key("Shift+Down");
    assert_eq!(g.app.ap().table.cursor, step, "thumbnails: one line down");
}

#[test]
fn the_right_tab_is_active_after_a_restart() {
    let mut g = Gui::new("tabs", &[("l/a", "")]);
    let loc = crate::vfs::register_results(vec![g.p("l/a")], &g.p("l"), "Search results");
    let r = g.p("r");
    g.app.add_tab(0, &loc, true).unwrap(); g.app.add_tab(0, &r, true).unwrap();
    let st = g.app.tabs_state();
    assert_eq!(st[0]["tabs"][st[0]["active"].as_u64().unwrap() as usize]["location"], serde_json::json!(r));
}

#[test]
fn closing_a_background_tab_keeps_the_active_one() {
    let mut g = Gui::new("tabclose", &[("l/one/", ""), ("l/two/", ""), ("l/three/", "")]);
    for d in ["one", "two", "three"] { let p = g.p(&format!("l/{d}")); g.app.add_tab(0, &p, true).unwrap(); }
    g.frame();
    // the × stands left of the next tab's name
    let next = g.texts().into_iter().find(|t| t.0 == "two").unwrap().1;
    g.click_at(next.x - 8.0 - 4.0 - 11.0, next.center().1);
    assert_eq!(g.app.sides[0].tabs.len(), 3, "× hit");
    assert_eq!(util::basename(&g.here()), "three");
}

#[test]
fn history_command_opens_the_list() {
    let mut g = Gui::with("cmdhist", &[("l/a", "")], || config::set("cmd_history", serde_json::json!(["make test", "ls -l"])));
    g.key("Alt+F8");
    assert!(g.shows("make test") && g.shows("ls -l"));
}

#[test]
fn hotlist_numbers_work() {
    let mut g = Gui::new("hotnum", &[("l/a", "")]);
    let r = g.p("r");
    config::set("hotlist", serde_json::json!([["Right", r]]));
    g.key("Ctrl+D"); assert!(g.shows("Right"));
    g.key("1");
    assert_eq!((g.here(), g.app.cmdline.as_str()), (g.p("r"), ""));
}

#[test]
fn long_messages_can_be_read() {
    let mut g = Gui::new("long", &[]);
    g.app.message("Long", &(0..100).map(|i| format!("line {i}\n")).collect::<String>()); g.frame(); g.frame();
    g.move_mouse(575.0, 370.0); for _ in 0..60 { g.wheel(-3.0); }
    assert!(g.shows("line 99"));
}

#[test]
fn search_enter_goes_to_the_file() {
    let mut g = Gui::new("search", &[("l/s/find.me", "x"), ("l/s/other", "")]);
    g.key("Alt+F7");
    assert!(g.focus_window("Find files"));
    let y = g.find("Search for:").unwrap().1;
    g.click_at(500.0, y); g.key("Ctrl+A"); g.type_text("*.me"); g.key("Enter");
    g.wait("search", |g| g.shows("1 file(s) found."));
    let p = g.p("l/s/find.me");
    assert!(g.click(&p)); g.key("Enter");
    assert_eq!((g.here(), g.cur()), (g.p("l/s"), "find.me".to_string()));
}

#[test]
fn lister_scrolls_and_finds_with_keys() {
    let text: String = (0..500).map(|i| format!("row {i}\n")).collect();
    let mut g = Gui::new("lister", &[("l/a.txt", &text)]);
    g.select("a.txt"); g.key("F3");
    assert!(g.focus_window("Lister"));
    g.key("PgDown"); g.key("PgDown");
    assert!(!g.shows("row 0"), "page down scrolls at once");
    g.key("F7"); g.type_text("row 4"); g.key("Enter"); g.key("F3");
    g.key("Esc");
    assert!(g.focus_window("Lister"), "Esc closes the search bar first");
    g.key("Esc");
    assert!(g.windows().is_empty());
}

#[test]
fn editor_find_bar_closes_with_escape() {
    let mut g = Gui::new("edfind", &[("l/a.txt", "one two one")]);
    g.select("a.txt"); g.key("F4");
    assert!(g.focus_window("Editor"));
    g.key("Ctrl+H"); g.key("Tab"); g.key("Esc");
    assert!(!g.shows("Replace:"));
    assert!(g.focus_window("Editor"), "still open");
    g.key("Esc");
    assert!(g.windows().is_empty());
}

#[test]
fn drives_are_told_apart() {
    let mut g = Gui::new("drives", &[("m/a/", ""), ("m/ab/x/", "")]);
    let d = |p: &str| util::Drive { path: p.into(), label: format!("drive {}", util::basename(p)), icon: "drive-harddisk", letter: String::new() };
    let (a, ab, x) = (g.p("m/a"), g.p("m/ab"), g.p("m/ab/x"));
    g.app.drives = vec![d(&a)];
    let _ = &ab;
    let _ = g.app.sides[0].cur_mut().set_location(&x, None, true, false);
    g.frame(); g.frame();
    assert!(g.click("drive a"));
    assert_eq!(g.here(), a, "the folder of the other drive was remembered for this one");
}

#[test]
fn window_size_is_remembered() {
    let mut g = Gui::new("winsize", &[]);
    g.app.save_state();
    assert_eq!(config::get("window_size"), serde_json::json!([1150.0, 740.0]));
    assert!(Path::new(&config::config_file()).starts_with(std::env::temp_dir()));
}

// ------------------------------------------------------------ every command

impl Gui {
    fn tabs(&self, side: usize) -> Vec<String> { self.app.sides[side].tabs.iter().map(|t| util::basename(&t.inner)).collect() }
    fn side(&self, side: usize) -> String { self.app.sides[side].cur().inner.clone() }
    fn names(&self, side: usize) -> Vec<String> { self.app.sides[side].cur().entries.iter().filter(|e| !e.is_up()).map(|e| e.name.clone()).collect() }
    fn enter(&mut self) { self.key("Enter"); self.idle(); }
    fn message(&self) -> String { match self.app.dialogs.last().map(|d| &d.kind) { Some(crate::dialogs::Kind::Message { text }) => text.clone(), _ => String::new() } }
    /// Fill the text field right of the label.
    fn fill(&mut self, label: &str, text: &str) {
        let r = self.texts().into_iter().rev().find(|t| t.0 == label).unwrap_or_else(|| panic!("no {label:?}")).1;
        let y = r.center().1; self.click_at(r.x + 215.0, y); self.key("Ctrl+A"); self.type_text(text);
    }
    fn done(&mut self) { while !self.app.dialogs.is_empty() { self.key("Esc"); } }
}

#[test]
fn copy_move_rename_delete() {
    let mut g = Gui::new("files", &[("l/a.txt", "A"), ("l/b.txt", "B"), ("l/d/x", "X"), ("l/gone", ""), ("l/perm", "")]);
    // copy one with a new name, several, with a filter
    g.select("a.txt"); g.key("F5"); g.type_text("neu"); g.enter();
    assert_eq!(g.read("r/neu.txt"), "A");
    g.select("a.txt"); g.key("Insert"); g.key("Insert"); g.select("d"); g.key("Insert");
    assert_eq!(g.marked(), ["a.txt", "b.txt", "d"]);
    g.key("F5"); g.enter();
    assert_eq!((g.read("r/a.txt"), g.read("r/b.txt"), g.read("r/d/x")), ("A".into(), "B".into(), "X".into()));
    assert!(g.marked().is_empty() && g.names(1).contains(&"b.txt".into()), "the other panel shows the copies");
    // in the same panel
    g.select("a.txt"); g.key("Shift+F5"); g.type_text("kopie"); g.enter();
    assert_eq!(g.read("l/kopie.txt"), "A");
    // onto itself
    g.select("a.txt"); g.key("Shift+F5"); g.enter();
    assert!(g.message().contains("onto itself")); g.done();
    // move, and rename with F6
    g.select("b.txt"); g.key("F6"); g.type_text("moved"); g.enter();
    assert!(!g.exists("l/b.txt")); assert_eq!(g.read("r/moved.txt"), "B");
    // rename in place
    g.select("kopie.txt"); g.key("Shift+F6"); g.type_text("umbenannt"); g.key("Enter");
    assert_eq!((g.read("l/umbenannt.txt"), g.cur()), ("A".into(), "umbenannt.txt".into()));
    g.key("Shift+F6"); g.type_text("a"); g.key("Enter");
    assert!(g.message().contains("exists") && g.exists("l/umbenannt.txt") && g.read("l/a.txt") == "A"); g.done();
    g.key("Shift+F6"); g.type_text("zzz"); g.key("Esc"); assert!(g.exists("l/umbenannt.txt") && g.app.ap().renaming.is_none());
    // delete
    g.select("gone"); g.key("F8"); assert!(g.shows("move to trash") || g.message().is_empty()); g.enter(); assert!(!g.exists("l/gone"));
    g.select("perm"); g.key("Shift+Del"); g.key("Esc"); assert!(g.exists("l/perm")); g.key("Shift+Del"); g.enter(); assert!(!g.exists("l/perm"));
    config::set("confirm_delete", false); g.select("umbenannt.txt"); g.key("Del"); g.idle(); assert!(!g.exists("l/umbenannt.txt"));
}

#[test]
fn new_folder_file_link_attributes_properties() {
    let mut g = Gui::new("create", &[("l/a.txt", "A")]);
    g.key("F7"); g.key("Ctrl+A"); g.type_text("x/y/z"); g.enter();
    assert!(g.exists("l/x/y/z")); assert_eq!(g.cur(), "x");
    g.key("Shift+F4"); g.key("Ctrl+A"); g.type_text("neu.txt"); g.enter();
    assert!(g.exists("l/neu.txt") && g.focus_window("neu.txt"));
    g.type_text("Hallo"); g.key("Ctrl+S"); g.key("Esc"); assert_eq!(g.read("l/neu.txt"), "Hallo");
    g.select("a.txt"); g.key("Ctrl+Shift+F5"); g.enter();
    #[cfg(unix)] assert!(fs::symlink_metadata(g.p("r/a.txt")).unwrap().file_type().is_symlink());
    g.key("Alt+Enter"); assert_eq!(g.title(), "Properties"); g.wait("size", |g| !g.shows("calculating…")); g.done();
    g.key("Ctrl+Shift+A"); g.fill("Date/time:", "2020-01-02 03:04:05"); g.click("OK");
    assert_eq!(chrono::DateTime::<chrono::Local>::from(fs::metadata(g.p("l/a.txt")).unwrap().modified().unwrap()).format("%F %T").to_string(), "2020-01-02 03:04:05");
}

#[test]
fn archives_by_keyboard() {
    let mut g = Gui::new("arc", &[("l/a.txt", "A"), ("l/d/x.txt", "X"), ("l/d/y.md", "Y")]);
    g.key("Ctrl+A"); g.key("Alt+F5"); g.key("Ctrl+A"); let z = g.p("r/all.zip"); g.type_text(&z); g.enter();
    assert!(g.exists("r/all.zip"));
    // look into it, view, copy out
    g.key("Tab"); g.select("all.zip"); g.enter();
    assert_eq!(g.names(1), ["d", "a.txt"]);
    g.select("d"); g.enter(); assert_eq!(g.names(1), ["x.txt", "y.md"]);
    g.select("x.txt"); g.key("F3"); g.idle(); assert!(g.focus_window("Lister") && g.shows("X")); g.key("Esc");
    g.select("y.md"); g.key("F5"); g.enter(); assert_eq!(g.read("l/y.md"), "Y");
    g.key("F8"); assert!(g.message().contains("not supported")); g.done();
    g.key("Backspace"); assert_eq!(g.cur(), "d"); g.key("Backspace"); assert_eq!(g.cur(), "all.zip");
    // test, unpack
    g.key("Alt+Shift+F9"); g.idle(); assert_eq!(g.title(), "Test archive"); g.done();
    g.key("Alt+F9"); g.key("Ctrl+A"); let o = g.p("out"); g.type_text(&o); g.enter();
    assert_eq!((g.read("out/a.txt"), g.read("out/d/x.txt")), ("A".into(), "X".into()));
}

#[test]
fn split_combine_checksums() {
    let text = "0123456789".repeat(100);
    let mut g = Gui::new("split", &[("l/big", &text)]);
    g.select("big"); g.cmd("cm_SplitFile"); g.key("Ctrl+A"); g.type_text("300"); g.enter();
    assert!(g.message().contains("4 part")); g.done();
    g.key("Tab"); g.select("big.001"); g.cmd("cm_CombineFiles"); g.idle(); assert!(!g.exists("r/big"), "into the other panel"); assert!(g.message().contains("exists"), "{}", g.message()); g.done();
    fs::rename(g.p("l/big"), g.p("l/old")).unwrap(); g.select("big.001"); g.cmd("cm_CombineFiles"); g.idle(); assert!(g.message().contains("CRC correct")); g.done();
    assert_eq!(g.read("l/big"), text);
    g.key("Tab"); g.select("big"); g.cmd("cm_CRCCreate"); g.click("SHA256"); g.click("Create"); g.idle(); assert!(g.shows("Done.")); g.done();
    assert!(g.exists("l/big.sha256"));
    g.app.refresh_all(); g.select("big.sha256"); g.cmd("cm_CRCVerify"); g.idle(); assert!(g.message().starts_with("1 OK, 0 bad"), "{}", g.message()); g.done();
}

#[test]
fn marking() {
    let mut g = Gui::new("mark", &[("l/a.txt", ""), ("l/b.txt", ""), ("l/c.md", ""), ("l/d/", "")]);
    let all = ["a.txt", "b.txt", "c.md", "d"];
    let check = |g: &mut Gui, c: &str, want: &[&str]| { g.cmd(c); assert_eq!(g.marked(), want, "{c}"); };
    check(&mut g, "cm_SelectAll", &all); check(&mut g, "cm_ClearAll", &[]);
    check(&mut g, "cm_SelectAllFiles", &all[..3]); check(&mut g, "cm_ExchangeSelBoth", &["d"]); check(&mut g, "cm_ExchangeSelFiles", &all);
    check(&mut g, "cm_UnselectAllFolders", &all[..3]); check(&mut g, "cm_UnselectAllFiles", &[]); check(&mut g, "cm_SelectAllFolders", &["d"]); check(&mut g, "cm_SelectAllBoth", &all);
    g.key("Ctrl+Shift+D"); g.select("a.txt"); check(&mut g, "cm_SelectCurrentExtension", &all[..2]);
    g.cmd("cm_SaveSelection"); g.cmd("cm_ClearAll"); check(&mut g, "cm_RestoreSelection", &all[..2]);
    g.cmd("cm_UnselectGroup"); g.key("Ctrl+A"); g.type_text("b*"); g.enter(); assert_eq!(g.marked(), ["a.txt"]);
    g.key_text("Shift+=", "+"); g.key("Ctrl+A"); g.type_text("*.md"); g.enter(); assert_eq!(g.marked(), ["a.txt", "c.md"]);
    g.cmd("cm_InvertSelection"); assert_eq!(g.marked(), ["b.txt"]);
    g.cmd("cm_CopyNamesToClip"); assert_eq!(pixelui::clipboard().unwrap(), "b.txt");
    g.cmd("cm_CopyFullNamesToClip"); assert_eq!(pixelui::clipboard().unwrap(), g.p("l/b.txt"));
    // Shift and Ctrl with the mouse
    g.cmd("cm_ClearAll"); g.select("a.txt"); let (x, y) = g.find("c").unwrap();
    g.set_mods(pixelui::Mods::SHIFT); g.click_at(x, y); g.set_mods(pixelui::Mods::NONE); assert_eq!(g.marked(), &all[..3]);
}

#[test]
fn compare_and_sync_folders() {
    let mut g = Gui::new("cmp", &[("l/same", "1"), ("r/same", "1"), ("l/new", "2"), ("r/other", "3"), ("l/t1", "a\nb\nc"), ("r/t2", "a\nX\nc")]);
    for f in ["l/same", "r/same"] { util::set_mtime_secs(g.p(f), 1_600_000_000).unwrap(); } g.app.refresh_all();
    g.key("Shift+F2"); assert_eq!(g.marked(), ["new", "t1"]); g.cmd("cm_ClearAll");
    g.select("t1"); g.app.sides[1].cur_mut().select_name("t2"); g.key("Ctrl+Shift+K");
    assert!(g.focus_window("Compare files")); g.wait("diff", |g| g.shows("1 difference(s)")); g.key("n"); assert!(g.shows("X")); g.key("Esc");
    g.cmd("cm_SyncDirs"); assert!(g.focus_window("Synchronize")); g.click("Compare"); g.wait("rows", |g| g.shows("4 difference(s)"));
    g.click("Synchronize"); g.wait("copied", |g| g.shows("4 file(s) copied.")); g.key("Esc");
    assert_eq!((g.read("r/new"), g.read("l/other")), ("2".into(), "3".into())); assert!(g.names(0).contains(&"other".into()));
}

#[test]
fn panels_tabs_and_navigation() {
    let mut g = Gui::new("nav", &[("l/s/t/f", ""), ("r/q/", "")]);
    let (l, r) = (g.p("l"), g.p("r"));
    g.select("s"); g.key("Ctrl+Right"); assert_eq!(g.side(1), g.p("l/s")); g.key("Ctrl+Left"); assert_eq!(g.side(0), g.p("l/s"));
    g.key("Alt+Left"); assert_eq!(g.side(0), l); g.key("Alt+Right"); assert_eq!(g.side(0), g.p("l/s"));
    g.key("Backspace"); assert_eq!((g.side(0), g.cur()), (l.clone(), "s".into())); g.key("Ctrl+PgDown"); assert_eq!(g.side(0), g.p("l/s"));
    g.key("Ctrl+Shift+E"); assert_eq!(g.side(1), g.p("l/s"));
    g.type_text(&format!("cd {r}")); g.key("Enter"); assert_eq!(g.side(0), r); g.type_text("q"); g.key("Enter"); assert_eq!(g.side(0), g.p("r/q")); g.type_text("cd .."); g.key("Enter"); assert_eq!(g.side(0), r);
    g.key("Ctrl+U"); assert_eq!((g.side(1), g.side(0)), (r.clone(), g.p("l/s"))); assert_eq!(g.here(), r, "the cursor stays in its folder"); g.key("Tab"); assert_eq!(g.app.active, 0);
    // tabs
    g.key("Ctrl+T"); assert_eq!(g.tabs(0), ["s", "s"]); g.select("t"); g.key("Ctrl+Up"); assert_eq!(g.tabs(0), ["s", "s", "t"]); g.key("Ctrl+Tab"); assert_eq!(g.app.sides[0].active, 0); g.key("Ctrl+Shift+Tab"); assert_eq!(g.app.sides[0].active, 2);
    g.key("Backspace"); g.select("t"); g.key("Ctrl+Shift+Up"); assert_eq!(g.tabs(1).len(), 2);
    g.key("Ctrl+Shift+L"); g.key("Ctrl+W"); assert!(g.message().contains("locked")); g.done(); g.key("Ctrl+Shift+L"); g.key("Ctrl+W"); assert_eq!(g.tabs(0).len(), 2); g.key("Ctrl+Shift+W"); assert_eq!(g.tabs(0).len(), 1);
    g.cmd("cm_LockTabNav"); g.key("Backspace"); assert_eq!(g.tabs(0), ["l"], "folder changes allowed");
    g.cmd("cm_SwitchPanel"); assert_eq!(g.app.active, 1);
}

#[test]
fn views_sorting_and_filters() {
    let mut g = Gui::new("view", &[("l/b.aa", "333"), ("l/a.zz", "1"), ("l/c.mm", "22"), ("l/.hidden", ""), ("l/d/", "")]);
    for (i, f) in ["l/c.mm", "l/a.zz", "l/b.aa"].iter().enumerate() { util::set_mtime_secs(g.p(f), 1_600_000_000 + i as i64 * 1000).unwrap(); } g.app.refresh_all();
    for (k, want) in [("Ctrl+F4", ["d", "b.aa", "c.mm", "a.zz"]), ("Ctrl+F5", ["d", "c.mm", "a.zz", "b.aa"]), ("Ctrl+F6", ["d", "a.zz", "c.mm", "b.aa"]), ("Ctrl+F3", ["d", "a.zz", "b.aa", "c.mm"])] { g.key(k); assert_eq!(g.names(0), want, "{k}"); }
    g.key("Ctrl+F7"); g.key("Ctrl+F3"); g.cmd("cm_ReverseOrder"); assert_eq!(g.names(0), ["d", "c.mm", "b.aa", "a.zz"]); g.cmd("cm_ReverseOrder");
    let (x, y) = g.texts().iter().find(|t| t.0 == "Size").unwrap().1.center(); g.click_at(x, y); assert_eq!(g.names(0)[1], "a.zz"); g.click_at(x, y); assert_eq!(g.names(0)[1], "b.aa"); g.key("Ctrl+F3"); if g.app.ap().sort_desc { g.cmd("cm_ReverseOrder"); }
    g.key("Ctrl+H"); assert_eq!(g.names(0).len(), 5); g.key("Ctrl+H"); assert_eq!(g.names(0).len(), 4);
    g.key("Ctrl+F12"); g.key("Ctrl+A"); g.type_text("*.mm"); g.enter(); assert_eq!(g.names(0), ["d", "c.mm"]); g.key("Ctrl+F11"); assert_eq!(g.names(0), ["d"]); g.key("Ctrl+F10"); assert_eq!(g.names(0).len(), 4);
    for (k, m) in [("Ctrl+F1", "brief"), ("Ctrl+Shift+F1", "thumbs"), ("Ctrl+F2", "full")] {
        g.key(k); assert_eq!(g.app.ap().mode.name(), m); assert!(g.shows("c.mm") || g.shows("c"), "{m}");
        g.key("End"); assert_eq!(g.cur(), "c.mm", "{m}"); g.key("Home"); assert_eq!(g.cur(), "..", "{m}"); g.key("Down"); g.key("Right"); g.key("Left"); g.key("PgDown"); g.key("PgUp");
        g.select("c.mm"); g.key("Shift+F6"); g.type_text("k"); g.key("Enter"); assert!(g.exists("l/k.mm"), "{m}: rename"); fs::rename(g.p("l/k.mm"), g.p("l/c.mm")).unwrap(); g.key("Ctrl+R");
    }
    g.key("Ctrl+F8"); assert_eq!(g.app.ap().mode.name(), "tree"); g.key("Down"); g.key("Ctrl+F8");
    g.key("Ctrl+Q"); assert!(g.app.quick_view); g.key("Ctrl+Q");
}

#[test]
fn quick_search() {
    let mut g = Gui::new("qs", &[("l/apple", ""), ("l/banana", ""), ("l/berry", ""), ("l/x.txt", "")]);
    g.key("Alt+b"); assert_eq!(g.cur(), "banana"); g.key("Down"); assert_eq!(g.cur(), "berry"); g.key("Up"); assert_eq!(g.cur(), "banana"); g.type_text("e"); assert_eq!(g.cur(), "berry"); g.key("Esc"); assert!(!g.app.ap().qs.open);
    g.key("Ctrl+S"); g.type_text("b"); assert_eq!(g.names(0), ["banana", "berry"]); g.key("Esc"); assert_eq!(g.names(0).len(), 4);
    g.cmd("cm_QuickSearch"); g.type_text("x"); assert_eq!(g.cur(), "x.txt"); g.key("Tab"); assert!(!g.app.ap().qs.open);
    for (mode, key) in [("ctrlalt", "Ctrl+Alt+b"), ("letters", "b"), ("letters_dialog", "b")] { config::set("quicksearch_mode", mode); g.key("Home"); g.key(key); assert_eq!(g.cur(), "banana", "{mode}"); g.key("Esc"); g.key("Esc"); assert!(g.app.cmdline.is_empty()); }
    config::set("quicksearch_mode", "off"); g.key("b"); assert_eq!(g.app.cmdline, "b");
}

#[test]
fn clipboard_and_command_line() {
    let mut g = Gui::new("clip", &[("l/a b", "1"), ("l/c", "2")]);
    g.select("a b"); g.key("Ctrl+C"); g.key("Tab"); g.key("Ctrl+V"); g.idle(); assert!(g.exists("l/a b") && g.exists("r/a b"));
    g.key("Tab"); g.select("c"); g.key("Ctrl+X"); g.key("Tab"); g.key("Ctrl+V"); g.idle(); assert!(!g.exists("l/c") && g.exists("r/c"));
    g.key("Ctrl+V"); g.idle(); assert!(g.app.dialogs.is_empty(), "cut files are pasted once: {}", g.message());
    g.key("Tab"); launched::take();
    g.select("a b"); g.key("Ctrl+J"); assert_eq!(g.app.cmdline, "'a b' "); g.key("Esc"); g.key("Ctrl+Shift+Enter"); assert_eq!(g.app.cmdline, format!("'{}' ", g.p("l/a b"))); g.key("Esc"); g.key("Ctrl+P"); assert!(g.app.cmdline.starts_with(&g.p("l"))); g.key("Esc"); assert_eq!(g.app.cmdline, "");
    g.type_text("make x"); g.key("Enter"); assert_eq!(launched::take(), ["xterm|-e|bash|-c|make x; echo; read -p \"[Enter] to close\" _"]);
    g.key("Ctrl+Shift+T"); assert!(launched::take()[0].starts_with("xterm"));
    g.key("Alt+F8"); g.key("Down"); g.key("Enter"); assert_eq!(g.app.cmdline, "make x"); g.key("Esc");
    g.type_text("gimp x"); g.key("Enter"); assert_eq!(launched::take(), ["sh|gimp x"]);
    g.type_text("bash"); g.key("Enter"); assert_eq!(launched::take(), ["xterm|-e|bash|-c|bash"]);
    g.type_text("cmd"); g.key("Enter"); assert_eq!(launched::take(), ["xterm"]);
    g.cmd("cm_FocusCmdLine"); g.type_text("z"); assert_eq!(g.app.cmdline, "z");
}

#[test]
fn opening_files() {
    let mut g = Gui::new("open", &[("l/doc.txt", "text"), ("l/run.sh", "#!/bin/sh\n"), ("l/pic.png", "no picture")]);
    g.app.drives.clear(); launched::take();
    g.select("doc.txt"); g.key("Enter"); assert_eq!(launched::take(), [format!("open|{}", g.p("l/doc.txt"))]);
    g.key("Alt+F3"); assert_eq!(launched::take().len(), 1);
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(g.p("l/run.sh"), fs::Permissions::from_mode(0o755)).unwrap(); g.app.refresh_all(); g.select("run.sh"); g.key("Enter"); assert_eq!(g.title(), "Run"); g.key("Enter"); assert_eq!(launched::take(), [g.p("l/run.sh")]); }
    g.select("pic.png"); g.key("Shift+F3"); assert!(g.focus_window("Image viewer")); for k in ["r", "l", "0", "1", "PgDown", "Home", "End", "Esc"] { g.key(k); } assert!(g.windows().is_empty());
    config::set("use_internal_editor", false); g.select("doc.txt"); g.key("F4"); assert_eq!(launched::take(), [format!("myedit|{}", g.p("l/doc.txt"))]);
    config::set("viewer", "look %s"); g.key("F3"); assert_eq!(launched::take(), [format!("look|{}", g.p("l/doc.txt"))]);
    g.cmd("cm_OpenWith"); g.click("or own command (e.g. gimp)"); g.type_text("gimp"); g.key("Enter"); assert_eq!(launched::take(), [format!("gimp|{}", g.p("l/doc.txt"))]);
}

#[test]
fn multi_rename() {
    let mut g = Gui::new("mr", &[("l/a.txt", "1"), ("l/b.txt", "2")]);
    g.cmd("cm_SelectAll"); g.key("Ctrl+M"); assert!(g.focus_window("Multi-rename"));
    assert!(g.click("[C]")); assert!(g.shows("a1.txt") && g.shows("b2.txt")); g.click("Start!"); assert!(g.shows("2 file(s) renamed.")); assert_eq!(g.read("l/b2.txt"), "2");
    g.click("Undo"); assert_eq!((g.read("l/a.txt"), g.read("l/b.txt")), ("1".into(), "2".into())); g.key("Esc"); assert!(g.windows().is_empty());
}

#[test]
fn menus_help_and_settings() {
    let mut g = Gui::new("menus", &[("l/a", "")]);
    for m in ["Files", "Mark", "Commands", "Net", "View", "Configuration", "Help"] { assert!(g.click(m), "{m}"); g.key("Esc"); }
    g.click("Help"); g.click("Keyboard shortcuts"); assert_eq!(g.title(), "Keyboard shortcuts"); g.done();
    g.cmd("cm_DisconnectNetwork"); assert!(g.message().contains("no open")); g.done();
    g.cmd("cm_Config");
    for t in ["Operation", "Quick search", "Mark", "Programs", "Colors", "Start", "Drives", "Button bar", "Shortcuts", "Appearance"] { assert!(g.click(t), "{t}"); }
    let before = config::b("alt_rows"); g.click("Alternate row colors"); assert_ne!(config::b("alt_rows"), before); g.click("Cancel"); assert_eq!(config::b("alt_rows"), before, "Cancel takes it back");
    g.cmd("cm_Config"); g.click("Alternate row colors"); g.click("OK"); assert_ne!(config::b("alt_rows"), before);
    g.cmd("cm_Config"); g.click("Shortcuts"); g.click("cm_ViewExternal");g.fill("Key", "Ctrl+Shift+Y");g.key("Enter"); 
    assert_eq!(crate::commands::shortcut("cm_ViewExternal"), "Ctrl+Shift+Y"); g.done();
    // the context menu by mouse and by key
    g.select("a"); let (x, y) = g.find("a").unwrap(); g.right_click_at(x, y); assert!(g.shows("Properties…")); g.key("Esc"); g.key("Menu"); g.key("Down"); g.key("Esc"); assert!(!g.shows("Properties…"));
    // hotlist
    g.key("Ctrl+D"); g.click("Add current folder"); assert_eq!((g.title().as_str(), config::get("hotlist").as_array().unwrap().len()), ("Add to hotlist", 0));
    g.key("Esc"); assert!(config::get("hotlist").as_array().unwrap().is_empty());
    let l = g.p("l"); g.key("Ctrl+D"); g.click("Add current folder"); g.key("Enter"); g.key("Ctrl+D"); g.click("Add current folder"); g.type_text("mine"); g.key("Enter");
    assert_eq!(config::get("hotlist"), serde_json::json!([["l", l], ["mine", l]]));
    g.key("Ctrl+D"); g.click("Edit path…"); let r = g.p("r"); g.key("Ctrl+A"); g.type_text(&r); g.key("Enter"); assert_eq!(g.here(), r);
    g.key("Alt+F1"); assert!(g.app.active == 0); g.key("Esc"); g.key("Alt+F2"); assert!(g.app.active == 1); g.key("Esc");
    g.cmd("cm_SaveSettings"); assert!(config::config_file().exists());
}

/// Every command in every kind of panel must at least not crash, and everything must close again.
#[test]
fn every_command_everywhere() {
    for place in ["file", "folder", "up", "archive", "results", "tree", "brief", "thumbs", "empty"] {
        let mut g = Gui::new("all", &[("l/a.txt", "1"), ("l/d/x", ""), ("l/z.zip", EMPTY_ZIP), ("e/", "")]);
        for (cmd, _, _, _) in crate::commands::COMMANDS {
            if *cmd == "cm_CheckUpdates" { continue; } // asks the network
            let l = g.p(if place == "empty" { "e" } else { "l" });
            g.app.active = 0;
            while g.app.sides[0].tabs.len() > 1 { g.app.sides[0].tabs.pop(); g.app.sides[0].active = 0; }
            let p = g.app.ap_mut(); p.locked = false; p.lock_nav = false; p.set_mode(crate::panel::Mode::Full); p.user_filter = crate::panel::UserFilter::All;
            p.set_location(&l, None, true, false).unwrap();
            match place {
                "file" => { p.select_name("a.txt"); } "folder" => { p.select_name("d"); }
                "archive" => { let z = format!("{l}/z.zip"); p.set_location(&z, None, true, false).unwrap(); }
                "results" => { let r = crate::vfs::register_results(vec![format!("{l}/a.txt")], &l, "Search results"); g.app.ap_mut().set_location(&r, Some("a.txt"), true, false).unwrap(); }
                "tree" => p.set_mode(crate::panel::Mode::Tree), "brief" => p.set_mode(crate::panel::Mode::Brief), "thumbs" => p.set_mode(crate::panel::Mode::Thumbs), _ => {}
            }
            g.cmd(cmd);
            for _ in 0..3 { g.key("Esc"); }
            g.idle();
            for _ in 0..4 { if let Some(w) = g.windows().first().cloned() { g.focus_window(&w); g.key("Esc"); g.focus_window(""); } g.key("Esc"); }
            assert!(g.windows().is_empty() && g.app.dialogs.is_empty(), "{cmd} in {place}: {:?} {:?}", g.windows(), g.title());
            assert!(g.exists("l/a.txt") && g.exists("l/d/x"), "{cmd} in {place} lost files");
        }
    }
}

#[test]
fn sync_filters_and_shows_differences() {
    let mut g = Gui::new("syncf", &[("l/eq", "1"), ("r/eq", "1"), ("l/newl", "a\nb"), ("r/newl", "a\nX"), ("l/newr", "1"), ("r/newr", "2"), ("l/onlyl", "3"), ("r/onlyr", "4"), ("l/sub/deep", "5")]);
    for (f, t) in [("l/eq", 0), ("r/eq", 0), ("l/newl", 100), ("r/newl", 0), ("l/newr", 0), ("r/newr", 100)] { util::set_mtime_secs(g.p(f), 1_600_000_000 + t).unwrap(); }
    g.cmd("cm_SyncDirs"); assert!(g.focus_window("Synchronize")); g.click("Compare"); g.wait("rows", |g| g.shows("5 difference(s)"));
    assert!(g.shows("sub/deep") && g.find("eq").is_none());
    // without subfolders: compares again by itself, and the setting is kept
    g.click("Include subfolders"); g.wait("no subfolders", |g| g.shows("4 difference(s)")); assert!(!g.shows("sub/deep")); assert!(!config::b("sync_subfolders"));
    // filter
    g.click("Equal (1)"); assert!(g.find("eq").is_some());
    g.click("Only left (1)"); g.click("Right newer (1)"); assert!(g.find("onlyl").is_none() && g.find("newr").is_none() && g.find("onlyr").is_some());
    // double click compares the files
    let (x, y) = g.find("newl").unwrap(); g.double_click_at(x, y);
    assert!(g.focus_window("Compare files")); g.wait("diff", |g| g.shows("1 difference(s)") && g.shows("X")); g.key("Esc");
    // a click on the arrow and Space change the direction
    assert!(g.focus_window("Synchronize")); let n = g.texts().iter().filter(|t| t.0 == "→").count(); assert_eq!(n, 1);
    g.click("→"); assert!(g.find("→").is_none()); g.key("Space"); assert!(g.find("→").is_none()); g.key("Space"); assert!(g.find("→").is_some());
    // only what is shown is copied
    g.click("Synchronize"); g.wait("copied", |g| g.shows("2 file(s) copied."));
    assert_eq!((g.read("r/newl"), g.read("l/onlyr"), g.read("l/newr")), ("a\nb".into(), "4".into(), "1".into()));
    assert!(!g.exists("r/onlyl") && !g.exists("r/sub"));
}

#[test]
fn compared_lines_stand_side_by_side() {
    let g = Gui::new("pairs", &[("l/a", "x\n1\n2\n3\ny\n"), ("r/a", "x\n4\n5\ny\nz\n")]);
    let (rows, n, _) = crate::windows::compare_files(&g.p("l/a"), &g.p("r/a"));
    let r: Vec<_> = rows.iter().map(|r| (r.1.as_str(), r.3.as_str(), r.4)).collect();
    assert_eq!((r, n), (vec![("x", "x", 0), ("1", "4", 3), ("2", "5", 3), ("3", "", 1), ("y", "y", 0), ("", "z", 2)], 2));
}

#[test]
fn large_archives_open_in_the_background() {
    let mut g = Gui::new("bigzip", &[("l/sub/f", "F")]);
    let noise: Vec<u8> = { let mut x = 1u64; (0..3_000_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 24) as u8 }).collect() };
    fs::write(g.p("l/noise"), noise).unwrap(); g.app.refresh_all();
    g.key("Ctrl+A"); g.key("Alt+F5"); g.key("Ctrl+A"); let z = g.p("r/big.zip"); g.type_text(&z); g.enter();
    assert!(fs::metadata(&z).unwrap().len() > 2_000_000, "{}", fs::metadata(&z).unwrap().len());
    g.key("Tab"); g.select("big.zip"); g.enter(); assert_eq!(g.names(1), ["sub", "noise"]);
    g.key("Backspace"); assert_eq!(g.cur(), "big.zip");
    fs::write(g.p("r/bad.zip"), vec![7; 2_500_000]).unwrap(); g.app.refresh_all(); g.select("bad.zip"); g.enter(); assert_eq!(g.names(1), ["bad.zip", "big.zip"]); assert!(!g.app.dialogs.is_empty()); g.done();
}

#[test]
fn lister_text_functions() {
    let text: String = (1..=500).map(|i| format!("Zeile {i} Apfel{}\n", if i % 100 == 0 { " Birne" } else { "" })).collect();
    let mut g = Gui::new("lister2", &[("l/a.txt", &text), ("l/b.txt", "second")]);
    g.select("a.txt"); g.key("F3"); assert!(g.focus_window("Lister"));
    // counter, highlighting, end of the text, not found
    g.key("Ctrl+F"); g.type_text("birne"); assert!(g.shows("1 / 5"), "{:?}", g.texts().iter().rev().take(9).collect::<Vec<_>>());
    g.key("Enter"); g.key("F3"); assert!(g.shows("3 / 5")); g.key("Shift+F3"); assert!(g.shows("2 / 5") && g.shows("Zeile 200 Apfel Birne"));
    g.key("Shift+F3"); g.key("Shift+F3"); assert!(g.shows("Continued from the other end."));
    g.type_text("xyz"); assert!(g.shows("Not found")); g.key("Ctrl+A"); g.type_text("Zeile 1"); assert!(g.shows("111 match(es)") || g.shows("/ 111")); assert!(g.click("Whole words")); assert!(g.shows("/ 1") || g.shows("1 match(es)")); g.key("Esc");
    // go to
    g.key("Ctrl+G"); g.type_text("250"); g.key("Enter"); assert!(g.shows("Zeile 250 ") && !g.shows("Zeile 200 "));
    g.key("Ctrl+G"); g.type_text("0%"); g.key("Enter"); assert!(g.shows("Zeile 1 ")); g.key("Ctrl+G"); g.type_text("abc"); g.key("Enter"); assert!(g.shows("Not a valid position: abc"));
    g.key("End"); assert!(g.shows("Zeile 500 ") && g.shows("100%")); g.key("Home"); g.key("Down"); assert!(!g.shows("Zeile 1 ") && g.shows("Zeile 2 ")); g.key("Up"); g.key("Space"); assert!(!g.shows("Zeile 1 "));
    // font, line numbers, wrap
    g.key("Ctrl++"); assert_eq!(config::i("lister_font_size"), 14); g.key("Ctrl+0"); assert_eq!(config::i("lister_font_size"), 0); g.key("l"); assert!(config::b("lister_line_numbers")); g.key("l"); g.key("w"); g.key("w");
    // follows a growing file
    g.key("f"); assert!(g.shows("Following")); let mut t = text.clone(); t += "ganz neu\n"; fs::write(g.p("l/a.txt"), t).unwrap(); g.wait("new line", |g| g.shows("ganz neu"));
    g.key("n"); assert!(g.shows("second") && !g.shows("Following")); g.key("p"); g.key("F4"); assert!(g.windows().iter().any(|w| w.contains("Editor")));
}

#[test]
fn lister_hex_and_encodings() {
    let mut g = Gui::new("lister3", &[("l/x", "")]);
    let mut d = vec![0u8; 20 << 20]; d[..4].copy_from_slice(b"MZab"); let n = d.len(); d[n - 4..].copy_from_slice(b"EndE"); fs::write(g.p("l/big.bin"), &d).unwrap();
    fs::write(g.p("l/dos.txt"), b"Gr\x81\xe1e").unwrap(); g.app.refresh_all();
    g.select("big.bin"); g.key("F3"); assert!(g.focus_window("Lister")); assert!(g.shows("4D 5A 61 62"));
    g.key("End"); assert!(g.shows("013FFFF0"), "the end of a file larger than 8 MB");
    g.key("Home"); g.key("F7"); g.type_text("ende"); g.key("Enter"); g.wait("found", |g| g.shows("013FFFF0")); assert!(g.shows("4 byte(s) selected"));
    assert!(g.click("Hex bytes")); g.key("F7"); g.key("Ctrl+A"); g.type_text("4d 5a"); g.key("Enter"); g.wait("bytes", |g| g.shows("MZab")); g.key("Esc");
    g.key("Ctrl+C"); assert_eq!(pixelui::clipboard().unwrap(), "4D 5A"); g.key("Ctrl+Shift+C"); assert_eq!(pixelui::clipboard().unwrap(), "MZ");
    g.key("Ctrl+G"); g.type_text("100000"); g.key("Enter"); assert!(g.shows("00100000")); g.key("Esc"); g.focus_window("");
    g.select("dos.txt"); g.key("F3"); g.focus_window("Lister"); assert!(!g.shows("Grüße")); assert!(g.click("Encoding") && g.click("DOS (CP850)")); assert!(g.shows("Grüße"));
}

#[test]
fn lister_reads_large_texts_in_parts() {
    let mut g = Gui::new("lister4", &[("l/x", "")]);
    let text: String = (0..1_900_000).map(|i| format!("Zeile Nummer {i}\n")).collect(); assert!(text.len() as u64 > crate::lister::PART * 2);
    fs::write(g.p("l/big.log"), &text).unwrap(); g.app.refresh_all(); g.select("big.log"); g.key("F3"); g.focus_window("Lister");
    g.wait("part 1", |g| g.shows("Zeile Nummer 0") && g.shows("Part 1 of 3"));
    g.key("Ctrl+PgDown"); g.wait("part 2", |g| g.shows("Part 2 of 3") && !g.shows("Zeile Nummer 0"));
    g.key("Ctrl+G"); g.type_text("100%"); g.key("Enter"); g.wait("end", |g| g.shows("Zeile Nummer 1899999"));
    // from the last part back to the first
    g.key("F7"); g.type_text("Nummer 77"); g.key("Enter"); g.wait("found", |g| g.shows("Part 1 of 3") && g.shows("Zeile Nummer 77"));
    g.key("Ctrl+A"); g.type_text("gibt es nicht"); g.key("Enter"); g.wait("searched all", |g| g.shows("Not found"));
}

/// A picture of one colour, `w`×`h`, with a red left edge.
#[cfg(test)]
fn picture(p: &str, w: u32, h: u32, c: [u8; 3]) { image::RgbImage::from_fn(w, h, |x, _| image::Rgb(if x < w / 4 { [255, 0, 0] } else { c })).save(p).unwrap(); }

#[test]
fn image_viewer_functions() {
    let mut g = Gui::new("iv", &[("l/z.txt", "")]);
    for (n, w, h, c) in [("a.png", 400, 200, [0, 0, 255]), ("b.png", 3000, 2000, [0, 255, 0]), ("c.ppm", 40, 30, [0, 0, 0])] { picture(&g.p(&format!("l/{n}")), w, h, c); }
    fs::write(g.p("l/d.png"), "broken").unwrap(); g.app.refresh_all();
    let red = |g: &Gui, x: f32, y: f32| { let (w, _, px) = g.paint(); let i = (y as usize * w as usize + x as usize) * 4; px[i] > 200 && px[i + 1] < 60 && px[i + 2] < 60 };
    g.select("a.png"); g.key("F3"); assert!(g.focus_window("Image viewer"));
    g.wait("a", |g| g.shows("400 × 200") && g.shows("100%"));
    // the picture lies in the middle of 900 × 700: 32 px bar above, status line below
    assert!(red(&g, 270.0, 350.0) && !red(&g, 630.0, 350.0));
    g.key("h"); g.wait("mirrored", |g| red(g, 630.0, 350.0) && !red(g, 270.0, 350.0)); g.key("h"); g.key("r"); g.wait("turned", |g| g.shows("200 × 400")); g.key("l"); g.wait("back", |g| g.shows("400 × 200"));
    g.key("Num+"); assert!(g.shows("125%")); g.key("0"); assert!(g.shows("100%")); g.key("w"); assert!(g.shows("225%")); g.key("0"); g.key("e"); assert!(g.shows("225%")); g.key("e");
    // the point under the mouse stays there
    g.move_mouse(255.0, 350.0); let before = red(&g, 255.0, 350.0); g.wheel(3.0); assert!(before && red(&g, 255.0, 350.0) && red(&g, 290.0, 350.0)); g.key("0");
    g.key("i"); assert!(g.shows("400 × 200  (0.1 MP)")); g.key("i"); g.key("t"); g.frame(); g.key("t");
    g.key("PgDown"); g.wait("b", |g| g.shows("3000 × 2000")); g.key("1"); assert!(g.shows("100%")); g.key("Right"); assert!(g.shows("2 / 4"), "moves a large picture, does not go on"); g.key("0"); g.key("Right"); g.wait("c", |g| g.shows("40 × 30"));
    g.key("PgDown"); g.wait("broken", |g| g.shows("This picture cannot be read.")); g.key("Home"); g.wait("a", |g| g.shows("400 × 200"));
    // a picture that was read ahead: the status line is right in the very same frame
    g.key("PgDown"); g.wait("b", |g| g.shows("3000 × 2000")); std::thread::sleep(Duration::from_millis(300)); g.frame(); g.queue_key("PgUp", None); g.frame(); g.frame(); assert!(g.shows("400 × 200"));
    // full screen, Esc leaves it first
    g.double_click_at(450.0, 350.0); g.wait("controls hide", |g| !g.shows("1 / 4")); g.move_mouse(460.0, 350.0); g.frame(); assert!(g.shows("1 / 4")); g.key("Esc"); assert!(g.windows().len() == 1); std::thread::sleep(Duration::from_millis(2100)); g.frame(); assert!(g.shows("1 / 4"));
    // the arrow at the side
    g.move_mouse(860.0, 335.0); g.frame(); g.click_at(855.0, 335.0); assert!(g.shows("2 / 4")); g.key("Home"); g.wait("a", |g| g.shows("400 × 200"));
    // delete with question
    g.key("Del"); assert!(g.shows("Move \"a.png\" to the trash?")); g.key("Esc"); assert!(g.exists("l/a.png")); g.key("Del"); g.key("Enter"); assert!(!g.exists("l/a.png") && g.shows("1 / 3"));
    g.right_click_at(450.0, 350.0); assert!(g.click("Show in panel")); assert_eq!(g.cur(), "b.png");
    g.key("Esc"); assert!(g.windows().is_empty());
}

#[test]
fn slide_show_and_animation() {
    let mut g = Gui::new("anim", &[("l/z.txt", "")]);
    let f = fs::File::create(g.p("l/a.gif")).unwrap(); let mut e = image::codecs::gif::GifEncoder::new(f);
    for c in [[255, 0, 0, 255], [0, 0, 255, 255]] { e.encode_frame(image::Frame::from_parts(image::RgbaImage::from_pixel(20, 20, image::Rgba(c)), 0, 0, image::Delay::from_numer_denom_ms(60, 1))).unwrap(); } drop(e);
    picture(&g.p("l/b.png"), 30, 30, [0, 0, 0]); g.app.refresh_all(); config::set("slideshow_seconds", 1);
    g.select("a.gif"); g.key("F3"); g.focus_window("Image viewer");
    g.wait("frame 2", |g| g.shows("Frame 2/2")); g.wait("frame 1", |g| g.shows("Frame 1/2")); g.key("p"); let s = g.shows("Frame 1/2"); std::thread::sleep(Duration::from_millis(150)); g.frame(); g.frame(); assert_eq!(g.shows("Frame 1/2"), s, "paused");
    g.key("s"); g.wait("next picture", |g| g.shows("30 × 30")); g.wait("from the start again", |g| g.shows("20 × 20")); g.key("s");
}

/// All of it on a real server: PC_SFTP=sftp://user@host:port/empty-folder
#[test]
fn sftp_panel() {
    let Ok(url) = std::env::var("PC_SFTP") else { return };
    let mut g = Gui::new("sftp", &[("l/up.txt", "UP"), ("l/dir/in", "IN")]);
    g.app.set_location_checked(1, &url).unwrap(); g.idle(); assert!(g.app.dialogs.is_empty(), "{}", g.message());
    g.key("Ctrl+A"); g.key("F5"); g.enter(); assert_eq!(g.names(1), ["dir", "up.txt"], "{}", g.message());
    g.key("Tab"); g.select("dir"); g.enter(); assert_eq!(g.names(1), ["in"]); g.key("Backspace"); g.idle(); assert_eq!(g.cur(), "dir");
    g.select("up.txt"); g.key("F3"); g.idle(); assert!(g.focus_window("Lister") && g.shows("UP")); g.key("Esc"); g.focus_window("");
    g.select("up.txt"); g.key("Shift+F6"); g.type_text("new"); g.key("Enter"); assert_eq!(g.names(1), ["dir", "new.txt"]);
    g.key("F7"); g.key("Ctrl+A"); g.type_text("made"); g.enter(); assert!(g.names(1).contains(&"made".into()));
    g.select("new.txt"); g.key("F5"); g.enter(); assert_eq!(g.read("l/new.txt"), "UP");
    g.key("Ctrl+A"); g.key("Shift+Del"); g.enter(); assert!(g.names(1).is_empty(), "{:?}", g.names(1));
    g.cmd("cm_DisconnectNetwork"); assert!(g.app.sides[1].cur().fs.is_local());
}

/// Times for a large folder: `cargo test --release speed -- --ignored --nocapture`
#[test]
#[ignore]
fn speed() {
    let n = 20_000;
    let files: Vec<String> = (0..n).map(|i| format!("l/file number {i:05}.{}", ["txt", "jpg", "rs", "zip"][i % 4])).collect();
    let mut g = Gui::new("speed", &files.iter().map(|x| (x.as_str(), "x")).collect::<Vec<_>>());
    let ms = |t: Instant, n: u32| t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    fn many(g: &mut Gui, name: &str, n: u32, mut f: impl FnMut(&mut Gui)) { let t = Instant::now(); for _ in 0..n { f(g); } println!("{:8.2} ms  {name}", t.elapsed().as_secs_f64() * 1000.0 / n as f64); }
    for (k, m) in [("Ctrl+F1", "brief"), ("Ctrl+Shift+F1", "thumbs"), ("Ctrl+F2", "full")] {
        many(&mut g, &format!("{m}: switch"), 1, |g| g.key(k));
        many(&mut g, &format!("{m}: frame"), 40, |g| g.frame());
        many(&mut g, &format!("{m}: cursor down"), 40, |g| g.key("Down"));
        many(&mut g, &format!("{m}: paint"), 10, |g| { g.paint(); });
    }
    many(&mut g, "typing a letter", 20, |g| g.type_text("x")); g.key("Esc");
    many(&mut g, "mark all", 1, |g| g.key("Ctrl+A"));
    many(&mut g, "frame with all marked", 40, |g| g.frame());
    many(&mut g, "sort by size", 1, |g| g.key("Ctrl+F6"));
    many(&mut g, "read again", 3, |g| g.key("Ctrl+R"));
    many(&mut g, "quick search letter", 1, |g| g.key("Alt+f")); many(&mut g, "frame in quick search", 20, |g| g.frame()); g.key("Esc");
    many(&mut g, "menu open: frame", 1, |g| { g.click("Commands"); }); many(&mut g, "menu frame", 40, |g| g.frame()); g.key("Esc");
    // large files
    let lines = |k: usize| (0..200_000).map(|i| format!("line {} {}\n", i * k % 7919, i % 13)).collect::<String>();
    fs::write(g.p("l/00a"), lines(3)).unwrap(); fs::write(g.p("r/00b"), lines(5)).unwrap(); g.app.refresh_all();
    g.select("00a"); many(&mut g, "Lister 3 MB", 1, |g| g.key("F3")); g.focus_window("Lister"); many(&mut g, "Lister page", 20, |g| g.key("PgDown")); g.key("Esc"); g.focus_window("");
    g.select("00a"); many(&mut g, "Editor 3 MB", 1, |g| g.key("F4")); g.focus_window("Editor"); many(&mut g, "Editor letter", 10, |g| g.type_text("x")); 
    g.close_window(); g.app.dialogs.clear(); g.focus_window("");
    let t = Instant::now(); let c = crate::windows::compare_files(&g.p("l/00a"), &g.p("r/00b")); assert!(c.1 > 0); println!("{:8.2} ms  compare very different files", ms(t, 1));
}

// ------------------------------------------------------------ wishes of users

/// The program started again with the settings saved so far.
fn restart(args: &[String]) -> Headless<PixelApp> { config::with_mut(|c| *c = config::Config::reload()); Headless::new(PixelApp::new(pixelui::Waker::dummy(), args), 1150.0, 740.0) }

#[test]
fn escape_unmarks_and_ctrl_shift_marks_the_cursor_too() {
    let mut g = Gui::new("esc", &[("l/a", ""), ("l/b", ""), ("l/c", ""), ("l/d", "")]);
    g.select("a"); g.key("Ctrl+Shift+Down"); assert_eq!((g.marked(), g.cur()), (vec!["a".to_string(), "b".into()], "b".into()));
    g.key("Ctrl+Shift+Down"); assert_eq!(g.marked(), ["a", "b", "c"]);
    // what is typed goes first
    g.app.cmdline = "x".into(); g.key("Esc"); assert_eq!((g.marked().len(), g.app.cmdline.as_str()), (3, ""));
    g.key("Esc"); assert!(g.marked().is_empty());
    g.key("Home"); g.key("Ctrl+Shift+End"); assert_eq!(g.marked(), ["a", "b", "c", "d"]); g.key("Esc");
    g.select("a"); g.key("Shift+Down"); assert_eq!((g.marked(), g.cur()), (vec!["a".to_string(), "b".into()], "b".into()));
}

#[test]
fn shift_marks_up_to_the_cursor() {
    let mut g = Gui::new("shift", &[("l/a", ""), ("l/b", ""), ("l/c", ""), ("l/d", ""), ("l/e", "")]);
    for mode in ["cm_FullView", "cm_BriefView"] {
        g.cmd(mode);
        g.select("b"); g.key("Shift+PgDown"); assert_eq!((g.marked(), g.cur()), (["b", "c", "d", "e"].map(String::from).to_vec(), "e".into()));
        // back: the marks go with the cursor, also to the other side of the start
        g.key("Shift+Up"); assert_eq!(g.marked(), ["b", "c", "d"]);
        g.key("Shift+Home"); assert_eq!(g.marked(), ["a", "b"]);
        g.key("Esc");
        // marks from before stay
        g.select("e"); g.key("Insert"); g.select("a"); g.key("Shift+Down"); g.key("Shift+Down"); assert_eq!(g.marked(), ["a", "b", "c", "e"]);
        g.key("Shift+Up"); assert_eq!(g.marked(), ["a", "b", "e"]);
        // a new start after the cursor went on without Shift
        g.key("Down"); g.key("Down"); g.key("Shift+Up"); assert_eq!(g.marked(), ["a", "b", "c", "d", "e"]);
        g.key("Esc");
        g.key("Home"); g.key("Shift+Down"); assert_eq!((g.marked(), g.cur()), (vec!["a".to_string()], "a".into()), "from ..");
        g.key("Esc");
    }
}

#[test]
fn space_marks_and_stays() {
    let mut g = Gui::new("spacestay", &[("l/a", ""), ("l/b", ""), ("l/d/x", "12345")]);
    g.select("a"); g.key("Space"); assert_eq!((g.marked(), g.cur()), (vec!["a".to_string()], "a".into()));
    g.key("Space"); assert!(g.marked().is_empty());
    let size = |g: &Gui| g.app.ap().current().and_then(|e| e.dir_size);
    g.select("d"); g.key("Space"); g.wait("size", |g| size(g) == Some(5)); assert_eq!((g.marked(), g.cur()), (vec!["d".to_string()], "d".into()));
    // marked again: the size as it is now
    fs::write(g.p("l/d/y"), "123").unwrap(); g.key("Space"); g.key("Space"); g.wait("new size", |g| size(g) == Some(8));
    // settings of an older version: switched off once, after that the choice of the user counts
    fs::create_dir_all(config::config_dir()).unwrap(); fs::write(config::config_file(), r#"{"space_moves_down": true, "setup_done": true, "check_updates_on_start": false}"#).unwrap();
    config::with_mut(|c| *c = config::Config::reload()); assert!(!config::b("space_moves_down"));
    config::set("space_moves_down", true); config::save(); config::with_mut(|c| *c = config::Config::reload());
    g.select("a"); g.key("Space"); assert_eq!(g.cur(), "b");
}

#[test]
fn properties_of_the_system_first() {
    let mut g = Gui::new("props", &[("l/a.sys", ""), ("l/b.sys", ""), ("l/c.txt", ""), ("l/d.sys/", "")]);
    launched::take();
    g.select("a.sys"); g.key("Insert"); g.key("Insert"); g.key("Alt+Enter");
    assert_eq!(launched::take(), [format!("properties|{}|{}", g.p("l/a.sys"), g.p("l/b.sys"))]); assert!(g.app.dialogs.is_empty());
    g.key("Esc"); g.select("c.txt"); g.key("Alt+Enter"); assert_eq!(g.title(), "Properties"); g.key("Esc");
    // Ctrl+Enter too, also for a folder
    g.select("d.sys"); g.key("Ctrl+Enter"); assert_eq!(launched::take(), [format!("properties|{}", g.p("l/d.sys"))]);
    g.key("Menu"); assert!(g.shows("Ctrl+Enter")); g.click("Properties…"); assert_eq!(launched::take().len(), 1);
}

#[cfg(unix)]
#[test]
fn run_as_administrator() {
    use std::os::unix::fs::PermissionsExt;
    let mut g = Gui::new("admin", &[("l/run it.sh", "#!/bin/sh\n"), ("l/doc.txt", "x")]);
    fs::set_permissions(g.p("l/run it.sh"), fs::Permissions::from_mode(0o755)).unwrap(); launched::take();
    g.select("doc.txt"); g.key("Menu"); assert!(!g.shows("Run as administrator")); g.key("Esc");
    g.key("Ctrl+Alt+Enter"); assert_eq!(g.title(), "Run as administrator"); g.key("Esc"); assert!(launched::take().is_empty());
    g.select("run it.sh"); g.key("Menu"); assert!(g.click("Run as administrator"));
    let l = launched::take(); assert!(l.len() == 1 && l[0].contains(&format!("sudo -- '{}'", g.p("l/run it.sh"))), "{l:?}");
    g.key("Ctrl+Alt+Enter"); assert_eq!(launched::take(), l);
}

#[test]
fn windows_shares() {
    let mut g = Gui::new("shares", &[("net/public/doc/x", ""), ("net/secret/y", ""), ("l/f", "")]);
    *crate::net::sys::FOLDER.lock().unwrap() = g.p("net");
    // from the list of computers into a share and up again
    g.cmd("cm_NetworkBrowse"); g.idle(); assert_eq!((g.names(0), g.here()), (vec!["nas".to_string()], String::new()));
    g.key("Enter"); g.idle(); assert_eq!(g.names(0), ["public", "secret"]);
    // computers and shares cannot be deleted or copied
    g.select("public"); for k in ["F8", "F5", "F6", "Shift+Del"] { g.key(k); assert!(g.message().contains("only available in local folders"), "{k}"); g.done(); }
    assert!(g.exists("net/public/doc/x"));
    g.key("Enter"); g.idle(); assert_eq!(g.here(), g.p("net/public"));
    g.key("Backspace"); g.idle(); assert_eq!((g.names(0).len(), g.cur()), (2, "public".into()));
    g.key("Backspace"); g.idle(); assert_eq!(g.cur(), "nas"); g.key("Backspace"); assert_eq!(g.cur(), "nas");
    // typed, with and without cd
    g.type_text(r"cd \\nas\public\doc"); g.key("Enter"); g.idle(); assert_eq!(g.here(), g.p("net/public/doc"));
    g.type_text("smb://nas"); g.key("Enter"); g.idle(); assert_eq!(g.names(0), ["public", "secret"]);
    g.type_text("cd .."); g.key("Enter"); g.idle(); assert_eq!(g.names(0), ["nas"]); g.type_text("cd nas"); g.key("Enter"); g.idle(); assert_eq!(g.names(0), ["public", "secret"]);
    g.type_text("cd public"); g.key("Enter"); g.idle(); assert_eq!(g.here(), g.p("net/public"));
    // name and password
    g.type_text(r"cd \\nas\secret"); g.key("Enter"); g.idle(); assert_eq!(g.title(), "Log in");
    g.key("Ctrl+A"); g.type_text("anna"); g.key("Tab"); g.type_text("falsch"); g.key("Enter"); g.idle(); assert_eq!(g.title(), "Log in");
    g.key("Ctrl+A"); g.type_text("anna"); g.key("Tab"); g.type_text("geheim"); g.key("Enter"); g.idle(); assert_eq!((g.here(), g.title().as_str()), (g.p("net/secret"), ""));
    g.type_text(r"cd \\away"); g.key("Enter"); g.idle(); assert!(g.message().contains("no such server")); g.done();
    assert_eq!(g.here(), g.p("net/secret"));
}

#[test]
fn tabs_can_be_renamed() {
    let mut g = Gui::new("tabname", &[("l/sub/deep/x", ""), ("l/other/", "")]);
    g.key("Ctrl+T"); g.select("sub"); g.key("Enter");
    let (x, y) = g.texts().iter().filter(|t| t.0 == "sub").min_by(|a, b| a.1.y.total_cmp(&b.1.y)).unwrap().1.center();
    g.right_click_at(x, y); assert!(g.click("Rename tab…")); g.key("Ctrl+A"); g.type_text("Work"); g.key("Enter");
    assert!(g.shows("Work")); g.select("deep"); g.key("Enter"); assert!(g.shows("Work"));
    g.cmd("cm_LockTabNav"); assert!(g.shows("+ Work"));
    g.app.save_state();
    let h = restart(&[]); assert!(h.shows("+ Work")); drop(h);
    // no name: the folder again
    g.cmd("cm_LockTabNav"); g.cmd("cm_RenameTab"); g.key("Ctrl+A"); g.key("Del"); g.key("Enter"); assert!(!g.shows("Work")); assert_eq!(g.app.ap().tab_title(), "deep");
}

#[test]
fn a_tab_with_changed_folder_keeps_the_name_of_the_locked_one() {
    let mut g = Gui::new("tablock", &[("l/sub/deep/x", ""), ("l/other/", "")]);
    g.key("Ctrl+T"); g.select("sub"); g.key("Enter"); g.cmd("cm_LockTabNav"); g.select("deep"); g.key("Enter");
    assert_eq!((g.here(), g.app.ap().tab_title()), (g.p("l/sub/deep"), "+* sub".into()));
    g.key("Ctrl+Tab"); g.frame(); assert!(g.shows("+* sub"));
    g.key("Ctrl+Tab"); g.frame(); assert_eq!(g.here(), g.p("l/sub"));
}

#[test]
fn locked_tabs_and_sorting_survive_every_start() {
    let mut g = Gui::new("restart", &[("l/usb/a", ""), ("l/two/", ""), ("n/", "")]);
    let (usb, two, n) = (g.p("l/usb"), g.p("l/two"), g.p("n"));
    g.app.add_tab(0, &two, true).unwrap(); g.app.add_tab(0, &usb, true).unwrap(); g.cmd("cm_LockTab"); g.key("Ctrl+F5"); g.cmd("cm_ReverseOrder"); g.key("Ctrl+Shift+Tab");
    g.key("Ctrl+F6"); assert_eq!(g.here(), two);
    g.app.save_state();
    let tabs = |h: &Headless<PixelApp>| h.app.sides[0].tabs.iter().map(|t| (util::basename(&t.inner), t.locked, t.sort_col, t.sort_desc)).collect::<Vec<_>>();
    let t = |n: &str, l: bool, c: usize, d: bool| (n.to_string(), l, c, d);
    let h = restart(&[]); assert_eq!(tabs(&h), [t("l", false, 0, false), t("two", false, 2, false), t("usb", true, 3, true)]); drop(h);
    // started with a folder, or with a start folder: the locked tab is still there, the new one is sorted as before
    let mut h = restart(&[n.clone()]); assert_eq!(tabs(&h), [t("usb", true, 3, true), t("n", false, 2, false)]); assert_eq!(h.app.sides[0].active, 1);
    h.app.save_state(); drop(h);
    let h = restart(&[]); assert_eq!(tabs(&h).len(), 3, "only looking does not change the saved tabs"); drop(h);
    config::set("start_left", n.as_str()); config::save(); let h = restart(&[]); assert_eq!(tabs(&h)[0], t("usb", true, 3, true)); drop(h); config::set("start_left", ""); config::save();
    // its drive is not there at one start
    fs::rename(&usb, g.p("away")).unwrap();
    let mut h = restart(&[]); assert_eq!(h.app.sides[0].tabs[2].tab_title(), "* usb"); h.app.add_tab(0, &n, true).unwrap(); h.app.save_state(); drop(h);
    fs::rename(g.p("away"), &usb).unwrap();
    let h = restart(&[]); assert!(h.app.sides[0].tabs.iter().any(|t| t.locked && t.inner == usb));
}

#[test]
fn two_windows_keep_each_others_changes() {
    let mut g = Gui::new("twowin", &[("l/a", "")]);
    g.app.save_state();
    // the other window locks a tab and adds to the hotlist
    let f = config::config_file(); let mut v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&f).unwrap()).unwrap();
    v["left"] = serde_json::json!({"tabs": [{"location": "/", "locked": true}], "active": 0}); v["hotlist"] = serde_json::json!([["x", "/"]]);
    fs::write(&f, v.to_string()).unwrap();
    g.app.splitter = 0.4; g.app.save_state();
    let read = || serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&f).unwrap()).unwrap();
    assert_eq!((&read()["left"], &read()["hotlist"]), (&v["left"], &v["hotlist"])); assert!((read()["splitter"].as_f64().unwrap() - 0.4).abs() < 1e-3);
    // a damaged file: the last good one is used
    fs::write(&f, "").unwrap(); assert_eq!(config::Config::reload().get("hotlist"), &v["hotlist"]);
}

#[test]
fn packages_and_pictures_open_with_the_system() {
    let mut g = Gui::new("deb", &[("l/a.zip", EMPTY_ZIP), ("l/p.deb", EMPTY_ZIP), ("l/q.pkg.tar.zst", EMPTY_ZIP), ("l/r.docx", EMPTY_ZIP), ("l/s.png", "x"), ("l/t.unknown", "x")]);
    launched::take();
    for f in ["p.deb", "q.pkg.tar.zst", "r.docx", "s.png"] { g.select(f); g.key("Enter"); assert_eq!((launched::take(), g.here()), (vec![format!("open|{}", g.p(&format!("l/{f}")))], g.p("l")), "{f}"); }
    let (x, y) = g.find("p").unwrap(); g.double_click_at(x, y); assert_eq!(launched::take().len(), 1);
    g.select("p.deb"); g.key("Ctrl+PgDown"); assert!(g.app.ap().location().ends_with("p.deb"), "{}", g.message()); g.key("Backspace"); assert_eq!(g.cur(), "p.deb");
    g.select("a.zip"); g.key("Enter"); assert!(g.app.ap().location().ends_with("a.zip")); g.key("Backspace");
    config::set("enter_opens_archives", false); g.key("Enter"); assert_eq!(launched::take(), [format!("open|{}", g.p("l/a.zip"))]);
    // no program for it
    g.select("t.unknown"); g.key("Enter"); g.frame(); assert!(g.shows("Choose a program?")); g.key("Enter"); assert_eq!(g.title(), "Open with"); g.done();
}

#[test]
fn alt_opens_the_menu() {
    use pixelui::Mods;
    let mut g = Gui::new("alt", &[("l/a", ""), ("l/b", "")]);
    let tap = |g: &mut Gui| { g.set_mods(Mods::ALT); g.frame(); g.set_mods(Mods::NONE); g.frame(); g.frame(); };
    tap(&mut g); g.key("Down"); assert!(g.shows("Multi-rename…")); g.key("Right"); assert!(g.shows("Mark group…") && !g.shows("Multi-rename…")); g.key("Left"); assert!(g.shows("Multi-rename…"));
    // Esc: first the menu, then the bar
    g.key("Esc"); assert!(!g.shows("Multi-rename…")); g.key("Right"); g.key("Enter"); assert!(g.shows("Mark group…")); g.key("Esc"); g.key("Esc");
    g.select("a"); g.key("Down"); assert_eq!(g.cur(), "b", "the keys belong to the list again");
    // the underlined letter; nothing arrives in the command line
    tap(&mut g); g.key("h"); assert!(g.shows("Check for updates…")); g.key("Down"); g.key("Enter"); assert_eq!((g.title().as_str(), g.app.cmdline.as_str()), ("Keyboard shortcuts", "")); g.done();
    // twice: closed again
    tap(&mut g); tap(&mut g); g.key("Up"); assert_eq!(g.cur(), "a");
    // Alt as part of a combination
    g.set_mods(Mods::ALT); g.frame(); g.queue_key("Alt+Down", None); g.frame(); g.frame(); g.key("Esc"); g.frame(); g.key("Down"); assert_eq!(g.cur(), "b");
    g.key("Alt+a"); g.key("Esc"); g.key("Down"); assert_eq!(g.cur(), "b");
}

#[test]
fn f5_selects_the_parts_of_a_path() {
    let mut g = Gui::new("f5", &[("l/a.tar.txt", "1")]);
    // replacing the selected part shows what was selected
    let r = g.p("r");
    for (n, want) in [(1, format!("{r}/X.txt")), (2, format!("{r}/X")), (3, "X".into()), (4, "X/a.tar.txt".into()), (5, format!("{r}/X.txt"))] {
        for key in ["F5", "F6"] {
            g.select("a.tar.txt"); g.key("F5"); for _ in 0..n { g.key(key); } g.type_text("X");
            match &g.app.dialogs.last().unwrap().kind { crate::dialogs::Kind::Copy { target, .. } => assert_eq!(*target, want, "{n} × {key}"), _ => panic!() }
            g.done();
        }
    }
}

#[test]
fn f5_and_f6_select_the_parts_of_a_name_while_renaming() {
    let mut g = Gui::new("f6ren", &[("l/a.b.txt", "1"), ("l/dir.x/", ""), ("l/plain", "")]);
    for mode in ["cm_FullView", "cm_BriefView", "cm_ThumbnailsView"] {
        g.cmd(mode);
        for (name, n, want) in [("a.b.txt", 0, "X.txt"), ("a.b.txt", 1, "a.b.X"), ("a.b.txt", 2, "X"), ("a.b.txt", 3, "X.txt"), ("dir.x", 1, "X"), ("plain", 1, "X")] {
            for key in ["F5", "F6"] {
                g.select(name); g.key("Shift+F6"); for _ in 0..n { g.key(key); }
                assert!(g.app.dialogs.is_empty()); g.type_text("X");
                assert_eq!(g.app.ap().renaming.as_ref().map(|r| r.1.as_str()), Some(want), "{mode} {name} {n} × {key}");
                g.key("Esc"); assert!(g.app.ap().renaming.is_none());
            }
        }
    }
    // afterwards F6 moves again
    g.cmd("cm_FullView"); g.select("plain"); g.key("F6"); assert_eq!(g.title(), "Move/rename");
}

#[test]
fn drive_button_follows_the_other_panel() {
    let mut g = Gui::new("drv2", &[("m/a/x/y/", ""), ("m/b/z/", "")]);
    let d = |p: String| util::Drive { label: format!("drive {}", util::basename(&p)), path: p, icon: "drive-harddisk", letter: String::new() };
    g.app.drives = vec![d(g.p("m/a")), d(g.p("m/b"))];
    let (a, y) = (g.p("m/a"), g.p("m/a/x/y")); g.app.sides[0].cur_mut().set_location(&y, None, true, false).unwrap(); g.app.active = 1; g.frame();
    let click = |g: &mut Gui, l: &str| { let (x, y) = g.texts().iter().filter(|t| t.0 == l).max_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap().1.center(); g.click_at(x, y); };
    click(&mut g, "drive a"); assert_eq!(g.side(1), y); click(&mut g, "drive a"); assert_eq!(g.side(1), a);
    click(&mut g, "drive b"); assert_eq!(g.side(1), g.p("m/b"));
}

#[test]
fn own_buttons_for_folders_and_programs() {
    let mut g = Gui::with("ownbtn", &[("l/my dir/f", ""), ("l/tool.AppImage", "x"), ("l/doc.txt", "")], || config::set("buttons", serde_json::json!([])));
    let bar = |i: usize| (24.0 + 34.0 * i as f32, 53.0);
    // dragged onto the bar
    let from = g.find("my dir").unwrap(); g.drag(from, (600.0, 53.0)); assert!(g.app.dialogs.is_empty()); assert_eq!(crate::buttonbar::load().len(), 1);
    g.click_at(bar(0).0, bar(0).1); assert_eq!(g.here(), g.p("l/my dir")); g.key("Backspace");
    g.select("tool.AppImage"); g.key("Menu"); assert!(g.click("Add to button bar")); launched::take(); g.click_at(bar(1).0, bar(1).1); assert_eq!(launched::take(), [g.p("l/tool.AppImage")]);
    g.move_mouse(900.0, 53.0); let p = PathBuf::from(g.p("l/doc.txt")); g.drop_files(vec![p]); g.click_at(bar(2).0, bar(2).1); assert_eq!(launched::take(), [format!("open|{}", g.p("l/doc.txt"))]);
    // another icon
    picture(&g.p("l/red.png"), 40, 40, [255, 0, 0]);
    g.right_click_at(bar(1).0, bar(1).1); assert!(g.click("Change button…")); assert!(g.click("empty = automatic")); let i = g.p("l/red.png"); g.type_text(&i); g.key("Enter");
    assert_eq!((crate::buttonbar::load()[1].1.clone(), g.app.dialogs.len()), (i, 0)); g.move_mouse(600.0, 500.0); g.frame();
    let (w, _, px) = g.paint(); let q = (53 * w as usize + bar(1).0 as usize) * 4; assert!(px[q] > 200 && px[q + 1] < 60, "the chosen icon is drawn");
    g.right_click_at(bar(0).0, bar(0).1); g.click("Remove button"); assert_eq!(crate::buttonbar::load().len(), 2);
    g.right_click_at(700.0, 53.0); assert!(g.click("New button…")); g.type_text("gimp %s"); g.key("Enter"); assert_eq!(crate::buttonbar::load()[2].0, "gimp %s");
}

#[test]
fn about_shows_the_release_date() {
    let mut g = Gui::new("about", &[]);
    g.cmd("cm_About"); assert!(g.shows(&format!("{}  (released on 20", env!("CARGO_PKG_VERSION"))));
}

#[test]
fn drive_buttons_show_their_letters() {
    let mut g = Gui::new("letters", &[]);
    let d = |l: &str, n: &str, p: &str| util::Drive { letter: l.into(), label: n.into(), path: p.into(), icon: "drive-harddisk" };
    g.app.drives = vec![d("c", "/", "/"), d("d", "Work", "/work"), d("h", "~", "/home/x"), d("e", "E:", "E:/")]; g.frame();
    for l in ["C: /", "D: Work", "H: ~", "E:"] { assert!(g.shows(l), "{l}"); }
    // no room for names
    g.app.drives = (0..12).map(|i| d(&"cdefghijklmn"[i..=i], "a long name of a drive", &format!("/{i}"))).collect(); g.frame();
    assert!(g.shows("D:") && !g.shows("D: a long"));
}

#[test]
fn a_button_leads_to_its_folder() {
    let mut g = Gui::with("goto", &[("r/apps/tool.AppImage", "x"), ("r/docs/", "")], || config::set("buttons", serde_json::json!([])));
    let (tool, docs) = (g.p("r/apps/tool.AppImage"), g.p("r/docs"));
    g.app.add_buttons(vec![tool, docs], 0); g.cmd("cm_AddToButtonBar"); g.frame();
    let mut b = crate::buttonbar::load(); b.push(("cm_Copy".into(), String::new(), String::new())); b.push(("/gone/x".into(), String::new(), String::new())); crate::buttonbar::store(&b); g.frame();
    let go = |g: &mut Gui, i: usize| { g.right_click_at(24.0 + 34.0 * i as f32, 53.0); assert!(g.click("Go to its folder")); g.frame(); };
    go(&mut g, 0); assert_eq!((g.here(), g.cur()), (g.p("r/apps"), "tool.AppImage".into()));
    go(&mut g, 1); assert_eq!((g.here(), g.cur()), (g.p("r"), "docs".into()));
    // nothing to go to
    for i in [2, 3] { go(&mut g, i); assert_eq!(g.here(), g.p("r")); g.key("Esc"); }
}

#[test]
fn icons_are_chosen_from_a_list() {
    let mut g = Gui::with("icons", &[], || config::set("buttons", serde_json::json!([["gimp %s", "", "Gimp"], ["cd /usr", "", "usr"]])));
    // in the settings: chosen for the marked button without a further click
    g.cmd("cm_Config"); g.click("Button bar"); assert!(g.click("Choose…")); assert_eq!(g.title(), "Choose icon");
    g.type_text("hotl"); g.frame(); assert!(!g.shows("copy")); assert!(g.click("hotlist")); assert_eq!(g.title(), "Settings"); assert!(g.click("OK"));
    assert_eq!(crate::buttonbar::load()[0].1, "tool:hotlist"); assert_eq!(crate::buttonbar::load()[1].1, "");
    // with the right button, and back again
    g.right_click_at(58.0, 53.0); assert!(g.click("Choose icon…")); g.type_text("home"); g.frame(); assert!(g.click("home")); assert_eq!(crate::buttonbar::load()[1].1, "tool:home");
    g.right_click_at(58.0, 53.0); g.click("Choose icon…"); assert!(g.click("Automatic")); assert_eq!(crate::buttonbar::load()[1].1, "");
    // a new button
    g.right_click_at(700.0, 53.0); g.click("New button…"); g.type_text("x"); g.click("Choose…"); g.type_text("usb"); g.frame(); g.click("usb"); assert_eq!(g.title(), "New button"); g.key("Enter");
    assert_eq!(crate::buttonbar::load()[2], ("x".into(), "tool:usb".into(), String::new()));
    for (n, i) in crate::buttonbar::own_icons() { assert!(crate::buttonbar::chosen_icon(&i, 40).is_some(), "{n}"); }
}

#[test]
fn models_are_shown() {
    use crate::windows::Win;
    let cube = crate::model::tests::BOX;
    let mut g = Gui::new("model", &[("l/box.obj", cube), ("l/broken.stl", "solid nothing")]);
    fs::write(g.p("l/code.obj"), [0x4c, 1, 0, 0, 0, 0, 0, 0]).unwrap(); g.app.refresh_all();
    fn ready(g: &Gui) -> bool { matches!(g.app.win.list.last(), Some(Win::Lister(l)) if l.model().is_some_and(|m| m.ready())) }
    g.select("box.obj"); g.key("F3"); assert!(g.focus_window("Lister")); g.wait("model", ready);
    assert!(g.texts().iter().any(|t| t.0.contains("10 × 20 × 30") && t.0.contains("12 triangles")));
    for k in ["Left", "Up", "+", "-", "0"] { g.key(k); }
    g.drag((500.0, 300.0), (600.0, 350.0)); g.wheel(2.0);
    g.key("1"); assert!(!ready(&g)); g.key("5"); g.wait("model again", ready);
    g.key("n"); g.wait("message", |g| g.texts().iter().any(|t| t.0.contains("This 3D model cannot be read."))); g.key("Esc");
    // written by a compiler: no model
    g.select("code.obj"); g.key("F3"); assert!(g.focus_window("Lister")); assert!(g.texts().iter().any(|t| t.0.contains("Hex"))); g.key("Esc");
    // quick view: a file that is no model is shown as text
    g.select("broken.stl"); g.key("Ctrl+Q"); g.wait("text", |g| g.texts().iter().any(|t| t.0.contains("solid nothing")));
}
