//! Settings dialog (same tabs as the Python version) and the first-start setup wizard.
use crate::{config, dialogs::{check, list_keys, row}, i18n::{self, tr}, util};
use pixelui::*;

pub struct Settings { tab: usize, buttons: Vec<(String, String, String)>, btn_st: TableState, btn_cmd: String, btn_icon: String, btn_tip: String, hk_st: TableState, hk_edit: String,
    drv_st: TableState, drv_letter: String, colors: [String; 5], snapshot: serde_json::Value,
    /// The icon dialog is to be opened for this icon.
    pub want_icon: Option<String> }

const TABS: [&str; 10] = ["Appearance", "Operation", "Quick search", "Mark", "Programs", "Colors", "Start", "Drives", "Button bar", "Shortcuts"];

impl Settings {
    pub fn new(tab: usize) -> Self {
        let tab = if tab == 5 { 8 } else { tab };
        let buttons = crate::buttonbar::load();
        let colors = ["color_mark", "color_text", "color_bg", "color_cursor", "color_cursor_text"].map(config::s);
        let snapshot = serde_json::json!(["show_hidden"].iter().map(|k| config::get(k)).collect::<Vec<_>>());
        let (btn_cmd, btn_icon, btn_tip) = buttons.first().cloned().unwrap_or_default();
        Settings { tab, buttons, btn_st: TableState::default(), btn_cmd, btn_icon, btn_tip, hk_st: TableState::default(), hk_edit: crate::commands::shortcut(crate::commands::COMMANDS[0].0),
            drv_st: TableState::default(), drv_letter: String::new(), colors, snapshot, want_icon: None }
    }

    /// An icon was chosen for the button that is being edited.
    pub fn set_icon(&mut self, icon: String) {
        if let Some(b) = self.buttons.get_mut(self.btn_st.cursor).filter(|b| b.0 == self.btn_cmd) { b.1 = icon.clone(); }
        self.btn_icon = icon;
    }

    /// None = still open, Some(true) = OK, Some(false) = cancel.
    pub fn draw(&mut self, ui: &mut Ui) -> Option<bool> {
        let _ = &self.snapshot;
        let rh = ui.row_height();
        let (bot, rest) = ui.rect.cut_bottom(rh + 14.0);
        let (tabs_r, body) = rest.cut_top(rh + 8.0);
        let labels: Vec<String> = TABS.iter().map(|t| tr(t)).collect();
        if let Some(i) = ui.tab_bar(Id::new("set-tabs"), tabs_r, &labels, self.tab, false).clicked { self.tab = i; }
        ui.rect = body.shrink2(8.0, 8.0);
        let b = |ui: &mut Ui, key: &str, text: &str| { let mut v = config::b(key); if check(ui, &mut v, &tr(text)) { config::set(key, v); } };
        let choice = |ui: &mut Ui, key: &str, label: &str, opts: &[(&str, &str)]| {
            let r = row(ui, &tr(label), 230.0);
            let cur = config::s(key);
            let mut i = opts.iter().position(|o| o.0 == cur).unwrap_or(0);
            let names: Vec<String> = opts.iter().map(|o| tr(o.1)).collect();
            if ui.combo(Id::new(("set-combo", key)), Rect::new(r.x, r.y, r.w.min(320.0), r.h), &mut i, &names) { config::set(key, opts[i].0); }
        };
        let text = |ui: &mut Ui, key: &str, label: &str, hint: &str| {
            let r = row(ui, &tr(label), 230.0);
            let mut v = config::s(key);
            if ui.text_edit_ex(Id::new(("set-text", key)), r, &mut v, &tr(hint), false).changed { config::set(key, v); }
        };
        match self.tab {
            0 => {
                for (k, t) in [("show_hidden", "Show hidden files (Ctrl+H)"), ("dirs_first", "Folders always first"), ("show_icons", "Show icons"), ("show_buttonbar", "Show button bar"),
                    ("show_drivebar", "Show drive bar"), ("show_cmdline", "Show command line"), ("show_fkeys", "Show function key bar"), ("show_drivebuttons", "Show drive buttons (c: d: …)"),
                    ("show_tabs_always", "Always show tab bar (even with one tab)"), ("show_dotdot", "Show “..” entry"), ("alt_rows", "Alternate row colors"),
                    ("natural_sort", "Natural sorting (file2 before file10)"), ("case_sensitive_sort", "Case-sensitive sorting")] { b(ui, k, t); }
                let r = ui.take_top(rh + 2.0);
                let c = r.split_h(&[Len::Fill(1.0); 4], 4.0);
                for (i, (k, t)) in [("col_ext", "Show “Ext.” column"), ("col_size", "Show “Size” column"), ("col_date", "Show “Date” column"), ("col_attr", "Show “Attr.” column")].iter().enumerate() {
                    let mut v = config::b(k); if ui.checkbox(c[i], &mut v, &tr(t)) { config::set(k, v); }
                }
                ui.take_top(6.0);
                choice(ui, "theme", "Color scheme:", &[("system", "System"), ("light", "Light"), ("dark", "Dark")]);
                let langs: Vec<(&str, String)> = i18n::LANGUAGES.iter().map(|(c, n, ok)| (*c, if *ok { n.to_string() } else { format!("{n} ({})", tr("translated by AI")) })).collect();
                let r = row(ui, &tr("Language (after restart):"), 230.0);
                let cur = config::s("language");
                let mut i = langs.iter().position(|l| l.0 == cur).unwrap_or(0);
                let names: Vec<String> = langs.iter().map(|l| l.1.clone()).collect();
                if ui.combo(Id::new("set-lang"), Rect::new(r.x, r.y, 320.0, r.h), &mut i, &names) { config::set("language", langs[i].0); }
                choice(ui, "size_format", "File size:", &[("bytes", "Bytes (1,234,567)"), ("dynamic", "Dynamic (1.2 M)")]);
                text(ui, "date_format", "Date format (Qt):", "yyyy-MM-dd HH:mm");
                let r = row(ui, &tr("Font size:"), 230.0);
                let sizes: Vec<String> = std::iter::once(tr("Default")).chain((8..=20).map(|s| s.to_string())).collect();
                let mut i = (config::i("font_size") as usize).saturating_sub(7).min(sizes.len() - 1);
                if ui.combo(Id::new("set-font"), Rect::new(r.x, r.y, 120.0, r.h), &mut i, &sizes) { config::set("font_size", if i == 0 { 0 } else { i as i64 + 7 }); }
                if crate::settings::default_fm_supported() {
                    let r = ui.take_top(rh + 6.0);
                    if ui.button(Rect::new(r.x, r.y, ui.button_width(&tr("Make PixelCommander my default file manager")), r.h), &tr("Make PixelCommander my default file manager")).clicked { let _ = set_default_file_manager(); }
                }
            }
            1 => {
                for (k, t) in [("confirm_delete", "Confirm delete"), ("use_trash", "Delete to trash (F8/Del); Shift+Del deletes permanently"), ("confirm_drop", "Confirm drag & drop"),
                    ("confirm_exit", "Confirm exit"), ("check_updates_on_start", "Check for updates at startup"), ("dblclick_up", "Double-click on empty space = parent folder"),
                    ("enter_opens_archives", "Enter opens archives (zip, tar, 7z, rar…) like folders, otherwise with the system program")] { b(ui, k, t); }
            }
            2 => {
                choice(ui, "quicksearch_mode", "Start quick search with:", &[("ctrlalt", "Ctrl+Alt+letters"), ("alt", "Alt+letters"), ("letters", "Letters only"), ("letters_dialog", "Letters with search dialog"), ("off", "Disabled (letters → command line)")]);
                for (k, t) in [("qs_show_dialog", "Show search dialog for Ctrl+Alt / Alt too (otherwise hidden, shown in the status bar)"), ("qs_match_begin", "Beginning: name must start with the input (otherwise * before it)"),
                    ("qs_match_end", "End: name must end with the input (otherwise * after it)"), ("qs_filter", "Filter: show only matching files (always, not only with Ctrl+S)")] { b(ui, k, t); }
                choice(ui, "qs_kind", "Search in:", &[("both", "Files and folders"), ("files", "Files only"), ("dirs", "Folders only")]);
                let r = ui.take_top(80.0);
                ui.label_wrapped(r, &tr("Wildcards: * any number of characters, ? exactly one character. Typing the last letter again or ↑/↓ jumps to the next match. Ctrl+S opens quick search with filter, Esc clears the filter."), ui.theme().window_text);
            }
            3 => {
                for (k, t) in [("select_all_dirs", "Ctrl+A / Ctrl+Num+ also marks folders"), ("select_group_dirs", "Num+ / Num− / Num* also apply to folders"),
                    ("plusminus_main", "Use + − * of the main keyboard like the numpad (when the command line is empty)"), ("mark_with_right_mouse", "Right mouse button marks (instead of context menu)"),
                    ("space_moves_down", "Space moves cursor down")] { b(ui, k, t); }
            }
            4 => {
                text(ui, "editor", "Editor (F4), %s = file:", "");
                text(ui, "viewer", "External viewer (F3):", "empty = internal Lister");
                let r = row(ui, &tr("Terminal:"), 230.0);
                let terms = util::installed_terminals();
                let mut v = config::s("terminal");
                let names: Vec<String> = terms.iter().map(|t| t.0.clone()).collect();
                if ui.combo_edit(Id::new("set-term"), r, &mut v, &names).changed { config::set("terminal", v); }
                for (k, t) in [("use_internal_editor", "Use internal editor for F4 (otherwise the program above)"), ("editor_wrap", "Editor: word wrap"), ("editor_line_numbers", "Editor: line numbers"),
                    ("lister_wrap", "Lister: word wrap"), ("internal_image_viewer", "Internal image viewer")] { b(ui, k, t); }
                let r = row(ui, &tr("Editor: tab width:"), 230.0);
                let tw: Vec<String> = [2, 4, 8].iter().map(|x| x.to_string()).collect();
                let mut i = match config::i("editor_tab_width") { 2 => 0, 8 => 2, _ => 1 };
                if ui.combo(Id::new("set-tw"), Rect::new(r.x, r.y, 80.0, r.h), &mut i, &tw) { config::set("editor_tab_width", [2, 4, 8][i]); }
            }
            5 => {
                let names = ["Marked files", "Text", "Background", "Cursor (selection bar)", "Cursor text"];
                let keys = ["color_mark", "color_text", "color_bg", "color_cursor", "color_cursor_text"];
                for i in 0..5 {
                    let r = row(ui, &tr(names[i]), 230.0);
                    let (sw, rest) = r.cut_left(30.0);
                    if let Some(c) = Color::from_hex(&self.colors[i]) { ui.fill_rounded(sw.shrink(2.0), c, 3.0); } else { ui.stroke_rounded(sw.shrink(2.0), ui.theme().mid, 1.0, 3.0); }
                    let (ed, rest) = rest.cut_left(130.0);
                    if ui.text_edit_ex(Id::new(("set-color", i)), ed.shrink2(4.0, 0.0), &mut self.colors[i], "#rrggbb", false).changed { config::set(keys[i], self.colors[i].clone()); }
                    let mut x = rest.x + 6.0;
                    for p in ["#dc0000", "#1f6fd6", "#22a55a", "#f2a516", "#000000", "#ffffff"] {
                        let pr = Rect::new(x, rest.y + 2.0, rest.h - 4.0, rest.h - 4.0);
                        ui.fill_rounded(pr, Color::from_hex(p).unwrap(), 3.0); ui.stroke_rounded(pr, ui.theme().mid, 1.0, 3.0);
                        if ui.interact(pr, Id::new(("pal", i, p))).clicked { self.colors[i] = p.into(); config::set(keys[i], p); }
                        x += rest.h;
                    }
                    if ui.button(Rect::new(x + 8.0, rest.y, 90.0, rest.h), &tr("Default")).clicked { self.colors[i].clear(); config::set(keys[i], ""); }
                }
            }
            6 => { text(ui, "start_left", "Start folder left:", "empty = last used folder"); text(ui, "start_right", "Start folder right:", "empty = last used folder"); }
            7 => {
                let r = ui.take_top(44.0);
                ui.label_wrapped(r, &tr("Assign drive letters (double-click to change a letter). “c:” or “d:\\folder” works in the path bar and command line."), ui.theme().window_text);
                let drives = util::drive_letters();
                let (er, list) = ui.rect.cut_bottom(rh + 10.0);
                let mut cols = [Column::new(tr("Letter"), 70.0), Column::new(tr("Mount point"), 300.0), Column::new(tr("Name"), 200.0)];
                let opts = TableOpts { header: true, row_height: rh, focused: list_keys(ui, &[Id::new("set-drv-l")]), show_cursor: true, alt_rows: false, grid: false, sort: None, keyboard: true };
                let d = &drives;
                let resp = ui.table(Id::new("set-drv"), list, &mut cols, drives.len(), &mut self.drv_st, &opts, &mut |ui, r, c, cr, sel| {
                    let t = ui.theme().clone(); let s = [&d[r].letter, &d[r].path, &d[r].label][c];
                    ui.text_in(cr.shrink2(4.0, 0.0), s, FontId::Sans, ui.font_size(), if sel { t.selection_text } else { t.text }, 0.0);
                });
                if (resp.cursor_moved || resp.clicked.is_some()) && let Some(x) = drives.get(self.drv_st.cursor) { self.drv_letter = x.letter.clone(); }
                if let Some(r) = resp.clicked { self.drv_st.cursor = r; if let Some(d) = drives.get(r) { self.drv_letter = d.letter.clone(); } }
                if resp.double_clicked.is_some() { ui.request_focus(Id::new("set-drv-l")); }
                if resp.activated.is_some() { ui.submit(); }
                ui.rect = er;
                let r = row(ui, &tr("Letter"), 80.0);
                let (ed, bt) = r.cut_left(60.0);
                let enter = ui.text_edit(Id::new("set-drv-l"), ed, &mut self.drv_letter).submitted;
                if (ui.button(Rect::new(bt.x + 8.0, bt.y, 100.0, bt.h), &tr("Apply")).clicked || enter)
                    && let Some(x) = drives.get(self.drv_st.cursor) {
                        let l = self.drv_letter.trim().to_lowercase();
                        if l.len() == 1 && l.chars().all(|c| c.is_ascii_lowercase()) {
                            let mut m = config::get("drive_letters").as_object().cloned().unwrap_or_default();
                            m.retain(|_, v| v.as_str() != Some(&l));
                            m.insert(x.path.clone(), l.into());
                            config::set("drive_letters", serde_json::Value::Object(m));
                        }
                    }
            }
            8 => self.draw_buttons_tab(ui),
            _ => self.draw_hotkeys_tab(ui),
        }
        ui.rect = bot;
        let l = [tr("OK"), tr("Cancel")];
        match ui.dialog_buttons(bot, &[&l[0], &l[1]]) {
            Some(0) => {
                crate::buttonbar::store(&self.buttons);
                config::save(); Some(true)
            }
            Some(_) => { config::with_mut(|c| *c = crate::config::Config::reload()); Some(false) }
            None => None,
        }
    }

    fn draw_buttons_tab(&mut self, ui: &mut Ui) {
        let rh = ui.row_height();
        let (form, list_area) = ui.rect.cut_bottom(rh * 4.0 + 38.0);
        let (side, list) = list_area.cut_right(150.0);
        let labels: Vec<String> = self.buttons.iter().map(|(c, _, t)| if c == "-" { tr("--- Separator ---") } else { if t.is_empty() { crate::commands::label(c).map(tr).unwrap_or_else(|| c.clone()) } else { tr(t) } }).collect();
        let keys = list_keys(ui, &[Id::new("set-btn-cmd"), Id::new("set-btn-icon"), Id::new("set-btn-tip")]);
        let opts = TableOpts { header: false, row_height: rh, focused: keys, show_cursor: true, alt_rows: false, grid: false, sort: None, keyboard: true };
        let buttons = &self.buttons;
        let resp = ui.table(Id::new("set-btns"), list, &mut [Column::new("", list.w - 16.0)], labels.len(), &mut self.btn_st, &opts, &mut |ui, r, _, cr, sel| {
            let t = ui.theme().clone();
            if buttons[r].0 != "-" && let Some(i) = crate::buttonbar::icon_of(&buttons[r].0, &buttons[r].1, 40, ui) { ui.image(Rect::new(cr.x + 4.0, cr.y + (cr.h - 18.0) / 2.0, 18.0, 18.0), &i); }
            ui.text_in(Rect::new(cr.x + 30.0, cr.y, cr.w - 34.0, cr.h), &labels[r], FontId::Sans, ui.font_size(), if sel { t.selection_text } else { t.text }, 0.0);
        });
        if resp.activated.is_some() { ui.submit(); }
        if (resp.cursor_moved || resp.clicked.is_some()) && let Some(b) = self.buttons.get(self.btn_st.cursor) { self.btn_cmd = b.0.clone(); self.btn_icon = b.1.clone(); self.btn_tip = b.2.clone(); }
        let mut sr = side.shrink2(8.0, 0.0);
        let mut sb = |ui: &mut Ui, t: &str| { let (b, r) = sr.cut_top(rh + 6.0); sr = r.cut_top(4.0).1; ui.button(b, &tr(t)).clicked };
        let c = self.btn_st.cursor;
        if sb(ui, "Add") { let i = (c + 1).min(self.buttons.len()); self.buttons.insert(i, (if self.btn_cmd.is_empty() { "-".into() } else { self.btn_cmd.clone() }, self.btn_icon.clone(), self.btn_tip.clone())); self.btn_st.cursor = i; }
        if sb(ui, "Add separator") { let i = (c + 1).min(self.buttons.len()); self.buttons.insert(i, ("-".into(), String::new(), String::new())); }
        if sb(ui, "Change") && c < self.buttons.len() { self.buttons[c].0 = self.btn_cmd.clone(); self.buttons[c].1 = self.btn_icon.clone(); self.buttons[c].2 = self.btn_tip.clone(); }
        if sb(ui, "Remove") && c < self.buttons.len() { self.buttons.remove(c); }
        if sb(ui, "Up") && c > 0 && c < self.buttons.len() { self.buttons.swap(c, c - 1); self.btn_st.cursor -= 1; }
        if sb(ui, "Down") && c + 1 < self.buttons.len() { self.buttons.swap(c, c + 1); self.btn_st.cursor += 1; }
        if sb(ui, "Restore defaults") { self.buttons = config::default_buttons().as_array().unwrap().iter().map(|b| (b[0].as_str().unwrap().to_string(), String::new(), b[2].as_str().unwrap_or("").to_string())).collect(); }
        ui.rect = form;
        ui.take_top(6.0);
        let r = row(ui, &tr("Command:"), 120.0);
        let cmds: Vec<String> = crate::commands::COMMANDS.iter().map(|c| c.0.to_string()).collect();
        ui.combo_edit(Id::new("set-btn-cmd"), r, &mut self.btn_cmd, &cmds);
        if crate::dialogs::icon_row(ui, "set-btn-icon", &self.btn_cmd, &mut self.btn_icon) { self.want_icon = Some(self.btn_icon.clone()); }
        let r = row(ui, &tr("Tooltip:"), 120.0);
        ui.text_edit_ex(Id::new("set-btn-tip"), r, &mut self.btn_tip, &tr("or external command, e.g. gimp %s"), false);
    }

    fn draw_hotkeys_tab(&mut self, ui: &mut Ui) {
        let rh = ui.row_height();
        let r = ui.take_top(rh + 4.0); ui.label(r, &tr("Custom shortcuts (double-click a key to change, empty = default):"));
        let (form, list) = ui.rect.cut_bottom(rh + 12.0);
        let cmds = crate::commands::COMMANDS;
        let mut cols = [Column::new(tr("Command"), 220.0), Column::new(tr("Description"), 300.0), Column::new(tr("Key"), 140.0)];
        let opts = TableOpts { header: true, row_height: rh, focused: list_keys(ui, &[Id::new("set-hk-key")]), show_cursor: true, alt_rows: true, grid: false, sort: None, keyboard: true };
        let resp = ui.table(Id::new("set-hk"), list, &mut cols, cmds.len(), &mut self.hk_st, &opts, &mut |ui, r, c, cr, sel| {
            let t = ui.theme().clone(); let s = match c { 0 => cmds[r].0.to_string(), 1 => tr(cmds[r].1), _ => crate::commands::shortcut(cmds[r].0) };
            ui.text_in(cr.shrink2(4.0, 0.0), &s, FontId::Sans, ui.font_size(), if sel { t.selection_text } else { t.text }, 0.0);
        });
        if let Some(r) = resp.clicked { self.hk_st.cursor = r; }
        if resp.cursor_moved || resp.clicked.is_some() { self.hk_edit = crate::commands::shortcut(cmds[self.hk_st.cursor].0); }
        if resp.double_clicked.is_some() { ui.request_focus(Id::new("set-hk-key")); }
        if resp.activated.is_some() { ui.submit(); }
        ui.rect = form;
        let r = row(ui, &tr("Key"), 80.0);
        let (ed, bt) = r.cut_left(200.0);
        let enter = ui.text_edit_ex(Id::new("set-hk-key"), ed, &mut self.hk_edit, "Ctrl+Shift+X", false).submitted;
        // a name that is no key would be ignored
        if !self.hk_edit.trim().is_empty() && Shortcut::parse(&self.hk_edit).is_none() { ui.stroke_rounded(ed, Color::rgb(220, 60, 60), 1.5, 3.0); }
        if ui.button(Rect::new(bt.x + 8.0, bt.y, 100.0, bt.h), &tr("Apply")).clicked || enter {
            let cmd = cmds[self.hk_st.cursor].0;
            let mut m = config::get("user_hotkeys").as_object().cloned().unwrap_or_default();
            let def = cmds[self.hk_st.cursor].2;
            if self.hk_edit.trim().is_empty() || self.hk_edit.trim() == def { m.remove(cmd); }
            else if Shortcut::parse(&self.hk_edit).is_some() { m.insert(cmd.into(), self.hk_edit.trim().into()); }
            config::set("user_hotkeys", serde_json::Value::Object(m));
        }
    }
}

// ---------------------------------------------------------------- setup wizard

#[derive(Default)]
pub struct Wizard { page: usize }

impl Wizard {
    pub fn draw(&mut self, ui: &mut Ui) -> Option<bool> {
        let rh = ui.row_height();
        let fg = ui.theme().window_text;
        let (bot, body) = ui.rect.cut_bottom(rh + 14.0);
        ui.rect = body;
        let pages = 4;
        let title = [tr("Language"), tr("Appearance"), tr("Programs"), tr("Done")][self.page].clone();
        let r = ui.take_top(32.0); ui.text_in(r, &title, FontId::Bold, ui.font_size() + 4.0, fg, 0.0);
        ui.take_top(8.0);
        match self.page {
            0 => {
                for (code, name, _) in i18n::LANGUAGES {
                    let r = ui.take_top(rh + 6.0);
                    if ui.radio(r, config::s("language") == *code || (config::s("language").is_empty() && *code == "en"), name) { config::set("language", *code); i18n::set_language(code); }
                }
            }
            1 => {
                for (k, n) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] { let r = ui.take_top(rh + 6.0); if ui.radio(r, config::s("theme") == k, &tr(n)) { config::set("theme", k); } }
                ui.take_top(10.0);
                for (k, t) in [("show_hidden", "Show hidden files (Ctrl+H)"), ("show_buttonbar", "Show button bar"), ("show_drivebuttons", "Show drive buttons (c: d: …)")] {
                    let mut v = config::b(k); if check(ui, &mut v, &tr(t)) { config::set(k, v); }
                }
                let mut q = config::s("quicksearch_mode") == "letters_dialog";
                if check(ui, &mut q, &tr("Letters start the quick search (otherwise Alt+letters)")) { config::set("quicksearch_mode", if q { "letters_dialog" } else { "alt" }); }
            }
            2 => {
                let r = row(ui, &tr("Terminal:"), 140.0);
                let terms = util::installed_terminals();
                let names: Vec<String> = terms.iter().map(|t| t.1.clone()).collect();
                let mut i = terms.iter().position(|t| t.0 == config::s("terminal")).unwrap_or(0);
                if !names.is_empty() && ui.combo(Id::new("wiz-term"), Rect::new(r.x, r.y, 300.0, r.h), &mut i, &names) { config::set("terminal", terms[i].0.clone()); }
                let mut v = config::b("use_internal_editor"); if check(ui, &mut v, &tr("Use internal editor for F4 (otherwise the program above)")) { config::set("use_internal_editor", v); }
                if default_fm_supported() {
                    ui.take_top(10.0);
                    let r = ui.take_top(rh + 6.0);
                    let l = tr("Make PixelCommander my default file manager");
                    if ui.button(Rect::new(r.x, r.y, ui.button_width(&l), r.h), &l).clicked { let _ = set_default_file_manager(); }
                }
            }
            _ => { let r = ui.take_top(80.0); ui.label_wrapped(r, &tr("PixelCommander is ready. You can change all settings later under Configuration → Settings."), fg); }
        }
        let labels = [tr("Back"), tr(if self.page + 1 == pages { "Finish" } else { "Next" }), tr("Cancel")];
        match ui.dialog_buttons(bot, &[&labels[0], &labels[1], &labels[2]]) {
            Some(0) => { self.page = self.page.saturating_sub(1); None }
            Some(1) => { if self.page + 1 == pages { config::set("setup_done", true); config::save(); Some(true) } else { self.page += 1; None } }
            Some(_) => { config::set("setup_done", true); config::save(); Some(false) }
            None => None,
        }
    }
}

pub fn default_fm_supported() -> bool { cfg!(windows) || config::which("xdg-mime").is_some() }

pub fn set_default_file_manager() -> Result<(), String> {
    if cfg!(windows) { return Err("not supported".into()); }
    let apps = util::join(&util::home_str(), ".local/share/applications");
    let _ = std::fs::create_dir_all(&apps);
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or("pixelcommander".into());
    let desktop = format!("[Desktop Entry]\nType=Application\nName=PixelCommander\nExec={exe} %U\nIcon=pixelcommander\nMimeType=inode/directory;\nCategories=System;FileManager;\nTerminal=false\n");
    let name = if std::path::Path::new("/usr/share/applications/pixelcommander.desktop").exists() { "pixelcommander.desktop" } else {
        std::fs::write(util::join(&apps, "pixelcommander-local.desktop"), desktop).map_err(|e| e.to_string())?; "pixelcommander-local.desktop" };
    util::run_capture(&["xdg-mime", "default", name, "inode/directory"], None).map(|_| ())
}
