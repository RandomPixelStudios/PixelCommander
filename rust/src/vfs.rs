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
    let lst = std::fs::symlink_metadata(path).ok()?;
    let is_link = lst.file_type().is_symlink();
    let (st, broken) = if is_link { match std::fs::metadata(path) { Ok(m) => (m, false), Err(_) => (lst.clone(), true) } } else { (lst.clone(), false) };
    let target = is_link.then(|| std::fs::read_link(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "?".into()));
    let is_dir = st.is_dir();
    #[cfg(windows)]
    let hidden_name = name.clone();
    #[cfg(not(windows))]
    let hidden_name = name.clone();
    Some(Entry { name: hidden_name, is_dir, size: if is_dir { 0 } else { st.len() }, mtime: mtime_of(&st),
        mode: Some(if is_link { mode_of(&lst) } else { mode_of(&st) }), path: path.to_string(), is_link, link_target: target, dir_size: None, broken })
}

#[cfg(windows)]
fn is_hidden_win(path: &Path) -> bool { use std::os::windows::fs::MetadataExt; std::fs::metadata(path).map(|m| m.file_attributes() & 2 != 0).unwrap_or(false) }

pub fn list_local(dir: &str, show_hidden: bool) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for de in std::fs::read_dir(dir)?.flatten() {
        let name = de.file_name().to_string_lossy().into_owned();
        if !show_hidden {
            if name.starts_with('.') { continue; }
            #[cfg(windows)] if is_hidden_win(&de.path()) { continue; }
        }
        if let Some(e) = local_entry(&de.path().to_string_lossy(), Some(&name)) { out.push(e); }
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
pub enum Fs { Local, Archive(Rc<ArchiveFs>), Results(Rc<ResultFs>), Remote(Rc<RemoteFs>) }

impl Fs {
    pub fn kind(&self) -> &'static str { match self { Fs::Local => "local", Fs::Archive(_) => "archive", Fs::Results(_) => "results", Fs::Remote(_) => "ftp" } }
    pub fn is_local(&self) -> bool { matches!(self, Fs::Local | Fs::Results(_)) }
    pub fn writable(&self) -> bool { matches!(self, Fs::Local | Fs::Remote(_)) }
    pub fn list(&self, inner: &str, show_hidden: bool) -> Result<Vec<Entry>, String> {
        match self {
            Fs::Local => list_local(inner, show_hidden).map_err(|e| e.to_string()),
            Fs::Archive(a) => a.list(inner, show_hidden),
            Fs::Results(r) => Ok(r.list()),
            Fs::Remote(r) => r.list(inner, show_hidden),
        }
    }
    pub fn display(&self, inner: &str) -> String {
        match self {
            Fs::Local => inner.to_string(),
            Fs::Archive(a) => a.display(inner),
            Fs::Results(r) => format!("[{}: {}]", r.title, r.paths.len()),
            Fs::Remote(r) => r.display(inner),
        }
    }
    pub fn parent(&self, inner: &str) -> String {
        match self {
            Fs::Local => util::parent_dir(inner),
            Fs::Archive(_) => inner.trim_matches('/').rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(),
            Fs::Remote(_) => remote::parent(inner),
            Fs::Results(_) => String::new(),
        }
    }
    pub fn join(&self, inner: &str, name: &str) -> String {
        match self {
            Fs::Local => util::join(inner, name),
            Fs::Archive(_) => if inner.is_empty() { name.to_string() } else { format!("{inner}/{name}") },
            Fs::Remote(_) => remote::join(inner, name),
            Fs::Results(_) => name.to_string(),
        }
    }
    pub fn same(&self, o: &Fs) -> bool {
        match (self, o) { (Fs::Local, Fs::Local) => true, (Fs::Archive(a), Fs::Archive(b)) => Rc::ptr_eq(a, b),
            (Fs::Results(a), Fs::Results(b)) => Rc::ptr_eq(a, b), (Fs::Remote(a), Fs::Remote(b)) => Rc::ptr_eq(a, b), _ => false }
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
pub fn resolve(location: &str) -> Result<(Fs, String), String> {
    if let Some(id) = location.strip_prefix("results://") {
        let id: u32 = id.parse().map_err(|_| location.to_string())?;
        return RESULTS.with(|r| r.borrow().iter().find(|x| x.id == id).cloned()).map(|r| (Fs::Results(r), String::new())).ok_or_else(|| location.to_string());
    }
    if is_url(location) { return remote::resolve(location).map(|(r, i)| (Fs::Remote(r), i)); }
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
    match fs { Fs::Local => inner.to_string(), Fs::Archive(_) | Fs::Remote(_) => fs.display(inner), Fs::Results(r) => format!("results://{}", r.id) }
}
