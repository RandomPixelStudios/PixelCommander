//! File clipboard shared with other file managers (Dolphin, Nautilus, Thunar, Explorer, …),
//! including whether the files were cut. Plain text (one path or file:// URI per line) is read as a fallback.
use std::cell::RefCell;

thread_local! { static CUT: RefCell<Option<Vec<String>>> = const { RefCell::new(None) }; }

pub fn set_files(paths: &[String], cut: bool) {
    let list: Vec<std::path::PathBuf> = paths.iter().map(std::path::PathBuf::from).collect();
    if !pixelui::set_clipboard_files_cut(&list, cut) {
        let uris: Vec<String> = paths.iter().map(|p| if cfg!(windows) { p.clone() } else { format!("file://{}", crate::remote::percent_encode(p, true)) }).collect();
        pixelui::set_clipboard(&uris.join("\n"));
    }
    // also remembered here, in case the clipboard cannot carry the cut marker
    CUT.with(|c| *c.borrow_mut() = cut.then(|| paths.to_vec()));
}

/// (paths, cut)
pub fn get_files() -> (Vec<String>, bool) {
    let from_system = pixelui::clipboard_files_cut().is_some();
    let (mut files, mut cut) = match pixelui::clipboard_files_cut() {
        Some((f, cut)) => (f.into_iter().map(|p| p.to_string_lossy().into_owned()).filter(|p| crate::util::is_abs(p)).collect::<Vec<_>>(), cut),
        None => (Vec::new(), false),
    };
    if files.is_empty() {
        let text = pixelui::clipboard().unwrap_or_default();
        for line in text.lines() {
            let l = line.trim().trim_matches('"');
            if l.is_empty() || l == "copy" || l == "cut" || l.starts_with('#') { continue; }
            let p = if let Some(r) = l.strip_prefix("file://") { crate::remote::percent_decode(r.strip_prefix("localhost").unwrap_or(r)) } else { l.to_string() };
            if crate::util::is_abs(&p) { files.push(p); }
        }
    }
    // the local marker only fills in for clipboards that cannot carry a cut flag (plain text)
    if !from_system && CUT.with(|c| c.borrow().as_ref().is_some_and(|v| *v == files)) { cut = true; }
    if cut { CUT.with(|c| *c.borrow_mut() = None); }
    (files, cut)
}
