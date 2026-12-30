//! All cm_ commands of the main window.
use crate::{app::PixelApp, archive, config, dialogs::Dialog, fileops::{Job, Op}, i18n::tr, panel::Mode, panel::UserFilter, trf, util, vfs::{self, Entry, Fs}};
use pixelui::*;

pub fn what(entries: &[Entry]) -> String {
    if entries.len() == 1 { let e = &entries[0]; format!("{} \"{}\"", if e.is_dir { tr("the folder") } else { tr("the file") }, e.name) }
    else {
        let d = entries.iter().filter(|e| e.is_dir).count();
        trf!("%d file(s) and %d folder(s)", entries.len() - d, d)
    }
}

impl PixelApp {
    pub fn start_job(&mut self, title: &str, op: Op, done: impl FnMut(&mut PixelApp, bool, &str) + 'static) {
        let mut job = Job::start(&tr(title), op, self.waker.clone());
        job.below = self.dialogs.len();
        self.jobs.push((job, Box::new(done)));
    }
    fn start_op(&mut self, title: &str, op: Op) { self.start_job(title, op, |app, _, _| app.refresh_all()); }

    pub fn poll_jobs(&mut self, ui: &mut Ui) {
        let mut i = 0;
        while i < self.jobs.len() {
            let st = self.jobs[i].0.state();
            if let Some((ok, msg)) = st.done {
                let (_job, mut cb) = self.jobs.remove(i);
                cb(self, ok, &msg);
                if !ok && msg != "Cancelled" && !msg.is_empty() { self.error(&msg); }
                ui.repaint();
            } else { i += 1; }
        }
        if !self.jobs.is_empty() { ui.repaint_after(std::time::Duration::from_millis(100)); }
    }

    fn need_local(&mut self, side: usize, what_: &str) -> bool {
        if matches!(self.sides[side].cur().fs, Fs::Local) { return true; }
        self.message(&tr(what_), &tr("This function is only available in local folders."));
        false
    }
    /// Like [`Self::need_local`], but search results are fine too: they are real files.
    fn need_files(&mut self, what_: &str) -> bool { self.ap().fs.is_local() || self.need_local(self.active, what_) }

    // ------------------------------------------------------------ opening
    pub fn open_current(&mut self, ui: &mut Ui) {
        let a = self.active;
        let Some(e) = self.ap().current().cloned() else { return };
        if e.is_up() { self.go_up(a); return; }
        match self.ap().fs.clone() {
            Fs::Archive(_) | Fs::Remote(_) => {
                if e.is_dir { let loc = self.ap().fs.display(&e.path); if let Err(err) = self.set_location_checked(a, &loc) { self.error(&err); } }
                else { self.with_member(&e, |app, p| app.open_default(p)); }
            }
            _ => {
                if e.is_dir { if let Err(err) = self.set_location_checked(a, &e.path) { self.error(&err); } }
                else { self.open_file(ui, &e.path); }
            }
        }
    }

    /// Longer work in the background with a progress window; `done` gets the result text.
    pub fn start_task(&mut self, title: &str, total: u64, f: impl FnOnce(crate::fileops::Step) -> Result<String, String> + Send + 'static, done: impl FnOnce(&mut PixelApp, &str) + 'static) {
        let mut job = Job::task(&tr(title), self.waker.clone(), total, f);
        job.below = self.dialogs.len();
        let mut done = Some(done);
        self.jobs.push((job, Box::new(move |app, ok, msg| if ok && let Some(d) = done.take() { d(app, msg) })));
    }

    /// Give `then` a local file with the contents of `e` (taken out of the archive or downloaded first).
    fn with_member(&mut self, e: &Entry, then: impl FnOnce(&mut PixelApp, &str) + 'static) {
        let inner = e.path.clone();
        match &self.ap().fs {
            Fs::Archive(a) => { let arc = a.archive.clone(); self.start_task("Unpack", 0, move |step| { step(&util::basename(&inner), 0)?; archive::ArchiveFs::open(&arc)?.extract_temp(&inner) }, then); }
            Fs::Remote(r) => { let spec = r.spec.clone(); self.start_task("Download", e.size, move |step| crate::remote::fetch_temp(&spec, &inner, step), then); }
            _ => then(self, &inner),
        }
    }

    pub fn open_file(&mut self, ui: &mut Ui, path: &str) {
        // packages and documents (deb, pkg.tar.zst, docx…) are archives too, but they belong to their program
        if config::b("enter_opens_archives") && archive::opens_as_folder(path) && archive::backend(path).is_some() && (std::fs::metadata(path).is_ok_and(|m| m.len() > 2_000_000) || archive::get(path).is_ok()) {
            let a = self.active;
            if self.set_location_checked(a, path).is_ok() { return; }
        }
        if util::is_executable_file(path) {
            let p = path.to_string();
            self.dialogs.push(Dialog::confirm(&tr("Run"), &trf!("Run program?\n%s", path), false, move |_app, _ui| {
                let _ = util::spawn_detached(std::slice::from_ref(&p), Some(&util::parent_dir(&p)));
            }));
            return;
        }
        let _ = ui;
        self.open_default(path);
    }
    /// Open with the program of the system; if there is none, the user is asked for one.
    pub fn open_default(&mut self, path: &str) {
        let (tx, w, p) = (self.open_failed.0.clone(), self.waker.clone(), path.to_string());
        util::open_default_or(path, move || { let _ = tx.send(p); w.wake(); });
    }
    /// Show a folder or what is inside an archive, whatever Enter does with it.
    pub fn look_into_current(&mut self, ui: &mut Ui) {
        let Some(e) = self.ap().current().cloned() else { return };
        if e.is_dir || !self.ap().fs.is_local() { self.open_current(ui); return; }
        let a = self.active;
        if let Err(m) = self.set_location_checked(a, &e.path) { self.error(&m); }
    }

    fn siblings(&self) -> Vec<String> { self.ap().entries.iter().filter(|x| !x.is_dir && !x.path.is_empty()).map(|x| x.path.clone()).collect() }

    pub fn view_file(&mut self, path: &str, siblings: Vec<String>) {
        let ext = config::s("viewer");
        if !ext.is_empty() { util::run_command_template(&ext, Some(path), Some(&util::parent_dir(path))); return; }
        if crate::icons::is_image(path) && config::b("internal_image_viewer") { self.win.open_image(path, siblings); return; }
        self.win.open_lister(path, siblings);
    }

    pub fn open_editor(&mut self, path: &str) {
        if config::b("use_internal_editor") || config::s("editor").is_empty() { self.win.open_editor(path); return; }
        util::run_command_template(&config::s("editor"), Some(path), Some(&util::parent_dir(path)));
    }

    // ------------------------------------------------------------ rename
    pub fn rename_entry(&mut self, _ui: &mut Ui, s: usize, e: Entry, new_name: String) {
        if new_name.contains('/') || (cfg!(windows) && new_name.contains('\\')) { self.error(&tr("The name must not contain a path separator.")); return; }
        let p = self.sides[s].cur();
        let res = match &p.fs {
            Fs::Local => {
                let dst = util::join(&util::parent_dir(&e.path), &new_name);
                if std::fs::symlink_metadata(&dst).is_ok() && !util::same_file(&dst, &e.path) { Err(trf!("%s exists. Overwrite?", new_name)) }
                else { std::fs::rename(&e.path, &dst).map_err(|x| x.to_string()) }
            }
            Fs::Remote(r) => { let dst = crate::remote::join(&crate::remote::parent(&e.path), &new_name); r.with(|c| if dst != e.path && c.exists(&dst).is_some() { Err(trf!("%s exists. Overwrite?", new_name)) } else { c.rename(&e.path, &dst) }) }
            _ => Err(tr("Renaming is not possible here.")),
        };
        match res {
            Ok(()) => { let p = self.sides[s].cur_mut(); p.refresh(); p.select_name(&new_name); }
            Err(m) => self.message(&tr("Rename"), &m),
        }
    }

    // ------------------------------------------------------------ drop from other programs
    pub fn drop_files(&mut self, _ui: &mut Ui, paths: Vec<String>) {
        let Some(dest) = self.ap().local_dir() else { self.message(&tr("Drop"), &tr("Files cannot be dropped here.")); return };
        let paths: Vec<String> = paths.into_iter().filter(|x| util::parent_dir(x).trim_end_matches('/') != dest.trim_end_matches('/')).collect();
        if paths.is_empty() { return; }
        let mv = _ui.mods().shift;
        self.drop_to(paths, dest, mv);
    }
    /// Copy or move dropped files into `dest`, after asking if that is switched on.
    pub fn drop_to(&mut self, paths: Vec<String>, dest: String, mv: bool) {
        if config::b("confirm_drop") { self.dialogs.push(Dialog::drop_choice(paths, dest)); return; }
        self.start_op(if mv { "Move" } else { "Copy" }, Op::Copy { sources: paths, dest, new_name: None, mask: None, mv });
    }

    pub fn context_menu(&mut self, ui: &mut Ui) {
        let e = self.ap().current().cloned();
        let local = self.ap().fs.is_local();
        let mut act: Option<&str> = None;
        let (mut open, mut inside) = (false, false);
        let keys = |c: &str| crate::commands::shortcut(c).replace("Return", "Enter");
        ui.popup_menu(Id::new("ctx-menu"), |m| {
            if let Some(e) = e.as_ref().filter(|e| !e.is_up()) {
                if m.item(&tr("Open"), "Enter") { open = true; }
                if local && !e.is_dir && archive::is_archive_name(&e.name) && m.item(&tr("Show contents"), "Ctrl+PgDown") { inside = true; }
                if local && !e.is_dir && m.item(&tr("Open with…"), "") { act = Some("cm_OpenWith"); }
                if local && !e.is_dir && crate::shell::can_run_as_admin(&e.path) && m.item(&tr("Run as administrator"), &keys("cm_RunAsAdmin")) { act = Some("cm_RunAsAdmin"); }
                m.separator();
                if m.item(&tr("View (Lister, read-only)"), "F3") { act = Some("cm_View"); }
                if !e.is_dir && m.item(&tr("Edit (editor)"), "F4") { act = Some("cm_Edit"); }
                m.separator();
                if m.item(&tr("Cut (clipboard)"), "Ctrl+X") { act = Some("cm_CutToClipboard"); }
                if m.item(&tr("Copy (clipboard)"), "Ctrl+C") { act = Some("cm_CopyToClipboard"); }
            }
            if m.item(&tr("Paste (clipboard)"), "Ctrl+V") { act = Some("cm_PasteFromClipboard"); }
            m.separator();
            if let Some(e) = e.as_ref().filter(|e| !e.is_up()) {
                for (c, l, s) in [("cm_Copy", "Copy", "F5"), ("cm_RenMov", "Rename/move", "F6"), ("cm_RenameOnly", "Rename (in place)", "Shift+F6"), ("cm_Delete", "Delete", "F8"), ("cm_CreateLink", "Create link…", "Ctrl+Shift+F5")] {
                    if m.item(&tr(l), s) { act = Some(c); }
                }
                m.separator();
                if m.item(&tr("Pack…"), "Alt+F5") { act = Some("cm_PackFiles"); }
                if archive::is_archive_name(&e.name) && !e.is_dir && m.item(&tr("Unpack…"), "Alt+F9") { act = Some("cm_UnpackFiles"); }
                m.separator();
                if m.item(&tr("Names with path to clipboard"), "Ctrl+Shift+C") { act = Some("cm_CopyFullNamesToClip"); }
            }
            if local && e.as_ref().is_some_and(|e| !e.is_up()) && m.item(&tr("Add to button bar"), "") { act = Some("cm_AddToButtonBar"); }
            if m.item(&tr("Create folder"), "F7") { act = Some("cm_MkDir"); }
            if m.item(&tr("Edit new file"), "Shift+F4") { act = Some("cm_EditNewFile"); }
            if m.item(&tr("Open terminal here"), "Ctrl+Shift+T") { act = Some("cm_OpenTerminal"); }
            m.separator();
            if m.item(&tr("Properties…"), &keys("cm_Properties")) { act = Some("cm_Properties"); }
        });
        if open { self.open_current(ui); }
        if inside { self.look_into_current(ui); }
        if let Some(a) = act { self.run_cmd(ui, a); }
    }

    // ------------------------------------------------------------ dispatcher
    pub fn run_cmd(&mut self, ui: &mut Ui, cmd: &str) {
        if std::env::var_os("PC_DEBUG").is_some() { eprintln!("cmd {cmd}"); }
        let a = self.active;
        macro_rules! nav { ($e:expr) => { if let Err(e) = $e { self.error(&e); } }; }
        match cmd {
            "cm_View" => self.cmd_view(),
            "cm_ViewExternal" => { if let Some(e) = self.ap().current().filter(|e| !e.is_up() && self.ap().fs.is_local()) { let p = e.path.clone(); self.open_default(&p); } }
            "cm_ImageView" => {
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_up() && !e.is_dir) else { return };
                if self.ap().fs.is_local() { let s = self.siblings(); self.win.open_image(&e.path, s); }
                else { self.with_member(&e, |app, p| app.win.open_image(p, vec![p.to_string()])); }
            }
            "cm_Edit" => {
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_up() && !e.is_dir) else { return };
                match self.ap().fs.clone() {
                    Fs::Archive(_) | Fs::Remote(_) => self.with_member(&e, |app, p| {
                        app.message(&tr("Archive"), &(tr("The file was unpacked to a temporary folder.\nChanges are not written back to the archive:\n") + p));
                        app.open_editor(p);
                    }),
                    _ => self.open_editor(&e.path),
                }
            }
            "cm_EditNewFile" => {
                let Some(d) = self.ap().local_dir() else { return };
                let def = self.ap().current().filter(|e| !e.is_up() && !e.is_dir).map(|e| e.name.clone()).unwrap_or_else(|| tr("new.txt"));
                self.dialogs.push(Dialog::input(&tr("Edit new file"), &tr("File name:"), &def, "", move |app, _ui, name| {
                    if name.is_empty() { return; }
                    let path = util::join(&d, &name);
                    if !std::path::Path::new(&path).exists() {
                        if let Some(p) = std::path::Path::new(&path).parent() { let _ = std::fs::create_dir_all(p); }
                        if let Err(e) = std::fs::OpenOptions::new().create(true).append(true).open(&path) { app.error(&e.to_string()); return; }
                    }
                    let p = app.ap_mut(); p.refresh(); p.select_name(name.split(['/', '\\']).next().unwrap_or(&name));
                    app.open_editor(&path);
                }));
            }
            "cm_Copy" => self.cmd_copy(false, false),
            "cm_CopySamePanel" => self.cmd_copy(true, false),
            "cm_RenMov" => self.cmd_copy(false, true),
            "cm_RenameOnly" => {
                if self.ap().mode == Mode::Tree && let Some(e) = self.ap().current().cloned() {
                    self.dialogs.push(Dialog::input(&tr("Rename"), &tr("New name:"), &e.name.clone(), "", move |app, ui, n| if !n.is_empty() && n != e.name {
                        let to = util::join(&util::parent_dir(&e.path), &n);
                        app.rename_entry(ui, a, e, n);
                        // the tree stood on the old name
                        if std::path::Path::new(&to).is_dir() && let Err(e) = app.set_location_checked(a, &to) { app.error(&e); }
                    }));
                    return;
                }
                let p = self.ap_mut();
                if !p.fs.writable() { return; }
                // the field is drawn in the row, so that has to be visible
                let r = p.table.cursor; p.select_row(r);
                if let Some(e) = p.current().cloned().filter(|e| !e.is_up()) { p.renaming = Some((e.name.clone(), e.name)); }
            }
            "cm_MkDir" => self.cmd_mkdir(),
            "cm_Delete" | "cm_DeleteDel" => self.cmd_delete(false),
            "cm_DeletePermanent" | "cm_DeletePermanentF8" => self.cmd_delete(true),
            "cm_CreateLink" => {
                if !self.need_local(a, "Create link…") { return; }
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_up()) else { return };
                let dest = self.op().local_dir().unwrap_or_else(|| self.ap().cwd());
                self.dialogs.push(Dialog::link(&e.path, &util::join(&dest, &e.name)));
            }
            "cm_ChangeAttributes" => {
                if !self.need_local(a, "Change attributes…") { return; }
                let sel = self.ap().selected(false);
                if !sel.is_empty() { self.dialogs.push(Dialog::attributes(sel)); }
            }
            "cm_Properties" | "cm_PropertiesAlt" => {
                let sel = self.ap().selected(false);
                let sel = if sel.is_empty() { vfs::local_entry(&self.ap().location_text(), None).into_iter().collect() } else { sel };
                if sel.is_empty() { return; }
                if !self.ap().fs.is_local() { self.dialogs.push(Dialog::properties(sel, false)); return; }
                // the window of the system; the own one only where there is none
                let (tx, w) = (self.no_properties.0.clone(), self.waker.clone());
                let paths: Vec<String> = sel.iter().map(|e| e.path.clone()).collect();
                crate::shell::properties(&paths, move || { let _ = tx.send(sel); w.wake(); });
            }
            "cm_RunAsAdmin" => {
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_up() && !e.is_dir) else { return };
                if !self.need_local(a, "Run as administrator") { return; }
                if !crate::shell::can_run_as_admin(&e.path) { self.message(&tr("Run as administrator"), &trf!("This is not a program:\n%s", e.name)); return; }
                let (tx, w) = (self.errors.0.clone(), self.waker.clone());
                crate::shell::run_as_admin(&e.path, move |m| { let _ = tx.send(m); w.wake(); });
            }
            "cm_OpenWith" => {
                let paths: Vec<String> = if self.ap().fs.is_local() { self.ap().selected_paths() } else { vec![] };
                if !paths.is_empty() { self.dialogs.push(Dialog::open_with(paths)); }
            }
            "cm_PackFiles" => self.cmd_pack(),
            "cm_UnpackFiles" => self.cmd_unpack(),
            "cm_TestArchive" => {
                if !self.need_files("Test archive") { return; }
                let sel: Vec<Entry> = self.ap().selected(false).into_iter().filter(|e| !e.is_dir && archive::is_archive_name(&e.name)).collect();
                if sel.is_empty() { self.message(&tr("Test archive"), &tr("Please select one or more archives.")); return; }
                let total = sel.iter().map(|e| e.size).sum();
                self.start_task("Test archive", total, move |step| Ok(sel.iter().map(|e| archive::test(&e.path, &mut *step)).collect::<Result<Vec<_>, _>>()?.join("\n")),
                    |app, r| app.message(&tr("Test archive"), r));
            }
            "cm_CompareFilesByContent" => {
                let mut sel: Vec<String> = self.ap().marked_entries().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
                if sel.len() != 2 {
                    let a_ = self.ap().current().filter(|e| !e.is_dir && !e.is_up()).map(|e| e.path.clone());
                    let b_ = self.op().current().filter(|e| !e.is_dir && !e.is_up()).map(|e| e.path.clone());
                    sel = a_.into_iter().chain(b_).collect();
                }
                if sel.len() == 2 && self.ap().fs.is_local() { self.win.open_compare(&sel[0], &sel[1]); }
                else { self.message(&tr("Compare files"), &tr("Please put the cursor on one file in each panel (or mark two files).")); }
            }
            "cm_MultiRenameFiles" => {
                if !self.need_local(a, "Multi-rename…") { return; }
                let sel: Vec<String> = self.ap().selected(false).into_iter().map(|e| e.path).collect();
                if !sel.is_empty() { self.win.open_multirename(sel); }
            }
            "cm_CRCCreate" => { if !self.need_local(a, "Create checksums (MD5/SHA)…") { return; } let sel: Vec<String> = self.ap().selected(false).into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect(); if !sel.is_empty() { self.dialogs.push(Dialog::checksum_create(sel)); } }
            "cm_CRCVerify" => {
                if !self.need_files("Verify checksums") { return; }
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_dir && !e.is_up()) else { return };
                self.start_task("Verify checksums", crate::dialogs::checksum_total(&e.path), move |step| crate::dialogs::verify_checksum_file(&e.path, step),
                    |app, r| app.message(&tr("Verify checksums"), r));
            }
            "cm_SplitFile" => {
                if !self.need_local(a, "Split file…") { return; }
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_dir && !e.is_up()) else { return };
                let dest = self.op().local_dir().unwrap_or_else(|| self.ap().cwd());
                self.dialogs.push(Dialog::split(&e.path, &dest));
            }
            "cm_CombineFiles" => {
                if !self.need_files("Combine files") { return; }
                let Some(e) = self.ap().current().cloned().filter(|e| !e.is_dir && !e.is_up()) else { return };
                let dest = self.op().local_dir().unwrap_or_else(|| self.ap().cwd());
                self.start_task("Combine files", crate::dialogs::parts_of(&e.path).1.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum(),
                    move |step| crate::dialogs::combine_files(&e.path, &dest, step), |app, m| { app.message(&tr("Combine files"), m); app.refresh_all(); });
            }
            "cm_CalcSpace" => {
                let p = self.ap_mut();
                let names: Vec<String> = { let m = p.marked_entries(); if m.is_empty() { p.entries.iter().filter(|e| e.is_dir && !e.is_up()).map(|e| e.name.clone()).collect() } else { m.into_iter().filter(|e| e.is_dir).map(|e| e.name).collect() } };
                p.calc_dir_sizes(names);
            }
            "cm_Exit" => { if self.on_close() { ui.quit(); } }
            // ---- marking
            "cm_SelectGroup" => self.dialogs.push(Dialog::select_group(true)),
            "cm_UnselectGroup" => self.dialogs.push(Dialog::select_group(false)),
            "cm_SelectAll" => { if config::b("select_all_dirs") { self.ap_mut().mark_where(|_| true, true) } else { self.ap_mut().mark_where(|e| !e.is_dir, true) } }
            "cm_SelectAllFiles" => self.ap_mut().mark_where(|e| !e.is_dir, true),
            "cm_SelectAllFolders" => self.ap_mut().mark_where(|e| e.is_dir, true),
            "cm_SelectAllBoth" => self.ap_mut().mark_where(|_| true, true),
            "cm_ClearAll" => self.ap_mut().marked.clear(),
            "cm_UnselectAllFiles" => self.ap_mut().mark_where(|e| !e.is_dir, false),
            "cm_UnselectAllFolders" => self.ap_mut().mark_where(|e| e.is_dir, false),
            "cm_InvertSelection" => { let f = !config::b("select_group_dirs"); self.ap_mut().invert_marks(f) }
            "cm_ExchangeSelFiles" => self.ap_mut().invert_marks(true),
            "cm_ExchangeSelBoth" => self.ap_mut().invert_marks(false),
            "cm_SelectCurrentExtension" => self.ap_mut().select_same_ext(true),
            "cm_SaveSelection" => { let p = self.ap_mut(); p.saved_selection = p.marked.iter().cloned().collect(); }
            "cm_RestoreSelection" => { let p = self.ap_mut(); let n: std::collections::HashSet<String> = p.saved_selection.iter().cloned().collect(); p.mark_where(|e| n.contains(&e.name), true); }
            "cm_CopyNamesToClip" => { let s: Vec<String> = self.ap().selected(false).into_iter().map(|e| e.name).collect(); set_clipboard(&s.join(if cfg!(windows) { "\r\n" } else { "\n" })); }
            "cm_CopyFullNamesToClip" => { let s: Vec<String> = self.ap().selected(false).into_iter().map(|e| self.ap().fs.display(&e.path)).collect(); set_clipboard(&s.join(if cfg!(windows) { "\r\n" } else { "\n" })); }
            "cm_CompareDirs" => self.cmd_compare_dirs(),
            // ---- commands
            "cm_SearchFor" => { let start = match &self.ap().fs { Fs::Results(r) => r.base.clone(), Fs::Archive(x) => util::parent_dir(&x.archive), _ => self.ap().cwd() }; self.win.open_search(&start); }
            "cm_SyncDirs" => { if !(self.need_local(0, "Synchronize folders") && self.need_local(1, "Synchronize folders")) { return; } let (l, r) = (self.sides[0].cur().location_text(), self.sides[1].cur().location_text()); self.win.open_sync(&l, &r); }
            "cm_DirHotlist" => { let (x, y) = self.menu_place(a, false); ui.open_popup(Id::new("hotlist-menu"), x, y); }
            "cm_ConfigHotlist" => self.dialogs.push(Dialog::hotlist()),
            "cm_SwapPanels" => { self.sides.swap(0, 1); self.sides[0].key = "left"; self.sides[1].key = "right"; self.active = 1 - self.active; }
            "cm_TargetEqualSource" => { let loc = self.ap().location(); let o = 1 - a; nav!(self.set_location_checked(o, &loc)); }
            "cm_TransferLeft" | "cm_TransferRight" => {
                let to = if cmd == "cm_TransferLeft" { 0 } else { 1 };
                let e = self.ap().current().cloned();
                let loc = match e { Some(e) if e.is_dir && !e.is_up() => self.ap().fs.display(&e.path), _ => self.ap().location() };
                nav!(self.set_location_checked(to, &loc));
            }
            "cm_OpenTerminal" => { let d = self.ap().cwd(); if !util::open_terminal(&d, None, false) { self.error(&trf!("Cannot start terminal:\n%s", config::s("terminal"))); } }
            "cm_CopyToClipboard" | "cm_CutToClipboard" => {
                if !self.ap().fs.is_local() { return; }
                let paths = self.ap().selected_paths();
                if paths.is_empty() { return; }
                crate::clip::set_files(&paths, cmd == "cm_CutToClipboard");
                self.clipboard_cut = if cmd == "cm_CutToClipboard" { Some(paths) } else { None };
            }
            "cm_PasteFromClipboard" => {
                let Some(dest) = self.ap().local_dir() else { return };
                let (files, cut) = crate::clip::get_files();
                let files: Vec<String> = files.into_iter().filter(|f| std::fs::symlink_metadata(f).is_ok()).collect();
                if files.is_empty() { return; }
                let mv = cut || self.clipboard_cut.as_ref().is_some_and(|c| c == &files);
                self.clipboard_cut = None;
                self.start_op(if mv { "Move" } else { "Copy" }, Op::Copy { sources: files, dest, new_name: None, mask: None, mv });
            }
            "cm_QuickFilter" => { let p = self.ap_mut(); if p.qs.open && p.qs.filter { p.close_quick(true); } else { let t = if p.qs.open { p.qs.text.clone() } else { String::new() }; p.open_quick(&t, Some(true)); } }
            "cm_QuickSearch" => self.ap_mut().open_quick("", Some(false)),
            "cm_LeftOpenDrives" | "cm_RightOpenDrives" => { let s = if cmd == "cm_LeftOpenDrives" { 0 } else { 1 }; self.active = s; let r = self.sides[s].cur().list_rect; ui.open_popup(Id::new(("drive-menu", s)), r.x, r.y); }
            "cm_CmdLineHistory" => self.cmd_history = true,
            "cm_AddPathToCmdline" => { let p = self.ap().location_text(); self.cmdline.push_str(&util::shell_quote(&p)); self.cmdline.push(' '); self.cmd_focus = true; }
            "cm_AddFilenameToCmdline" => { if let Some(e) = self.ap().current().filter(|e| !e.is_up()) { let n = util::shell_quote(&e.name); self.cmdline.push_str(&n); self.cmdline.push(' '); self.cmd_focus = true; } }
            "cm_AddPathAndNameToCmdline" => { if let Some(e) = self.ap().current().filter(|e| !e.is_up()) { let n = util::shell_quote(&e.path); self.cmdline.push_str(&n); self.cmdline.push(' '); self.cmd_focus = true; } }
            "cm_NetworkBrowse" => nav!(self.set_location_checked(a, crate::net::ROOT)),
            "cm_ConnectNetwork" => self.dialogs.push(Dialog::network()),
            "cm_DisconnectNetwork" => {
                let conns = crate::remote::connections();
                if conns.is_empty() { self.message(&tr("Disconnect"), &tr("There are no open network connections.")); return; }
                for c in &conns { crate::remote::unregister(c); }
                for s in 0..2 { for p in self.sides[s].tabs.iter_mut() { if matches!(p.fs, Fs::Remote(_)) { let _ = p.set_location(&util::home_str(), None, true, false); } } }
            }
            // ---- view
            "cm_BriefView" => self.ap_mut().set_mode(Mode::Brief),
            "cm_FullView" => self.ap_mut().set_mode(Mode::Full),
            "cm_ThumbnailsView" => self.ap_mut().set_mode(Mode::Thumbs),
            "cm_TreeView" => { let p = self.ap_mut(); let m = if p.mode == Mode::Tree { Mode::Full } else { Mode::Tree }; p.set_mode(m); }
            "cm_QuickView" => self.quick_view = !self.quick_view,
            "cm_SortByName" => self.ap_mut().sort_by(0, false),
            "cm_SortByExt" => self.ap_mut().sort_by(1, false),
            "cm_SortBySize" => self.ap_mut().sort_by(2, false),
            "cm_SortByDate" => self.ap_mut().sort_by(3, false),
            "cm_SortByAttr" => self.ap_mut().sort_by(4, false),
            "cm_ReverseOrder" => { let p = self.ap_mut(); p.sort_desc = !p.sort_desc; let c = p.sort_col; p.sort_by(c, false); }
            "cm_AllFiles" => { let p = self.ap_mut(); p.user_filter = UserFilter::All; p.apply(); }
            "cm_ExecutablesOnly" => { let p = self.ap_mut(); p.user_filter = UserFilter::Exec; p.apply(); }
            "cm_UserFilter" => {
                let cur = match &self.ap().user_filter { UserFilter::Mask(m) => m.clone(), _ => "*.*".into() };
                self.dialogs.push(Dialog::input(&tr("Custom (filter)…"), &tr("Show only files matching (e.g. *.txt *.md | *.bak):"), &cur, "select_history", |app, _ui, m| {
                    let p = app.ap_mut(); p.user_filter = if m.trim().is_empty() || util::Mask::new(&m).is_all() { UserFilter::All } else { UserFilter::Mask(m) }; p.apply();
                }));
            }
            "cm_RereadSource" | "cm_RereadF2" => {
                self.drives_now = true;
                if matches!(self.ap().fs, Fs::Network) { crate::net::forget(&self.ap().inner); let l = self.ap().location(); nav!(self.set_location_checked(a, &l)); } else { self.ap_mut().refresh(); }
            }
            "cm_ConfigShowHidden" => { config::set("show_hidden", !config::b("show_hidden")); config::save(); for s in 0..2 { for p in self.sides[s].tabs.iter_mut() { p.refresh(); } } }
            "cm_OpenNewTab" => { let l = self.ap().location(); nav!(self.add_tab(a, &l, true)); }
            "cm_OpenDirInNewTab" | "cm_OpenDirInNewTabOther" => {
                let e = self.ap().current().cloned();
                let loc = match e { Some(e) if e.is_dir && !e.is_up() => self.ap().fs.display(&e.path), _ => self.ap().location() };
                let s = if cmd == "cm_OpenDirInNewTab" { a } else { 1 - a };
                nav!(self.add_tab(s, &loc, cmd == "cm_OpenDirInNewTab"));
            }
            "cm_CloseCurrentTab" => { let i = self.sides[a].active; self.close_tab(a, i, false); }
            "cm_CloseAllTabs" => { let keep = self.sides[a].active; let side = &mut self.sides[a]; let mut i = 0; let mut k = keep; side.tabs.retain(|p| { let r = i == keep || p.locked; if !r && i < keep { k -= 1; } i += 1; r }); side.active = k; }
            "cm_LockTab" => { let p = self.ap_mut(); if p.locked && !p.lock_nav { p.locked = false; } else { p.locked = true; p.lock_nav = false; } p.lock_dir = if p.locked && !matches!(p.fs, Fs::Results(_)) { p.location() } else { String::new() }; }
            "cm_LockTabNav" => { let p = self.ap_mut(); if p.locked && p.lock_nav { p.locked = false; p.lock_nav = false; p.lock_dir.clear(); } else { p.locked = true; p.lock_nav = true; p.lock_dir = if matches!(p.fs, Fs::Results(_)) { String::new() } else { p.location() }; } }
            "cm_RenameTab" => {
                let p = self.ap();
                let (id, old) = (p.id, p.tab_name());
                self.dialogs.push(Dialog::input(&tr("Rename tab"), &tr("Name of the tab (empty = name of the folder):"), &old.clone(), "", move |app, _ui, name| {
                    if name == old { return; }
                    if let Some(p) = app.sides.iter_mut().flat_map(|s| s.tabs.iter_mut()).find(|p| p.id == id) { p.title = name.trim().to_string(); }
                }));
            }
            "cm_NextTab" => { let s = &mut self.sides[a]; s.active = (s.active + 1) % s.tabs.len(); }
            "cm_PrevTab" => { let s = &mut self.sides[a]; s.active = (s.active + s.tabs.len() - 1) % s.tabs.len(); }
            // ---- configuration / help
            "cm_Config" => self.dialogs.push(Dialog::settings(0)),
            "cm_AddToButtonBar" => {
                let sel = if self.ap().fs.is_local() { self.ap().selected_paths() } else { vec![] };
                if sel.is_empty() { return; }
                self.add_buttons(sel, usize::MAX);
                config::set("show_buttonbar", true); config::save();
            }
            "cm_SaveSettings" => self.save_state(),
            "pc_SetupWizard" => self.dialogs.push(Dialog::setup_wizard()),
            "cm_Keyboard" => self.dialogs.push(Dialog::keyboard()),
            "cm_CheckUpdates" => self.start_update_check(true),
            "cm_About" => self.dialogs.push(Dialog::about()),
            "cm_SwitchPanel" => self.active = 1 - self.active,
            "cm_FocusCmdLine" => self.cmd_focus = true,
            // own buttons: a folder, a document
            _ if cmd.starts_with("cd ") => { if let Some(p) = crate::buttonbar::cd_target(cmd) { nav!(self.set_location_checked(a, &p)); self.focus_list(ui); } }
            _ if !cmd.starts_with("cm_") && let Some(p) = crate::buttonbar::document(cmd) => self.open_default(&p),
            // own buttons: any program, %s is the file under the cursor
            _ if !cmd.starts_with("cm_") && !cmd.starts_with("pc_") => {
                let file = self.ap().current().filter(|e| !e.is_up() && self.ap().fs.is_local()).map(|e| e.path.clone());
                let file = if cmd.contains("%s") { file } else { None };
                if !util::run_command_template(cmd, file.as_deref(), Some(&self.ap().cwd())) { self.error(&trf!("Cannot start program:\n%s", cmd)); }
            }
            _ => {}
        }
        ui.repaint();
    }

    pub fn on_close_check(&mut self) -> bool {
        if !self.jobs.is_empty() { self.message(&tr("Exit"), &tr("File operations are still running.")); return false; }
        let unsaved = self.win.unsaved();
        if !unsaved.is_empty() {
            if self.dialogs.iter().all(|d| !d.is_unsaved()) {
                self.dialogs.push(Dialog::unsaved(&trf!("Unsaved changes in the editor:\n%s\n\nExit without saving?", unsaved.join("\n"))));
            }
            return false;
        }
        self.save_state();
        true
    }

    fn cmd_view(&mut self) {
        let Some(e) = self.ap().current().cloned().filter(|e| !e.is_up()) else { return };
        match self.ap().fs.clone() {
            Fs::Archive(_) | Fs::Remote(_) => {
                if e.is_dir { if matches!(self.ap().fs, Fs::Remote(_)) { self.ap_mut().calc_dir_sizes(vec![e.name.clone()]); } return; }
                self.with_member(&e, |app, p| app.view_file(p, vec![p.to_string()]));
            }
            _ => {
                if e.is_dir { self.ap_mut().calc_dir_sizes(vec![e.name.clone()]); return; }
                let s = self.siblings();
                self.view_file(&e.path, s);
            }
        }
    }

    fn cmd_compare_dirs(&mut self) {
        let (a, b) = (self.sides[0].cur().entries.clone(), self.sides[1].cur().entries.clone());
        let fa: std::collections::HashMap<String, Entry> = a.into_iter().filter(|e| !e.is_up() && !e.is_dir).map(|e| (e.name.clone(), e)).collect();
        let fb: std::collections::HashMap<String, Entry> = b.into_iter().filter(|e| !e.is_up() && !e.is_dir).map(|e| (e.name.clone(), e)).collect();
        let newer = |x: &Entry, y: Option<&Entry>| y.is_none_or(|y| x.mtime.unwrap_or(0) > y.mtime.unwrap_or(0) + 1);
        let ma: std::collections::HashSet<String> = fa.iter().filter(|(n, e)| newer(e, fb.get(*n))).map(|x| x.0.clone()).collect();
        let mb: std::collections::HashSet<String> = fb.iter().filter(|(n, e)| newer(e, fa.get(*n))).map(|x| x.0.clone()).collect();
        let (pa, pb) = (&mut self.sides[0].cur_mut().marked, ma.clone());
        *pa = pb;
        self.sides[1].cur_mut().marked = mb.clone();
        if ma.is_empty() && mb.is_empty() { self.message(&tr("Compare folders"), &tr("The files in both folders are the same.")); }
    }

    fn cmd_mkdir(&mut self) {
        let p = self.ap();
        if let Fs::Remote(r) = &p.fs {
            let (r, inner) = (r.clone(), p.inner.clone());
            self.dialogs.push(Dialog::input(&tr("New folder"), &tr("New folder on the server:"), "", "", move |app, _ui, name| {
                let name = name.trim().trim_matches('/').to_string();
                if name.is_empty() { return; }
                let mut path = inner.clone();
                for part in name.split('/') { path = crate::remote::join(&path, part); if let Err(e) = r.with(|c| c.mkdir(&path)) { app.message(&tr("Create folder"), &e); return; } }
                let p = app.ap_mut(); p.refresh(); p.select_name(name.split('/').next().unwrap_or(""));
            }));
            return;
        }
        let Some(d) = p.local_dir() else { let a = self.active; self.need_local(a, "Create folder"); return };
        let def = p.current().filter(|e| !e.is_up() && p.mode != Mode::Tree).map(|e| if e.is_dir { e.name.clone() } else { util::split_ext(&e.name, false).0.to_string() }).unwrap_or_default();
        self.dialogs.push(Dialog::input(&tr("New folder"), &tr("New folder (several levels allowed, e.g. a/b/c):"), &def, "", move |app, _ui, name| {
            let name = name.trim().to_string();
            if name.is_empty() { return; }
            let path = util::join(&d, &util::expand_user(&name));
            if let Err(e) = std::fs::create_dir_all(&path) { app.message(&tr("Create folder"), &e.to_string()); return; }
            let rel = std::path::Path::new(&path).strip_prefix(&d).map(|r| r.to_string_lossy().into_owned()).unwrap_or(name);
            let p = app.ap_mut(); p.refresh(); p.select_name(rel.split(['/', '\\']).next().unwrap_or(""));
        }));
    }

    fn cmd_delete(&mut self, permanent: bool) {
        let p = self.ap();
        if matches!(p.fs, Fs::Archive(_)) { self.message(&tr("Delete"), &tr("Deleting inside archives is not supported.")); return; }
        // computers and shares are no folders
        if matches!(p.fs, Fs::Network) { let a = self.active; self.need_local(a, "Delete"); return; }
        let entries = p.selected(false);
        if entries.is_empty() { return; }
        let row = p.table.cursor;
        let side = self.active;
        if let Fs::Remote(r) = &p.fs {
            let spec = r.spec.clone();
            let items: Vec<(String, bool)> = entries.iter().map(|e| (e.path.clone(), e.is_dir && !e.is_link)).collect();
            self.dialogs.push(Dialog::confirm(&tr("Delete"), &trf!("PERMANENTLY delete %s on the server?", what(&entries)), true, move |app, _ui| {
                app.sides[side].cur_mut().marked.clear();
                app.start_job("Delete", Op::FtpDelete { spec: spec.clone(), items: items.clone() }, move |app, _, _| { app.refresh_all(); app.sides[side].cur_mut().select_row(row); });
            }));
            return;
        }
        let trash = config::b("use_trash") && !permanent;
        let sources: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        let go = move |app: &mut PixelApp, _ui: &mut Ui| {
            app.sides[side].cur_mut().marked.clear();
            app.start_job("Delete", Op::Delete { sources: sources.clone(), trash }, move |app, _, _| { app.refresh_all(); app.sides[side].cur_mut().select_row(row); });
        };
        if config::b("confirm_delete") || permanent {
            let mut msg = format!("{} {}?", what(&entries), if trash { tr("move to trash") } else { tr("Delete PERMANENTLY") });
            let nonempty = entries.iter().filter(|e| e.is_dir && !e.is_link && std::fs::read_dir(&e.path).map(|mut r| r.next().is_some()).unwrap_or(false)).count();
            if nonempty > 0 && !trash { msg += &format!("\n\n{}", trf!("Warning: %d folder(s) are not empty!", nonempty)); }
            self.dialogs.push(Dialog::confirm(&tr("Delete"), &msg, !trash, go));
        } else { let mut g = go; let _ = &mut g; self.dialogs.push(Dialog::run_now(Box::new(g))); }
    }

    fn cmd_copy(&mut self, same_panel: bool, mv: bool) {
        let a = self.active;
        let src = self.ap();
        let entries = src.selected(false);
        if entries.is_empty() { return; }
        let dst_side = if same_panel { a } else { 1 - a };
        for s in [a, dst_side] { if matches!(self.sides[s].cur().fs, Fs::Network) { self.need_local(s, if mv { "Move" } else { "Copy" }); return; } }
        if mv && !(self.need_local(a, "Move") && self.need_local(dst_side, "Move")) { return; }
        let src = self.ap(); let dst = self.sides[dst_side].cur();
        if let Fs::Remote(r) = &dst.fs {
            if same_panel { self.message(&tr("Copy"), &tr("Copying within the FTP server is not possible.")); return; }
            if !src.fs.is_local() { self.message(&tr("Upload"), &tr("Only local files can be uploaded.")); return; }
            let (spec, dest_inner) = (r.spec.clone(), dst.inner.clone());
            let sources: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
            self.dialogs.push(Dialog::confirm(&tr("Upload"), &trf!("Upload %s to\n%s ?", what(&entries), dst.location_text()), false, move |app, _ui| {
                app.ap_mut().marked.clear();
                app.start_op("Upload", Op::FtpUpload { spec: spec.clone(), sources: sources.clone(), dest_inner: dest_inner.clone() });
            }));
            return;
        }
        if matches!(dst.fs, Fs::Archive(_)) { self.message(&tr("Copy"), &tr("The target is an archive. Please use “Pack” (Alt+F5) to add files.")); return; }
        let dest_dir = dst.local_dir().or_else(|| src.local_dir()).unwrap_or_else(util::home_str);
        let default = if same_panel || (entries.len() == 1 && mv && dst_side == a) {
            if entries.len() == 1 { util::join(&dest_dir, &entries[0].name) } else { format!("{}{}", dest_dir.trim_end_matches(util::sep()), util::sep()) }
        } else if entries.len() > 1 || entries[0].is_dir { format!("{}{}", dest_dir.trim_end_matches(util::sep()), util::sep()) } else { util::join(&dest_dir, &entries[0].name) };
        self.dialogs.push(Dialog::copy(mv, &what(&entries), &default, entries));
    }

    /// Called by the copy dialog.
    pub fn do_copy(&mut self, mv: bool, entries: Vec<Entry>, target: String, mask: String) {
        let src = self.ap();
        let dest_dir = src.local_dir().unwrap_or_else(util::home_str);
        let mut target = util::expand_user(target.trim());
        if target.is_empty() { return; }
        if !util::is_abs(&target) { target = util::join(&dest_dir, &target); }
        let base = util::basename(&target);
        let (dest, new_name) = if target.ends_with('/') || target.ends_with(util::sep()) || base == "*.*" || base == "*" || std::path::Path::new(&target).is_dir() {
            (if base == "*.*" || base == "*" { util::parent_dir(&target) } else { util::strip_sep(&target) }, None)
        } else if entries.len() == 1 { (util::parent_dir(&target), Some(base)) } else { (target.clone(), None) };
        match src.fs.clone() {
            Fs::Archive(arc) => { let inner = src.inner.clone(); self.start_op("Unpack", Op::Extract { archive: arc.archive.clone(), inner: entries.iter().map(|e| e.path.clone()).collect(), base: inner, dest, new_name, mask: (!mask.trim().is_empty()).then_some(mask) }); return; }
            Fs::Remote(r) => { self.ap_mut().marked.clear(); self.start_op("Download", Op::FtpDownload { spec: r.spec.clone(), items: entries.iter().map(|e| (e.path.clone(), e.is_dir && !e.is_link)).collect(), dest, new_name }); return; }
            _ => {}
        }
        let sources: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        if let Some(n) = &new_name
            && sources.len() == 1 && util::parent_dir(&sources[0]) == dest {
                if mv {
                    let to = util::join(&dest, n);
                    let from = sources[0].clone();
                    let n2 = n.clone();
                    let doit = move |app: &mut PixelApp, _ui: &mut Ui| {
                        if let Err(e) = std::fs::rename(&from, &to) { app.message(&tr("Rename"), &e.to_string()); }
                        let p = app.ap_mut(); p.refresh(); p.select_name(&n2);
                    };
                    if std::fs::symlink_metadata(util::join(&dest, n)).is_ok() { self.dialogs.push(Dialog::confirm(&tr("Rename"), &trf!("%s exists. Overwrite?", n), true, doit)); }
                    else { self.dialogs.push(Dialog::run_now(Box::new(doit))); }
                    return;
                }
                if *n == util::basename(&sources[0]) { self.message(&tr("Copy"), &tr("A file cannot be copied onto itself.")); return; }
            }
        self.ap_mut().marked.clear();
        let mask = (!mask.trim().is_empty()).then_some(mask);
        self.start_op(if mv { "Move" } else { "Copy" }, Op::Copy { sources, dest, new_name, mask, mv });
    }

    fn cmd_pack(&mut self) {
        let a = self.active;
        if !self.need_local(a, "Pack") { return; }
        let entries = self.ap().selected(false);
        if entries.is_empty() { return; }
        let base = self.ap().local_dir().unwrap();
        let dest_dir = self.op().local_dir().unwrap_or_else(|| base.clone());
        let name = if entries.len() == 1 { entries[0].name.clone() } else { { let b = util::basename(&base); if b.is_empty() { "archive".into() } else { b } } };
        self.dialogs.push(Dialog::pack(entries.into_iter().map(|e| e.path).collect(), &base, &util::join(&dest_dir, &name)));
    }

    fn cmd_unpack(&mut self) {
        let p = self.ap();
        let dest = self.op().local_dir().unwrap_or_else(|| p.cwd());
        match &p.fs {
            Fs::Archive(arc) => {
                let sel = p.selected(false);
                let paths: Vec<String> = if sel.is_empty() { arc.list("", true).unwrap_or_default().into_iter().map(|e| e.path).collect() } else { sel.into_iter().map(|e| e.path).collect() };
                self.dialogs.push(Dialog::unpack(vec![arc.archive.clone()], &dest, Some((paths, p.inner.clone()))));
            }
            Fs::Local | Fs::Results(_) => {
                let archives: Vec<String> = p.selected(false).into_iter().filter(|e| !e.is_dir && archive::is_archive_name(&e.name)).map(|e| e.path).collect();
                if archives.is_empty() { self.message(&tr("Unpack"), &tr("Please select one or more archives.")); return; }
                self.dialogs.push(Dialog::unpack(archives, &dest, None));
            }
            _ => {}
        }
    }

    pub fn do_pack(&mut self, sources: Vec<String>, base: String, archive_: String, fmt: String, mv: bool, level: u32, password: Option<String>) {
        self.ap_mut().marked.clear();
        self.start_op("Pack", Op::Pack { sources, base, archive: archive_, fmt, mv, level, password });
    }
    /// Pack every source into its own archive, one after the other.
    pub fn do_pack_each(&mut self, mut ops: std::collections::VecDeque<Op>) {
        self.ap_mut().marked.clear();
        let Some(op) = ops.pop_front() else { return };
        self.start_job("Pack", op, move |app, _, msg| {
            app.refresh_all();
            if msg != "Cancelled" { app.do_pack_each(std::mem::take(&mut ops)); }
        });
    }
    pub fn do_unpack(&mut self, archives: Vec<String>, dest: String, separate: bool, mask: Option<String>, inner: Option<(Vec<String>, String)>) {
        match inner {
            Some((paths, base)) => self.start_op("Unpack", Op::Extract { archive: archives[0].clone(), inner: paths, base, dest, new_name: None, mask }),
            None => self.start_op("Unpack", Op::Unpack { archives, dest, separate, mask }),
        }
    }

    // ------------------------------------------------------------ updates
    pub fn start_update_check(&mut self, manual: bool) {
        let (tx, rx) = std::sync::mpsc::channel();
        let w = self.waker.clone();
        std::thread::spawn(move || { let _ = tx.send(crate::updater::latest()); w.wake(); });
        self.update_check = Some(rx);
        self.update_manual = manual;
    }
    pub fn poll_update(&mut self, _ui: &mut Ui) {
        let Some(rx) = &self.update_check else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.update_check = None;
        match r {
            Ok((ver, _)) if !self.update_manual && config::s("skip_update_version") == ver => {}
            Ok((ver, url)) if crate::updater::newer(&ver, env!("CARGO_PKG_VERSION")) => self.dialogs.push(Dialog::update_available(&ver, &url)),
            Ok(_) => if self.update_manual { self.message(&tr("Check for updates…"), &trf!("PixelCommander %s is up to date.", env!("CARGO_PKG_VERSION"))); },
            Err(e) => if self.update_manual { self.error(&e); },
        }
    }
}
