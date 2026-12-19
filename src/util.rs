//! Helpers: formatting, wildcard masks, drives, trash, launching programs.
use crate::config;
use std::{cmp::Ordering, path::{Path, PathBuf}, process::{Command, Stdio}};

// ---------------------------------------------------------------- formatting

pub fn group_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i).is_multiple_of(3) { out.push(','); } out.push(c); }
    out
}

pub fn human_size(n: u64) -> String {
    let units = ["B", "k", "M", "G", "T", "P"];
    let mut f = n as f64;
    for u in units {
        if f < 1024.0 || u == "P" { return if u == "B" { format!("{n} B") } else { format!("{f:.1} {u}") }; }
        f /= 1024.0;
    }
    n.to_string()
}

pub fn format_size(n: u64) -> String { if config::s("size_format") == "dynamic" { human_size(n) } else { group_thousands(n) } }

/// Convert a Qt date format ("yyyy-MM-dd HH:mm") to chrono's strftime syntax.
pub fn qt_to_strftime(q: &str) -> String {
    let rules = [("yyyy", "%Y"), ("yy", "%y"), ("MMMM", "%B"), ("MMM", "%b"), ("MM", "%m"), ("M", "%-m"), ("dddd", "%A"), ("ddd", "%a"),
        ("dd", "%d"), ("d", "%-d"), ("HH", "%H"), ("H", "%-H"), ("hh", "%I"), ("h", "%-I"), ("mm", "%M"), ("m", "%-M"), ("ss", "%S"),
        ("s", "%-S"), ("AP", "%p"), ("ap", "%P")];
    let mut out = String::new();
    let mut rest = q;
    'outer: while !rest.is_empty() {
        for (k, v) in rules { if let Some(r) = rest.strip_prefix(k) { out += v; rest = r; continue 'outer; } }
        let c = rest.chars().next().unwrap();
        if c == '%' { out += "%%"; } else { out.push(c); }
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub fn format_time(ts: Option<i64>) -> String {
    let Some(ts) = ts else { return String::new() };
    let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) else { return String::new() };
    let local: chrono::DateTime<chrono::Local> = dt.into();
    let f = qt_to_strftime(&{ let f = config::s("date_format"); if f.is_empty() { "yyyy-MM-dd HH:mm".into() } else { f } });
    local.format(&f).to_string()
}

pub fn format_mode(mode: Option<u32>) -> String {
    let Some(m) = mode else { return String::new() };
    if cfg!(windows) { return if m & 0o200 == 0 { "r-".into() } else { "rw".into() }; }
    let t = match m & 0o170000 { 0o040000 => 'd', 0o120000 => 'l', 0o060000 => 'b', 0o020000 => 'c', 0o010000 => 'p', 0o140000 => 's', _ => '-' };
    let mut s = String::from(t);
    for (i, ch) in ["r", "w", "x", "r", "w", "x", "r", "w", "x"].iter().enumerate() {
        let bit = 1 << (8 - i);
        s.push_str(if m & bit != 0 { ch } else { "-" });
    }
    let mut c: Vec<char> = s.chars().collect();
    if m & 0o4000 != 0 { c[3] = if c[3] == 'x' { 's' } else { 'S' }; }
    if m & 0o2000 != 0 { c[6] = if c[6] == 'x' { 's' } else { 'S' }; }
    if m & 0o1000 != 0 { c[9] = if c[9] == 'x' { 't' } else { 'T' }; }
    c.into_iter().collect()
}

/// Extension is everything after the last dot (not for leading dots / dirs).
pub fn split_ext(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir || name == ".." { return (name, ""); }
    match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i + 1..]), _ => (name, "") }
}

// ---------------------------------------------------------------- wildcard matching

/// fnmatch-style match (`*`, `?`, `[abc]`, `[!abc]`), case-sensitive.
pub fn fnmatch(name: &str, pat: &str) -> bool {
    fn go(n: &[char], p: &[char]) -> bool {
        if p.is_empty() { return n.is_empty(); }
        match p[0] {
            '*' => (0..=n.len()).any(|i| go(&n[i..], &p[1..])),
            '?' => !n.is_empty() && go(&n[1..], &p[1..]),
            '[' => {
                if n.is_empty() { return false; }
                if let Some(end) = p.iter().skip(1).position(|c| *c == ']').map(|e| e + 1) {
                    let set = &p[1..end];
                    let (neg, set) = if set.first() == Some(&'!') { (true, &set[1..]) } else { (false, set) };
                    let mut hit = false; let mut i = 0;
                    while i < set.len() {
                        if i + 2 < set.len() && set[i + 1] == '-' { if set[i] <= n[0] && n[0] <= set[i + 2] { hit = true; } i += 3; }
                        else { if set[i] == n[0] { hit = true; } i += 1; }
                    }
                    hit != neg && go(&n[1..], &p[end + 1..])
                } else { n[0] == '[' && go(&n[1..], &p[1..]) }
            }
            c => !n.is_empty() && n[0] == c && go(&n[1..], &p[1..]),
        }
    }
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pat.chars().collect();
    go(&n, &p)
}

/// File mask: "*.txt *.doc | *.bak dir\". Spaces or ';' separate, '|' starts excludes,
/// a trailing '/' or '\' means directories only.
#[derive(Clone, Debug)]
pub struct Mask { pub text: String, pub include: Vec<(String, bool)>, pub exclude: Vec<(String, bool)> }

impl Mask {
    pub fn new(text: &str) -> Self {
        let text = { let t = text.trim(); if t.is_empty() { "*".to_string() } else { t.to_string() } };
        let (inc, exc) = text.split_once('|').unwrap_or((&text, ""));
        let parse = |part: &str| -> Vec<(String, bool)> {
            let p = part.replace(';', " ");
            let toks = shlex::split(&p).unwrap_or_else(|| p.split_whitespace().map(|s| s.to_string()).collect());
            toks.into_iter().filter_map(|t| {
                let dir_only = t.ends_with('/') || t.ends_with('\\');
                let mut t = t.trim_end_matches(['/', '\\']).to_string();
                if t == "*.*" { t = "*".into(); }
                (!t.is_empty()).then(|| (t.to_lowercase(), dir_only))
            }).collect()
        };
        let mut include = parse(inc);
        if include.is_empty() { include.push(("*".into(), false)); }
        Self { text: text.clone(), include, exclude: parse(exc) }
    }
    fn hit(pats: &[(String, bool)], name: &str, is_dir: bool) -> bool {
        let n = name.to_lowercase();
        pats.iter().any(|(p, d)| (!*d || is_dir) && (fnmatch(&n, p) || (p.ends_with(".*") && fnmatch(&n, &p[..p.len() - 2]))))
    }
    pub fn matches(&self, name: &str, is_dir: bool) -> bool {
        if !self.exclude.is_empty() && Self::hit(&self.exclude, name, is_dir) { return false; }
        if is_dir && self.include.iter().all(|(_, d)| !d) && matches!(self.text.trim(), "*" | "*.*") { return true; }
        Self::hit(&self.include, name, is_dir)
    }
    pub fn is_all(&self) -> bool { matches!(self.text.trim(), "*" | "*.*" | "") }
}

// ---------------------------------------------------------------- sorting

/// Natural ("file2" < "file10") comparison honouring the natural_sort / case_sensitive_sort settings.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let case = config::b("case_sensitive_sort");
    let natural = config::b("natural_sort");
    let (a, b) = if case { (a.to_string(), b.to_string()) } else { (a.to_lowercase(), b.to_lowercase()) };
    if !natural { return a.cmp(&b); }
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut na = String::new(); while let Some(c) = x.peek().copied().filter(|c| c.is_ascii_digit()) { na.push(c); x.next(); }
                let mut nb = String::new(); while let Some(c) = y.peek().copied().filter(|c| c.is_ascii_digit()) { nb.push(c); y.next(); }
                let ta = na.trim_start_matches('0'); let tb = nb.trim_start_matches('0');
                let o = ta.len().cmp(&tb.len()).then(ta.cmp(tb));
                if o != Ordering::Equal { return o; }
            }
            (Some(c), Some(d)) => { if c != d { return c.cmp(&d); } x.next(); y.next(); }
        }
    }
}

// ---------------------------------------------------------------- paths

pub fn sep() -> char { std::path::MAIN_SEPARATOR }

/// path without trailing separators, but roots ("/", "C:\") stay roots.
pub fn strip_sep(p: &str) -> String {
    let q = if cfg!(windows) { p.trim_end_matches(['/', '\\']) } else { p.trim_end_matches('/') };
    if q.is_empty() { return sep().to_string(); }
    if cfg!(windows) && q.ends_with(':') { return format!("{q}\\"); }
    q.to_string()
}

pub fn parent_dir(p: &str) -> String {
    let s = strip_sep(p);
    Path::new(&s).parent().map(|x| x.to_string_lossy().into_owned()).filter(|x| !x.is_empty()).unwrap_or_else(|| s.clone())
}

pub fn is_root(p: &str) -> bool { Path::new(&strip_sep(p)).parent().is_none() }

pub fn basename(p: &str) -> String {
    let s = strip_sep(p);
    Path::new(&s).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or(s)
}

pub fn join(a: &str, b: &str) -> String { Path::new(a).join(b).to_string_lossy().into_owned() }

pub fn expand_user(p: &str) -> String {
    if p == "~" { return config::home().to_string_lossy().into_owned(); }
    if let Some(r) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) { return join(&config::home().to_string_lossy(), r); }
    p.to_string()
}

pub fn home_str() -> String { config::home().to_string_lossy().into_owned() }

/// Normalise "a/./b/../c" lexically.
pub fn normpath(p: &str) -> String {
    let mut out = PathBuf::new();
    for c in Path::new(p).components() {
        match c {
            std::path::Component::ParentDir => { if !out.pop() && !out.has_root() { out.push(".."); } }
            std::path::Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    let s = out.to_string_lossy().into_owned();
    if s.is_empty() { ".".into() } else { s }
}

pub fn is_abs(p: &str) -> bool { Path::new(p).is_absolute() || (!cfg!(windows) && p.starts_with('/')) }


pub fn unique_name(path: &str) -> String {
    if std::fs::symlink_metadata(path).is_err() { return path.to_string(); }
    let p = Path::new(path);
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()), _ => (name.clone(), String::new()) };
    (2..).map(|i| join(&dir, &format!("{stem} ({i}){ext}"))).find(|c| std::fs::symlink_metadata(c).is_err()).unwrap()
}

pub fn is_text_file(path: &str) -> bool {
    use std::io::Read;
    let mut buf = vec![0u8; 8192];
    std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)).map(|n| !buf[..n].contains(&0)).unwrap_or(false)
}

pub fn is_executable_file(path: &str) -> bool {
    if cfg!(windows) {
        let l = path.to_lowercase();
        return Path::new(path).is_file() && [".exe", ".bat", ".cmd", ".com"].iter().any(|e| l.ends_with(e));
    }
    #[cfg(unix)]
    {
        use std::{io::Read, os::unix::fs::PermissionsExt};
        let Ok(m) = std::fs::metadata(path) else { return false };
        if !m.is_file() || m.permissions().mode() & 0o111 == 0 { return false; }
        let mut head = [0u8; 4];
        return std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).map(|_| &head == b"\x7fELF" || &head[..2] == b"#!").unwrap_or(false);
    }
    #[allow(unreachable_code)]
    false
}

// ---------------------------------------------------------------- drives

#[derive(Clone, Debug, PartialEq)]
pub struct Drive { pub letter: String, pub label: String, pub path: String, pub icon: &'static str }

const PSEUDO_FS: &[&str] = &["proc", "sysfs", "devtmpfs", "devpts", "tmpfs", "cgroup", "cgroup2", "securityfs", "pstore", "debugfs", "tracefs",
    "configfs", "fusectl", "mqueue", "hugetlbfs", "bpf", "autofs", "binfmt_misc", "efivarfs", "rpc_pipefs", "nsfs", "ramfs", "squashfs",
    "overlay", "fuse.portal", "fuse.gvfsd-fuse", "selinuxfs", "fuse.snapfuse", "nfsd"];
const SYSTEM_MOUNTS: &[&str] = &["/boot", "/efi", "/tmp", "/var", "/srv", "/opt", "/usr", "/root", "/home", "/.snapshots", "/snapshots",
    "/swap", "/nix", "/gnu", "/recovery", "/lost+found"];

pub fn in_flatpak() -> bool { Path::new("/.flatpak-info").exists() }

pub fn gvfs_dir() -> String {
    #[cfg(unix)] { return format!("/run/user/{}/gvfs", unsafe { libc::getuid() }); }
    #[allow(unreachable_code)] String::new()
}

/// Drive letters with their GetDriveTypeW kind (2 removable, 3 fixed, 4 network, 5 optical).
#[cfg(windows)]
fn windows_drives() -> Vec<(char, u32)> {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetLogicalDrives() -> u32; fn GetDriveTypeW(root: *const u16) -> u32; }
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| {
        let c = (b'A' + i) as char;
        let root: Vec<u16> = format!("{c}:\\").encode_utf16().chain(std::iter::once(0)).collect();
        (c, unsafe { GetDriveTypeW(root.as_ptr()) })
    }).collect()
}
#[cfg(not(windows))]
fn windows_drives() -> Vec<(char, u32)> { Vec::new() }

/// (label, path, icon)
pub fn list_drives() -> Vec<(String, String, &'static str)> {
    let home = home_str();
    if cfg!(windows) {
        let mut out = Vec::new();
        // GetLogicalDrives is a bitmask and touches no drive. Probing A:..Z: with exists() blocked for
        // seconds on disconnected network drives and empty card readers, every 5 s on the UI thread.
        for (letter, kind) in windows_drives() {
            let icon = match kind { 2 => "drive-removable-media", 4 => "folder-remote", 5 => "media-optical", _ => "drive-harddisk" };
            out.push((format!("{letter}:"), format!("{letter}:\\"), icon));
        }
        out.push(("~".into(), home, "user-home"));
        return out;
    }
    let mut drives = vec![("/".to_string(), "/".to_string(), "drive-harddisk"), ("~".to_string(), home.clone(), "user-home")];
    let mut seen: Vec<String> = vec!["/".into(), home];
    let mut seen_dev: Vec<String> = Vec::new();
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    for line in mounts.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 { continue; }
        let (dev, mnt, fstype) = (parts[0].to_string(), parts[1].replace("\\040", " "), parts[2]);
        if mnt == "/" { seen_dev.push(dev.clone()); }
        if PSEUDO_FS.contains(&fstype) || seen.contains(&mnt) { continue; }
        if ["/proc", "/sys", "/dev", "/run/user", "/snap", "/var/lib/docker", "/boot/efi"].iter().any(|p| mnt.starts_with(p)) { continue; }
        if mnt.starts_with("/run") && !mnt.starts_with("/run/media") { continue; }
        if in_flatpak() && !["/media/", "/run/media/", "/mnt/"].iter().any(|p| mnt.starts_with(p)) { continue; }
        if !Path::new(&mnt).is_dir() { continue; }
        let user_mount = ["/media", "/run/media", "/mnt"].iter().any(|r| mnt == *r || mnt.starts_with(&format!("{r}/")));
        if !user_mount {
            if SYSTEM_MOUNTS.iter().any(|m| mnt == *m || mnt.starts_with(&format!("{m}/"))) { continue; }
            if dev.starts_with("/dev/") && seen_dev.contains(&dev) { continue; }
        }
        seen.push(mnt.clone());
        let mut icon = if ["/media", "/run/media", "/mnt"].iter().any(|p| mnt.starts_with(p)) { "drive-removable-media" } else { "drive-harddisk" };
        if ["nfs", "cifs", "smb", "sshfs", "fuse.sshfs"].iter().any(|p| fstype.starts_with(p)) { icon = "folder-remote"; }
        drives.push((basename(&mnt), mnt, icon));
        seen_dev.push(dev);
    }
    let gvfs = gvfs_dir();
    if let Ok(rd) = std::fs::read_dir(&gvfs) {
        let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for n in names {
            let label: String = n.split_once('=').map(|x| x.1).unwrap_or(&n).chars().take(24).collect();
            drives.push((label, join(&gvfs, &n), "folder-remote"));
        }
    }
    drives
}

const LETTERS: &str = "cdefghijklmnopqrstuvwxyzab";

/// Drives with stable letters (stored in the config), sorted by letter.
pub fn drive_letters() -> Vec<Drive> {
    let drives = list_drives();
    if cfg!(windows) {
        return drives.into_iter().map(|(label, path, icon)| Drive {
            letter: if label == "~" { String::new() } else { path[..1].to_lowercase() }, label, path, icon }).collect();
    }
    let mut mapping = config::get("drive_letters").as_object().cloned().unwrap_or_default();
    let mut used: Vec<String> = mapping.values().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
    let home = home_str();
    let mut changed = false;
    let mut out = Vec::new();
    for (label, path, icon) in drives {
        let mut letter = mapping.get(&path).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if letter.is_empty() {
            let pref = if path == "/" { Some("c") } else if path == home { Some("h") } else { None };
            letter = match pref { Some(p) if !used.iter().any(|u| u == p) => p.to_string(),
                _ => LETTERS.chars().map(|c| c.to_string()).find(|c| !used.contains(c) && c != "c" && c != "h")
                    .or_else(|| LETTERS.chars().map(|c| c.to_string()).find(|c| !used.contains(c))).unwrap_or_default() };
            if !letter.is_empty() { mapping.insert(path.clone(), letter.clone().into()); used.push(letter.clone()); changed = true; }
        }
        out.push(Drive { letter, label, path, icon });
    }
    if changed { config::set("drive_letters", serde_json::Value::Object(mapping)); config::save(); }
    out.sort_by_key(|d| (d.letter.is_empty(), LETTERS.find(&d.letter).unwrap_or(99), d.path.clone()));
    out
}

pub fn path_for_letter(letter: &str) -> Option<String> {
    let l = letter.to_lowercase();
    drive_letters().into_iter().find(|d| d.letter == l).map(|d| d.path)
}

/// "c:" / "D:\sub" / "d:/sub" → real path on Linux (drive letters are configurable), otherwise unchanged.
pub fn expand_drive(loc: &str) -> String {
    let t = loc.trim();
    if cfg!(windows) { return loc.to_string(); }
    let b = t.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || b[2] == b'/' || b[2] == b'\\')
        && let Some(base) = path_for_letter(&t[..1]) {
            let rest = t[2..].replace('\\', "/");
            let rest = rest.trim_matches('/');
            return if rest.is_empty() { base } else { join(&base, rest) };
        }
    loc.to_string()
}

pub fn disk_free(path: &str) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        let c = std::ffi::CString::new(path).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 { return None; }
        return Some((s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64));
    }
    #[cfg(windows)]
    {
        // Native call: no PowerShell process, no console window. Cached because the drive bar asks every frame.
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static CACHE: Mutex<Vec<(String, Instant, Option<(u64, u64)>)>> = Mutex::new(Vec::new());
        #[link(name = "kernel32")]
        unsafe extern "system" { fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32; }
        let mut cache = CACHE.lock().ok()?;
        if let Some(e) = cache.iter().find(|e| e.0 == path && e.1.elapsed() < Duration::from_secs(2)) { return e.2; }
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) } != 0;
        let r = ok.then_some((avail, total));
        cache.retain(|e| e.0 != path);
        if cache.len() > 32 { cache.clear(); }
        cache.push((path.to_string(), Instant::now(), r));
        return r;
    }
    #[allow(unreachable_code)] None
}

// ---------------------------------------------------------------- trash

pub fn move_to_trash(path: &str) -> Result<(), String> { trash::delete(path).map_err(|e| e.to_string()) }

// ---------------------------------------------------------------- launching

#[cfg(windows)]
fn no_window(c: &mut Command) { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }

/// Start a program detached from PixelCommander.
pub fn spawn_detached(args: &[String], cwd: Option<&str>) -> Result<(), String> {
    let (exe, rest) = args.split_first().ok_or("empty command")?;
    let mut c = Command::new(exe);
    c.args(rest).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(d) = cwd { c.current_dir(d); }
    #[cfg(unix)] { use std::os::unix::process::CommandExt; c.process_group(0); }
    c.spawn().map(|_| ()).map_err(|e| format!("{exe}: {e}"))
}

pub fn open_default(path: &str) -> bool { open::that_detached(path).is_ok() }

pub fn split_command(s: &str) -> Vec<String> {
    if cfg!(windows) { return s.split_whitespace().map(|x| x.to_string()).collect(); }
    shlex::split(s).unwrap_or_else(|| s.split_whitespace().map(|x| x.to_string()).collect())
}

/// True if both paths name the same existing filesystem object (also catches case-insensitive aliases).
pub fn same_file(a: &str, b: &str) -> bool {
    if a == b { return true; }
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        #[cfg(unix)]
        (Ok(x), Ok(y)) => { use std::os::unix::fs::MetadataExt; x.dev() == y.dev() && x.ino() == y.ino() }
        #[cfg(not(unix))]
        (Ok(_), Ok(_)) => matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y),
        _ => false,
    }
}

pub fn shell_quote(s: &str) -> String {
    if cfg!(windows) {
        // cmd.exe: quote anything that is not plainly safe; inside quotes only " and % stay special
        if !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || "\\/:._-+~".contains(c)) { return s.to_string(); }
        let mut q = String::from("\"");
        for c in s.chars() { match c { '"' => q.push_str("\"\""), '%' => q.push_str("%%"), '\n' | '\r' => q.push(' '), c => q.push(c) } }
        q.push('"');
        return q;
    }
    shlex::try_quote(s).map(|c| c.into_owned()).unwrap_or_else(|_| s.to_string())
}

/// Run "editor %s" or "editor" with the path appended.
pub fn run_command_template(template: &str, path: Option<&str>, cwd: Option<&str>) -> bool {
    let mut parts = split_command(template);
    if parts.is_empty() { return false; }
    if let Some(p) = path {
        if parts.iter().any(|x| x.contains("%s")) { for x in parts.iter_mut() { *x = x.replace("%s", p); } } else { parts.push(p.to_string()); }
        if parts[0] == "xdg-open" { return open_default(p); }
    }
    spawn_detached(&parts, cwd).is_ok()
}

pub const KNOWN_TERMINALS: &[(&str, &str)] = &[("x-terminal-emulator", "Default terminal (Debian/Ubuntu)"), ("kitty", "kitty"),
    ("alacritty", "Alacritty"), ("wezterm", "WezTerm"), ("ghostty", "Ghostty"), ("foot", "foot"), ("gnome-terminal", "GNOME Terminal"),
    ("kgx", "GNOME Console"), ("ptyxis", "Ptyxis"), ("konsole", "Konsole"), ("xfce4-terminal", "Xfce Terminal"), ("mate-terminal", "MATE Terminal"),
    ("tilix", "Tilix"), ("terminator", "Terminator"), ("lxterminal", "LXTerminal"), ("qterminal", "QTerminal"), ("deepin-terminal", "Deepin Terminal"),
    ("cosmic-term", "COSMIC Terminal"), ("warp-terminal", "Warp"), ("tabby", "Tabby"), ("st", "st"), ("urxvt", "rxvt-unicode"), ("xterm", "XTerm")];

pub fn installed_terminals() -> Vec<(String, String)> {
    if cfg!(windows) {
        let mut v = vec![("powershell".to_string(), "PowerShell".to_string())];
        if config::which("pwsh").is_some() { v.push(("pwsh".into(), "PowerShell 7".into())); }
        if config::which("wt").is_some() { v.push(("wt".into(), "Windows Terminal".into())); }
        v.push(("cmd".into(), "Command Prompt (cmd)".into()));
        return v;
    }
    KNOWN_TERMINALS.iter().filter(|(e, _)| config::which(e).is_some()).map(|(e, n)| (e.to_string(), n.to_string())).collect()
}

pub fn terminal_args(cmd: Option<&str>, cwd: &str, hold: bool) -> Vec<String> {
    let s = |x: &str| x.to_string();
    if cfg!(windows) {
        let term = { let t = config::s("terminal"); if t.is_empty() { "cmd".into() } else { t } };
        let l = term.to_lowercase();
        if l.starts_with("powershell") || l == "pwsh" {
            let mut v = vec![term]; if hold { v.push(s("-NoExit")); } if let Some(c) = cmd { v.push(s("-Command")); v.push(c.into()); } return v;
        }
        if l == "wt" { let mut v = vec![s("wt"), s("-d"), cwd.into()]; if let Some(c) = cmd { v.extend([s("cmd"), s(if hold { "/K" } else { "/C" }), c.into()]); } return v; }
        let mut v = vec![s("cmd"), s(if hold || cmd.is_none() { "/K" } else { "/C" })]; if let Some(c) = cmd { v.push(c.into()); } return v;
    }
    let term = { let t = config::s("terminal"); if t.is_empty() { "xterm".into() } else { t } };
    let mut exe = split_command(&term);
    let name = basename(&exe[0]);
    let Some(cmd) = cmd else {
        match name.as_str() {
            "gnome-terminal" | "mate-terminal" | "xfce4-terminal" | "tilix" | "ghostty" | "foot" | "kgx" => exe.push(format!("--working-directory={cwd}")),
            "konsole" => { exe.push(s("--workdir")); exe.push(cwd.into()); }
            "ptyxis" => { exe.extend([s("--new-window"), s("-d"), cwd.into()]); }
            "wezterm" => { exe.extend([s("start"), s("--cwd"), cwd.into()]); }
            _ => {}
        }
        return exe;
    };
    let shell_cmd = format!("{cmd}{}", if hold { "; echo; read -p \"[Enter] to close\" _" } else { "" });
    match name.as_str() {
        "gnome-terminal" | "tilix" | "ptyxis" | "kgx" => exe.extend([s("--"), s("bash"), s("-c"), shell_cmd]),
        "wezterm" => exe.extend([s("start"), s("--"), s("bash"), s("-c"), shell_cmd]),
        "xfce4-terminal" | "mate-terminal" | "lxterminal" => exe.extend([s("-x"), s("bash"), s("-c"), shell_cmd]),
        "kitty" => exe.extend([s("bash"), s("-c"), shell_cmd]),
        _ => exe.extend([s("-e"), s("bash"), s("-c"), shell_cmd]),
    }
    exe
}

/// Open a terminal in `cwd` (optionally running `cmd`). On Windows the console gets its own window.
pub fn open_terminal(cwd: &str, cmd: Option<&str>, hold: bool) -> bool {
    let args = terminal_args(cmd, cwd, hold);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        let Some((exe, rest)) = args.split_first() else { return false };
        return Command::new(exe).args(rest).current_dir(cwd).creation_flags(CREATE_NEW_CONSOLE).spawn().is_ok();
    }
    #[allow(unreachable_code)]
    spawn_detached(&args, Some(cwd)).is_ok()
}

/// Run a shell command line without a window.
pub fn run_shell(cmd: &str, cwd: &str) -> Result<(), String> {
    let mut c = if cfg!(windows) { let mut c = Command::new("cmd"); c.args(["/C", cmd]); c } else { let mut c = Command::new("sh"); c.args(["-c", cmd]); c };
    c.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)] no_window(&mut c);
    #[cfg(unix)] { use std::os::unix::process::CommandExt; c.process_group(0); }
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Run a program and capture its output (no window on Windows).
pub fn run_capture(args: &[&str], cwd: Option<&str>) -> Result<std::process::Output, String> {
    let (exe, rest) = args.split_first().ok_or("empty")?;
    let mut c = Command::new(exe);
    c.args(rest).stdin(Stdio::null());
    if let Some(d) = cwd { c.current_dir(d); }
    #[cfg(windows)] no_window(&mut c);
    c.output().map_err(|e| format!("{exe}: {e}"))
}

/// Mime type guess by extension (for "Open with" matching).
pub fn mime_for(path: &str) -> String {
    let ext = split_ext(&basename(path), false).1.to_lowercase();
    let m = match ext.as_str() {
        "txt" | "log" | "md" | "ini" | "conf" | "cfg" => "text/plain", "html" | "htm" => "text/html", "css" => "text/css",
        "py" => "text/x-python", "rs" => "text/rust", "c" | "h" => "text/x-c", "cpp" | "hpp" => "text/x-c++src", "sh" => "application/x-shellscript",
        "js" => "application/javascript", "json" => "application/json", "xml" => "application/xml", "pdf" => "application/pdf",
        "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "svg" => "image/svg+xml", "webp" => "image/webp",
        "bmp" => "image/bmp", "tif" | "tiff" => "image/tiff", "ico" => "image/vnd.microsoft.icon",
        "mp3" => "audio/mpeg", "ogg" => "audio/ogg", "flac" => "audio/flac", "wav" => "audio/x-wav",
        "mp4" => "video/mp4", "mkv" => "video/x-matroska", "webm" => "video/webm", "avi" => "video/x-msvideo",
        "zip" => "application/zip", "tar" => "application/x-tar", "gz" => "application/gzip", "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar", "odt" => "application/vnd.oasis.opendocument.text", "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    };
    m.to_string()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn normpath_cases() {
        assert_eq!(normpath("/a/b/../c"), "/a/c");
        assert_eq!(normpath("/a/./b/"), "/a/b");
        assert_eq!(normpath("/a/../../b"), "/b");
        assert_eq!(join("/a", "b"), "/a/b");
    }
}

/// Set the modification time of a file or folder.
pub fn set_mtime(path: impl AsRef<Path>, t: std::time::SystemTime) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    { use std::os::windows::fs::OpenOptionsExt; o.write(true).custom_flags(0x0200_0000); } // FILE_FLAG_BACKUP_SEMANTICS: folders too
    o.open(path)?.set_times(std::fs::FileTimes::new().set_modified(t))
}
/// Set the modification time from seconds since 1970 (negative: before).
pub fn set_mtime_secs(path: impl AsRef<Path>, secs: i64) -> std::io::Result<()> {
    let t = if secs >= 0 { std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64) } else { std::time::UNIX_EPOCH - std::time::Duration::from_secs(secs.unsigned_abs()) };
    set_mtime(path, t)
}
