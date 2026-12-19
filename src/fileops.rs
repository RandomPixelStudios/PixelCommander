//! File operations on a worker thread. The UI polls `Job::state()` and answers questions (overwrite, error)
//! through `Job::answer()`; the worker blocks until the answer arrives.
use crate::{archive, remote::RemoteSpec, util::{self, Mask}};
use pixelui::Waker;
use std::{fs, io::{Read, Write}, path::Path, sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex}, time::Instant};

const CHUNK: usize = 1 << 20;

#[derive(Clone, Debug)]
pub enum Op {
    Copy { sources: Vec<String>, dest: String, new_name: Option<String>, mask: Option<String>, mv: bool },
    Delete { sources: Vec<String>, trash: bool },
    FtpDownload { spec: RemoteSpec, items: Vec<(String, bool)>, dest: String, new_name: Option<String> },
    FtpUpload { spec: RemoteSpec, sources: Vec<String>, dest_inner: String },
    FtpDelete { spec: RemoteSpec, items: Vec<(String, bool)> },
    Extract { archive: String, inner: Vec<String>, base: String, dest: String },
    Unpack { archives: Vec<String>, dest: String, separate: bool, mask: Option<String> },
    Pack { sources: Vec<String>, base: String, archive: String, fmt: String, mv: bool, level: u32, password: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask { Overwrite { src: String, dst: String }, Error { text: String } }

#[derive(Clone, Debug, PartialEq)]
pub enum Answer { Overwrite, All, Skip, SkipAll, OlderAll, RenameAll, NewName(String), Retry, Cancel }

#[derive(Clone, Debug, Default)]
pub struct State { pub line: String, pub name: String, pub fpct: u32, pub tpct: u32, pub ask: Option<Ask>, pub done: Option<(bool, String)> }

pub struct Job { pub title: String, state: Arc<Mutex<State>>, cancel: Arc<AtomicBool>, paused: Arc<AtomicBool>, tx: mpsc::Sender<Answer> }

impl Job {
    pub fn start(title: &str, op: Op, waker: Waker) -> Job {
        let state = Arc::new(Mutex::new(State::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let mut w = Worker { state: state.clone(), cancel: cancel.clone(), paused: paused.clone(), rx, waker, policy: None, skip_errors: false,
            total: 0, done_bytes: 0, errors: Vec::new(), last_emit: Instant::now() };
        std::thread::spawn(move || {
            let r = w.run(op);
            let res = match r {
                Ok(()) if w.errors.is_empty() => (true, String::new()),
                Ok(()) => (false, format!("{} error(s):\n{}", w.errors.len(), w.errors.iter().take(30).cloned().collect::<Vec<_>>().join("\n"))),
                Err(e) if e == "Cancelled" => (false, "Cancelled".into()),
                Err(e) => (false, format!("Error: {e}")),
            };
            w.state.lock().unwrap_or_else(|e| e.into_inner()).done = Some(res);
            w.waker.wake();
        });
        Job { title: title.to_string(), state, cancel, paused, tx }
    }
    pub fn state(&self) -> State { self.state.lock().unwrap_or_else(|e| e.into_inner()).clone() }
    pub fn answer(&self, a: Answer) { self.state.lock().unwrap_or_else(|e| e.into_inner()).ask = None; let _ = self.tx.send(a); }
    pub fn cancel(&self) { self.cancel.store(true, Ordering::SeqCst); self.paused.store(false, Ordering::SeqCst); let _ = self.tx.send(Answer::Cancel); }
    pub fn toggle_pause(&self) { let p = !self.paused.load(Ordering::SeqCst); self.paused.store(p, Ordering::SeqCst); }
    pub fn is_paused(&self) -> bool { self.paused.load(Ordering::SeqCst) }
}

struct Worker {
    state: Arc<Mutex<State>>, cancel: Arc<AtomicBool>, paused: Arc<AtomicBool>, rx: mpsc::Receiver<Answer>, waker: Waker,
    policy: Option<Answer>, skip_errors: bool, total: u64, done_bytes: u64, errors: Vec<String>, last_emit: Instant,
}

type R<T = ()> = Result<T, String>;

fn lexists(p: &str) -> bool { fs::symlink_metadata(p).is_ok() }
fn is_real_dir(p: &str) -> bool { fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false) }
fn is_link(p: &str) -> bool { fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false) }
fn mtime(p: &str) -> Option<std::time::SystemTime> { fs::metadata(p).and_then(|m| m.modified()).ok() }
fn remove_any(p: &str) -> std::io::Result<()> { if is_real_dir(p) { fs::remove_dir_all(p) } else { fs::remove_file(p) } }

/// Walk a directory tree: (path, is_dir_not_link, is_link), parents first, sorted.
fn walk(root: &str, out: &mut Vec<(String, bool, bool)>) {
    let Ok(rd) = fs::read_dir(root) else { return };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path().to_string_lossy().into_owned()).collect();
    v.sort();
    for p in v {
        let l = is_link(&p); let d = !l && is_real_dir(&p);
        out.push((p.clone(), d, l));
        if d { walk(&p, out); }
    }
}

fn copy_stat(src: &str, dst: &str) {
    if let Ok(m) = fs::metadata(src) {
        if let Ok(t) = m.modified() { let _ = crate::util::set_mtime(dst, t); }
        let _ = fs::set_permissions(dst, m.permissions());
    }
}

/// Plain recursive copy without progress (used for moves across devices of extracted temp files).
pub fn copy_tree_simple(s: &str, d: &str) -> R {
    if is_real_dir(s) {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
        for e in fs::read_dir(s).map_err(|e| e.to_string())?.flatten() {
            copy_tree_simple(&e.path().to_string_lossy(), &util::join(d, &e.file_name().to_string_lossy()))?;
        }
        Ok(())
    } else if is_link(s) {
        // recreate the link itself instead of copying whatever it points to
        #[cfg(unix)] { let t = fs::read_link(s).map_err(|e| e.to_string())?; std::os::unix::fs::symlink(t, d).map_err(|e| e.to_string()) }
        #[cfg(not(unix))] { fs::copy(s, d).map(|_| ()).map_err(|e| e.to_string()) }
    } else { fs::copy(s, d).map(|_| ()).map_err(|e| e.to_string()) }
}

impl Worker {
    fn check(&self) -> R {
        while self.paused.load(Ordering::SeqCst) && !self.cancel.load(Ordering::SeqCst) { std::thread::sleep(std::time::Duration::from_millis(50)); }
        if self.cancel.load(Ordering::SeqCst) { Err("Cancelled".into()) } else { Ok(()) }
    }
    fn emit(&mut self, line: &str, name: &str, fpct: u32, force: bool) {
        if force || self.last_emit.elapsed().as_millis() > 50 {
            self.last_emit = Instant::now();
            let tp = if self.total > 0 { (self.done_bytes * 100 / self.total).min(100) as u32 } else { 0 };
            { let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner()); s.line = line.into(); s.name = name.into(); s.fpct = fpct; s.tpct = tp; }
            self.waker.wake();
        }
    }
    fn request(&mut self, a: Ask) -> Answer {
        while self.rx.try_recv().is_ok() {}
        self.state.lock().unwrap_or_else(|e| e.into_inner()).ask = Some(a);
        self.waker.wake();
        let r = loop {
            match self.rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(a) => break a,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Answer::Cancel,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => if self.cancel.load(Ordering::SeqCst) { break Answer::Cancel },
            }
        };
        self.state.lock().unwrap_or_else(|e| e.into_inner()).ask = None;
        r
    }
    /// Ok(true) = retry, Ok(false) = skip.
    fn handle_error(&mut self, what: &str, err: &str) -> R<bool> {
        if err == "Cancelled" { return Err(err.into()); }
        if self.skip_errors { self.errors.push(format!("{what}: {err}")); return Ok(false); }
        match self.request(Ask::Error { text: format!("{what}\n\n{err}") }) {
            Answer::Retry => Ok(true),
            Answer::SkipAll => { self.skip_errors = true; self.errors.push(format!("{what}: {err}")); Ok(false) }
            Answer::Skip => { self.errors.push(format!("{what}: {err}")); Ok(false) }
            _ => Err("Cancelled".into()),
        }
    }
    /// Target path to write, or None to skip.
    fn resolve_conflict(&mut self, src: &str, dst: &str, src_newer: Option<bool>) -> R<Option<String>> {
        let ans = match &self.policy { Some(p) => p.clone(), None => self.request(Ask::Overwrite { src: src.into(), dst: dst.into() }) };
        Ok(match ans {
            Answer::Cancel | Answer::Retry => return Err("Cancelled".into()),
            Answer::Overwrite => Some(dst.into()),
            Answer::All => { self.policy = Some(Answer::All); Some(dst.into()) }
            Answer::Skip => None,
            Answer::SkipAll => { self.policy = Some(Answer::SkipAll); None }
            Answer::OlderAll => {
                self.policy = Some(Answer::OlderAll);
                let newer = src_newer.unwrap_or_else(|| match (mtime(src), mtime(dst)) { (Some(a), Some(b)) => a > b, _ => true });
                newer.then(|| dst.to_string())
            }
            Answer::RenameAll => { self.policy = Some(Answer::RenameAll); Some(util::unique_name(dst)) }
            Answer::NewName(n) => Some(util::join(&util::parent_dir(dst), &n)),
        })
    }
    fn run(&mut self, op: Op) -> R {
        match op {
            Op::Copy { sources, dest, new_name, mask, mv } => self.copy(sources, &dest, new_name, mask, mv),
            Op::Delete { sources, trash } => self.delete(&sources, trash),
            Op::FtpDownload { spec, items, dest, new_name } => self.ftp_download(&spec, &items, &dest, new_name),
            Op::FtpUpload { spec, sources, dest_inner } => self.ftp_upload(&spec, &sources, &dest_inner),
            Op::FtpDelete { spec, items } => self.ftp_delete(&spec, &items),
            Op::Extract { archive, inner, base, dest } => self.extract(&archive, &inner, &base, &dest),
            Op::Unpack { archives, dest, separate, mask } => self.unpack(&archives, &dest, separate, mask),
            Op::Pack { sources, base, archive, fmt, mv, level, password } => self.pack(&sources, &base, &archive, &fmt, mv, level, password),
        }
    }

    // ------------------------------------------------------------ copy / move
    fn plan(&mut self, sources: &[String], dest: &str, new_name: &Option<String>, mask: &Option<Mask>) -> R<Vec<(String, String, u8)>> {
        // kind: 0 dir, 1 file, 2 link
        let mut items = Vec::new();
        for src in sources {
            self.check()?;
            let src = util::strip_sep(src);
            let name = new_name.clone().unwrap_or_else(|| util::basename(&src));
            let dst = util::join(dest, &name);
            if is_real_dir(&src) {
                let rs = fs::canonicalize(&src).map(|p| p.to_string_lossy().into_owned()).unwrap_or(src.clone());
                let rd = fs::canonicalize(dest).map(|p| util::join(&p.to_string_lossy(), &name)).unwrap_or(dst.clone());
                if rd == rs || rd.starts_with(&format!("{rs}{}", util::sep())) { return Err(format!("A folder cannot be copied into itself:\n{src}")); }
                items.push((src.clone(), dst.clone(), 0));
                let mut sub = Vec::new(); walk(&src, &mut sub);
                for (p, d, l) in sub {
                    let rel = Path::new(&p).strip_prefix(&src).unwrap().to_string_lossy().into_owned();
                    let t = util::join(&dst, &rel);
                    if l { items.push((p, t, 2)); } else if d { items.push((p, t, 0)); } else {
                        if let Some(m) = mask && !m.matches(&util::basename(&p), false) { continue; }
                        self.total += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        items.push((p, t, 1));
                    }
                }
            } else if is_link(&src) { items.push((src, dst, 2)); } else {
                if let Some(m) = mask && !m.matches(&util::basename(&src), false) { continue; }
                self.total += fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
                items.push((src, dst, 1));
            }
        }
        Ok(items)
    }
    fn copy_file(&mut self, src: &str, dst: &str, line: &str) -> R<bool> {
        let mut dst = dst.to_string();
        if lexists(&dst) {
            if let (Ok(a), Ok(b)) = (fs::canonicalize(src), fs::canonicalize(&dst)) && a == b { return Err(format!("Source and target are identical: {src}")); }
            match self.resolve_conflict(src, &dst, None)? { Some(d) => dst = d, None => { self.done_bytes += fs::metadata(src).map(|m| m.len()).unwrap_or(0); return Ok(false); } }
        }
        let size = fs::metadata(src).map_err(|e| e.to_string())?.len();
        let mut fi = fs::File::open(src).map_err(|e| e.to_string())?;
        if is_real_dir(&dst) { return Err(format!("Target exists as a directory: {dst}")); }
        // write to a temp file next to the target; the existing target is only replaced on success
        let tmp = format!("{dst}.pc-part");
        let mut fo = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; CHUNK];
        let mut copied = 0u64;
        let name = util::basename(src);
        let r: R = (|| loop {
            self.check()?;
            let n = fi.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 { return Ok(()); }
            fo.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            copied += n as u64; self.done_bytes += n as u64;
            self.emit(line, &name, if size > 0 { (copied * 100 / size) as u32 } else { 100 }, false);
        })();
        drop(fo);
        if r.is_err() { let _ = fs::remove_file(&tmp); }
        r?;
        copy_stat(src, &tmp);
        if let Err(e) = fs::rename(&tmp, &dst) { let _ = fs::remove_file(&tmp); return Err(e.to_string()); }
        Ok(true)
    }
    fn copy_link(&mut self, src: &str, dst: &str) -> R<bool> {
        let target = fs::read_link(src).map_err(|e| e.to_string())?;
        let mut dst = dst.to_string();
        if lexists(&dst) {
            match self.resolve_conflict(src, &dst, None)? { Some(d) => dst = d, None => return Ok(false) }
            if lexists(&dst) { remove_any(&dst).map_err(|e| e.to_string())?; }
        }
        #[cfg(unix)] { std::os::unix::fs::symlink(target, &dst).map(|_| true).map_err(|e| e.to_string()) }
        #[cfg(windows)] { if Path::new(src).is_dir() { std::os::windows::fs::symlink_dir(target, &dst) } else { std::os::windows::fs::symlink_file(target, &dst) }.map(|_| true).map_err(|e| e.to_string()) }
    }
    fn copy(&mut self, mut sources: Vec<String>, dest: &str, new_name: Option<String>, mask: Option<String>, mv: bool) -> R {
        let mask = mask.filter(|m| !matches!(m.trim(), "*" | "*.*" | "")).map(|m| Mask::new(&m));
        let verb = if mv { "Moving" } else { "Copying" };
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        if mv && mask.is_none() {
            let mut rest = Vec::new();
            for src in sources {
                self.check()?;
                let mut dst = util::join(dest, &new_name.clone().unwrap_or_else(|| util::basename(&src)));
                if util::same_file(&src, &dst) {
                    // moving onto itself: only a pure case change is meaningful, never delete anything
                    if src != dst && fs::rename(&src, &dst).is_ok() { self.emit(&format!("{verb} {src}"), &util::basename(&src), 100, true); }
                    continue;
                }
                if lexists(&dst) {
                    if is_real_dir(&dst) && is_real_dir(&src) { rest.push(src); continue; }
                    match self.resolve_conflict(&src, &dst, None)? { Some(d) => dst = d, None => continue }
                    if lexists(&dst) && remove_any(&dst).is_err() { rest.push(src); continue; }
                }
                if fs::rename(&src, &dst).is_ok() { self.emit(&format!("{verb} {src}"), &util::basename(&src), 100, true); } else { rest.push(src); }
            }
            sources = rest;
            if sources.is_empty() { return Ok(()); }
        }
        let items = self.plan(&sources, dest, &new_name, &mask)?;
        let mut dirs_made = Vec::new();
        let mut done = vec![false; items.len()];
        for (i, (src, dst, kind)) in items.iter().enumerate() {
            if mv && util::same_file(src, dst) { continue; }
            self.check()?;
            let line = format!("{verb} {src}\n→ {dst}");
            loop {
                let r: R = (|| {
                    match kind {
                        0 => { done[i] = true; if !Path::new(dst).is_dir() { if lexists(dst) { return Err(format!("Target exists as a file: {dst}")); } fs::create_dir_all(dst).map_err(|e| e.to_string())?; } dirs_made.push((src.clone(), dst.clone())); }
                        2 => { done[i] = self.copy_link(src, dst)?; }
                        _ => { self.emit(&line, &util::basename(src), 0, true); done[i] = self.copy_file(src, dst, &line)?; }
                    }
                    Ok(())
                })();
                match r { Ok(()) => break, Err(e) => if !self.handle_error(&format!("{src} → {dst}"), &e)? { break } }
            }
        }
        for (s, d) in dirs_made.iter().rev() { copy_stat(s, d); }
        if mv {
            // only remove sources that were actually transferred (skipped/failed items stay put);
            // remove_dir fails for directories that still contain skipped entries, which is intended
            for (i, (src, dst, kind)) in items.iter().enumerate().rev() {
                if !done[i] || !lexists(dst) || util::same_file(src, dst) { continue; }
                let _ = if *kind == 0 { fs::remove_dir(src) } else { fs::remove_file(src) };
            }
        }
        self.emit("Done", "", 100, true);
        Ok(())
    }

    // ------------------------------------------------------------ delete
    fn delete(&mut self, sources: &[String], trash: bool) -> R {
        if trash {
            self.total = sources.len() as u64;
            for (i, src) in sources.iter().enumerate() {
                self.check()?;
                self.done_bytes = i as u64;
                self.emit(&format!("To trash: {src}"), &util::basename(src), 0, true);
                loop { match util::move_to_trash(src) { Ok(()) => break, Err(e) => if !self.handle_error(&format!("Trash: {src}"), &e)? { break } } }
            }
            return Ok(());
        }
        let mut items = Vec::new();
        for src in sources {
            if is_real_dir(src) {
                let mut sub = Vec::new(); walk(src, &mut sub);
                for (p, d, _) in sub.into_iter().rev() { items.push((p, d)); }
                items.push((src.clone(), true));
            } else { items.push((src.clone(), false)); }
        }
        self.total = items.len() as u64;
        for (i, (p, d)) in items.iter().enumerate() {
            self.check()?;
            self.done_bytes = i as u64;
            self.emit(&format!("Deleting {p}"), &util::basename(p), 100, false);
            loop {
                let r = if *d { fs::remove_dir(p) } else { fs::remove_file(p) };
                match r {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(e) => if !self.handle_error(&format!("Delete: {p}"), &e.to_string())? { break },
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ ftp / sftp
    fn ftp_download(&mut self, spec: &RemoteSpec, items: &[(String, bool)], dest: &str, new_name: Option<String>) -> R {
        let mut c = spec.connect()?;
        let r = (|| -> R {
            let mut plan: Vec<(String, String, bool, u64)> = Vec::new();
            for (remote, is_dir) in items {
                self.check()?;
                let local = util::join(dest, &new_name.clone().unwrap_or_else(|| remote.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()));
                if *is_dir {
                    plan.push((remote.clone(), local.clone(), true, 0));
                    let mut sub = Vec::new();
                    let cancel = self.cancel.clone();
                    c.walk(remote, &mut sub, &|| cancel.load(Ordering::SeqCst))?;
                    for e in sub { let rel = e.path[remote.len()..].trim_start_matches('/').to_string(); plan.push((e.path.clone(), util::join(&local, &rel), e.is_dir && !e.is_link, e.size)); }
                } else {
                    let size = c.exists(remote).map(|e| e.size).unwrap_or(0);
                    plan.push((remote.clone(), local, false, size));
                }
            }
            self.total = plan.iter().map(|x| x.3).sum::<u64>().max(1);
            fs::create_dir_all(dest).map_err(|e| e.to_string())?;
            for (remote, local, is_dir, _) in plan {
                self.check()?;
                let line = format!("Downloading {remote}\n→ {local}");
                loop {
                    let r: R = (|| {
                        if is_dir { return fs::create_dir_all(&local).map_err(|e| e.to_string()); }
                        let mut l = local.clone();
                        if lexists(&l) { match self.resolve_conflict(&remote, &l, Some(true))? { Some(x) => l = x, None => return Ok(()) } }
                        let name = util::basename(&l);
                        let mut fb = 0u64;
                        let mut prog = |n: u64| { fb += n; self.done_bytes += n; self.emit(&line, &name, 0, false); self.check().is_ok() };
                        c.download(&remote, &l, &mut prog)
                    })();
                    match r { Ok(()) => break, Err(e) => if !self.handle_error(&format!("Download: {remote}"), &e)? { break } }
                }
            }
            Ok(())
        })();
        c.quit();
        r
    }
    fn ftp_upload(&mut self, spec: &RemoteSpec, sources: &[String], dest_inner: &str) -> R {
        let mut c = spec.connect()?;
        let r = (|| -> R {
            let mut plan: Vec<(String, String, bool, u64)> = Vec::new();
            for src in sources {
                self.check()?;
                let remote = crate::remote::join(dest_inner, &util::basename(src));
                if is_real_dir(src) {
                    plan.push((src.clone(), remote.clone(), true, 0));
                    let mut sub = Vec::new(); walk(src, &mut sub);
                    for (p, d, _) in sub {
                        let rel = Path::new(&p).strip_prefix(src).unwrap().to_string_lossy().replace('\\', "/");
                        let sz = if d { 0 } else { fs::metadata(&p).map(|m| m.len()).unwrap_or(0) };
                        plan.push((p, crate::remote::join(&remote, &rel), d, sz));
                    }
                } else { plan.push((src.clone(), remote, false, fs::metadata(src).map(|m| m.len()).unwrap_or(0))); }
            }
            self.total = plan.iter().map(|x| x.3).sum::<u64>().max(1);
            let mut existing: std::collections::HashMap<String, Vec<String>> = Default::default();
            for (local, remote, is_dir, _) in plan {
                self.check()?;
                let line = format!("Uploading {local}\n→ {}{remote}", spec.base_url());
                loop {
                    let r: R = (|| {
                        if is_dir { return c.mkdir(&remote); }
                        let parent = crate::remote::parent(&remote);
                        if !existing.contains_key(&parent) { existing.insert(parent.clone(), c.list(&parent).map(|v| v.into_iter().map(|e| e.name).collect()).unwrap_or_default()); }
                        let name = remote.rsplit('/').next().unwrap_or("").to_string();
                        if existing[&parent].contains(&name) && self.policy != Some(Answer::All) {
                            let ans = match &self.policy { Some(p) => p.clone(), None => self.request(Ask::Overwrite { src: local.clone(), dst: format!("{}{remote}", spec.base_url()) }) };
                            match ans { Answer::All => self.policy = Some(Answer::All), Answer::SkipAll => { self.policy = Some(Answer::SkipAll); return Ok(()); }
                                Answer::Cancel => return Err("Cancelled".into()), Answer::Overwrite => {}, _ => return Ok(()) }
                        }
                        let mut prog = |n: u64| { self.done_bytes += n; self.emit(&line, &name, 0, false); self.check().is_ok() };
                        c.upload(&local, &remote, &mut prog)
                    })();
                    match r { Ok(()) => break, Err(e) => if !self.handle_error(&format!("Upload: {local}"), &e)? { break } }
                }
            }
            Ok(())
        })();
        c.quit();
        r
    }
    fn ftp_delete(&mut self, spec: &RemoteSpec, items: &[(String, bool)]) -> R {
        let mut c = spec.connect()?;
        let r = (|| -> R {
            for (remote, d) in items {
                self.check()?;
                self.emit(&format!("Deleting {}{remote}", spec.base_url()), remote.rsplit('/').next().unwrap_or(""), 0, true);
                loop { match c.delete(remote, *d) { Ok(()) => break, Err(e) => if !self.handle_error(&format!("Delete: {remote}"), &e)? { break } } }
            }
            Ok(())
        })();
        c.quit();
        r
    }

    // ------------------------------------------------------------ archives
    fn extract(&mut self, arc: &str, inner: &[String], base: &str, dest: &str) -> R {
        let fs_ = archive::ArchiveFs::open(arc)?;
        self.total = fs_.total_size(inner).max(1);
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let line = format!("Unpacking from {}\n→ {dest}", util::basename(arc));
        let mut cur = String::new();
        fs_.extract(inner, base, dest, &mut |name, n| {
            self.check()?;
            if let Some(nm) = name { cur = nm.to_string(); }
            self.done_bytes += n;
            self.emit(&line, &cur, 0, false);
            Ok(())
        })
    }
    fn unpack(&mut self, archives: &[String], dest: &str, separate: bool, mask: Option<String>) -> R {
        self.total = archives.iter().map(|a| fs::metadata(a).map(|m| m.len()).unwrap_or(0)).sum();
        for a in archives {
            self.check()?;
            let d = if separate { util::join(dest, &archive::strip_archive_ext(&util::basename(a))) } else { dest.to_string() };
            loop {
                let r: R = (|| {
                    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                    let fs_ = archive::ArchiveFs::open(a)?;
                    let top: Vec<String> = match mask.as_deref().filter(|m| !matches!(m.trim(), "*" | "*.*" | "")) {
                        Some(m) => { let m = Mask::new(m); fs_.members_under("").into_iter().filter(|p| !p.is_empty() && fs_.entry(p).is_some_and(|e| !e.is_dir) && m.matches(p.rsplit('/').next().unwrap_or(p), false)).collect() }
                        None => fs_.list("", true)?.into_iter().map(|e| e.path).collect(),
                    };
                    let line = format!("Unpacking {a}\n→ {d}");
                    self.emit(&line, &util::basename(a), 0, true);
                    let an = util::basename(a);
                    fs_.extract(&top, "", &d, &mut |name, _| { self.check()?; self.emit(&line, name.unwrap_or(&an), 0, false); Ok(()) })?;
                    self.done_bytes += fs::metadata(a).map(|m| m.len()).unwrap_or(0);
                    Ok(())
                })();
                match r { Ok(()) => break, Err(e) => if !self.handle_error(&format!("Unpack: {a}"), &e)? { break } }
            }
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn pack(&mut self, sources: &[String], base: &str, arc: &str, fmt: &str, mv: bool, level: u32, password: Option<String>) -> R {
        let mut files: Vec<(String, bool)> = Vec::new();
        self.total = 0;
        for s in sources {
            if is_real_dir(s) {
                files.push((s.clone(), true));
                let mut sub = Vec::new(); walk(s, &mut sub);
                for (p, d, _) in sub { if !d { self.total += fs::symlink_metadata(&p).map(|m| m.len()).unwrap_or(0); } files.push((p, d)); }
            } else { self.total += fs::symlink_metadata(s).map(|m| m.len()).unwrap_or(0); files.push((s.clone(), false)); }
        }
        let line = format!("Packing to {arc}");
        let rel = |p: &str| Path::new(p).strip_prefix(base).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| util::basename(p));
        if fmt == "zip" {
            let exists = Path::new(arc).is_file() && zip::ZipArchive::new(fs::File::open(arc).map_err(|e| e.to_string())?).is_ok();
            let mut zw = if exists {
                zip::ZipWriter::new_append(fs::OpenOptions::new().read(true).write(true).open(arc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?
            } else { zip::ZipWriter::new(fs::File::create(arc).map_err(|e| e.to_string())?) };
            let method = if level > 0 { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
            for (p, d) in &files {
                self.check()?;
                let a = rel(p);
                self.emit(&line, &a, 0, false);
                let mut opts = zip::write::SimpleFileOptions::default().compression_method(method).large_file(true);
                if level > 0 { opts = opts.compression_level(Some(level.min(9) as i64)); }
                #[cfg(unix)] if let Ok(m) = fs::metadata(p) { use std::os::unix::fs::PermissionsExt; opts = opts.unix_permissions(m.permissions().mode()); }
                if let Some(t) = mtime(p) {
                    let dt: chrono::DateTime<chrono::Local> = t.into();
                    use chrono::{Datelike, Timelike};
                    if let Ok(z) = zip::DateTime::from_date_and_time(dt.year().clamp(1980, 2107) as u16, dt.month() as u8, dt.day() as u8, dt.hour() as u8, dt.minute() as u8, dt.second() as u8) { opts = opts.last_modified_time(z); }
                }
                if *d { zw.add_directory(format!("{a}/"), opts).map_err(|e| e.to_string())?; continue; }
                zw.start_file(a, opts).map_err(|e| e.to_string())?;
                let mut f = fs::File::open(p).map_err(|e| format!("{p}: {e}"))?;
                let mut buf = vec![0u8; CHUNK];
                loop { let n = f.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { break; } zw.write_all(&buf[..n]).map_err(|e| e.to_string())?; self.done_bytes += n as u64; self.check()?; }
            }
            zw.finish().map_err(|e| e.to_string())?;
        } else if fmt.starts_with("tar") {
            let f = fs::File::create(arc).map_err(|e| e.to_string())?;
            let w: Box<dyn Write> = match fmt {
                "tar.gz" => Box::new(flate2::write::GzEncoder::new(f, flate2::Compression::new(level.min(9)))),
                "tar.bz2" => Box::new(bzip2::write::BzEncoder::new(f, bzip2::Compression::new(level.clamp(1, 9)))),
                "tar.xz" => Box::new(xz2::write::XzEncoder::new(f, level.min(9))),
                "tar.zst" => Box::new(zstd::stream::write::Encoder::new(f, level as i32).map_err(|e| e.to_string())?.auto_finish()),
                _ => Box::new(f),
            };
            let mut b = tar::Builder::new(w);
            b.follow_symlinks(false);
            for (p, d) in &files {
                self.check()?;
                let a = rel(p);
                self.emit(&line, &a, 0, false);
                if *d { b.append_dir(&a, p).map_err(|e| e.to_string())?; } else {
                    b.append_path_with_name(p, &a).map_err(|e| format!("{p}: {e}"))?;
                    self.done_bytes += fs::symlink_metadata(p).map(|m| m.len()).unwrap_or(0);
                }
            }
            let w = b.into_inner().map_err(|e| e.to_string())?;
            drop(w);
        } else if fmt == "7z" {
            let exe = archive::sevenzip().ok_or("7z is not installed (package p7zip-full or 7zip)")?;
            self.emit(&line, "", 0, true);
            let mx = format!("-mx={}", level.min(9));
            let pw = password.map(|p| format!("-p{p}"));
            let rels: Vec<String> = sources.iter().map(|s| rel(s)).collect();
            let mut args: Vec<&str> = vec![&exe, "a", &mx, arc];
            if let Some(p) = &pw { args.push(p); }
            args.push("--");
            for r in &rels { args.push(r); }
            let o = util::run_capture(&args, Some(base))?;
            if !o.status.success() { let e = String::from_utf8_lossy(&o.stderr).trim().to_string(); return Err(if e.is_empty() { String::from_utf8_lossy(&o.stdout).trim().chars().rev().take(400).collect::<String>().chars().rev().collect() } else { e }); }
            self.done_bytes = self.total;
        }
        if mv { self.delete(sources, false)?; }
        self.emit("Done", "", 100, true);
        Ok(())
    }
}
