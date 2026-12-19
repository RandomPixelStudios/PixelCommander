//! Archives: browse and extract zip / tar(.gz/.bz2/.xz/.zst) natively, 7z / rar / iso / … with the 7z program;
//! pack zip / tar* natively and 7z with the 7z program.
use crate::{config, util, vfs::Entry};
use std::{cell::RefCell, collections::{BTreeMap, HashMap}, fs::File, io::{BufReader, Read, Write}, path::Path, rc::Rc};

pub const ARCHIVE_EXT: &[&str] = &[".zip", ".jar", ".apk", ".war", ".epub", ".odt", ".ods", ".docx", ".xlsx", ".cbz", ".tar", ".tgz", ".tar.gz",
    ".tbz", ".tbz2", ".tar.bz2", ".txz", ".tar.xz", ".tar.zst", ".tzst", ".7z", ".rar", ".cbr", ".iso", ".cab", ".arj", ".lzh", ".deb", ".rpm",
    ".cpio", ".xz", ".gz", ".bz2", ".zst"];
pub const PACK_FORMATS: &[&str] = &["zip", "tar", "tar.gz", "tar.bz2", "tar.xz", "7z"];

pub fn is_archive_name(name: &str) -> bool { let n = name.to_lowercase(); ARCHIVE_EXT.iter().any(|e| n.ends_with(e)) }

pub fn sevenzip() -> Option<String> {
    for c in ["7z", "7zz", "7za", "7zr"] { if let Some(p) = config::which(c) { return Some(p.to_string_lossy().into_owned()); } }
    if cfg!(windows) {
        for p in [r"C:\Program Files\7-Zip\7z.exe", r"C:\Program Files (x86)\7-Zip\7z.exe"] { if Path::new(p).is_file() { return Some(p.into()); } }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Comp { None, Gz, Bz2, Xz, Zst }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend { Zip, Tar(Comp), Single(Comp), SevenZip }

fn magic(path: &str) -> Vec<u8> { let mut b = vec![0u8; 512]; let n = File::open(path).and_then(|mut f| f.read(&mut b)).unwrap_or(0); b.truncate(n); b }

fn comp_of(m: &[u8]) -> Comp {
    if m.starts_with(&[0x1f, 0x8b]) { Comp::Gz } else if m.starts_with(b"BZh") { Comp::Bz2 }
    else if m.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) { Comp::Xz } else if m.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) { Comp::Zst } else { Comp::None }
}

fn reader(path: &str, c: Comp) -> std::io::Result<Box<dyn Read>> {
    let f = BufReader::new(File::open(path)?);
    Ok(match c {
        Comp::None => Box::new(f), Comp::Gz => Box::new(flate2::read::MultiGzDecoder::new(f)),
        Comp::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(f)), Comp::Xz => Box::new(xz2::read::XzDecoder::new_multi_decoder(f)),
        Comp::Zst => Box::new(zstd::stream::read::Decoder::new(f)?),
    })
}

fn looks_like_tar(path: &str, c: Comp) -> bool {
    let Ok(mut r) = reader(path, c) else { return false };
    let mut h = [0u8; 512];
    if r.read_exact(&mut h).is_err() { return false; }
    &h[257..262] == b"ustar" || {
        // old-style tar: verify the header checksum
        let stored = std::str::from_utf8(&h[148..156]).ok().and_then(|s| u32::from_str_radix(s.trim_matches(|c: char| c == '\0' || c == ' '), 8).ok());
        let sum: u32 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u32 }).sum();
        stored == Some(sum) && h[0] != 0
    }
}

pub fn backend(path: &str) -> Option<Backend> {
    let m = magic(path);
    if m.starts_with(b"PK\x03\x04") || m.starts_with(b"PK\x05\x06") { return Some(Backend::Zip); }
    let c = comp_of(&m);
    if looks_like_tar(path, c) { return Some(Backend::Tar(c)); }
    let l = path.to_lowercase();
    if sevenzip().is_some() && !(c != Comp::None && !l.ends_with(".tar.gz")) { return Some(Backend::SevenZip); }
    if c != Comp::None { return Some(Backend::Single(c)); }
    if sevenzip().is_some() { return Some(Backend::SevenZip); }
    None
}

pub struct ArchiveFs { pub archive: String, pub backend: Backend, tree: HashMap<String, BTreeMap<String, Entry>> }

fn clean(name: &str) -> String {
    let mut n = name.replace('\\', "/");
    n = n.trim_start_matches('/').to_string();
    while let Some(r) = n.strip_prefix("./") { n = r.to_string(); }
    n.trim_end_matches('/').to_string()
}

impl ArchiveFs {
    pub fn open(path: &str) -> Result<Self, String> {
        let backend = backend(path).ok_or_else(|| crate::i18n::tr("Archive format not supported (for 7z/rar please install p7zip-full / 7zip)"))?;
        let mut a = ArchiveFs { archive: path.to_string(), backend, tree: HashMap::new() };
        a.tree.insert(String::new(), BTreeMap::new());
        a.load()?;
        Ok(a)
    }
    fn add(&mut self, name: &str, is_dir: bool, size: u64, mtime: Option<i64>, mode: Option<u32>) {
        let name = clean(name);
        if name.is_empty() || name == "." { return; }
        let parts: Vec<&str> = name.split('/').collect();
        for i in 0..parts.len() - 1 {
            let d = parts[..i].join("/"); let sub = parts[..=i].join("/");
            let entry = self.tree.entry(d).or_default();
            entry.entry(parts[i].to_string()).or_insert_with(|| Entry { name: parts[i].into(), is_dir: true, mtime, mode: Some(0o040755), path: sub.clone(), ..Default::default() });
            self.tree.entry(sub).or_default();
        }
        let d = parts[..parts.len() - 1].join("/");
        let last = parts[parts.len() - 1].to_string();
        if is_dir {
            self.tree.entry(name.clone()).or_default();
            if let Some(e) = self.tree.get_mut(&d).and_then(|m| m.get_mut(&last)) { if mtime.is_some() { e.mtime = mtime; } return; }
        }
        let mode = mode.or(Some(if is_dir { 0o040755 } else { 0o100644 }));
        self.tree.entry(d).or_default().insert(last.clone(), Entry { name: last, is_dir, size: if is_dir { 0 } else { size }, mtime, mode, path: name, ..Default::default() });
    }
    fn load(&mut self) -> Result<(), String> {
        let path = self.archive.clone();
        match self.backend {
            Backend::Zip => {
                let mut z = zip::ZipArchive::new(File::open(&path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                for i in 0..z.len() {
                    let f = z.by_index_raw(i).map_err(|e| e.to_string())?;
                    let mt = f.last_modified().and_then(|d| chrono::NaiveDate::from_ymd_opt(d.year() as i32, d.month() as u32, d.day() as u32)
                        .and_then(|day| day.and_hms_opt(d.hour() as u32, d.minute() as u32, d.second() as u32)))
                        .and_then(|n| n.and_local_timezone(chrono::Local).single()).map(|t| t.timestamp());
                    let (name, is_dir, size, mode) = (f.name().to_string(), f.is_dir(), f.size(), f.unix_mode());
                    drop(f);
                    self.add(&name, is_dir, size, mt, mode);
                }
            }
            Backend::Tar(c) => {
                let mut t = tar::Archive::new(reader(&path, c).map_err(|e| e.to_string())?);
                for e in t.entries().map_err(|e| e.to_string())? {
                    let e = e.map_err(|e| e.to_string())?;
                    let h = e.header();
                    let name = e.path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    let is_dir = h.entry_type().is_dir();
                    let mode = h.mode().ok().map(|m| m | if is_dir { 0o040000 } else { 0o100000 });
                    let (size, mt) = (h.size().unwrap_or(0), h.mtime().ok().map(|m| m as i64));
                    self.add(&name, is_dir, size, mt, mode);
                }
            }
            Backend::Single(_) => {
                let n = util::basename(&path);
                let inner = n.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(n);
                let m = std::fs::metadata(&path).ok();
                self.add(&inner, false, m.as_ref().map_or(0, |m| m.len()), None, None);
            }
            Backend::SevenZip => {
                let exe = sevenzip().ok_or("7z not installed")?;
                let out = util::run_capture(&[&exe, "l", "-slt", "-ba", "--", &path], None)?;
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                if !out.status.success() && text.trim().is_empty() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
                let mut rec: HashMap<String, String> = HashMap::new();
                for line in text.lines().chain(std::iter::once("")) {
                    if line.trim().is_empty() {
                        if let Some(p) = rec.get("Path").cloned() {
                            let is_dir = rec.get("Folder").map(|s| s == "+").unwrap_or(false) || rec.get("Attributes").is_some_and(|a| a.starts_with('D'));
                            let mt = rec.get("Modified").and_then(|m| chrono::NaiveDateTime::parse_from_str(m.get(..19)?, "%Y-%m-%d %H:%M:%S").ok())
                                .and_then(|n| n.and_local_timezone(chrono::Local).single()).map(|t| t.timestamp());
                            let size = rec.get("Size").and_then(|s| s.parse().ok()).unwrap_or(0);
                            self.add(&p, is_dir, size, mt, None);
                        }
                        rec.clear(); continue;
                    }
                    if let Some((k, v)) = line.split_once(" = ") { rec.insert(k.trim().to_string(), v.to_string()); }
                }
            }
        }
        Ok(())
    }
    pub fn list(&self, inner: &str, show_hidden: bool) -> Result<Vec<Entry>, String> {
        let inner = inner.trim_matches('/');
        let d = self.tree.get(inner).ok_or_else(|| format!("{inner}: not found"))?;
        Ok(d.values().filter(|e| show_hidden || !e.name.starts_with('.')).cloned().collect())
    }
    pub fn exists_dir(&self, inner: &str) -> bool { self.tree.contains_key(inner.trim_matches('/')) }
    pub fn display(&self, inner: &str) -> String { if inner.is_empty() { self.archive.clone() } else { format!("{}{}{}", self.archive, '/', inner) } }
    pub fn entry(&self, inner: &str) -> Option<&Entry> {
        let (d, n) = inner.rsplit_once('/').unwrap_or(("", inner));
        self.tree.get(d).and_then(|m| m.get(n))
    }
    /// All inner paths below `inner` (recursive), including `inner` itself.
    pub fn members_under(&self, inner: &str) -> Vec<String> {
        let inner = inner.trim_matches('/').to_string();
        let mut res = vec![inner.clone()];
        let mut stack = vec![inner];
        while let Some(d) = stack.pop() {
            if let Some(m) = self.tree.get(&d) { for e in m.values() { res.push(e.path.clone()); if e.is_dir { stack.push(e.path.clone()); } } }
        }
        res
    }
    pub fn total_size(&self, paths: &[String]) -> u64 {
        paths.iter().flat_map(|p| self.members_under(p)).filter_map(|m| self.entry(&m).filter(|e| !e.is_dir).map(|e| e.size)).sum()
    }

    /// Extract `paths` (inner) into `dest`, stripping `base`. `progress(name, bytes)`; return Err("Cancelled") from it to stop.
    pub fn extract(&self, paths: &[String], base: &str, dest: &str, progress: &mut dyn FnMut(Option<&str>, u64) -> Result<(), String>) -> Result<(), String> {
        let base = base.trim_matches('/').to_string();
        let wanted: std::collections::HashSet<String> = paths.iter().flat_map(|p| self.members_under(p)).collect();
        let dest_n = util::normpath(dest);
        let target = |name: &str| -> Result<String, String> {
            let mut r = clean(name);
            if !base.is_empty() { r = r.get(base.len() + 1..).unwrap_or("").to_string(); }
            let out = util::normpath(&util::join(dest, &r));
            if !(out == dest_n || out.starts_with(&format!("{}{}", dest_n, util::sep()))) { return Err(format!("Unsafe path in archive: {name}")); }
            if through_symlink(&dest_n, &out) { return Err(format!("Unsafe path in archive (symbolic link): {name}")); }
            Ok(out)
        };
        let copy = |src: &mut dyn Read, out: &str, progress: &mut dyn FnMut(Option<&str>, u64) -> Result<(), String>| -> Result<(), String> {
            if let Some(p) = Path::new(out).parent() { std::fs::create_dir_all(p).map_err(|e| e.to_string())?; }
            let mut f = File::create(out).map_err(|e| format!("{out}: {e}"))?;
            let mut buf = vec![0u8; 1 << 20];
            loop { let n = src.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { break; } f.write_all(&buf[..n]).map_err(|e| e.to_string())?; progress(None, n as u64)?; }
            Ok(())
        };
        match self.backend {
            Backend::Zip => {
                let mut z = zip::ZipArchive::new(File::open(&self.archive).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                for i in 0..z.len() {
                    let mut f = z.by_index(i).map_err(|e| e.to_string())?;
                    let name = clean(f.name());
                    if !wanted.contains(&name) { continue; }
                    let out = target(f.name())?;
                    if f.is_dir() { std::fs::create_dir_all(&out).map_err(|e| e.to_string())?; continue; }
                    progress(Some(&name), 0)?;
                    copy(&mut f, &out, progress)?;
                    #[cfg(unix)] if let Some(m) = f.unix_mode() { use std::os::unix::fs::PermissionsExt; if m & 0o777 != 0 { let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(m & 0o777)); } }
                }
            }
            Backend::Tar(c) => {
                let mut t = tar::Archive::new(reader(&self.archive, c).map_err(|e| e.to_string())?);
                for e in t.entries().map_err(|e| e.to_string())? {
                    let mut e = e.map_err(|e| e.to_string())?;
                    let raw = e.path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    let name = clean(&raw);
                    if !wanted.contains(&name) { continue; }
                    let out = target(&raw)?;
                    let et = e.header().entry_type();
                    if et.is_dir() { std::fs::create_dir_all(&out).map_err(|e| e.to_string())?; continue; }
                    if let Some(p) = Path::new(&out).parent() { std::fs::create_dir_all(p).map_err(|e| e.to_string())?; }
                    if et.is_symlink() {
                        #[cfg(unix)] if let Ok(Some(l)) = e.link_name() {
                            // only links that stay inside the extraction folder
                            let ls = l.to_string_lossy();
                            let resolved = util::normpath(&util::join(&util::parent_dir(&out), &ls));
                            if l.is_absolute() || !(resolved == dest_n || resolved.starts_with(&format!("{}{}", dest_n, util::sep()))) { return Err(format!("Unsafe symbolic link in archive: {name} → {ls}")); }
                            if std::fs::symlink_metadata(&out).is_ok_and(|m| !m.is_dir()) { let _ = std::fs::remove_file(&out); }
                            let _ = std::os::unix::fs::symlink(l, &out);
                        }
                        continue;
                    }
                    if !et.is_file() { continue; }
                    progress(Some(&name), 0)?;
                    let mode = e.header().mode().ok(); let mt = e.header().mtime().ok();
                    copy(&mut e, &out, progress)?;
                    #[cfg(unix)] if let Some(m) = mode { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(m & 0o777)); }
                    if let Some(m) = mt { let _ = crate::util::set_mtime_secs(&out, m as i64); }
                }
            }
            Backend::Single(c) => {
                let inner = self.tree[""].keys().next().cloned().unwrap_or_default();
                if wanted.contains(&inner) {
                    let out = target(&inner)?;
                    progress(Some(&inner), 0)?;
                    let mut r = reader(&self.archive, c).map_err(|e| e.to_string())?;
                    copy(&mut r, &out, progress)?;
                }
            }
            Backend::SevenZip => {
                let exe = sevenzip().ok_or("7z not installed")?;
                let tmp = tempdir_in(if is_writable(dest) { Some(dest) } else { None })?;
                progress(Some(&util::basename(&self.archive)), 0)?;
                let o = format!("-o{tmp}");
                let mut args: Vec<&str> = vec![&exe, "x", "-y", &o, "--", &self.archive];
                for p in paths { args.push(p); }
                let r = util::run_capture(&args, None);
                let res = (|| -> Result<(), String> {
                    let r = r?;
                    if !r.status.success() { let e = String::from_utf8_lossy(&r.stderr).trim().to_string(); return Err(if e.is_empty() { String::from_utf8_lossy(&r.stdout).chars().rev().take(400).collect::<String>().chars().rev().collect() } else { e }); }
                    let src_base = if base.is_empty() { tmp.clone() } else { util::join(&tmp, &base) };
                    for p in paths {
                        let s = util::join(&tmp, p);
                        let rel = Path::new(&s).strip_prefix(&src_base).map(|r| r.to_string_lossy().into_owned()).unwrap_or_else(|_| util::basename(p));
                        let d = util::join(dest, &rel);
                        move_merge(&s, &d)?;
                    }
                    Ok(())
                })();
                let _ = std::fs::remove_dir_all(&tmp);
                res?;
            }
        }
        Ok(())
    }

    /// Extract one member to a temporary folder; returns its path there.
    pub fn extract_temp(&self, inner: &str) -> Result<String, String> {
        let d = tempdir_in(None)?;
        let parent = inner.rsplit_once('/').map(|x| x.0).unwrap_or("");
        self.extract(&[inner.to_string()], parent, &d, &mut |_, _| Ok(()))?;
        Ok(util::join(&d, inner.rsplit('/').next().unwrap_or(inner)))
    }
}

/// True if any existing part of `out` below `root` (including `out` itself) is a symbolic link.
/// Writing there would follow the link and could leave the extraction folder.
fn through_symlink(root: &str, out: &str) -> bool {
    let Ok(rel) = Path::new(out).strip_prefix(root) else { return true };
    let mut p = std::path::PathBuf::from(root);
    for c in rel.components() {
        p.push(c);
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

fn is_writable(dir: &str) -> bool { let t = util::join(dir, ".pc-write-test"); let ok = File::create(&t).is_ok(); let _ = std::fs::remove_file(&t); ok }

pub fn tempdir_in(dir: Option<&str>) -> Result<String, String> {
    let base = dir.map(|d| d.to_string()).unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned());
    for i in 0..1000 {
        let p = util::join(&base, &format!("pixelcommander-{}-{}", std::process::id(), chrono::Local::now().timestamp_micros() + i));
        if std::fs::create_dir(&p).is_ok() { return Ok(p); }
    }
    Err("cannot create temporary folder".into())
}

/// Move s to d; folders are merged into existing folders.
pub fn move_merge(s: &str, d: &str) -> Result<(), String> {
    let sp = Path::new(s);
    let real_dir = |p: &Path| std::fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false);
    if real_dir(sp) && real_dir(Path::new(d)) {
        for e in std::fs::read_dir(sp).map_err(|e| e.to_string())?.flatten() {
            move_merge(&e.path().to_string_lossy(), &util::join(d, &e.file_name().to_string_lossy()))?;
        }
        let _ = std::fs::remove_dir(sp);
        return Ok(());
    }
    if let Ok(m) = std::fs::symlink_metadata(d) { if m.is_dir() { std::fs::remove_dir_all(d).map_err(|e| e.to_string())?; } else { std::fs::remove_file(d).map_err(|e| e.to_string())?; } }
    if let Some(p) = Path::new(d).parent() { std::fs::create_dir_all(p).map_err(|e| e.to_string())?; }
    if std::fs::rename(s, d).is_err() { crate::fileops::copy_tree_simple(s, d)?; let _ = if real_dir(sp) { std::fs::remove_dir_all(s) } else { std::fs::remove_file(s) }; }
    Ok(())
}

thread_local! { static CACHE: RefCell<Vec<(String, Option<std::time::SystemTime>, Rc<ArchiveFs>)>> = const { RefCell::new(Vec::new()) }; }

/// Cached archive for a path (re-read when the file changed).
pub fn get(path: &str) -> Result<Rc<ArchiveFs>, String> {
    let mt = std::fs::metadata(path).map_err(|e| e.to_string())?.modified().ok();
    if let Some(a) = CACHE.with(|c| c.borrow().iter().find(|x| x.0 == path && x.1 == mt).map(|x| x.2.clone())) { return Ok(a); }
    let a = Rc::new(ArchiveFs::open(path)?);
    CACHE.with(|c| { let mut c = c.borrow_mut(); c.retain(|x| x.0 != path); c.push((path.to_string(), mt, a.clone())); if c.len() > 8 { c.remove(0); } });
    Ok(a)
}

/// Strip a known archive extension ("a.tar.gz" → "a").
pub fn strip_archive_ext(name: &str) -> String {
    let l = name.to_lowercase();
    let mut exts: Vec<&&str> = ARCHIVE_EXT.iter().collect();
    exts.sort_by_key(|e| std::cmp::Reverse(e.len()));
    for e in exts { if l.ends_with(*e) { return name[..name.len() - e.len()].to_string(); } }
    name.to_string()
}

/// Test an archive: Ok(message).
pub fn test(path: &str) -> String {
    let name = util::basename(path);
    match backend(path) {
        Some(Backend::Zip) => {
            let r = (|| -> Result<Option<String>, String> {
                let mut z = zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                for i in 0..z.len() {
                    let mut f = z.by_index(i).map_err(|e| e.to_string())?;
                    let n = f.name().to_string();
                    if std::io::copy(&mut f, &mut std::io::sink()).is_err() { return Ok(Some(n)); }
                }
                Ok(None)
            })();
            match r { Ok(None) => format!("{name}: OK"), Ok(Some(b)) => format!("{name}: ERROR in {b}"), Err(e) => format!("{name}: ERROR {e}") }
        }
        Some(Backend::Tar(c)) => {
            let r = (|| -> Result<(), String> {
                let mut t = tar::Archive::new(reader(path, c).map_err(|e| e.to_string())?);
                for e in t.entries().map_err(|e| e.to_string())? { let mut e = e.map_err(|e| e.to_string())?; std::io::copy(&mut e, &mut std::io::sink()).map_err(|e| e.to_string())?; }
                Ok(())
            })();
            match r { Ok(()) => format!("{name}: OK"), Err(e) => format!("{name}: ERROR {e}") }
        }
        Some(Backend::SevenZip) => match sevenzip().map(|exe| util::run_capture(&[&exe, "t", path], None)) {
            Some(Ok(o)) if o.status.success() => format!("{name}: OK"), _ => format!("{name}: FAILED"),
        },
        _ => format!("{name}: cannot be tested"),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> String { let d = tempdir_in(None).unwrap(); util::join(&d, tag) }

    fn tar_with(path: &str, build: impl FnOnce(&mut tar::Builder<File>)) {
        let mut b = tar::Builder::new(File::create(path).unwrap());
        build(&mut b);
        b.finish().unwrap();
    }

    fn file_entry(b: &mut tar::Builder<File>, name: &str, data: &[u8]) {
        let mut h = tar::Header::new_gnu(); h.set_size(data.len() as u64); h.set_mode(0o644); h.set_entry_type(tar::EntryType::Regular);
        b.append_data(&mut h, name, data).unwrap();
    }

    fn extract_all(arc: &str, dest: &str) -> Result<(), String> {
        let a = ArchiveFs::open(arc)?;
        let all: Vec<String> = a.tree.get("").map(|m| m.keys().cloned().collect()).unwrap_or_default();
        std::fs::create_dir_all(dest).unwrap();
        a.extract(&all, "", dest, &mut |_, _| Ok(()))
    }

    #[test]
    fn plain_tar_extracts() {
        let root = scratch("plain"); std::fs::create_dir_all(&root).unwrap();
        let arc = util::join(&root, "a.tar");
        tar_with(&arc, |b| { file_entry(b, "dir/hello.txt", b"hi"); });
        let dest = util::join(&root, "out");
        extract_all(&arc, &dest).unwrap();
        assert_eq!(std::fs::read(util::join(&dest, "dir/hello.txt")).unwrap(), b"hi");
    }

    #[test]
    fn tar_symlink_cannot_redirect_writes() {
        let root = scratch("link"); std::fs::create_dir_all(&root).unwrap();
        let outside = util::join(&root, "outside"); std::fs::create_dir_all(&outside).unwrap();
        let arc = util::join(&root, "evil.tar");
        tar_with(&arc, |b| {
            let mut h = tar::Header::new_gnu(); h.set_entry_type(tar::EntryType::Symlink); h.set_size(0); h.set_mode(0o777);
            b.append_link(&mut h, "x", &outside).unwrap();
            file_entry(b, "x/pwned.txt", b"evil");
        });
        let dest = util::join(&root, "out");
        let r = extract_all(&arc, &dest);
        assert!(r.is_err(), "extraction through a symlink must fail");
        assert!(!Path::new(&util::join(&outside, "pwned.txt")).exists());
    }

    #[test]
    fn tar_dotdot_is_rejected() {
        let root = scratch("dotdot"); std::fs::create_dir_all(&root).unwrap();
        let arc = util::join(&root, "evil.tar");
        // tar::Builder refuses "..", so write the header name by hand
        tar_with(&arc, |b| {
            let mut h = tar::Header::new_old(); h.set_size(4); h.set_mode(0o644); h.set_entry_type(tar::EntryType::Regular);
            h.as_old_mut().name[..13].copy_from_slice(b"../escape.txt"); h.set_cksum();
            b.append(&h, &b"evil"[..]).unwrap();
        });
        let dest = util::join(&root, "out");
        let _ = extract_all(&arc, &dest);
        assert!(!Path::new(&util::join(&root, "escape.txt")).exists());
    }

    #[test]
    fn move_merge_does_not_follow_source_symlinks() {
        let root = scratch("merge"); std::fs::create_dir_all(&root).unwrap();
        let victim = util::join(&root, "victim"); std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(util::join(&victim, "keep.txt"), b"k").unwrap();
        let src = util::join(&root, "src"); std::fs::create_dir_all(&src).unwrap();
        std::os::unix::fs::symlink(&victim, util::join(&src, "x")).unwrap();
        let dst = util::join(&root, "dst"); std::fs::create_dir_all(util::join(&dst, "x")).unwrap();
        move_merge(&util::join(&src, "x"), &util::join(&dst, "x")).unwrap();
        assert!(Path::new(&util::join(&victim, "keep.txt")).exists(), "files behind a symlink must not be moved");
    }
}
