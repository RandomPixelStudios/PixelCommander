//! A file panel: folders first in [brackets], Enter/double click opens, Backspace goes up.
use pixelqt::prelude::*;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

fn list(dir: &PathBuf) -> Vec<String> {
    let mut v: Vec<(bool, String)> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|e| (!e.path().is_dir(), e.file_name().to_string_lossy().into_owned())).collect();
    v.sort_by(|a, b| (a.0, a.1.to_lowercase()).cmp(&(b.0, b.1.to_lowercase())));
    let up = dir.parent().map(|_| "[..]".to_string());
    up.into_iter().chain(v.into_iter().map(|(f, n)| if f { n } else { format!("[{n}]") })).collect()
}

pub fn new(start: PathBuf) -> ListView {
    let dir = Rc::new(RefCell::new(start.clone()));
    let open = {
        let dir = dir.clone();
        Rc::new(move |lv: &mut ListView, name: &str| {
            let mut d = dir.borrow_mut();
            let next = if name == "[..]" { d.parent().map(|p| p.to_path_buf()) }
                else if name.starts_with('[') && name.ends_with(']') { Some(d.join(&name[1..name.len() - 1])) }
                else { let _ = open::that_detached(d.join(name)); None };
            if let Some(n) = next { *d = n; lv.set_items(list(&d)); }
        })
    };
    let o = open.clone();
    ListView::new(list(&start))
        .on_activate(move |lv, i, _| { let n = lv.items()[i].clone(); o(lv, &n) })
        .on_key(move |lv, k, _| if *k == Key::Backspace { open(lv, "[..]"); true } else { false })
}
