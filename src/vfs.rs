//! Virtual file systems: local folders, archives, search results and network connections.
use crate::{archive::{self, ArchiveFs}, remote::{self, RemoteFs}, util};
use std::{path::Path, rc::Rc};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<i64>,
    pub mode: Option<u32>,
    /// Local: full path. Archive: path inside the archive. Remote: path on the server.
    pub path: String,
    pub is_link: bool,
    pub link_target: Option<String>,
    pub dir_size: Option<u64>,
    pub broken: bool,
}

impl Entry {
    pub fn up(path: &str) -> Self { Entry { name: "..".into(), is_dir: true, path: path.into(), ..Default::default() } }
    pub fn is_up(&self) -> bool { self.name == ".." }
    pub fn is_exec(&self) -> bool { !self.is_dir && self.mode.is_some_and(|m| m & 0o111 != 0 && m & 0o170000 == 0o100000) }
}

fn mtime_of(m: &std::fs::Metadata) -> Option<i64> {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64))
        .or_else(|| m.modified().ok().and_then(|t| std::time::UNIX_EPOCH.duration_since(t).ok().map(|d| -(d.as_secs() as i64))))
}

#[cfg(unix)]
fn mode_of(m: &std::fs::Metadata) -> u32 { use std::os::unix::fs::MetadataExt; m.mode() }
#[cfg(not(unix))]
fn mode_of(m: &std::fs::Metadata) -> u32 {
    let t = if m.is_dir() { 0o040000 } else { 0o100000 };
    t | if m.permissions().readonly() { 0o444 } else { 0o644 }
}

/// Entry for a local path (does not follow the link for is_link, but does for size/type).
pub fn local_entry(path: &str, name: Option<&str>) -> Option<Entry> {
    let name = name.map(|s| s.to_string()).unwrap_or_else(|| util::basename(path));
    Some(make_entry(path.to_string(), name, std::fs::symlink_metadata(path).ok()?))
}

fn make_entry(path: String, name: String, lst: std::fs::Metadata) -> Entry {
    let is_link = lst.file_type().is_symlink();
    let mut mode = mode_of(&lst);
    let (st, broken, target) = if is_link {
        let target = std::fs::read_link(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "?".into());
        match std::fs::metadata(&path) { Ok(m) => { if cfg!(windows) { mode = mode_of(&m); } (m, false, Some(target)) } Err(_) => (lst, true, Some(target)) }
    } else { (lst, false, None) };
    let is_dir = st.is_dir();
    Entry { name, is_dir, size: if is_dir { 0 } else { st.len() }, mtime: mtime_of(&st), mode: Some(mode), path, is_link, link_target: target, dir_size: None, broken }
}

/// Contents of a folder. On Windows everything comes with the directory listing itself, no file has to be opened
/// (that costs most of the time with a virus scanner or on a network drive).
pub fn list_local(dir: &str, show_hidden: bool) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for de in std::fs::read_dir(dir)?.flatten() {
        let name = de.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') { continue; }
        let Ok(m) = de.metadata() else { continue };
        #[cfg(windows)]
        { use std::os::windows::fs::MetadataExt; if !show_hidden && m.file_attributes() & 2 != 0 { continue; } }
        out.push(make_entry(de.path().to_string_lossy().into_owned(), name, m));
    }
    Ok(out)
}

/// A flat list of real files (search results, "feed to listbox").
pub struct ResultFs { pub id: u32, pub paths: Vec<String>, pub base: String, pub title: String }

impl ResultFs {
    pub fn list(&self) -> Vec<Entry> {
        self.paths.iter().filter_map(|p| {
            let rel = Path::new(p).strip_prefix(&self.base).ok().map(|r| r.to_string_lossy().into_owned()).filter(|r| !r.is_empty()).unwrap_or_else(|| p.clone());
            local_entry(p, Some(&rel))
        }).collect()
    }
}

#[derive(Clone)]
pub enum Fs { Local, Archive(Rc<ArchiveFs>), Results(Rc<ResultFs>), Remote(Rc<RemoteFs>),
    /// The computers in the network, or the shares of one of them. The folders in a share are `Local`.
    Network }

impl Fs {
    pub fn is_local(&self) -> bool { matches!(self, Fs::Local | Fs::Results(_)) }
    pub fn writable(&self) -> bool { matches!(self, Fs::Local | Fs::Remote(_)) }
    pub fn list(&self, inner: &str, show_hidden: bool) -> Result<Vec<Entry>, String> {
        match self {
            Fs::Local => list_local(inner, show_hidden).map_err(|e| e.to_string()),
            Fs::Archive(a) => a.list(inner, show_hidden),
            Fs::Results(r) => Ok(r.list()),
            Fs::Remote(r) => r.list(inner, show_hidden),
            Fs::Network => crate::net::list(inner),
        }
    }
    pub fn display(&self, inner: &str) -> String {
        match self {
            Fs::Local => inner.to_string(),
            Fs::Archive(a) => a.display(inner),
            Fs::Results(r) => format!("[{}: {}]", r.title, r.paths.len()),
            Fs::Remote(r) => r.display(inner),
            Fs::Network => crate::net::location_of(inner),
        }
    }
    pub fn parent(&self, inner: &str) -> String {
        match self {
            Fs::Local => util::parent_dir(inner),
            Fs::Archive(_) => inner.trim_matches('/').rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(),
            Fs::Remote(_) => remote::parent(inner),
            Fs::Results(_) | Fs::Network => String::new(),
        }
    }
}

thread_local! {
    static RESULTS: std::cell::RefCell<Vec<Rc<ResultFs>>> = const { std::cell::RefCell::new(Vec::new()) };
    static NEXT_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

pub fn register_results(paths: Vec<String>, base: &str, title: &str) -> String {
    let id = NEXT_ID.with(|n| { let v = n.get(); n.set(v + 1); v });
    RESULTS.with(|r| r.borrow_mut().push(Rc::new(ResultFs { id, paths, base: base.to_string(), title: title.to_string() })));
    format!("results://{id}")
}

pub fn is_url(loc: &str) -> bool { let l = loc.to_lowercase(); l.starts_with("ftp://") || l.starts_with("ftps://") || l.starts_with("sftp://") }

/// Map a location string to (fs, inner path).
/// The archive file in a path like /a/b.zip/c.
pub fn archive_in(location: &str) -> Option<String> {
    if location.starts_with("results://") || is_url(location) { return None; }
    let mut p = util::normpath(&util::expand_user(location));
    if Path::new(&p).is_dir() { return None; }
    loop {
        if Path::new(&p).is_file() { return Some(p); }
        let up = util::parent_dir(&p);
        if up == p || up.is_empty() || Path::new(&up).is_dir() && !Path::new(&up).is_file() { return None; }
        p = up;
    }
}

pub fn resolve(location: &str) -> Result<(Fs, String), String> {
    if let Some(id) = location.strip_prefix("results://") {
        let id: u32 = id.parse().map_err(|_| location.to_string())?;
        return RESULTS.with(|r| r.borrow().iter().find(|x| x.id == id).cloned()).map(|r| (Fs::Results(r), String::new())).ok_or_else(|| location.to_string());
    }
    if is_url(location) { return remote::resolve(location).map(|(r, i)| (Fs::Remote(r), i)); }
    if let Some(p) = crate::net::parse(location) { return crate::net::resolve(&p); }
    resolve_path(location)
}

/// The same for a path of this computer (also \\server\share on Windows).
pub fn resolve_path(location: &str) -> Result<(Fs, String), String> {
    let mut loc = util::expand_user(location);
    if !util::is_abs(&loc) { loc = std::env::current_dir().map(|d| util::join(&d.to_string_lossy(), &loc)).unwrap_or(loc); }
    let loc = util::normpath(&loc);
    if Path::new(&loc).is_dir() { return Ok((Fs::Local, loc)); }
    // find the archive part of the path
    let mut probe = loc.clone();
    let mut rest: Vec<String> = Vec::new();
    loop {
        let p = Path::new(&probe);
        if p.is_file() {
            let fs = archive::get(&probe)?;
            rest.reverse();
            let inner = rest.join("/");
            if !fs.exists_dir(&inner) { return Err(format!("{location}: not found")); }
            return Ok((Fs::Archive(fs), inner));
        }
        if p.exists() { break; }
        let Some(parent) = p.parent() else { break };
        if parent == p { break; }
        rest.push(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        probe = parent.to_string_lossy().into_owned();
        if probe.is_empty() { break; }
    }
    Err(format!("{location}: No such file or directory"))
}

pub fn location_of(fs: &Fs, inner: &str) -> String {
    match fs { Fs::Local => inner.to_string(), Fs::Archive(_) | Fs::Remote(_) | Fs::Network => fs.display(inner), Fs::Results(r) => format!("results://{}", r.id) }
}
