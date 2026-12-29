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

pub fn format_size(n: u64) -> String { if config::with(|c| c.get("size_format").as_str() == Some("dynamic")) { human_size(n) } else { group_thousands(n) } }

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
    // the converted format is kept: this runs for every visible row
    thread_local! { static FORMAT: std::cell::RefCell<(String, String)> = const { std::cell::RefCell::new((String::new(), String::new())) }; }
    FORMAT.with(|f| {
        let mut f = f.borrow_mut();
        config::with(|c| {
            let q = c.get("date_format").as_str().filter(|q| !q.is_empty()).unwrap_or("yyyy-MM-dd HH:mm");
            if f.0 != q { *f = (q.to_string(), qt_to_strftime(q)); }
        });
        local.format(&f.1).to_string()
    })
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
    /// Does `c` match the single-character pattern at `p[i]`? Returns the index after it.
    fn one(c: char, p: &[char], i: usize) -> Option<usize> {
        match p[i] {
            '?' => Some(i + 1),
            '[' => match p[i + 1..].iter().position(|c| *c == ']') {
                Some(len) => {
                    let set = &p[i + 1..i + 1 + len];
                    let (neg, set) = if set.first() == Some(&'!') { (true, &set[1..]) } else { (false, set) };
                    let mut hit = false; let mut k = 0;
                    while k < set.len() {
                        if k + 2 < set.len() && set[k + 1] == '-' { hit |= set[k] <= c && c <= set[k + 2]; k += 3; }
                        else { hit |= set[k] == c; k += 1; }
                    }
                    (hit != neg).then_some(i + len + 2)
                }
                None => (c == '[').then_some(i + 1),
            },
            x => (x == c).then_some(i + 1),
        }
    }
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pat.chars().collect();
    let (mut i, mut j) = (0, 0);
    // after a mismatch only the last '*' has to take one more character
    let mut star: Option<(usize, usize)> = None;
    loop {
        if j < p.len() && p[j] == '*' { star = Some((i, j + 1)); j += 1; continue; }
        if i == n.len() { return j == p.len(); }
        if j < p.len() && let Some(next) = one(n[i], &p, j) { i += 1; j = next; continue; }
        let Some((si, sj)) = star else { return false };
        star = Some((si + 1, sj)); i = si + 1; j = sj;
    }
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

#[cfg(test)]
/// Natural ("file2" < "file10") comparison honouring the natural_sort / case_sensitive_sort settings.
pub fn natural_cmp(a: &str, b: &str) -> Ordering { let s = NameSort::new(); s.cmp(&s.key(a), &s.key(b)) }

/// Name order for sorting many names: read the settings once, make one key per name, compare without allocating.
#[derive(Clone, Copy)]
pub struct NameSort { case: bool, natural: bool }

impl NameSort {
    pub fn new() -> Self { config::with(|c| Self { case: c.b("case_sensitive_sort"), natural: c.b("natural_sort") }) }
    pub fn key(&self, name: &str) -> String {
        let s = if self.case { name.to_string() } else { name.to_lowercase() };
        if s.is_ascii() { s } else { base_letters(&s) }
    }
    pub fn cmp(&self, a: &str, b: &str) -> Ordering {
        if !self.natural { return a.cmp(b); }
        // bytes are enough: UTF-8 sorts like the characters, and only ASCII digits are special
        let (a, b) = (a.as_bytes(), b.as_bytes());
        let (mut i, mut j) = (0, 0);
        let digits = |s: &[u8], from: usize| from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        loop {
            match (a.get(i), b.get(j)) {
                (None, None) => return Ordering::Equal,
                (None, _) => return Ordering::Less,
                (_, None) => return Ordering::Greater,
                (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                    let (ei, ej) = (digits(a, i), digits(b, j));
                    let trim = |s: &[u8], from: usize, to: usize| from + s[from..to].iter().take_while(|c| **c == b'0').count();
                    let (x, y) = (&a[trim(a, i, ei)..ei], &b[trim(b, j, ej)..ej]);
                    let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
                    if o != Ordering::Equal { return o; }
                    (i, j) = (ei, ej);
                }
                (Some(c), Some(d)) => { if c != d { return c.cmp(d); } i += 1; j += 1; }
            }
        }
    }
}

/// Accented letters as their base letters, so that "Äpfel" is sorted with "Apfel" and not behind "Zebra".
fn base_letters(s: &str) -> String {
    const MAP: &[(&str, &str)] = &[("àáâãäåāăą", "a"), ("çćĉċč", "c"), ("ďđð", "d"), ("èéêëēĕėęě", "e"), ("ĝğġģ", "g"), ("ĥħ", "h"), ("ìíîïĩīĭįı", "i"), ("ĵ", "j"),
        ("ķ", "k"), ("ĺļľŀł", "l"), ("ñńņňŉ", "n"), ("òóôõöøōŏő", "o"), ("ŕŗř", "r"), ("śŝşšș", "s"), ("ţťŧț", "t"), ("ùúûüũūŭůűų", "u"), ("ŵ", "w"), ("ýÿŷ", "y"), ("źżž", "z"),
        ("ß", "ss"), ("æ", "ae"), ("œ", "oe"), ("þ", "th")];
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{300}'..='\u{36f}' => {} // separate accents (names from macOS)
            '\u{c0}'..='\u{24f}' | 'ẞ' => {
                let low = c.to_lowercase().next().unwrap_or(c);
                match MAP.iter().find(|m| m.0.contains(low)) {
                    Some(m) if low != c => out.push_str(&m.1.to_uppercase()),
                    Some(m) => out.push_str(m.1),
                    None => out.push(c),
                }
            }
            c => out.push(c),
        }
    }
    out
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

/// Undo the octal escapes of /proc/mounts (space, tab, line break, backslash).
fn unescape_mount(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && let Some(v) = s.get(i + 1..i + 4).and_then(|o| u8::from_str_radix(o, 8).ok()) { out.push(v); i += 4; continue; }
        out.push(b[i]); i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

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
        let (dev, mnt, fstype) = (parts[0].to_string(), unescape_mount(parts[1]), parts[2]);
        if mnt == "/" { seen_dev.push(dev.clone()); }
        if PSEUDO_FS.contains(&fstype) || seen.contains(&mnt) { continue; }
        if ["/proc", "/sys", "/dev", "/run/user", "/snap", "/var/lib/docker", "/boot/efi"].iter().any(|p| mnt.starts_with(p)) { continue; }
        if mnt.starts_with("/run") && !mnt.starts_with("/run/media") { continue; }
        if in_flatpak() && !["/media/", "/run/media/", "/mnt/"].iter().any(|p| mnt.starts_with(p)) { continue; }
        // asking a dead network drive would block the window
        let network = ["nfs", "cifs", "smb", "fuse.", "9p", "davfs"].iter().any(|p| fstype.starts_with(p));
        if !network && !Path::new(&mnt).is_dir() { continue; }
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
pub fn drive_letters() -> Vec<Drive> { letters_for(list_drives()) }

/// Give the drives found by [`list_drives`] (which may run on another thread) their letters.
pub fn letters_for(drives: Vec<(String, String, &'static str)>) -> Vec<Drive> {
    // the network has no letter
    let network = crate::net::available().then(|| Drive { letter: String::new(), label: crate::i18n::tr("Network"), path: crate::net::ROOT.into(), icon: "folder-remote" });
    if cfg!(windows) {
        return drives.into_iter().map(|(label, path, icon)| Drive {
            letter: if label == "~" { String::new() } else { path[..1].to_lowercase() }, label, path, icon }).chain(network).collect();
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
    out.extend(network);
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

/// (free, total) bytes. Kept for two seconds, the drive bar asks for every frame.
pub fn disk_free(path: &str) -> Option<(u64, u64)> {
    use std::time::{Duration, Instant};
    type Known = Vec<(String, Instant, Option<(u64, u64)>)>;
    static CACHE: std::sync::Mutex<Known> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE.lock().ok()?;
    if let Some(e) = cache.iter().find(|e| e.0 == path && e.1.elapsed() < Duration::from_secs(2)) { return e.2; }
    let r = query_disk_free(path);
    cache.retain(|e| e.0 != path);
    if cache.len() > 32 { cache.clear(); }
    cache.push((path.to_string(), Instant::now(), r));
    r
}

fn query_disk_free(path: &str) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        let c = std::ffi::CString::new(path).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 { return None; }
        return Some((s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64));
    }
    #[cfg(windows)]
    {
        // Native call: no PowerShell process, no console window.
        #[link(name = "kernel32")]
        unsafe extern "system" { fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32; }
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) } != 0;
        return ok.then_some((avail, total));
    }
    #[allow(unreachable_code)] None
}

// ---------------------------------------------------------------- trash

/// Tests move the file to a folder below the temporary one instead of the trash of the user.
#[cfg(test)]
pub fn move_to_trash(path: &str) -> Result<(), String> {
    let d = std::env::temp_dir().join(format!("pc-test-{}-trash", std::process::id()));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    std::fs::rename(path, unique_name(&d.join(basename(path)).to_string_lossy())).map_err(|e| e.to_string())
}
#[cfg(not(test))]
pub fn move_to_trash(path: &str) -> Result<(), String> { trash::delete(path).map_err(|e| e.to_string()) }

// ---------------------------------------------------------------- launching

#[cfg(windows)]
fn no_window(c: &mut Command) { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }

/// Start the program; a thread waits for its end, otherwise every closed program stays in the process list (Linux).
fn spawn_and_forget(mut c: Command) -> std::io::Result<()> {
    let mut child = c.spawn()?;
    if cfg!(unix) { let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || child.wait()); }
    Ok(())
}

/// Tests start no programs; what would have been started is noted here.
#[cfg(test)]
pub mod launched {
    thread_local! { static LOG: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) }; }
    pub fn add(s: String) { LOG.with(|l| l.borrow_mut().push(s)); }
    pub fn take() -> Vec<String> { LOG.with(|l| std::mem::take(&mut *l.borrow_mut())) }
}
#[cfg(test)]
pub fn spawn_detached(args: &[String], _cwd: Option<&str>) -> Result<(), String> { if args.is_empty() { return Err("empty command".into()); } launched::add(args.join("|")); Ok(()) }
#[cfg(test)]
pub fn open_default(path: &str) -> bool { launched::add(format!("open|{path}")); true }
#[cfg(test)]
pub fn open_default_or(path: &str, failed: impl FnOnce() + Send + 'static) { if path.ends_with(".unknown") { failed(); } else { open_default(path); } }

/// Start a program detached from PixelCommander.
#[cfg(not(test))]
pub fn spawn_detached(args: &[String], cwd: Option<&str>) -> Result<(), String> {
    let (exe, rest) = args.split_first().ok_or("empty command")?;
    let mut c = Command::new(exe);
    c.args(rest).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(d) = cwd { c.current_dir(d); }
    #[cfg(unix)] { use std::os::unix::process::CommandExt; c.process_group(0); }
    let front = crate::front::before();
    front.prepare(&mut c);
    spawn_and_forget(c).map_err(|e| format!("{exe}: {e}"))?;
    front.go();
    Ok(())
}

#[cfg(not(test))]
pub fn open_default(path: &str) -> bool { open::that_detached(path).is_ok() }

/// Open with the program of the system. `failed` is called (on another thread) if there is none for this file.
#[cfg(not(test))]
pub fn open_default_or(path: &str, failed: impl FnOnce() + Send + 'static) {
    #[cfg(windows)]
    { crate::front::before().go(); if !open_default(path) { failed(); } }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let cmds = open::commands(path);
        std::thread::spawn(move || {
            let mut cmds = cmds;
            let front = crate::front::before();
            for c in &mut cmds { front.prepare(c); }
            front.go();
            for mut c in cmds {
                let t = std::time::Instant::now();
                match c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).status() {
                    // some of them stay until the program is closed: an error after a while is one of the program
                    Ok(s) if s.success() || t.elapsed().as_secs() >= 5 => return,
                    _ => {}
                }
            }
            failed();
        });
    }
}

/// The main section of a .desktop file.
pub fn desktop_entry(text: &str) -> std::collections::HashMap<String, String> {
    let (mut info, mut main) = (std::collections::HashMap::new(), false);
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') { main = l == "[Desktop Entry]"; }
        else if main && let Some((k, v)) = l.split_once('=') { info.entry(k.trim().to_string()).or_insert(v.trim().to_string()); }
    }
    info
}
/// Where the menu entries of programs are.
pub fn desktop_dirs(home: &str) -> [String; 5] {
    [format!("{home}/.local/share/applications"), "/usr/share/applications".into(), "/usr/local/share/applications".into(),
        "/var/lib/flatpak/exports/share/applications".into(), format!("{home}/.local/share/flatpak/exports/share/applications")]
}

/// Split a Windows command: quotes keep words together, a backslash is an ordinary character. A program path with
/// spaces also works without quotes if the file exists ("C:\\Program Files\\X\\x.exe -a").
pub fn split_windows(s: &str, is_file: &dyn Fn(&str) -> bool) -> Vec<String> {
    let s = s.trim();
    if !s.starts_with('"') {
        let ends = s.char_indices().filter(|(_, c)| c.is_whitespace()).map(|(i, _)| i).chain([s.len()]);
        for e in ends.skip(1) {
            if is_file(&s[..e]) { let mut v = vec![s[..e].to_string()]; v.extend(split_windows(&s[e..], &|_| false)); return v; }
        }
    }
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        match c {
            '"' => { quoted = !quoted; any = true; }
            c if c.is_whitespace() && !quoted => { if any { out.push(std::mem::take(&mut cur)); any = false; } }
            c => { cur.push(c); any = true; }
        }
    }
    if any { out.push(cur); }
    out
}

/// Argument line for cmd.exe. It takes away the outer quotes only, so the command keeps its own.
#[cfg(any(windows, test))]
pub fn cmd_line(switch: &str, cmd: &str) -> String { format!("/S {switch} \"{cmd}\"") }
/// cmd.exe cannot start in \\server\share; pushd gives the share a drive letter for as long as the window is open.
#[cfg(any(windows, test))]
pub fn in_folder(cwd: &str, cmd: &str) -> String { if !is_unc(cwd) { cmd.to_string() } else if cmd.is_empty() { format!("pushd \"{cwd}\"") } else { format!("pushd \"{cwd}\" && {cmd}") } }
#[cfg(any(windows, test))]
pub fn is_unc(p: &str) -> bool { p.starts_with("\\\\") }

pub fn split_command(s: &str) -> Vec<String> {
    if cfg!(windows) { return split_windows(s, &|p| Path::new(p).is_file()); }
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
        let mut c = Command::new(exe);
        // cmd.exe has its own quoting rules, the usual escaping would break commands with quotes
        match rest {
            [sw, cmd] if exe == "cmd" => { c.raw_arg(cmd_line(sw, &in_folder(cwd, cmd))); }
            [sw] if exe == "cmd" && is_unc(cwd) => { c.raw_arg(cmd_line(sw, &in_folder(cwd, ""))); }
            _ => { c.args(rest); }
        }
        if exe != "cmd" || !is_unc(cwd) { c.current_dir(cwd); }
        return c.creation_flags(CREATE_NEW_CONSOLE).spawn().is_ok();
    }
    #[allow(unreachable_code)]
    spawn_detached(&args, Some(cwd)).is_ok()
}

#[cfg(test)]
pub fn run_shell(cmd: &str, _cwd: &str) -> Result<(), String> { launched::add(format!("sh|{cmd}")); Ok(()) }
/// Run a shell command line without a window.
#[cfg(not(test))]
pub fn run_shell(cmd: &str, cwd: &str) -> Result<(), String> {
    #[cfg(windows)]
    let mut c = { use std::os::windows::process::CommandExt; let mut c = Command::new("cmd"); c.raw_arg(cmd_line("/C", cmd)); c };
    #[cfg(not(windows))]
    let mut c = { let mut c = Command::new("sh"); c.args(["-c", cmd]); c };
    c.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)] no_window(&mut c);
    #[cfg(unix)] { use std::os::unix::process::CommandExt; c.process_group(0); }
    spawn_and_forget(c).map_err(|e| e.to_string())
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
    if path.to_lowercase().contains(".pkg.tar") { return "application/x-alpm-package".into(); }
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
        "deb" => "application/vnd.debian.binary-package", "rpm" => "application/x-rpm", "iso" => "application/vnd.efi.iso", "appimage" => "application/vnd.appimage",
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
    #[test]
    fn many_stars_do_not_hang() {
        assert!(!fnmatch(&"a".repeat(200), &format!("{}b", "*a".repeat(40))));
        for (n, p, r) in [("abc", "a*c", true), ("abcbc", "*bc", true), ("", "*", true), ("", "?", false), ("a[b", "a[b", true), ("ab", "a[!b]", false),
            ("a5", "a[0-9]", true), ("abc", "ab", false), ("abab", "*ab?", false), ("x.tar.gz", "*.*.gz", true)] { assert_eq!(fnmatch(n, p), r, "{n} {p}"); }
    }
    #[test]
    fn windows_commands() {
        let none: &dyn Fn(&str) -> bool = &|_| false;
        assert_eq!(split_windows(r#""C:\Program Files\N\n.exe" -x "a b" c"#, none), [r"C:\Program Files\N\n.exe", "-x", "a b", "c"]);
        assert_eq!(split_windows(r"C:\Program Files\N\n.exe -x", &|p| p == r"C:\Program Files\N\n.exe"), [r"C:\Program Files\N\n.exe", "-x"]);
        assert_eq!(split_windows("notepad", none), ["notepad"]);
        assert_eq!((in_folder(r"C:\x", "dir"), in_folder(r"\\nas\a b", "dir"), in_folder(r"\\nas\x", "")), ("dir".into(), r#"pushd "\\nas\a b" && dir"#.into(), r#"pushd "\\nas\x""#.into()));
        assert_eq!(cmd_line("/C", r#""a b.exe" "c d""#), r#"/S /C ""a b.exe" "c d"""#);
    }
    #[test]
    fn mount_escapes() { assert_eq!(unescape_mount(r"/mnt/a\040b\134c\011d"), "/mnt/a b\\c\td"); }
}

/// Set the modification time of a file or folder.
pub fn set_mtime(path: impl AsRef<Path>, t: std::time::SystemTime) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    { use std::os::windows::fs::OpenOptionsExt; o.write(true).custom_flags(0x0200_0000); } // FILE_FLAG_BACKUP_SEMANTICS: folders too
    o.open(path)?.set_times(std::fs::FileTimes::new().set_modified(t))
}
/// Time from seconds since 1970 (negative: before).
pub fn system_time(secs: i64) -> Option<std::time::SystemTime> {
    let d = std::time::Duration::from_secs(secs.unsigned_abs());
    if secs >= 0 { std::time::UNIX_EPOCH.checked_add(d) } else { std::time::UNIX_EPOCH.checked_sub(d) }
}
/// Set the modification time from seconds since 1970 (negative: before).
pub fn set_mtime_secs(path: impl AsRef<Path>, secs: i64) -> std::io::Result<()> {
    set_mtime(path, system_time(secs).ok_or_else(|| std::io::Error::other("time out of range"))?)
}
