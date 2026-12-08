//! File clipboard: paths as text (one per line, file:// URIs accepted); "cut" is remembered internally.
use std::cell::RefCell;

thread_local! { static CUT: RefCell<Option<Vec<String>>> = const { RefCell::new(None) }; }

pub fn set_files(paths: &[String], cut: bool) {
    let uris: Vec<String> = paths.iter().map(|p| if cfg!(windows) { p.clone() } else { format!("file://{}", crate::remote::percent_encode(p, true)) }).collect();
    pixelui::set_clipboard(&uris.join("\n"));
    CUT.with(|c| *c.borrow_mut() = cut.then(|| paths.to_vec()));
}

/// (paths, cut)
pub fn get_files() -> (Vec<String>, bool) {
    let text = pixelui::clipboard().unwrap_or_default();
    let mut files = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l == "copy" || l == "cut" || l.starts_with('#') { continue; }
        let p = if let Some(r) = l.strip_prefix("file://") { crate::remote::percent_decode(r) } else { l.to_string() };
        if crate::util::is_abs(&p) { files.push(p); }
    }
    let cut = CUT.with(|c| c.borrow().as_ref().is_some_and(|v| *v == files));
    if cut { CUT.with(|c| *c.borrow_mut() = None); }
    (files, cut)
}
