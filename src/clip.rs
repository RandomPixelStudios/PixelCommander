//! File clipboard shared with other file managers: a real file list (text/uri-list on Linux,
//! CF_HDROP on Windows), plain text (one path per line, file:// URIs accepted) as a fallback.
//! "Cut" is remembered internally, since the formats used by other programs differ per desktop.
use std::cell::RefCell;

thread_local! { static CUT: RefCell<Option<Vec<String>>> = const { RefCell::new(None) }; }

pub fn set_files(paths: &[String], cut: bool) {
    let list: Vec<std::path::PathBuf> = paths.iter().map(std::path::PathBuf::from).collect();
    if !pixelui::set_clipboard_files(&list) {
        let uris: Vec<String> = paths.iter().map(|p| if cfg!(windows) { p.clone() } else { format!("file://{}", crate::remote::percent_encode(p, true)) }).collect();
        pixelui::set_clipboard(&uris.join("\n"));
    }
    CUT.with(|c| *c.borrow_mut() = cut.then(|| paths.to_vec()));
}

/// (paths, cut)
pub fn get_files() -> (Vec<String>, bool) {
    let mut files: Vec<String> = pixelui::clipboard_files().into_iter().map(|p| p.to_string_lossy().into_owned()).filter(|p| crate::util::is_abs(p)).collect();
    if files.is_empty() {
        let text = pixelui::clipboard().unwrap_or_default();
        for line in text.lines() {
            let l = line.trim().trim_matches('"');
            if l.is_empty() || l == "copy" || l == "cut" || l.starts_with('#') { continue; }
            let p = if let Some(r) = l.strip_prefix("file://") { crate::remote::percent_decode(r.strip_prefix("localhost").unwrap_or(r)) } else { l.to_string() };
            if crate::util::is_abs(&p) { files.push(p); }
        }
    }
    let cut = CUT.with(|c| c.borrow().as_ref().is_some_and(|v| *v == files));
    if cut { CUT.with(|c| *c.borrow_mut() = None); }
    (files, cut)
}
