//! Windows shares (\\server\share): the computers in the network, the shares of a computer, connecting to them.
//! Windows opens them itself; on Linux GVfs (the `gio` program) mounts them, then they are ordinary folders.
use crate::{config, i18n::tr, util, vfs::{Entry, Fs}};
use std::{cell::RefCell, collections::HashMap, time::{Duration, Instant}};

/// The list of all computers.
pub const ROOT: &str = if cfg!(windows) { "\\\\" } else { "smb://" };

/// A place in the network. No server: all computers. No share: the shares of the server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place { pub server: String, pub share: String, pub rest: Vec<String> }

// Windows asks for name and password itself
#[cfg_attr(windows, allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub enum NetError {
    /// Name and password are needed (or were wrong).
    Login,
    /// The system cannot do this (Linux without GVfs).
    Unsupported,
    /// Message, empty if the user cancelled.
    Other(String),
}
#[cfg_attr(windows, allow(dead_code))]
pub struct Login { pub user: String, pub password: String }
/// What [`fetch`] found: names of computers or shares, or the folder of a share.
pub enum Found { Names(Vec<String>), Folder(String) }

/// \\server\share\folder, //server/share or smb://server/share. None for everything else.
pub fn parse(loc: &str) -> Option<Place> {
    let t = loc.trim();
    let sep = |c: char| c == '/' || c == '\\';
    let (text, url) = match t.get(..6) {
        Some(p) if p.eq_ignore_ascii_case("smb://") => (crate::remote::percent_decode(&t[6..]), true),
        _ => { if !(t.starts_with(sep) && t[1..].starts_with(sep)) { return None; } (t[2..].to_string(), false) }
    };
    let mut parts = text.split(sep).filter(|p| !p.is_empty()).map(String::from);
    let mut server = parts.next().unwrap_or_default();
    // \\?\C:\… and \\.\pipe are no computers
    if server == "?" || server == "." { return None; }
    // on Linux //tmp/x is the same as /tmp/x
    if !cfg!(windows) && !url && t.starts_with('/') && (server.is_empty() || std::path::Path::new("/").join(&server).exists()) { return None; }
    if url && let Some((_, s)) = server.rsplit_once('@') { server = s.to_string(); }
    Some(Place { server, share: parts.next().unwrap_or_default(), rest: parts.collect() })
}

impl Place {
    pub fn location(&self) -> String {
        let all = [&self.server, &self.share].into_iter().chain(&self.rest).filter(|p| !p.is_empty()).map(|s| s.as_str());
        if cfg!(windows) { format!("{ROOT}{}", all.collect::<Vec<_>>().join("\\")) }
        else { format!("{ROOT}{}", all.map(|p| crate::remote::percent_encode(p, false)).collect::<Vec<_>>().join("/")) }
    }
    /// For messages.
    pub fn name(&self) -> String { if self.server.is_empty() { tr("Network") } else { format!("\\\\{}{}{}", self.server, if self.share.is_empty() { "" } else { "\\" }, self.share) } }
    fn key(&self) -> String { format!("{}\\{}", self.server, self.share).to_lowercase() }
}

/// Location of the list of shares of a server (empty: of all computers).
pub fn location_of(server: &str) -> String {
    if server.starts_with(ROOT) { return server.to_string(); }
    Place { server: server.to_string(), ..Default::default() }.location()
}

type Known<T> = RefCell<HashMap<String, (Instant, T)>>;
thread_local! {
    static NAMES: Known<Vec<String>> = Default::default();
    static FOLDERS: Known<String> = Default::default();
}

/// Can it be shown right away, or does it have to be read in the background first?
pub fn is_ready(p: &Place) -> bool {
    if p.share.is_empty() { return NAMES.with(|n| n.borrow().get(&p.key()).is_some_and(|x| x.0.elapsed() < Duration::from_secs(10))); }
    FOLDERS.with(|f| f.borrow().get(&p.key()).is_some_and(|x| x.0.elapsed() < Duration::from_secs(60)))
}
/// Keep what was read.
pub fn give(p: &Place, found: Found) {
    let now = Instant::now();
    match found {
        Found::Names(v) => { NAMES.with(|n| n.borrow_mut().insert(p.key(), (now, v))); }
        Found::Folder(d) => { FOLDERS.with(|f| f.borrow_mut().insert(p.key(), (now, d))); }
    }
    // computers used before are listed even if the network does not show them
    if !p.server.is_empty() && !config::strings("net_servers").iter().any(|s| s.eq_ignore_ascii_case(&p.server)) { config::push_history("net_servers", &p.server, 20); config::save(); }
}
/// Read the list again next time.
pub fn forget(server: &str) { NAMES.with(|n| n.borrow_mut().remove(&Place { server: server.into(), ..Default::default() }.key())); }

/// Ask the network. This may take long: call it on another thread.
pub fn fetch(p: &Place, login: Option<&Login>) -> Result<Found, NetError> {
    if p.server.is_empty() { return sys::computers().map(Found::Names); }
    if p.share.is_empty() { return sys::shares(&p.server, login).map(Found::Names); }
    sys::open_share(p, login).map(Found::Folder)
}

pub fn error_text(e: &NetError) -> String {
    match e {
        NetError::Login => tr("Authentication failed"),
        NetError::Unsupported => tr("Windows shares need GVfs. Please install the packages gvfs, gvfs-smb (gvfs-backends) and gvfs-fuse."),
        NetError::Other(m) => m.clone(),
    }
}

/// File system and folder of a network place; reads it now if that was not done before.
pub fn resolve(p: &Place) -> Result<(Fs, String), String> {
    if p.share.is_empty() { return Ok((Fs::Network, p.server.clone())); }
    let known = FOLDERS.with(|f| f.borrow().get(&p.key()).map(|x| x.1.clone()));
    let base = match known {
        Some(b) => b,
        None => match fetch(p, None) { Ok(Found::Folder(d)) => { give(p, Found::Folder(d.clone())); d } Ok(_) => String::new(), Err(e) => return Err(error_text(&e)) },
    };
    crate::vfs::resolve_path(&p.rest.iter().fold(base, |a, b| util::join(&a, b)))
}

/// Computers or shares as entries of a panel.
pub fn list(server: &str) -> Result<Vec<Entry>, String> {
    let p = Place { server: server.to_string(), ..Default::default() };
    let known = NAMES.with(|n| n.borrow().get(&p.key()).map(|x| x.1.clone()));
    let mut names = match known {
        Some(n) => n,
        None => match fetch(&p, None) { Ok(Found::Names(n)) => { give(&p, Found::Names(n.clone())); n } Ok(_) => vec![], Err(e) => return Err(error_text(&e)) },
    };
    if server.is_empty() { names.extend(config::strings("net_servers")); }
    let mut seen = std::collections::HashSet::new();
    names.retain(|n| seen.insert(n.to_lowercase()));
    if server.is_empty() && names.is_empty() { return Err(tr("No computers were found in the network. A computer can also be opened by its name: type \\\\server into the command line.")); }
    Ok(names.into_iter().map(|n| {
        let to = if server.is_empty() { Place { server: n.clone(), ..Default::default() } } else { Place { server: server.to_string(), share: n.clone(), rest: vec![] } };
        Entry { name: n, is_dir: true, path: to.location(), ..Default::default() }
    }).collect())
}

/// Above the top folder of a share: location of the list of shares and the name to select there.
pub fn above(dir: &str) -> Option<(String, String)> {
    let p = if cfg!(windows) { if !util::is_root(dir) { return None; } parse(dir)? } else { mounted_as(dir)? };
    if p.share.is_empty() { return None; }
    let share = NAMES.with(|n| n.borrow().get(&Place { share: String::new(), ..p.clone() }.key()).and_then(|x| x.1.iter().find(|s| s.eq_ignore_ascii_case(&p.share)).cloned())).unwrap_or(p.share);
    Some((location_of(&p.server), share))
}

/// The share mounted at `dir`: one opened here, or a folder of GVfs (…/gvfs/smb-share:server=nas,share=public).
fn mounted_as(dir: &str) -> Option<Place> {
    let of = |server: &str, share: &str| Place { server: server.to_string(), share: share.to_string(), rest: vec![] };
    if let Some(k) = FOLDERS.with(|f| f.borrow().iter().find(|x| x.1.1 == dir).map(|x| x.0.clone())) { let (a, b) = k.split_once('\\')?; return Some(of(a, b)); }
    if util::parent_dir(dir) != util::gvfs_dir() { return None; }
    let name = util::basename(dir);
    let mut fields = name.strip_prefix("smb-share:")?.split(',').filter_map(|f| f.split_once('=')).collect::<HashMap<_, _>>();
    Some(of(&crate::remote::percent_decode(fields.remove("server")?), &crate::remote::percent_decode(fields.remove("share")?)))
}

/// Searches that run at the same time. The system may take very long for one of them, or never come back: then the
/// others still count, and what it finds later is there the next time.
#[cfg(any(windows, test))]
mod search {
    use std::{sync::Mutex, time::{Duration, Instant}};
    pub type Source = fn(&dyn Fn(String));
    /// What was found (with the number of the source) and the sources still running.
    pub struct State { found: Vec<(usize, String)>, running: Vec<usize> }
    impl State { pub const fn new() -> Self { State { found: Vec::new(), running: Vec::new() } } }

    pub fn gather(state: &'static Mutex<State>, sources: &[Source], limit: Duration) -> Vec<String> {
        let mut started = Vec::new();
        for (i, f) in sources.iter().copied().enumerate() {
            let mut s = state.lock().unwrap();
            // still busy since the last time: do not start it again, do not wait for it
            if s.running.contains(&i) { continue; }
            s.running.push(i); s.found.retain(|x| x.0 != i);
            started.push(i);
            std::thread::spawn(move || {
                f(&|name| state.lock().unwrap().found.push((i, name)));
                state.lock().unwrap().running.retain(|x| *x != i);
            });
        }
        let t = Instant::now();
        while t.elapsed() < limit && state.lock().unwrap().running.iter().any(|i| started.contains(i)) { std::thread::sleep(Duration::from_millis(20)); }
        state.lock().unwrap().found.iter().map(|x| x.1.clone()).collect()
    }

    #[test]
    fn a_search_that_hangs_does_not_block_the_list() {
        static S: Mutex<State> = Mutex::new(State::new());
        let sources: [Source; 2] = [|f| f("a".into()), |f| { f("b".into()); std::thread::sleep(Duration::from_secs(5)); }];
        let t = Instant::now();
        let mut v = gather(&S, &sources, Duration::from_millis(300)); v.sort();
        assert_eq!(v, ["a", "b"]);
        // the second time it is not waited for at all
        let mut v = gather(&S, &sources, Duration::from_secs(60)); v.sort();
        assert_eq!(v, ["a", "b"]);
        assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    }
}

/// Can networks be browsed here at all?
pub fn available() -> bool {
    static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !cfg!(test) && (cfg!(windows) || *A.get_or_init(|| config::which("gio").is_some()))
}

// ---------------------------------------------------------------- Windows

#[cfg(all(windows, not(test)))]
mod sys {
    use super::{search::{gather, Source, State}, Login, NetError, Place};
    use windows::{core::{PCWSTR, PWSTR}, Win32::{Foundation::*, NetworkManagement::WNet::*, System::Com::*, UI::{Shell::*, WindowsAndMessaging::GetForegroundWindow}}};

    fn message(code: u32) -> NetError {
        if code == ERROR_CANCELLED.0 { return NetError::Other(String::new()); }
        NetError::Other(std::io::Error::from_raw_os_error(code as i32).to_string())
    }
    /// Errors that go away with another name or password.
    fn wants_login(code: u32) -> bool {
        [ERROR_ACCESS_DENIED, ERROR_LOGON_FAILURE, ERROR_INVALID_PASSWORD, ERROR_ACCOUNT_RESTRICTION, ERROR_PASSWORD_EXPIRED, ERROR_BAD_USERNAME, ERROR_NO_SUCH_USER].iter().any(|e| e.0 == code)
    }

    /// Let Windows connect. It asks for name and password in its own window if they are needed.
    fn connect(remote: &str) -> Result<(), NetError> {
        let mut name: Vec<u16> = remote.encode_utf16().chain([0]).collect();
        let r = NETRESOURCEW { dwType: RESOURCETYPE_ANY, lpRemoteName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        let e = unsafe { WNetAddConnection3W(Some(GetForegroundWindow()), &r, PCWSTR::null(), PCWSTR::null(), CONNECT_INTERACTIVE) };
        if e == NO_ERROR { Ok(()) } else { Err(message(e.0)) }
    }

    /// Remote names of a network enumeration.
    fn enumerate(scope: NET_RESOURCE_SCOPE, container: Option<&str>) -> Result<Vec<String>, u32> {
        let mut name: Vec<u16> = container.unwrap_or("").encode_utf16().chain([0]).collect();
        let r = NETRESOURCEW { dwScope: RESOURCE_GLOBALNET, dwType: RESOURCETYPE_DISK, dwUsage: RESOURCEUSAGE_CONTAINER.0, lpRemoteName: PWSTR(name.as_mut_ptr()), ..Default::default() };
        let mut h = HANDLE::default();
        let e = unsafe { WNetOpenEnumW(scope, RESOURCETYPE_DISK, WNET_OPEN_ENUM_USAGE(0), container.map(|_| &r as *const _), &mut h) };
        if e != NO_ERROR { return Err(e.0); }
        let mut out = Vec::new();
        let mut buf = vec![0u64; 8192];
        let res = loop {
            let (mut n, mut size) = (u32::MAX, (buf.len() * 8) as u32);
            let e = unsafe { WNetEnumResourceW(h, &mut n, buf.as_mut_ptr().cast(), &mut size) };
            if e == ERROR_NO_MORE_ITEMS { break Ok(()); }
            if e == ERROR_MORE_DATA { let need = (size as usize / 8 + 1).max(buf.len() * 2); if need > 1 << 21 { break Err(e.0); } buf.resize(need, 0); continue; }
            if e != NO_ERROR { break Err(e.0); }
            // the system wrote `n` structures to the start of the buffer
            for x in unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<NETRESOURCEW>(), n as usize) } {
                if !x.lpRemoteName.is_null() && let Ok(s) = unsafe { x.lpRemoteName.to_string() } { out.push(s); }
            }
        };
        unsafe { let _ = WNetCloseEnum(h); }
        res.map(|_| out)
    }

    /// The computers Explorer shows under "Network".
    fn network_folder(found: &dyn Fn(String)) -> windows::core::Result<()> {
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_NetworkFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let (mut one, mut n) = ([None], 0);
                items.Next(&mut one, Some(&mut n))?;
                let (1, Some(i)) = (n, one[0].take()) else { break };
                // media players and routers have no name that starts with \\
                let Ok(p) = i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) else { continue };
                if let Ok(s) = p.to_string() { found(s); }
                CoTaskMemFree(Some(p.0.cast()));
            }
        }
        Ok(())
    }

    pub fn computers() -> Result<Vec<String>, NetError> {
        static STATE: std::sync::Mutex<State> = std::sync::Mutex::new(State::new());
        // the network folder can take minutes or hang; besides it the servers of connected drives and the workgroup
        let sources: [Source; 4] = [
            |found| {
                let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                let _ = network_folder(found);
                if com { unsafe { CoUninitialize(); } }
            },
            |found| enumerate(RESOURCE_CONNECTED, None).unwrap_or_default().into_iter().for_each(found),
            |found| enumerate(RESOURCE_REMEMBERED, None).unwrap_or_default().into_iter().for_each(found),
            |found| enumerate(RESOURCE_CONTEXT, None).unwrap_or_default().into_iter().for_each(found),
        ];
        let all = gather(&STATE, &sources, std::time::Duration::from_secs(8));
        let mut names: Vec<String> = all.iter().filter_map(|x| super::parse(x)).map(|p| p.server).filter(|s| !s.is_empty()).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        Ok(names)
    }

    pub fn shares(server: &str, _: Option<&Login>) -> Result<Vec<String>, NetError> {
        let name = format!("\\\\{server}");
        let list = match enumerate(RESOURCE_GLOBALNET, Some(&name)) {
            Err(e) if wants_login(e) => { connect(&format!("{name}\\IPC$"))?; enumerate(RESOURCE_GLOBALNET, Some(&name)) }
            r => r,
        };
        Ok(list.map_err(message)?.iter().filter_map(|x| super::parse(x)).map(|p| p.share).filter(|s| !s.is_empty()).collect())
    }

    pub fn open_share(p: &Place, _: Option<&Login>) -> Result<String, NetError> {
        let root = format!("\\\\{}\\{}", p.server, p.share);
        let full = p.location();
        // some users may only open a folder below the share, not the share itself
        let look = || std::fs::metadata(&full).or_else(|_| std::fs::metadata(format!("{root}\\"))).map(|_| ()).map_err(|e| e.raw_os_error().unwrap_or(0) as u32);
        if let Err(e) = look() {
            if !wants_login(e) { return Err(message(e)); }
            connect(&root)?;
            look().map_err(message)?;
        }
        Ok(format!("{root}\\"))
    }
}

// ---------------------------------------------------------------- Linux

#[cfg(all(unix, not(test)))]
mod sys {
    use super::{gio, Login, NetError, Place};
    pub fn computers() -> Result<Vec<String>, NetError> { gio::computers("gio") }
    pub fn shares(server: &str, login: Option<&Login>) -> Result<Vec<String>, NetError> { gio::shares("gio", server, login) }
    pub fn open_share(p: &Place, login: Option<&Login>) -> Result<String, NetError> { gio::open_share("gio", p, login) }
}

#[cfg(unix)]
mod gio {
    use super::{parse, Login, NetError, Place};
    use std::{io::{Read, Write}, process::{Command, Stdio}, sync::{mpsc, Arc, Mutex}, time::{Duration, Instant}};

    /// Time for the search for computers: GVfs may wait very long for a network that does not answer.
    const SEARCH: Duration = Duration::from_secs(8);
    /// Time for one question to a computer.
    const ANSWER: Duration = Duration::from_secs(30);

    fn no_answer() -> NetError { NetError::Other(crate::i18n::tr("The network does not answer.")) }
    fn command(exe: &str, args: &[&str]) -> Command {
        let mut c = Command::new(exe);
        // the answers are read here: always in English
        c.args(args).env("LC_ALL", "C.UTF-8").env_remove("LANGUAGE").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }
    fn failed(text: &str) -> NetError {
        let l = text.to_lowercase();
        if l.contains("not supported") || l.contains("implement mount") { return NetError::Unsupported; }
        if l.contains("permission denied") || l.contains("password") || l.contains("logon failure") { return NetError::Login; }
        // "gio: smb://nas/x: message"
        NetError::Other(text.trim().strip_prefix("gio: ").unwrap_or(text.trim()).to_string())
    }
    /// Output of the program. It is stopped at `end`; what it has written until then counts.
    fn run(exe: &str, args: &[&str], end: Instant) -> Result<String, NetError> {
        fn read(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
            std::thread::spawn(move || { let mut v = Vec::new(); let _ = from.read_to_end(&mut v); String::from_utf8_lossy(&v).into_owned() })
        }
        let mut child = command(exe, args).spawn().map_err(|_| NetError::Unsupported)?;
        let (out, err) = (read(child.stdout.take().unwrap()), read(child.stderr.take().unwrap()));
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
                _ => { let _ = child.kill(); let _ = child.wait(); break None; }
            }
        };
        let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        match status {
            Some(s) if s.success() => Ok(out),
            Some(_) => Err(failed(&err)),
            None if out.is_empty() => Err(no_answer()),
            None => Ok(out),
        }
    }

    /// (name, place) of the lines of `gio list -a standard::target-uri`: "name ⇥ size ⇥ (type) ⇥ standard::target-uri=smb://…"
    fn targets(text: &str) -> Vec<(String, Place)> {
        text.lines().filter_map(|l| {
            let uri = l.split_once("standard::target-uri=")?.1.trim();
            Some((l.split('\t').next()?.to_string(), parse(uri)?))
        }).collect()
    }
    fn list(exe: &str, uri: &str, end: Instant) -> Result<Vec<(String, Place)>, NetError> { run(exe, &["list", "-a", "standard::target-uri", uri], end).map(|t| targets(&t)) }

    /// Mount a share. `gio` asks for user, domain and password on its output; the answers go to its input.
    pub fn mount(exe: &str, uri: &str, login: Option<&Login>, limit: Duration) -> Result<(), NetError> {
        let mut child = command(exe, &["mount", uri]).stdin(Stdio::piped()).spawn().map_err(|_| NetError::Unsupported)?;
        let (mut to, mut from, mut err) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let errors = std::thread::spawn(move || { let mut s = Vec::new(); let _ = err.read_to_end(&mut s); String::from_utf8_lossy(&s).into_owned() });
        // stopped if it takes too long; its output ends then
        let child = Arc::new(Mutex::new(child));
        let (finished, wait) = mpsc::channel::<()>();
        let guard = { let child = child.clone(); std::thread::spawn(move || {
            let late = wait.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout);
            if late { let _ = child.lock().unwrap().kill(); }
            late
        }) };
        let (mut line, mut b, mut sent) = (Vec::new(), [0u8], false);
        while from.read(&mut b).is_ok_and(|n| n == 1) {
            if b[0] == b'\n' { line.clear(); continue; }
            line.push(b[0]);
            if !line.ends_with(b": ") { continue; }
            let ask = String::from_utf8_lossy(&line).to_lowercase();
            line.clear();
            // nothing to answer with, or it asks again because the password was wrong
            let Some(l) = login.filter(|_| !sent) else { let mut c = child.lock().unwrap(); let _ = c.kill(); let _ = c.wait(); return Err(NetError::Login) };
            let (domain, user) = l.user.split_once('\\').unwrap_or(("", &l.user));
            let answer = if ask.starts_with("user") { user } else if ask.starts_with("password") { sent = true; &l.password } else { domain };
            if writeln!(to, "{answer}").and_then(|_| to.flush()).is_err() { break; }
        }
        drop(to);
        drop(finished);
        let late = guard.join().unwrap_or(false);
        let ok = child.lock().unwrap().wait().is_ok_and(|s| s.success());
        let text = errors.join().unwrap_or_default();
        if ok || text.contains("already mounted") { Ok(()) } else if late { Err(no_answer()) } else { Err(failed(&text)) }
    }

    pub fn computers(exe: &str) -> Result<Vec<String>, NetError> { computers_within(exe, SEARCH) }
    fn computers_within(exe: &str, limit: Duration) -> Result<Vec<String>, NetError> {
        let end = Instant::now() + limit;
        // both searches at the same time: one that hangs does not take the time of the other
        let (net, old) = std::thread::scope(|s| {
            let old = s.spawn(|| {
                // computers of old networks are below their workgroup
                let mut found = Vec::new();
                for (_, g) in list(exe, "smb:///", end).unwrap_or_default() {
                    if g.server.is_empty() || Instant::now() >= end { continue; }
                    let uri = format!("smb://{}/", crate::remote::percent_encode(&g.server, false));
                    found.extend(list(exe, &uri, end).unwrap_or_default().into_iter().map(|x| x.1).filter(|p| p.share.is_empty() && !p.server.is_empty()).map(|p| p.server));
                }
                found
            });
            (list(exe, "network:///", end), old.join().unwrap_or_default())
        });
        let mut out: Vec<String> = net.as_deref().unwrap_or_default().iter().filter(|x| !x.1.server.is_empty()).map(|x| x.1.server.clone()).collect();
        out.extend(old);
        if out.is_empty() { net?; }
        out.sort_by_key(|n| n.to_lowercase());
        out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        Ok(out)
    }

    pub fn shares(exe: &str, server: &str, login: Option<&Login>) -> Result<Vec<String>, NetError> {
        let uri = format!("smb://{}/", crate::remote::percent_encode(server, false));
        let ask = || list(exe, &uri, Instant::now() + ANSWER);
        let l = match ask() {
            Ok(l) if login.is_none() => l,
            Err(e) if e == no_answer() => return Err(e),
            _ => { mount(exe, &uri, login, ANSWER)?; ask()? }
        };
        Ok(l.into_iter().map(|(n, p)| if p.share.is_empty() { n } else { p.share }).filter(|n| !n.ends_with('$')).collect())
    }

    pub fn open_share(exe: &str, p: &Place, login: Option<&Login>) -> Result<String, NetError> {
        let uri = Place { rest: vec![], ..p.clone() }.location();
        let folder = || run(exe, &["info", "-a", "standard::name", &uri], Instant::now() + ANSWER).ok().and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("local path: ").map(String::from)));
        if let Some(d) = folder() { return Ok(d); }
        mount(exe, &uri, login, ANSWER)?;
        folder().ok_or(NetError::Unsupported)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        /// A `gio` that knows the server "nas" with the share "daten" (user anna, password geheim).
        const FAKE: &str = r#"#!/bin/bash
d=$(dirname "$0")
case "$1 ${@: -1}" in
  "list network:///") printf 'smb-root\t0\t(shortcut)\tstandard::target-uri=smb:///\nNAS\t0\t(shortcut)\tstandard::target-uri=smb://nas/\nprinter\t0\t(shortcut)\tstandard::target-uri=http://p/\n';;
  "list smb:///") printf 'WORKGROUP\t0\t(shortcut)\tstandard::target-uri=smb://workgroup/\n';;
  "list smb://workgroup/") printf 'ALT\t0\t(shortcut)\tstandard::target-uri=smb://alt/\nNAS\t0\t(shortcut)\tstandard::target-uri=smb://NAS/\n';;
  "list smb://nas/") printf 'Daten A\t0\t(mountable)\tstandard::target-uri=smb://nas/Daten%%20A\nC$\t0\t(mountable)\tstandard::target-uri=smb://nas/C$\n';;
  "mount smb://nas/daten") for i in 1 2; do
      printf 'Authentication Required\nEnter user and password for "daten" on "nas":\nUser [me]: '; read u; printf 'Domain [WORKGROUP]: '; read o; printf 'Password: '; read p; echo
      [ "$u/$o/$p" = "anna/FIRMA/geheim" ] && { touch "$d/mounted"; exit 0; }; done; echo "gio: $2: Permission denied" >&2; exit 2;;
  "mount smb://away/x") echo "gio: $2: No route to host" >&2; exit 2;;
  "info smb://nas/daten") [ -e "$d/mounted" ] || exit 2; printf 'uri: x\nlocal path: /run/gvfs/smb-share:server=nas,share=daten\n';;
  *) echo "gio: Operation not supported" >&2; exit 2;;
esac
"#;
        #[test]
        fn talks_to_gio() {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("pc-test-{}-gio", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let exe = dir.join("gio");
            std::fs::write(&exe, FAKE).unwrap(); std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            let gio = exe.to_str().unwrap();
            assert_eq!(computers(gio).unwrap(), ["alt", "nas"]);
            assert_eq!(shares(gio, "nas", None).unwrap(), ["Daten A"]);
            let p = parse("smb://nas/daten/x").unwrap();
            let login = |u: &str, w: &str| Login { user: u.into(), password: w.into() };
            assert_eq!(open_share(gio, &p, None), Err(NetError::Login));
            assert_eq!(open_share(gio, &p, Some(&login("FIRMA\\anna", "falsch"))), Err(NetError::Login));
            assert_eq!(open_share(gio, &p, Some(&login("FIRMA\\anna", "geheim"))).unwrap(), "/run/gvfs/smb-share:server=nas,share=daten");
            assert_eq!(mount(gio, "smb://away/x", None, ANSWER), Err(NetError::Other("smb://away/x: No route to host".into())));
            assert_eq!(mount(gio, "smb://other/x", None, ANSWER), Err(NetError::Unsupported));
            assert_eq!(computers("/no/such/gio"), Err(NetError::Unsupported));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// GVfs that never answers for old networks and for the computer "dead".
        #[test]
        fn a_network_that_hangs_does_not_block() {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("pc-test-{}-gio-hangs", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let exe = |name: &str, text: &str| { let f = dir.join(name); std::fs::write(&f, text).unwrap(); std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); f.to_str().unwrap().to_string() };
            let half = exe("half", "#!/bin/bash\n[ \"${@: -1}\" = network:/// ] || exec sleep 60\nprintf 'NAS\\t0\\t(shortcut)\\tstandard::target-uri=smb://nas/\\n'\n");
            let dead = exe("dead", "#!/bin/bash\nexec sleep 60\n");
            let limit = Duration::from_millis(700);
            let t = Instant::now();
            assert_eq!(computers_within(&half, limit).unwrap(), ["nas"]);
            assert_eq!(computers_within(&dead, limit), Err(no_answer()));
            assert_eq!(mount(&dead, "smb://dead/x", None, limit), Err(no_answer()));
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

// ---------------------------------------------------------------- tests

/// The network of the tests: server "nas" with "public" and "secret" (user anna, password geheim); the shares are
/// folders below the temporary one, set for each test.
#[cfg(test)]
pub mod sys {
    use super::{Login, NetError, Place};
    pub static FOLDER: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    pub fn computers() -> Result<Vec<String>, NetError> { Ok(vec!["nas".into()]) }
    pub fn shares(server: &str, _: Option<&Login>) -> Result<Vec<String>, NetError> { if server == "nas" { Ok(vec!["public".into(), "secret".into()]) } else { Err(NetError::Other("no such server".into())) } }
    pub fn open_share(p: &Place, login: Option<&Login>) -> Result<String, NetError> {
        if p.share == "secret" && login.is_none_or(|l| (l.user.as_str(), l.password.as_str()) != ("anna", "geheim")) { return Err(NetError::Login); }
        Ok(crate::util::join(&FOLDER.lock().unwrap(), &p.share))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn network_names() {
        let p = |s: &str| parse(s).map(|p| (p.server, p.share, p.rest.join("|")));
        let r = |a: &str, b: &str, c: &str| Some((a.to_string(), b.to_string(), c.to_string()));
        assert_eq!(p(r"\\nas\daten\a b\c"), r("nas", "daten", "a b|c"));
        assert_eq!(p("//no-such-server/daten/"), r("no-such-server", "daten", ""));
        assert_eq!(p(r"\\nas"), r("nas", "", ""));
        assert_eq!(p(r"\\"), r("", "", ""));
        assert_eq!(p("smb://anna@nas/Daten%20A/x"), r("nas", "Daten A", "x"));
        for s in [r"\\?\C:\x", r"\\.\pipe\x", "/usr/bin", r"C:\x", "sftp://a/b", "", "/", "\\", "ü"] { assert_eq!(p(s), None, "{s}"); }
        #[cfg(unix)] { assert_eq!((p("//"), p("//tmp/x")), (None, None)); assert_eq!(parse(r"\\nas\Daten A\x").unwrap().location(), "smb://nas/Daten%20A/x"); }
        #[cfg(windows)] assert_eq!(parse("//nas/Daten A/x").unwrap().location(), r"\\nas\Daten A\x");
    }
}
