//! FTP / FTPS / SFTP connections for the panels: ftp://user@host:port/path, sftp://user@host/path.
//! The panel (main thread) keeps one connection per server; file operations open their own (`RemoteSpec::connect`).
use crate::vfs::Entry;
use std::{cell::RefCell, io::{Read, Write}, net::TcpStream, path::Path, rc::Rc, time::Duration};
use suppaftp::{NativeTlsConnector, NativeTlsFtpStream};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Ftp, Ftps, Sftp }

#[derive(Clone, Debug)]
pub struct RemoteSpec { pub kind: Kind, pub host: String, pub port: u16, pub user: String, pub password: String }

pub enum Conn { Ftp(Box<NativeTlsFtpStream>), Sftp(ssh2::Sftp) }

pub const UNKNOWN_HOST: &str = "UNKNOWN_HOST_KEY:";

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes(); let mut out = Vec::new(); let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len()
            && let Ok(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()).ok_or(()) { out.push(v); i += 3; continue; }
        out.push(b[i]); i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn percent_encode(s: &str, keep_slash: bool) -> String {
    s.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-._~".contains(&c) || (keep_slash && c == b'/') { (c as char).to_string() } else { format!("%{c:02X}") }).collect()
}

fn known_hosts_file() -> std::path::PathBuf { crate::config::home().join(".ssh").join("known_hosts") }

impl RemoteSpec {
    pub fn scheme(&self) -> &'static str { match self.kind { Kind::Ftp => "ftp", Kind::Ftps => "ftps", Kind::Sftp => "sftp" } }
    pub fn base_url(&self) -> String {
        let def = if self.kind == Kind::Sftp { 22 } else { 21 };
        let u = if self.kind != Kind::Sftp && self.user == "anonymous" { String::new() } else { format!("{}@", percent_encode(&self.user, false)) };
        let p = if self.port == def { String::new() } else { format!(":{}", self.port) };
        format!("{}://{u}{}{p}", self.scheme(), self.host)
    }
    fn key(&self) -> String { format!("{}://{}@{}:{}", self.scheme(), self.user, self.host.to_lowercase(), self.port) }

    pub fn connect(&self) -> Result<Conn, String> {
        match self.kind {
            Kind::Ftp | Kind::Ftps => {
                let t = tcp(&self.host, self.port)?;
                // a server that stops answering must not hang forever
                let _ = (t.set_read_timeout(Some(Duration::from_secs(60))), t.set_write_timeout(Some(Duration::from_secs(60))));
                let mut s = NativeTlsFtpStream::connect_with_stream(t).map_err(|e| e.to_string())?;
                if self.kind == Kind::Ftps {
                    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
                    s = s.into_secure(NativeTlsConnector::from(tls), &self.host).map_err(|e| e.to_string())?;
                }
                let pw = if self.password.is_empty() && self.user == "anonymous" { "anonymous@".to_string() } else { self.password.clone() };
                s.login(&self.user, &pw).map_err(|e| e.to_string())?;
                s.transfer_type(suppaftp::types::FileType::Binary).map_err(|e| e.to_string())?;
                Ok(Conn::Ftp(Box::new(s)))
            }
            Kind::Sftp => {
                let tcp = tcp(&self.host, self.port)?;
                let mut sess = ssh2::Session::new().map_err(|e| e.to_string())?;
                sess.set_timeout(60_000);
                sess.set_tcp_stream(tcp);
                sess.handshake().map_err(|e| e.to_string())?;
                self.check_host_key(&sess)?;
                let mut ok = false;
                if !self.password.is_empty() { ok = sess.userauth_password(&self.user, &self.password).is_ok(); }
                if !ok { ok = sess.userauth_agent(&self.user).is_ok(); }
                if !ok {
                    for k in ["id_ed25519", "id_ecdsa", "id_rsa"] {
                        let p = crate::config::home().join(".ssh").join(k);
                        if p.is_file() && sess.userauth_pubkey_file(&self.user, None, &p, None).is_ok() { ok = true; break; }
                    }
                }
                if !ok || !sess.authenticated() { return Err(crate::i18n::tr("Authentication failed")); }
                let sftp = sess.sftp().map_err(|e| e.to_string())?;
                Ok(Conn::Sftp(sftp))
            }
        }
    }

    fn host_name(&self) -> String { if self.port == 22 { self.host.clone() } else { format!("[{}]:{}", self.host, self.port) } }

    fn check_host_key(&self, sess: &ssh2::Session) -> Result<(), String> {
        let (key, _t) = sess.host_key().ok_or("no host key")?;
        let mut kh = sess.known_hosts().map_err(|e| e.to_string())?;
        for f in [known_hosts_file(), std::path::PathBuf::from("/etc/ssh/ssh_known_hosts")] {
            if f.is_file() { let _ = kh.read_file(&f, ssh2::KnownHostFileKind::OpenSSH); }
        }
        match kh.check_port(&self.host, self.port, key) {
            ssh2::CheckResult::Match => Ok(()),
            ssh2::CheckResult::Mismatch => Err(crate::i18n::tr("The host key of the server has changed! Connection refused.")),
            _ => {
                let fp = sess.host_key_hash(ssh2::HashType::Sha256).map(|h| h.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")).unwrap_or_default();
                Err(format!("{UNKNOWN_HOST}{fp}"))
            }
        }
    }

    /// Store the server key in ~/.ssh/known_hosts (after the user confirmed it).
    pub fn trust_host_key(&self) -> Result<(), String> {
        let tcp = tcp(&self.host, self.port)?;
        let mut sess = ssh2::Session::new().map_err(|e| e.to_string())?;
        sess.set_timeout(60_000);
        sess.set_tcp_stream(tcp);
        sess.handshake().map_err(|e| e.to_string())?;
        let (key, t) = sess.host_key().ok_or("no host key")?;
        let mut kh = sess.known_hosts().map_err(|e| e.to_string())?;
        let f = known_hosts_file();
        let fmt = match t { ssh2::HostKeyType::Rsa => ssh2::KnownHostKeyFormat::SshRsa, ssh2::HostKeyType::Dss => ssh2::KnownHostKeyFormat::SshDss,
            ssh2::HostKeyType::Ecdsa256 => ssh2::KnownHostKeyFormat::Ecdsa256, ssh2::HostKeyType::Ecdsa384 => ssh2::KnownHostKeyFormat::Ecdsa384,
            ssh2::HostKeyType::Ecdsa521 => ssh2::KnownHostKeyFormat::Ecdsa521, ssh2::HostKeyType::Ed25519 => ssh2::KnownHostKeyFormat::Ed25519,
            _ => return Err("unsupported key type".into()) };
        kh.add(&self.host_name(), key, "", fmt).map_err(|e| e.to_string())?;
        if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
        // only add a line: writing the whole file would drop comments and everything libssh2 does not understand
        let mut text = String::new();
        for h in kh.hosts().map_err(|e| e.to_string())? { text += kh.write_string(&h, ssh2::KnownHostFileKind::OpenSSH).map_err(|e| e.to_string())?.trim_end(); text.push('\n'); }
        if std::fs::read(&f).is_ok_and(|old| !old.is_empty() && !old.ends_with(b"\n")) { text.insert(0, '\n'); }
        std::fs::OpenOptions::new().create(true).append(true).open(&f).and_then(|mut o| o.write_all(text.as_bytes())).map_err(|e| e.to_string())
    }
}

/// TCP connection with a time limit (all addresses of the host are tried).
fn tcp(host: &str, port: u16) -> Result<TcpStream, String> {
    let mut last = "host not found".to_string();
    for a in std::net::ToSocketAddrs::to_socket_addrs(&(host, port)).map_err(|e| e.to_string())? {
        match TcpStream::connect_timeout(&a, Duration::from_secs(15)) {
            // short commands go out at once instead of waiting for the answer to the one before (40 ms each)
            Ok(s) => { let _ = s.set_nodelay(true); return Ok(s); }
            Err(e) => last = e.to_string() }
    }
    Err(last)
}

/// A file name sent by the server is usable: no path tricks like "../x".
fn valid_name(n: &str) -> bool { !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\0']) }

/// Local form of a (relative) remote path; characters that Windows does not allow are replaced.
pub fn local_name(rel: &str) -> String {
    rel.split('/').filter(|c| valid_name(c)).map(|c| if cfg!(windows) { c.replace(['<', '>', ':', '"', '\\', '|', '?', '*'], "_") } else { c.to_string() }).collect::<Vec<_>>().join("/")
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn local_ts(y: i32, m: u32, d: u32, hh: u32, mm: u32) -> Option<i64> {
    chrono::NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(hh, mm, 0)?.and_local_timezone(chrono::Local).earliest().map(|t| t.timestamp())
}

fn parse_list_line(line: &str) -> Option<(String, bool, u64, Option<i64>, u32, Option<String>)> {
    // eight columns, the rest of the line is the name (it may contain spaces and text of the other columns)
    let mut parts: Vec<&str> = Vec::with_capacity(9);
    let mut rest = line.trim_start().trim_end_matches(['\r', '\n']);
    for _ in 0..8 {
        let i = rest.find(char::is_whitespace)?;
        parts.push(&rest[..i]);
        rest = rest[i..].trim_start();
    }
    if rest.is_empty() { return None; }
    parts.push(rest);
    let perms = parts[0];
    if perms.len() < 10 || !perms.is_ascii() { return None; }
    let typ = perms.as_bytes()[0];
    let mut name = parts[8].to_string();
    let mut target = None;
    if typ == b'l' && let Some((n, t)) = name.clone().split_once(" -> ") { name = n.into(); target = Some(t.to_string()); }
    let mut mode = 0u32;
    for (i, ch) in perms[1..10].chars().enumerate() { if ch != '-' { mode |= 1 << (8 - i); } }
    mode |= match typ { b'd' => 0o040000, b'l' => 0o120000, _ => 0o100000 };
    let mon = MONTHS.iter().position(|m| parts[5].to_lowercase().starts_with(m)).map(|i| i as u32 + 1);
    let day: Option<u32> = parts[6].parse().ok();
    let mtime = match (mon, day) {
        (Some(m), Some(d)) => {
            if let Some((hh, mm)) = parts[7].split_once(':') {
                let now = chrono::Local::now();
                let y = chrono::Datelike::year(&now);
                let (hh, mm) = (hh.parse().unwrap_or(0), mm.parse().unwrap_or(0));
                local_ts(y, m, d, hh, mm).map(|t| if t > now.timestamp() + 86400 { local_ts(y - 1, m, d, hh, mm).unwrap_or(t) } else { t })
            } else { parts[7].parse().ok().and_then(|y| local_ts(y, m, d, 0, 0)) }
        }
        _ => None,
    };
    Some((name, typ == b'd', parts[4].parse().unwrap_or(0), mtime, mode, target))
}

fn parse_mdtm(v: &str) -> Option<i64> {
    chrono::NaiveDateTime::parse_from_str(v.get(..14)?, "%Y%m%d%H%M%S").ok().map(|n| n.and_utc().timestamp())
}

pub fn parent(inner: &str) -> String {
    let t = inner.trim_end_matches('/');
    match t.rfind('/') { Some(0) | None => "/".into(), Some(i) => t[..i].to_string() }
}
pub fn join(inner: &str, name: &str) -> String { if inner.ends_with('/') { format!("{inner}{name}") } else { format!("{inner}/{name}") } }

impl Conn {
    /// FTP commands are lines: a file name with a line break would start a command of its own.
    fn check_name(&self, path: &str) -> Result<(), String> {
        if matches!(self, Conn::Ftp(_)) && path.contains(['\r', '\n']) { return Err(format!("FTP cannot handle file names with line breaks: {path:?}")); }
        Ok(())
    }
    fn ftp_is_dir(s: &mut NativeTlsFtpStream, path: &str) -> bool {
        let cur = s.pwd().unwrap_or_else(|_| "/".into());
        let r = s.cwd(path).is_ok();
        let _ = s.cwd(&cur);
        r
    }
    pub fn list(&mut self, inner: &str) -> Result<Vec<Entry>, String> {
        let inner = if inner.is_empty() { "/" } else { inner };
        self.check_name(inner)?;
        let mut out = Vec::new();
        match self {
            Conn::Ftp(s) => {
                match s.mlsd(Some(inner)) {
                    Ok(lines) => for line in lines {
                        let Some((facts, name)) = line.split_once(' ') else { continue };
                        let mut t = String::new(); let mut size = 0; let mut mt = None; let mut um = None;
                        for f in facts.split(';') {
                            if let Some((k, v)) = f.split_once('=') {
                                match k.to_lowercase().as_str() { "type" => t = v.to_lowercase(), "size" => size = v.parse().unwrap_or(0),
                                    "modify" => mt = parse_mdtm(v), "unix.mode" => um = u32::from_str_radix(v, 8).ok(), _ => {} }
                            }
                        }
                        if t == "cdir" || t == "pdir" || !valid_name(name) { continue; }
                        // "OS.unix=slink:<target>" / "OS.unix=symlink": a link; recursive delete must not follow it
                        let is_link = t.starts_with("os.unix=slink") || t.starts_with("os.unix=symlink");
                        let target = is_link.then(|| t.split_once(':').map(|x| x.1.to_string()).unwrap_or_default());
                        let is_dir = if is_link { Self::ftp_is_dir(s, &join(inner, name)) } else { t == "dir" };
                        let mode = um.unwrap_or(if is_dir { 0o755 } else { 0o644 }) | if is_dir { 0o040000 } else { 0o100000 };
                        out.push(Entry { name: name.to_string(), is_dir, size: if is_dir { 0 } else { size }, mtime: mt, mode: Some(mode), path: join(inner, name), is_link, link_target: target, ..Default::default() });
                    },
                    Err(_) => {
                        s.cwd(inner).map_err(|e| e.to_string())?;
                        let lines = s.list(Some("-a")).or_else(|_| s.list(None)).map_err(|e| e.to_string())?;
                        for line in lines {
                            let Some((name, mut is_dir, size, mtime, mode, target)) = parse_list_line(&line) else { continue };
                            if !valid_name(&name) { continue; }
                            if target.is_some() { is_dir = Self::ftp_is_dir(s, &join(inner, &name)); }
                            out.push(Entry { path: join(inner, &name), name, is_dir, size: if is_dir { 0 } else { size }, mtime, mode: Some(mode), is_link: target.is_some(), link_target: target, ..Default::default() });
                        }
                    }
                }
            }
            Conn::Sftp(sftp) => {
                for (p, st) in sftp.readdir(Path::new(inner)).map_err(|e| e.to_string())? {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if !valid_name(&name) { continue; }
                    let path = join(inner, &name);
                    let is_link = st.file_type().is_symlink();
                    let (st2, broken) = if is_link { match sftp.stat(Path::new(&path)) { Ok(s) => (s, false), Err(_) => (st.clone(), true) } } else { (st.clone(), false) };
                    let target = is_link.then(|| sftp.readlink(Path::new(&path)).map(|t| t.to_string_lossy().into_owned()).unwrap_or_default());
                    let is_dir = st2.is_dir();
                    out.push(Entry { name, is_dir, size: if is_dir { 0 } else { st2.size.unwrap_or(0) }, mtime: st2.mtime.map(|m| m as i64), mode: st.perm, path, is_link, link_target: target, broken, dir_size: None });
                }
            }
        }
        Ok(out)
    }
    pub fn is_dir(&mut self, path: &str) -> bool {
        match self { Conn::Ftp(s) => Self::ftp_is_dir(s, path), Conn::Sftp(sftp) => sftp.stat(Path::new(path)).map(|s| s.is_dir()).unwrap_or(false) }
    }
    pub fn exists(&mut self, path: &str) -> Option<Entry> {
        let p = parent(path);
        let n = path.rsplit('/').next().unwrap_or("");
        self.list(&p).ok()?.into_iter().find(|e| e.name == n)
    }
    pub fn download(&mut self, remote: &str, local: &str, progress: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
        self.check_name(remote)?;
        let mut f = std::fs::File::create(local).map_err(|e| format!("{local}: {e}"))?;
        let mut copy = |r: &mut dyn Read| -> Result<(), String> {
            let mut buf = vec![0u8; 1 << 16];
            loop { let n = r.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { return Ok(()); } f.write_all(&buf[..n]).map_err(|e| e.to_string())?; if !progress(n as u64) { return Err("Cancelled".into()); } }
        };
        match self {
            Conn::Ftp(s) => {
                let mut res = Ok(());
                s.retr(remote, |r| { res = copy(r); Ok(()) }).map_err(|e| e.to_string())?;
                res
            }
            Conn::Sftp(sftp) => { let mut r = sftp.open(Path::new(remote)).map_err(|e| e.to_string())?; copy(&mut r) }
        }
    }
    pub fn upload(&mut self, local: &str, remote: &str, progress: &mut dyn FnMut(u64) -> bool) -> Result<(), String> {
        self.check_name(remote)?;
        let mut f = std::fs::File::open(local).map_err(|e| format!("{local}: {e}"))?;
        struct P<'a, R: Read> { r: R, p: &'a mut dyn FnMut(u64) -> bool }
        impl<R: Read> Read for P<'_, R> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = self.r.read(b)?;
                if !(self.p)(n as u64) { return Err(std::io::Error::other("Cancelled")); }
                Ok(n)
            }
        }
        let mut pr = P { r: &mut f, p: progress };
        match self {
            Conn::Ftp(s) => { s.put_file(remote, &mut pr).map_err(|e| e.to_string())?; }
            Conn::Sftp(sftp) => { let mut w = sftp.create(Path::new(remote)).map_err(|e| e.to_string())?; std::io::copy(&mut pr, &mut w).map_err(|e| e.to_string())?; }
        }
        Ok(())
    }
    pub fn mkdir(&mut self, path: &str) -> Result<(), String> {
        self.check_name(path)?;
        let r = match self { Conn::Ftp(s) => s.mkdir(path).map_err(|e| e.to_string()), Conn::Sftp(sftp) => sftp.mkdir(Path::new(path), 0o755).map_err(|e| e.to_string()) };
        if r.is_err() && self.is_dir(path) { return Ok(()); }
        r
    }
    pub fn delete(&mut self, path: &str, is_dir: bool) -> Result<(), String> {
        self.check_name(path)?;
        if is_dir {
            for e in self.list(path)? { self.delete(&e.path, e.is_dir && !e.is_link)?; }
            return match self { Conn::Ftp(s) => s.rmdir(path).map_err(|e| e.to_string()), Conn::Sftp(sftp) => sftp.rmdir(Path::new(path)).map_err(|e| e.to_string()) };
        }
        match self { Conn::Ftp(s) => s.rm(path).map_err(|e| e.to_string()), Conn::Sftp(sftp) => sftp.unlink(Path::new(path)).map_err(|e| e.to_string()) }
    }
    pub fn rename(&mut self, src: &str, dst: &str) -> Result<(), String> {
        self.check_name(src)?; self.check_name(dst)?;
        match self { Conn::Ftp(s) => s.rename(src, dst).map_err(|e| e.to_string()), Conn::Sftp(sftp) => sftp.rename(Path::new(src), Path::new(dst), None).map_err(|e| e.to_string()) }
    }
    /// All entries below path (dirs before their contents).
    pub fn walk(&mut self, path: &str, out: &mut Vec<Entry>, stop: &dyn Fn() -> bool) -> Result<(), String> {
        for e in self.list(path)? {
            if stop() { return Err("Cancelled".into()); }
            let d = e.is_dir && !e.is_link; let p = e.path.clone();
            out.push(e);
            if d { self.walk(&p, out, stop)?; }
        }
        Ok(())
    }
    pub fn alive(&mut self) -> bool { match self { Conn::Ftp(s) => s.noop().is_ok(), Conn::Sftp(s) => s.realpath(Path::new(".")).is_ok() } }
    pub fn quit(self) { if let Conn::Ftp(mut s) = self { let _ = s.quit(); } }
}

pub struct RemoteFs { pub spec: RemoteSpec, conn: RefCell<Option<Conn>>, /// Folder read in the background, for the next `list`.
    ready: RefCell<Option<(String, Vec<Entry>)>> }

impl RemoteFs {
    pub fn with<R>(&self, f: impl FnOnce(&mut Conn) -> Result<R, String>) -> Result<R, String> {
        let mut c = self.conn.borrow_mut();
        let alive = match c.as_mut() { Some(Conn::Ftp(s)) => s.noop().is_ok(), Some(Conn::Sftp(sftp)) => sftp.realpath(Path::new(".")).is_ok(), None => false };
        if !alive { *c = Some(self.spec.connect()?); }
        let r = f(c.as_mut().unwrap());
        if r.is_err() && let Some(Conn::Ftp(s)) = c.as_mut() && s.noop().is_err() { *c = None; }
        r
    }
    pub fn list(&self, inner: &str, show_hidden: bool) -> Result<Vec<Entry>, String> {
        let ready = self.ready.borrow_mut().take().filter(|r| r.0 == inner);
        let mut v = match ready { Some(r) => r.1, None => self.with(|c| c.list(inner))? };
        if !show_hidden { v.retain(|e| !e.name.starts_with('.')); }
        Ok(v)
    }
    pub fn display(&self, inner: &str) -> String { format!("{}{}", self.spec.base_url(), percent_encode(if inner.is_empty() { "/" } else { inner }, true)) }
    pub fn close(&self) { if let Some(c) = self.conn.borrow_mut().take() { c.quit(); } }
}

/// Download a file to a temporary folder over a connection of its own; returns its path there.
pub fn fetch_temp(spec: &RemoteSpec, inner: &str, step: crate::fileops::Step) -> Result<String, String> {
    let d = crate::archive::tempdir_in(None)?;
    let name = local_name(inner.rsplit('/').next().unwrap_or("file"));
    let local = crate::util::join(&d, &name);
    step(&name, 0)?;
    let mut c = spec.connect()?;
    let mut stop = false;
    let r = c.download(inner, &local, &mut |n| { stop = step(&name, n).is_err(); !stop });
    c.quit();
    if stop || r.is_err() { let _ = std::fs::remove_dir_all(&d); }
    if stop { return Err("Cancelled".into()); }
    r.map(|_| local)
}

/// A connection to this server is open.
pub fn is_connected(spec: &RemoteSpec) -> bool { CONNS.with(|c| c.borrow().iter().any(|x| x.spec.key() == spec.key())) }
/// Use a connection made in the background for the panels.
pub fn register(spec: RemoteSpec, conn: Conn) {
    if is_connected(&spec) { conn.quit(); return; }
    CONNS.with(|c| c.borrow_mut().push(Rc::new(RemoteFs { spec, conn: RefCell::new(Some(conn)), ready: RefCell::new(None) })));
}
/// The open connection to a server, to be used in the background; `give` brings it back.
pub fn take(spec: &RemoteSpec) -> Option<Conn> { CONNS.with(|c| c.borrow().iter().find(|x| x.spec.key() == spec.key()).and_then(|x| x.conn.borrow_mut().take())) }
pub fn give(spec: &RemoteSpec, conn: Conn, inner: &str, entries: Vec<Entry>) {
    let known = CONNS.with(|c| c.borrow().iter().find(|x| x.spec.key() == spec.key()).cloned());
    let fs = known.unwrap_or_else(|| { let f = Rc::new(RemoteFs { spec: spec.clone(), conn: RefCell::new(None), ready: RefCell::new(None) }); CONNS.with(|c| c.borrow_mut().push(f.clone())); f });
    *fs.conn.borrow_mut() = Some(conn);
    *fs.ready.borrow_mut() = Some((inner.to_string(), entries));
}
pub fn put_back(spec: &RemoteSpec, conn: Conn) { if let Some(x) = CONNS.with(|c| c.borrow().iter().find(|x| x.spec.key() == spec.key()).cloned()) { *x.conn.borrow_mut() = Some(conn); } else { conn.quit(); } }
/// The folder was already read in the background.
pub fn is_ready(spec: &RemoteSpec, inner: &str) -> bool { CONNS.with(|c| c.borrow().iter().any(|x| x.spec.key() == spec.key() && x.ready.borrow().as_ref().is_some_and(|r| r.0 == inner))) }

thread_local! { static CONNS: RefCell<Vec<Rc<RemoteFs>>> = const { RefCell::new(Vec::new()) }; }

pub fn connections() -> Vec<Rc<RemoteFs>> { CONNS.with(|c| c.borrow().clone()) }
pub fn unregister(fs: &Rc<RemoteFs>) { fs.close(); CONNS.with(|c| c.borrow_mut().retain(|x| !Rc::ptr_eq(x, fs))); }

pub fn parse_url(location: &str) -> Result<(RemoteSpec, String), String> {
    let (scheme, rest) = location.split_once("://").ok_or("bad url")?;
    let kind = match scheme.to_lowercase().as_str() { "ftp" => Kind::Ftp, "ftps" => Kind::Ftps, "sftp" => Kind::Sftp, _ => return Err("bad url".into()) };
    let (auth_host, path) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "/") };
    let (auth, hostport) = match auth_host.rfind('@') { Some(i) => (Some(&auth_host[..i]), &auth_host[i + 1..]), None => (None, auth_host) };
    let (user, password) = match auth { Some(a) => match a.split_once(':') { Some((u, p)) => (percent_decode(u), percent_decode(p)), None => (percent_decode(a), String::new()) }, None => (String::new(), String::new()) };
    let def = if kind == Kind::Sftp { 22 } else { 21 };
    let (host, port) = if let Some(r) = hostport.strip_prefix('[') {
        // IPv6 literal: [::1] or [::1]:2222
        let (h, after) = r.split_once(']').ok_or("bad url")?;
        (h.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(def))
    } else {
        match hostport.rsplit_once(':') { Some((h, p)) => match p.parse() { Ok(p) => (h.to_string(), p), Err(_) => (hostport.to_string(), def) }, None => (hostport.to_string(), def) }
    };
    let user = if !user.is_empty() { user } else if kind == Kind::Sftp { std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default() } else { "anonymous".into() };
    let mut inner = crate::util::normpath(&percent_decode(path)).replace('\\', "/");
    if !inner.starts_with('/') { inner = format!("/{inner}"); }
    if inner == "//" { inner = "/".into(); }
    Ok((RemoteSpec { kind, host, port, user, password }, inner))
}

pub fn resolve(location: &str) -> Result<(Rc<RemoteFs>, String), String> {
    let (spec, inner) = parse_url(location)?;
    let key = spec.key();
    if let Some(fs) = CONNS.with(|c| c.borrow().iter().find(|x| x.spec.key() == key).cloned()) { return Ok((fs, inner)); }
    let fs = Rc::new(RemoteFs { spec, conn: RefCell::new(None), ready: RefCell::new(None) });
    fs.with(|_| Ok(()))?;
    CONNS.with(|c| c.borrow_mut().push(fs.clone()));
    Ok((fs, inner))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percent_roundtrip() {
        for x in ["plain", "a b/c", "p@ss:w%rd", "ümlaut"] { assert_eq!(percent_decode(&percent_encode(x, false)), x); }
        assert!(!percent_encode("a@b:c", false).contains(['@', ':']));
    }
    #[test]
    fn list_lines() {
        let (n, d, size, _, mode, _) = parse_list_line("-rw-r--r--   1 bob      users        1234 Jan  5  2020 1234 users.txt").unwrap();
        assert_eq!((n.as_str(), d, size, mode & 0o777), ("1234 users.txt", false, 1234, 0o644));
        let (n, _, _, _, _, t) = parse_list_line("lrwxrwxrwx 1 a a 3 Jan 5 2020 x y -> z").unwrap();
        assert_eq!((n.as_str(), t.as_deref()), ("x y", Some("z")));
        assert!(parse_list_line("total 12").is_none());
    }
    #[test]
    fn names_from_the_server_stay_in_the_folder() {
        assert_eq!(local_name("a/../../b"), "a/b");
        assert!(!valid_name("../x") && !valid_name("..") && !valid_name("a/b") && valid_name("..a"));
    }
    #[test]
    fn urls() {
        let (s, p) = parse_url("sftp://bob:p%40ss@example.com:2222/home/bob").unwrap();
        assert!(s.kind == Kind::Sftp);
        assert_eq!((s.user.as_str(), s.password.as_str(), s.host.as_str(), s.port, p.as_str()), ("bob", "p@ss", "example.com", 2222, "/home/bob"));
        let (s, p) = parse_url("ftp://example.com").unwrap();
        assert_eq!((s.user.as_str(), s.port, p.as_str()), ("anonymous", 21, "/"));
        let (s, _) = parse_url("ftps://u@host/x").unwrap();
        assert!(s.kind == Kind::Ftps);
        let (s, _) = parse_url("sftp://u@[::1]/").unwrap();
        assert_eq!((s.host.as_str(), s.port), ("::1", 22));
        let (s, _) = parse_url("sftp://u@[fe80::1]:2200/").unwrap();
        assert_eq!((s.host.as_str(), s.port), ("fe80::1", 2200));
        let (_, p) = parse_url("sftp://u@h/a/../b/./c").unwrap();
        assert_eq!(p, "/b/c");
        assert!(parse_url("http://x").is_err());
        assert!(parse_url("nope").is_err());
    }
}
