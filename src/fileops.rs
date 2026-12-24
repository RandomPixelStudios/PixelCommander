//! File operations on a worker thread. The UI polls `Job::state()` and answers questions (overwrite, error)
//! through `Job::answer()`; the worker blocks until the answer arrives.
use crate::{archive, remote::RemoteSpec, util::{self, Mask}};
use pixelui::Waker;
use std::{fs, io::{BufWriter, Read, Write}, path::Path, sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex}, time::Instant};

const CHUNK: usize = 1 << 20;

#[derive(Clone, Debug)]
pub enum Op {
    Copy { sources: Vec<String>, dest: String, new_name: Option<String>, mask: Option<String>, mv: bool },
    Delete { sources: Vec<String>, trash: bool },
    FtpDownload { spec: RemoteSpec, items: Vec<(String, bool)>, dest: String, new_name: Option<String> },
    FtpUpload { spec: RemoteSpec, sources: Vec<String>, dest_inner: String },
    FtpDelete { spec: RemoteSpec, items: Vec<(String, bool)> },
    Extract { archive: String, inner: Vec<String>, base: String, dest: String, new_name: Option<String>, mask: Option<String> },
    Unpack { archives: Vec<String>, dest: String, separate: bool, mask: Option<String> },
    Pack { sources: Vec<String>, base: String, archive: String, fmt: String, mv: bool, level: u32, password: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask { Overwrite { src: String, dst: String }, Error { text: String } }

#[derive(Clone, Debug, PartialEq)]
pub enum Answer { Overwrite, All, Skip, SkipAll, OlderAll, RenameAll, NewName(String), Retry, Cancel }

#[derive(Clone, Debug, Default)]
pub struct State { pub line: String, pub name: String, pub fpct: u32, pub tpct: u32, pub ask: Option<Ask>, pub done: Option<(bool, String)> }

/// Reports progress of a [`Job::task`]: name of the file, bytes read since the last call. An error ("Cancelled") ends the task.
pub type Step<'a> = &'a mut dyn FnMut(&str, u64) -> R;

pub struct Job { /// Number of dialogs that were open already: the progress window lies above them, later ones lie above it.
    pub below: usize, pub title: String, pub started: Instant, state: Arc<Mutex<State>>, cancel: Arc<AtomicBool>, paused: Arc<AtomicBool>, tx: mpsc::Sender<Answer> }

impl Job {
    pub fn start(title: &str, op: Op, waker: Waker) -> Job { Self::spawn(title, waker, move |w| w.run(op).map(|_| String::new())) }

    /// Any longer work with progress and a cancel button. `total` is the expected number of bytes, the text returned is the result message.
    pub fn task(title: &str, waker: Waker, total: u64, f: impl FnOnce(Step) -> R<String> + Send + 'static) -> Job {
        Self::spawn(title, waker, move |w| {
            w.total = total;
            f(&mut |name, n| { w.check()?; w.done_bytes += n; w.emit("", name, 0, false); Ok(()) })
        })
    }

    fn spawn(title: &str, waker: Waker, f: impl FnOnce(&mut Worker) -> R<String> + Send + 'static) -> Job {
        let state = Arc::new(Mutex::new(State::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let mut w = Worker { state: state.clone(), cancel: cancel.clone(), paused: paused.clone(), rx, waker, policy: None, skip_errors: false,
            total: 0, done_bytes: 0, errors: Vec::new(), last_emit: Instant::now(),
            #[cfg(not(target_os = "linux"))]
            buf: Vec::new() };
        std::thread::spawn(move || {
            let r = f(&mut w);
            let res = match r {
                Ok(m) if w.errors.is_empty() => (true, m),
                Ok(_) => (false, format!("{} error(s):\n{}", w.errors.len(), w.errors.iter().take(30).cloned().collect::<Vec<_>>().join("\n"))),
                Err(e) if e == "Cancelled" => (false, "Cancelled".into()),
                Err(e) => (false, format!("Error: {e}")),
            };
            w.state.lock().unwrap_or_else(|e| e.into_inner()).done = Some(res);
            w.waker.wake();
        });
        Job { below: 0, title: title.to_string(), started: Instant::now(), state, cancel, paused, tx }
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
    /// Copy buffer, reused for all files of the job (Linux copies inside the kernel).
    #[cfg(not(target_os = "linux"))]
    buf: Vec<u8>,
}

type R<T = ()> = Result<T, String>;

fn lexists(p: &str) -> bool { fs::symlink_metadata(p).is_ok() }
fn is_real_dir(p: &str) -> bool { fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false) }
fn is_link(p: &str) -> bool { fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false) }
fn mtime(p: &str) -> Option<std::time::SystemTime> { fs::metadata(p).and_then(|m| m.modified()).ok() }
fn remove_any(p: &str) -> std::io::Result<()> { if is_real_dir(p) { fs::remove_dir_all(p) } else { remove_file(p) } }

/// Delete a file or link. On Windows links to folders need `remove_dir` and read-only files must be made writable first.
fn remove_file(p: &str) -> std::io::Result<()> {
    let r = fs::remove_file(p);
    #[cfg(windows)]
    if r.is_err() && let Ok(m) = fs::symlink_metadata(p) {
        use std::os::windows::fs::FileTypeExt;
        if m.file_type().is_symlink_dir() { return fs::remove_dir(p); }
        let mut perm = m.permissions();
        if perm.readonly() && !m.is_dir() {
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(p, perm)?;
            return fs::remove_file(p);
        }
    }
    r
}

/// Something found by [`walk`].
struct Node { path: String, dir: bool, link: bool, size: u64 }

/// Walk a directory tree, parents first, sorted. Links are not followed. The type comes with the directory
/// listing; the size (`sizes`) costs one more call per file on Linux and nothing on Windows.
/// Folders that cannot be read are reported in `errs`.
fn walk(root: &str, sizes: bool, out: &mut Vec<Node>, errs: &mut Vec<String>) {
    let rd = match fs::read_dir(root) { Ok(rd) => rd, Err(e) => { errs.push(format!("{root}: {e}")); return; } };
    let mut v: Vec<Node> = rd.flatten().filter_map(|e| {
        let t = e.file_type().ok()?;
        let size = if sizes && !t.is_dir() { e.metadata().map(|m| m.len()).unwrap_or(0) } else { 0 };
        Some(Node { path: e.path().to_string_lossy().into_owned(), dir: t.is_dir(), link: t.is_symlink(), size })
    }).collect();
    v.sort_by(|a, b| a.path.cmp(&b.path));
    for n in v {
        let sub = n.dir.then(|| n.path.clone());
        out.push(n);
        if let Some(d) = sub { walk(&d, sizes, out, errs); }
    }
}

/// Temporary name next to `dst` for a file that is being written.
pub(crate) fn part_name(dst: &str) -> String {
    // file systems allow 255 bytes for a name: a long one has no room for the ending
    if util::basename(dst).len() > 240 { return util::unique_name(&util::join(&util::parent_dir(dst), &format!(".pc-part-{}", std::process::id()))); }
    util::unique_name(&format!("{dst}.pc-part"))
}

/// Can `name` be the new name the user typed for a file that already exists? A plain name, not a path.
fn plain_name(name: &str) -> bool { !(name.is_empty() || name == "." || name == ".." || name.contains('/') || (cfg!(windows) && name.contains(['\\', ':']))) }

fn copy_stat(src: &str, dst: &str) {
    if let Ok(m) = fs::metadata(src) {
        if let Ok(t) = m.modified() { let _ = crate::util::set_mtime(dst, t); }
        let _ = fs::set_permissions(dst, m.permissions());
    }
}

/// Move `src` to `dst` by renaming. An existing target survives if that fails (other drive, no permission).
fn rename_over(src: &str, dst: &str) -> std::io::Result<()> {
    // a file replaces a file in one step
    if !lexists(dst) || !(is_real_dir(src) || is_real_dir(dst)) { return fs::rename(src, dst); }
    let aside = util::unique_name(&format!("{dst}.pc-old"));
    fs::rename(dst, &aside)?;
    if let Err(e) = fs::rename(src, dst) { let _ = fs::rename(&aside, dst); return Err(e); }
    remove_any(&aside)
}

/// Archive writer that reports errors when finishing (dropping an encoder would swallow a full disk).
pub(crate) enum Packer {
    Plain(BufWriter<fs::File>), Gz(flate2::write::GzEncoder<BufWriter<fs::File>>), Bz(bzip2::write::BzEncoder<BufWriter<fs::File>>),
    Xz(xz2::write::XzEncoder<BufWriter<fs::File>>), Zst(zstd::stream::write::Encoder<'static, BufWriter<fs::File>>),
}
impl Packer {
    pub(crate) fn new(f: fs::File, fmt: &str, level: u32) -> std::io::Result<Self> {
        let f = BufWriter::with_capacity(1 << 17, f);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        Ok(match fmt {
            "tar.gz" => Packer::Gz(flate2::write::GzEncoder::new(f, flate2::Compression::new(level.min(9)))),
            "tar.bz2" => Packer::Bz(bzip2::write::BzEncoder::new(f, bzip2::Compression::new(level.clamp(1, 9)))),
            "tar.xz" => {
                // several threads; the highest levels need several hundred MB for each of them
                let threads = cores.min(if level <= 6 { 4 } else { 2 });
                match xz2::stream::MtStreamBuilder::new().preset(level.min(9)).threads(threads).check(xz2::stream::Check::Crc64).encoder() {
                    Ok(st) => Packer::Xz(xz2::write::XzEncoder::new_stream(f, st)),
                    Err(_) => Packer::Xz(xz2::write::XzEncoder::new(f, level.min(9))),
                }
            }
            "tar.zst" => { let mut e = zstd::stream::write::Encoder::new(f, level as i32)?; let _ = e.multithread(cores.min(4)); Packer::Zst(e) }
            _ => Packer::Plain(f),
        })
    }
    pub(crate) fn finish(self) -> std::io::Result<()> {
        let mut f = match self { Packer::Plain(w) => w, Packer::Gz(e) => e.finish()?, Packer::Bz(e) => e.finish()?, Packer::Xz(e) => e.finish()?, Packer::Zst(e) => e.finish()? };
        f.flush()
    }
}
impl Write for Packer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self { Packer::Plain(w) => w.write(b), Packer::Gz(w) => w.write(b), Packer::Bz(w) => w.write(b), Packer::Xz(w) => w.write(b), Packer::Zst(w) => w.write(b) }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self { Packer::Plain(w) => w.flush(), Packer::Gz(w) => w.flush(), Packer::Bz(w) => w.flush(), Packer::Xz(w) => w.flush(), Packer::Zst(w) => w.flush() }
    }
}

/// Reads a file for packing: counts the progress and stops when the job is cancelled.
struct Feed<'a> { f: std::io::Take<fs::File>, w: &'a mut Worker, line: &'a str, name: &'a str }
impl Read for Feed<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.w.check().map_err(std::io::Error::other)?;
        let n = self.f.read(b)?;
        self.w.done_bytes += n as u64;
        self.w.emit(self.line, self.name, 0, false);
        Ok(n)
    }
}

/// Connects the extraction of an archive to the job: progress, questions about existing files, new name, mask.
struct Unpacking<'a> { w: &'a mut Worker, line: String, cur: String, count: bool, new_name: Option<String>, mask: Option<Mask> }
impl archive::Sink for Unpacking<'_> {
    fn progress(&mut self, name: Option<&str>, n: u64) -> R {
        self.w.check()?;
        if let Some(nm) = name { self.cur = nm.to_string(); }
        if self.count { self.w.done_bytes += n; }
        self.w.emit(&self.line, &self.cur, 0, false);
        Ok(())
    }
    fn conflict(&mut self, name: &str, out: &str, time: Option<i64>) -> R<Option<String>> {
        let newer = time.map(|t| mtime(out).and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).is_none_or(|d| t > d.as_secs() as i64));
        self.w.resolve_conflict(name, out, newer)
    }
    fn map(&self, rel: &str, is_dir: bool) -> Option<String> {
        if let Some(m) = &self.mask && !is_dir && !m.matches(rel.rsplit('/').next().unwrap_or(rel), false) { return None; }
        let Some(n) = &self.new_name else { return Some(rel.to_string()) };
        Some(match rel.split_once('/') { Some((_, r)) => format!("{n}/{r}"), None => n.clone() })
    }
}

fn mask_of(m: Option<String>) -> Option<Mask> { m.filter(|m| !matches!(m.trim(), "*" | "*.*" | "")).map(|m| Mask::new(&m)) }

/// One step of a copy job. kind: 0 dir, 1 file, 2 link; `over`: the user already agreed to replace the target.
struct Item { src: String, dst: String, kind: u8, over: bool }

/// Copy one file with its time; an existing target is only replaced when the copy is complete.
pub fn copy_one(src: &str, dst: &str) -> R {
    if let Some(p) = Path::new(dst).parent() { fs::create_dir_all(p).map_err(|e| e.to_string())?; }
    let tmp = part_name(dst);
    let r = fs::copy(src, &tmp).and_then(|_| {
        if let Ok(t) = fs::metadata(src).and_then(|m| m.modified()) { let _ = util::set_mtime(&tmp, t); }
        fs::rename(&tmp, dst)
    });
    if r.is_err() { let _ = remove_file(&tmp); }
    r.map_err(|e| e.to_string())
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
        let mut dst = dst.to_string();
        let ans = loop {
            let ans = match &self.policy { Some(p) => p.clone(), None => self.request(Ask::Overwrite { src: src.into(), dst: dst.clone() }) };
            let Answer::NewName(n) = &ans else { break ans };
            // the new name may be taken as well: ask again, now about that file
            if plain_name(n) { dst = util::join(&util::parent_dir(&dst), n); if !lexists(&dst) { return Ok(Some(dst)); } }
        };
        let dst = dst.as_str();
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
            Answer::NewName(_) => None,
        })
    }
    fn run(&mut self, op: Op) -> R {
        match op {
            Op::Copy { sources, dest, new_name, mask, mv } => self.copy(sources, &dest, new_name, mask, mv),
            Op::Delete { sources, trash } => self.delete(&sources, trash),
            Op::FtpDownload { spec, items, dest, new_name } => self.ftp_download(&spec, &items, &dest, new_name),
            Op::FtpUpload { spec, sources, dest_inner } => self.ftp_upload(&spec, &sources, &dest_inner),
            Op::FtpDelete { spec, items } => self.ftp_delete(&spec, &items),
            Op::Extract { archive, inner, base, dest, new_name, mask } => self.extract(&archive, &inner, &base, &dest, new_name, mask),
            Op::Unpack { archives, dest, separate, mask } => self.unpack(&archives, &dest, separate, mask),
            Op::Pack { sources, base, archive, fmt, mv, level, password } => self.pack(&sources, &base, &archive, &fmt, mv, level, password),
        }
    }

    // ------------------------------------------------------------ copy / move
    /// `sources`: (source, chosen target or None for the usual one).
    fn plan(&mut self, sources: &[(String, Option<String>)], dest: &str, new_name: &Option<String>, mask: &Option<Mask>) -> R<Vec<Item>> {
        let mut items = Vec::new();
        for (src, chosen) in sources {
            self.check()?;
            let src = util::strip_sep(src);
            let over = chosen.is_some();
            let dst = chosen.clone().unwrap_or_else(|| util::join(dest, &new_name.clone().unwrap_or_else(|| util::basename(&src))));
            if is_real_dir(&src) {
                let rs = fs::canonicalize(&src).map(|p| p.to_string_lossy().into_owned()).unwrap_or(src.clone());
                let rd = fs::canonicalize(util::parent_dir(&dst)).map(|p| util::join(&p.to_string_lossy(), &util::basename(&dst))).unwrap_or(dst.clone());
                if rd == rs || rd.starts_with(&format!("{rs}{}", util::sep())) { return Err(format!("A folder cannot be copied into itself:\n{src}")); }
                items.push(Item { src: src.clone(), dst: dst.clone(), kind: 0, over: false });
                let mut sub = Vec::new(); walk(&src, true, &mut sub, &mut self.errors);
                for n in sub {
                    let rel = Path::new(&n.path).strip_prefix(&src).unwrap().to_string_lossy().into_owned();
                    let kind = if n.link { 2 } else if n.dir { 0 } else { 1 };
                    if kind == 1 {
                        if let Some(m) = mask && !m.matches(&util::basename(&n.path), false) { continue; }
                        self.total += n.size;
                    }
                    items.push(Item { dst: util::join(&dst, &rel), src: n.path, kind, over: false });
                }
            } else if is_link(&src) { items.push(Item { src, dst, kind: 2, over }); } else {
                if let Some(m) = mask && !m.matches(&util::basename(&src), false) { continue; }
                self.total += fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
                items.push(Item { src, dst, kind: 1, over });
            }
        }
        Ok(items)
    }
    fn copy_file(&mut self, src: &str, dst: &str, over: bool, line: &str) -> R<bool> {
        let mut dst = dst.to_string();
        if lexists(&dst) {
            if let (Ok(a), Ok(b)) = (fs::canonicalize(src), fs::canonicalize(&dst)) && a == b { return Err(format!("Source and target are identical: {src}")); }
            if !over { match self.resolve_conflict(src, &dst, None)? { Some(d) => dst = d, None => { self.done_bytes += fs::metadata(src).map(|m| m.len()).unwrap_or(0); return Ok(false); } } }
        }
        let meta = fs::metadata(src).map_err(|e| e.to_string())?;
        // opening a named pipe would wait forever, a device may never end
        if !meta.is_file() { return Err(format!("Not a regular file (pipe, socket or device): {src}")); }
        if is_real_dir(&dst) { return Err(format!("Target exists as a directory: {dst}")); }
        // write to a temp file next to the target; the existing target is only replaced on success
        let tmp = part_name(&dst);
        let r = self.copy_data(src, &tmp, &meta, line).and_then(|()| fs::rename(&tmp, &dst).map_err(|e| e.to_string()));
        if r.is_err() { let _ = remove_file(&tmp); }
        r.map(|()| true)
    }
    /// Copy contents, time and permissions of a file to the new file `tmp`.
    fn copy_data(&mut self, src: &str, tmp: &str, meta: &fs::Metadata, line: &str) -> R {
        let size = meta.len();
        let name = util::basename(src);
        #[cfg(windows)]
        if size <= 4 << 20 {
            // one system call; also takes over attributes, times and alternate streams
            self.check()?;
            fs::copy(src, tmp).map_err(|e| e.to_string())?;
            self.done_bytes += size;
            self.emit(line, &name, 100, false);
            return Ok(());
        }
        let mut fi = fs::File::open(src).map_err(|e| e.to_string())?;
        let mut fo = fs::File::create(tmp).map_err(|e| e.to_string())?;
        let mut copied = 0u64;
        #[cfg(not(target_os = "linux"))]
        if self.buf.is_empty() { self.buf = vec![0; CHUNK]; }
        loop {
            self.check()?;
            // Linux: std copies inside the kernel (copy_file_range), on btrfs/xfs without duplicating the data
            #[cfg(target_os = "linux")]
            let n = std::io::copy(&mut (&mut fi).take(8 * CHUNK as u64), &mut fo).map_err(|e| e.to_string())?;
            #[cfg(not(target_os = "linux"))]
            let n = { let n = fi.read(&mut self.buf).map_err(|e| e.to_string())?; fo.write_all(&self.buf[..n]).map_err(|e| e.to_string())?; n as u64 };
            if n == 0 { break; }
            copied += n; self.done_bytes += n;
            self.emit(line, &name, if size > 0 { (copied.min(size) * 100 / size) as u32 } else { 100 }, false);
            #[cfg(target_os = "linux")]
            if copied >= size && size > 0 && n < 8 * CHUNK as u64 { break; }
        }
        if let Ok(t) = meta.modified() { let _ = fo.set_modified(t); }
        let _ = fo.set_permissions(meta.permissions());
        Ok(())
    }
    fn copy_link(&mut self, src: &str, dst: &str, over: bool) -> R<bool> {
        let target = fs::read_link(src).map_err(|e| e.to_string())?;
        let mut dst = dst.to_string();
        if util::same_file(src, &dst) { return Err(format!("Source and target are identical: {src}")); }
        if lexists(&dst) && !over { match self.resolve_conflict(src, &dst, None)? { Some(d) => dst = d, None => return Ok(false) } }
        if is_real_dir(&dst) { return Err(format!("Target exists as a directory: {dst}")); }
        // create the new link first: where links are not possible (FAT, Windows without the right) the old target stays
        let tmp = part_name(&dst);
        #[cfg(unix)] let r = std::os::unix::fs::symlink(target, &tmp);
        #[cfg(windows)] let r = if Path::new(src).is_dir() { std::os::windows::fs::symlink_dir(target, &tmp) } else { std::os::windows::fs::symlink_file(target, &tmp) };
        r.map_err(|e| e.to_string())?;
        if let Err(e) = fs::rename(&tmp, &dst) { let _ = remove_file(&tmp); return Err(e.to_string()); }
        Ok(true)
    }
    fn copy(&mut self, sources: Vec<String>, dest: &str, new_name: Option<String>, mask: Option<String>, mv: bool) -> R {
        let mask = mask_of(mask);
        let verb = if mv { "Moving" } else { "Copying" };
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let mut sources: Vec<(String, Option<String>)> = sources.into_iter().map(|s| (s, None)).collect();
        if mv && mask.is_none() {
            let mut rest = Vec::new();
            for (src, _) in sources {
                self.check()?;
                let mut dst = util::join(dest, &new_name.clone().unwrap_or_else(|| util::basename(&src)));
                if util::same_file(&src, &dst) {
                    // moving onto itself: only a pure case change is meaningful, never delete anything
                    if src != dst && fs::rename(&src, &dst).is_ok() { self.emit(&format!("{verb} {src}"), &util::basename(&src), 100, false); }
                    continue;
                }
                let mut chosen = None;
                if lexists(&dst) {
                    if is_real_dir(&dst) && is_real_dir(&src) { rest.push((src, None)); continue; }
                    match self.resolve_conflict(&src, &dst, None)? { Some(d) => dst = d, None => continue }
                    // "overwrite" is about one file, never about a folder with everything in it
                    if is_real_dir(&dst) { self.handle_error(&format!("{src} → {dst}"), &format!("Target exists as a directory: {dst}"))?; continue; }
                    chosen = Some(dst.clone());
                }
                // not possible (other drive): copy, with the answer already given
                if rename_over(&src, &dst).is_ok() { self.emit(&format!("{verb} {src}"), &util::basename(&src), 100, false); } else { rest.push((src, chosen)); }
            }
            sources = rest;
            if sources.is_empty() { return Ok(()); }
        }
        let items = self.plan(&sources, dest, &new_name, &mask)?;
        let mut dirs_made = Vec::new();
        let mut done = vec![false; items.len()];
        for (i, Item { src, dst, kind, over }) in items.iter().enumerate() {
            if mv && util::same_file(src, dst) { continue; }
            self.check()?;
            let line = format!("{verb} {src}\n→ {dst}");
            loop {
                let r: R = (|| {
                    match kind {
                        0 => { if !Path::new(dst).is_dir() { if lexists(dst) { return Err(format!("Target exists as a file: {dst}")); } fs::create_dir_all(dst).map_err(|e| e.to_string())?; } done[i] = true; dirs_made.push((src.clone(), dst.clone())); }
                        2 => { done[i] = self.copy_link(src, dst, *over)?; }
                        _ => { self.emit(&line, &util::basename(src), 0, false); done[i] = self.copy_file(src, dst, *over, &line)?; }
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
            for (i, Item { src, dst, kind, .. }) in items.iter().enumerate().rev() {
                if !done[i] || !lexists(dst) || util::same_file(src, dst) { continue; }
                if *kind == 0 { let _ = fs::remove_dir(src); } else if let Err(e) = remove_file(src) { self.errors.push(format!("Delete: {src}: {e}")); }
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
                self.emit(&format!("To trash: {src}"), &util::basename(src), 0, false);
                loop { match util::move_to_trash(src) { Ok(()) => break, Err(e) => if !self.handle_error(&format!("Trash: {src}"), &e)? { break } } }
            }
            return Ok(());
        }
        let mut items = Vec::new();
        for src in sources {
            if is_real_dir(src) {
                let mut sub = Vec::new(); walk(src, false, &mut sub, &mut Vec::new());
                for n in sub.into_iter().rev() { items.push((n.path, n.dir)); }
                items.push((src.clone(), true));
            } else { items.push((src.clone(), false)); }
        }
        self.total = items.len() as u64;
        for (i, (p, d)) in items.iter().enumerate() {
            self.check()?;
            self.done_bytes = i as u64;
            self.emit(&format!("Deleting {p}"), &util::basename(p), 100, false);
            loop {
                let r = if *d { fs::remove_dir(p) } else { remove_file(p) };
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
                let local = util::join(dest, &new_name.clone().unwrap_or_else(|| crate::remote::local_name(remote.trim_end_matches('/').rsplit('/').next().unwrap_or(""))));
                if *is_dir {
                    plan.push((remote.clone(), local.clone(), true, 0));
                    let mut sub = Vec::new();
                    let cancel = self.cancel.clone();
                    c.walk(remote, &mut sub, &|| cancel.load(Ordering::SeqCst))?;
                    for e in sub { let rel = e.path[remote.len()..].trim_start_matches('/').to_string(); plan.push((e.path.clone(), util::join(&local, &crate::remote::local_name(&rel)), e.is_dir && !e.is_link, e.size)); }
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
                        // an interrupted download must not replace the existing file
                        let tmp = part_name(&l);
                        let r = c.download(&remote, &tmp, &mut prog).and_then(|()| fs::rename(&tmp, &l).map_err(|e| e.to_string()));
                        if r.is_err() { let _ = remove_file(&tmp); }
                        r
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
                    let mut sub = Vec::new(); walk(src, true, &mut sub, &mut self.errors);
                    for n in sub {
                        let rel = Path::new(&n.path).strip_prefix(src).unwrap().to_string_lossy().into_owned();
                        let rel = if cfg!(windows) { rel.replace('\\', "/") } else { rel };
                        plan.push((n.path, crate::remote::join(&remote, &rel), n.dir, n.size));
                    }
                } else { plan.push((src.clone(), remote, false, fs::metadata(src).map(|m| m.len()).unwrap_or(0))); }
            }
            self.total = plan.iter().map(|x| x.3).sum::<u64>().max(1);
            let mut existing: std::collections::HashMap<String, std::collections::HashMap<String, Option<i64>>> = Default::default();
            for (local, remote, is_dir, _) in plan {
                self.check()?;
                let line = format!("Uploading {local}\n→ {}{remote}", spec.base_url());
                loop {
                    let r: R = (|| {
                        if is_dir { return c.mkdir(&remote); }
                        let parent = crate::remote::parent(&remote);
                        if !existing.contains_key(&parent) { existing.insert(parent.clone(), c.list(&parent).map(|v| v.into_iter().map(|e| (e.name, e.mtime)).collect()).unwrap_or_default()); }
                        let names = existing.get_mut(&parent).unwrap();
                        let mut name = remote.rsplit('/').next().unwrap_or("").to_string();
                        while let Some(time) = names.get(&name).copied() {
                            let ans = match &self.policy { Some(p) => p.clone(), None => self.request(Ask::Overwrite { src: local.clone(), dst: format!("{}{}", spec.base_url(), crate::remote::join(&parent, &name)) }) };
                            if matches!(ans, Answer::All | Answer::SkipAll | Answer::OlderAll | Answer::RenameAll) { self.policy = Some(ans.clone()); }
                            match ans {
                                Answer::Overwrite | Answer::All => {}
                                Answer::Skip | Answer::SkipAll => return Ok(()),
                                Answer::OlderAll => {
                                    let mine = mtime(&local).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
                                    if let (Some(a), Some(b)) = (mine, time) && a <= b { return Ok(()); }
                                }
                                Answer::RenameAll => {
                                    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => name.split_at(i), _ => (name.as_str(), "") };
                                    name = (2..).map(|i| format!("{stem} ({i}){ext}")).find(|n| !names.contains_key(n)).unwrap();
                                }
                                // taken as well? then the loop asks again
                                Answer::NewName(n) => { if plain_name(&n) { name = n; } continue; }
                                Answer::Cancel | Answer::Retry => return Err("Cancelled".into()),
                            }
                            break;
                        }
                        let remote = crate::remote::join(&parent, &name);
                        let mut prog = |n: u64| { self.done_bytes += n; self.emit(&line, &name, 0, false); self.check().is_ok() };
                        c.upload(&local, &remote, &mut prog)?;
                        names.insert(name.clone(), None);
                        Ok(())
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
    fn extract(&mut self, arc: &str, inner: &[String], base: &str, dest: &str, new_name: Option<String>, mask: Option<String>) -> R {
        let fs_ = archive::ArchiveFs::open(arc)?;
        self.total = fs_.total_size(inner).max(1);
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let line = format!("Unpacking from {}\n→ {dest}", util::basename(arc));
        fs_.extract_to(inner, base, dest, &mut Unpacking { w: self, line, cur: String::new(), count: true, new_name, mask: mask_of(mask) })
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
                    self.emit(&line, &util::basename(a), 0, false);
                    let an = util::basename(a);
                    fs_.extract_to(&top, "", &d, &mut Unpacking { w: self, line, cur: an, count: false, new_name: None, mask: None })?;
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
        let mut files: Vec<Node> = Vec::new();
        let mut errs = Vec::new();
        for s in sources {
            if is_real_dir(s) {
                files.push(Node { path: s.clone(), dir: true, link: false, size: 0 });
                walk(s, true, &mut files, &mut errs);
            } else { let m = fs::symlink_metadata(s).map_err(|e| format!("{s}: {e}"))?; files.push(Node { path: s.clone(), dir: false, link: m.file_type().is_symlink(), size: m.len() }); }
        }
        // an incomplete archive must be noticed, above all before the sources are deleted
        if let Some(e) = errs.first() { return Err(e.clone()); }
        files.retain(|n| n.path != arc);
        self.total = files.iter().map(|n| n.size).sum();
        // zip and 7z add to an existing archive, everything else would replace it
        let append = fmt == "7z" || (fmt == "zip" && Path::new(arc).is_file() && zip::ZipArchive::new(std::io::BufReader::new(fs::File::open(arc).map_err(|e| e.to_string())?)).is_ok());
        let mut target = arc.to_string();
        if !append && lexists(arc) {
            match self.resolve_conflict(sources.first().map_or("", |s| s), arc, None)? { Some(t) => target = t, None => return Ok(()) }
            if is_real_dir(&target) { return Err(format!("Target exists as a directory: {target}")); }
        }
        let arc = target.as_str();
        let line = format!("Packing to {arc}");
        let rel = |p: &str| Path::new(p).strip_prefix(base).map(|r| { let r = r.to_string_lossy(); if cfg!(windows) { r.replace('\\', "/") } else { r.into_owned() } }).unwrap_or_else(|_| util::basename(p));
        if fmt == "zip" || fmt.starts_with("tar") {
            // built under a temporary name: errors and cancelling leave an existing archive untouched
            let tmp = part_name(arc);
            let r = if fmt == "zip" { self.write_zip(&files, &rel, append.then_some(arc), &tmp, level, &line) } else { self.write_tar(&files, &rel, &tmp, fmt, level, &line) };
            let r = r.and_then(|()| fs::rename(&tmp, arc).map_err(|e| e.to_string()));
            if r.is_err() { let _ = remove_file(&tmp); }
            r?;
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
        // files that could not be packed are listed in `errors`: keep all sources then
        if mv && self.errors.is_empty() { self.delete(sources, false)?; }
        self.emit("Done", "", 100, true);
        Ok(())
    }
    fn write_zip(&mut self, files: &[Node], rel: &dyn Fn(&str) -> String, add_to: Option<&str>, tmp: &str, level: u32, line: &str) -> R {
        let err = |e: zip::result::ZipError| e.to_string();
        let mut zw = if let Some(old) = add_to {
            fs::copy(old, tmp).map_err(|e| e.to_string())?;
            zip::ZipWriter::new_append(fs::OpenOptions::new().read(true).write(true).open(tmp).map_err(|e| e.to_string())?).map_err(err)?
        } else { zip::ZipWriter::new(fs::File::create(tmp).map_err(|e| e.to_string())?) };
        let method = if level > 0 { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        let mut buf = vec![0u8; CHUNK];
        for n in files {
            self.check()?;
            let (p, a) = (n.path.as_str(), rel(&n.path));
            self.emit(line, &a, 0, false);
            let mut opts = zip::write::SimpleFileOptions::default().compression_method(method).large_file(n.size >= 0xf000_0000);
            if level > 0 { opts = opts.compression_level(Some(level.min(9) as i64)); }
            let meta = fs::metadata(p);
            // links to folders and broken links are stored as links, links to files as the file
            if n.link && !meta.as_ref().is_ok_and(|m| m.is_file()) {
                let t = fs::read_link(p).map_err(|e| format!("{p}: {e}"))?;
                zw.add_symlink(a, t.to_string_lossy(), opts).map_err(err)?;
                continue;
            }
            let meta = meta.map_err(|e| format!("{p}: {e}"))?;
            if !n.dir && !meta.is_file() { self.errors.push(format!("{p}: not a regular file")); continue; }
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; opts = opts.unix_permissions(meta.permissions().mode()); }
            if n.link { opts = opts.large_file(meta.len() >= 0xf000_0000); }
            if let Ok(t) = meta.modified() {
                let dt: chrono::DateTime<chrono::Local> = t.into();
                use chrono::{Datelike, Timelike};
                if let Ok(z) = zip::DateTime::from_date_and_time(dt.year().clamp(1980, 2107) as u16, dt.month() as u8, dt.day() as u8, dt.hour() as u8, dt.minute() as u8, dt.second() as u8) { opts = opts.last_modified_time(z); }
            }
            if n.dir { zw.add_directory(format!("{a}/"), opts).map_err(err)?; continue; }
            zw.start_file(a.as_str(), opts).map_err(err)?;
            let mut f = fs::File::open(p).map_err(|e| format!("{p}: {e}"))?;
            loop {
                self.check()?;
                let k = f.read(&mut buf).map_err(|e| format!("{p}: {e}"))?;
                if k == 0 { break; }
                zw.write_all(&buf[..k]).map_err(|e| e.to_string())?;
                self.done_bytes += k as u64;
                self.emit(line, &a, 0, false);
            }
        }
        zw.finish().map(|_| ()).map_err(err)
    }
    fn write_tar(&mut self, files: &[Node], rel: &dyn Fn(&str) -> String, tmp: &str, fmt: &str, level: u32, line: &str) -> R {
        let f = fs::File::create(tmp).map_err(|e| e.to_string())?;
        let mut b = tar::Builder::new(Packer::new(f, fmt, level).map_err(|e| e.to_string())?);
        b.follow_symlinks(false);
        for n in files {
            self.check()?;
            let (p, a) = (n.path.as_str(), rel(&n.path));
            self.emit(line, &a, 0, false);
            if n.dir { b.append_dir(&a, p).map_err(|e| format!("{p}: {e}"))?; continue; }
            if n.link { b.append_path_with_name(p, &a).map_err(|e| format!("{p}: {e}"))?; continue; }
            if !fs::metadata(p).is_ok_and(|m| m.is_file()) { self.errors.push(format!("{p}: not a regular file")); continue; }
            let f = fs::File::open(p).map_err(|e| format!("{p}: {e}"))?;
            let meta = f.metadata().map_err(|e| format!("{p}: {e}"))?;
            let mut h = tar::Header::new_gnu();
            h.set_metadata(&meta);
            let before = self.done_bytes;
            b.append_data(&mut h, &a, Feed { f: f.take(meta.len()), w: self, line, name: &a }).map_err(|e| if e.to_string() == "Cancelled" { "Cancelled".into() } else { format!("{p}: {e}") })?;
            if self.done_bytes - before != meta.len() { return Err(format!("{p}: the file became shorter while it was read")); }
        }
        b.into_inner().and_then(|w| w.finish()).map_err(|e| e.to_string())
    }
}
