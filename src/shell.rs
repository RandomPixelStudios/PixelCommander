//! Things the desktop does: its properties window, and programs typed into the command line.
use crate::util;

// ---------------------------------------------------------------- properties

/// Show the properties window of the system. `failed` is called if there is none (on Linux on another thread).
#[cfg(all(windows, not(test)))]
pub fn properties(paths: &[String], failed: impl FnOnce() + Send + 'static) { if !show_properties(paths) { failed(); } }

#[cfg(all(windows, not(test)))]
fn show_properties(paths: &[String]) -> bool {
    use windows::{core::{HSTRING, PCWSTR}, Win32::{System::Com::*, UI::Shell::*}};
    let paths: Vec<HSTRING> = paths.iter().map(|p| HSTRING::from(p.replace('/', "\\"))).collect();
    unsafe {
        if let [p] = &paths[..] { return SHObjectProperties(None, SHOP_FILEPATH, p, PCWSTR::null()).as_bool(); }
        let mut ids = Vec::new();
        for p in &paths { let mut id = std::ptr::null_mut(); if SHParseDisplayName(p, None, &mut id, 0, None).is_ok() { ids.push(id as *const Common::ITEMIDLIST); } }
        let show = || -> windows::core::Result<()> {
            let d: IDataObject = SHCreateShellItemArrayFromIDLists(&ids)?.BindToHandler(None, &BHID_DataObject)?;
            SHMultiFileProperties(&d, 0)
        };
        let ok = !ids.is_empty() && show().is_ok();
        for id in ids { CoTaskMemFree(Some(id.cast())); }
        ok
    }
}

/// The file manager of the desktop shows them (Nautilus, Dolphin, Nemo, Caja, Thunar … have this service).
#[cfg(all(unix, not(test)))]
pub fn properties(paths: &[String], failed: impl FnOnce() + Send + 'static) {
    let list: Vec<String> = paths.iter().map(|p| format!("'file://{}'", crate::remote::percent_encode(p, true))).collect();
    std::thread::spawn(move || {
        let front = crate::front::before();
        let r = util::run_capture(&["gdbus", "call", "--session", "--timeout", "15", "--dest", "org.freedesktop.FileManager1", "--object-path", "/org/freedesktop/FileManager1",
            "--method", "org.freedesktop.FileManager1.ShowItemProperties", &format!("[{}]", list.join(",")), "''"], None);
        if r.is_ok_and(|o| o.status.success()) { front.go(); } else { failed(); }
    });
}

/// Tests: only files that end in ".sys" have a window of the system.
#[cfg(test)]
pub fn properties(paths: &[String], failed: impl FnOnce() + Send + 'static) { if paths.iter().all(|p| p.ends_with(".sys")) { util::launched::add(format!("properties|{}", paths.join("|"))); } else { failed(); } }

// ---------------------------------------------------------------- administrator

/// Program and arguments Windows starts with the rights of an administrator for a file. None: it cannot be run.
#[cfg(any(windows, test))]
fn admin_call(path: &str) -> Option<(String, String)> {
    let l = path.to_lowercase();
    let is = |e: &[&str]| e.iter().any(|e| l.ends_with(e));
    // these two know no "runas" themselves
    if is(&[".msi"]) { return Some(("msiexec.exe".into(), format!("/i \"{path}\""))); }
    if is(&[".ps1"]) { return Some(("powershell.exe".into(), format!("-NoExit -File \"{path}\""))); }
    is(&[".exe", ".bat", ".cmd", ".com", ".msc", ".lnk"]).then(|| (path.to_string(), String::new()))
}

pub fn can_run_as_admin(path: &str) -> bool {
    #[cfg(windows)] { admin_call(path).is_some() }
    #[cfg(not(windows))] { util::is_executable_file(path) }
}

/// Windows asks for permission in its own window; `failed` gets the message if the start fails, but not when the user
/// says no. It runs on another thread, because the question blocks until it is answered.
#[cfg(all(windows, not(test)))]
pub fn run_as_admin(path: &str, failed: impl FnOnce(String) + Send + 'static) {
    use windows::{core::{w, HSTRING}, Win32::{Foundation::{GetLastError, ERROR_CANCELLED, HWND}, System::Com::*, UI::{Shell::ShellExecuteW, WindowsAndMessaging::{GetForegroundWindow, SW_SHOWNORMAL}}}};
    let path = path.replace('/', "\\");
    let Some((file, args)) = admin_call(&path) else { return };
    // with the window as owner the question comes to the front
    let owner = unsafe { GetForegroundWindow() }.0 as usize;
    std::thread::spawn(move || {
        let (f, a, d) = (HSTRING::from(&file), HSTRING::from(&args), HSTRING::from(util::parent_dir(&path)));
        let error = unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let r = ShellExecuteW(Some(HWND(owner as *mut _)), w!("runas"), &f, &a, &d, SW_SHOWNORMAL);
            let e = GetLastError();
            if com { CoUninitialize(); }
            // above 32 means started
            if r.0 as usize > 32 || e == ERROR_CANCELLED { return; }
            // some errors are only in the result
            if e.0 != 0 { e.0 } else { r.0 as u32 }
        };
        failed(format!("{path}\n\n{}", std::io::Error::from_raw_os_error(error as i32)));
    });
}

/// In a terminal, where sudo asks for the password.
#[cfg(any(not(windows), test))]
pub fn run_as_admin(path: &str, failed: impl FnOnce(String) + Send + 'static) {
    if let Err(e) = terminal(&util::parent_dir(path), Some(&format!("sudo -- {}", util::shell_quote(path))), true) { failed(e); }
}

// ---------------------------------------------------------------- command line

/// What a program needs: its own window, a console, or it is not known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Program { Gui, Console, Unknown }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// No console: the program has a window itself, or there is nothing to see.
    Hidden,
    /// In a new console window. `hold`: it stays open at the end, so that the output can be read.
    Console { hold: bool },
    /// Windows looks for it ("control", "ms-settings:", programs that are not in PATH) and tells if it finds nothing.
    System,
}

/// How a typed command is started. `program` tells what the first word is.
pub fn start_for(cmd: &str, windows: bool, program: &dyn Fn(&str) -> Program) -> Start {
    let cmd = cmd.trim();
    if !windows && cmd.ends_with('&') && !cmd.ends_with("&&") { return Start::Hidden; }
    let words = if windows { util::split_windows(cmd, &|p| std::path::Path::new(p).is_file()) } else { util::split_command(cmd) };
    let Some(first) = words.first() else { return Start::Hidden };
    let name = first.rsplit(['/', '\\']).next().unwrap_or(first).to_lowercase();
    let name = if windows { name.strip_suffix(".exe").unwrap_or(&name) } else { &name };
    let chained = cmd.contains(['|', '<', '>', '&', ';']);
    // nothing to read there
    let quiet: &[&str] = if windows { &["md", "mkdir", "ren", "rename"] } else { &["mkdir", "touch", "chmod", "ln", "xdg-open"] };
    if quiet.contains(&name) && !chained { return Start::Hidden; }
    let shells = ["cmd", "powershell", "pwsh", "wsl", "bash", "sh", "zsh", "fish", "nu"];
    // a shell ends when the user leaves it
    if name == "cmd" && windows || shells.contains(&name) && words.len() == 1 { return Start::Console { hold: false }; }
    match program(first) {
        Program::Gui => Start::Hidden,
        Program::Unknown if windows && !chained => Start::System,
        _ => Start::Console { hold: true },
    }
}

/// Commands cmd.exe has itself.
#[cfg(windows)]
const BUILTIN: &[&str] = &["assoc", "break", "call", "chdir", "cls", "color", "copy", "date", "del", "dir", "echo", "erase", "exit", "for", "ftype", "if", "md", "mkdir", "mklink",
    "move", "path", "pause", "popd", "prompt", "pushd", "rd", "rem", "ren", "rename", "rmdir", "set", "setlocal", "shift", "time", "title", "type", "ver", "verify", "vol"];

#[cfg(windows)]
fn program(first: &str, cwd: &str) -> Program {
    // "dir/w", "echo.": the name ends at the first other character
    let word: String = first.chars().take_while(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    if BUILTIN.contains(&word.as_str()) && !first[word.len()..].contains(['\\', ':']) && !first.to_lowercase().ends_with(".exe") { return Program::Console; }
    let exts: Vec<String> = std::env::var("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD".into()).split(';').map(|e| e.to_lowercase()).collect();
    // cmd.exe looks in the current folder first
    let here = util::join(cwd, first);
    let found = [String::new()].iter().chain(&exts).map(|e| format!("{here}{e}")).find(|p| exts.iter().any(|e| p.to_lowercase().ends_with(e)) && std::path::Path::new(p).is_file())
        .or_else(|| crate::config::which(first).map(|p| p.to_string_lossy().into_owned()));
    let Some(p) = found else { return if std::path::Path::new(&here).is_file() { Program::Gui } else { Program::Unknown } };
    let l = p.to_lowercase();
    if [".bat", ".cmd", ".com"].iter().any(|e| l.ends_with(e)) { return Program::Console; }
    if !l.ends_with(".exe") { return Program::Gui; }
    match subsystem(&p) { Some(3) => Program::Console, Some(_) => Program::Gui, None => Program::Unknown }
}

/// The kind of a Windows program from its header: 2 has windows, 3 needs a console.
#[cfg(any(windows, test))]
fn subsystem(path: &str) -> Option<u16> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut b = [0u8; 4];
    f.seek(SeekFrom::Start(0x3c)).ok()?; f.read_exact(&mut b).ok()?;
    let pe = u32::from_le_bytes(b) as u64;
    f.seek(SeekFrom::Start(pe)).ok()?; f.read_exact(&mut b).ok()?;
    if &b != b"PE\0\0" { return None; }
    let mut s = [0u8; 2];
    f.seek(SeekFrom::Start(pe + 24 + 68)).ok()?; f.read_exact(&mut s).ok()?;
    Some(u16::from_le_bytes(s))
}

/// Programs with a menu entry that does not ask for a terminal have their own window.
#[cfg(all(unix, not(test)))]
fn program(first: &str, _cwd: &str) -> Program {
    let name = util::basename(first);
    if name.to_lowercase().ends_with(".appimage") { return Program::Gui; }
    for d in util::desktop_dirs(&util::home_str()) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            if !text.contains(&name) { continue; }
            let info = util::desktop_entry(&text);
            let exec = util::split_command(info.get("Exec").map_or("", |s| s.as_str()));
            // "env X=1 program"
            let prog = exec.iter().find(|w| *w != "env" && !w.contains('='));
            if prog.is_some_and(|p| util::basename(p) == name) { return if info.get("Terminal").is_some_and(|t| t == "true") { Program::Console } else { Program::Gui }; }
        }
    }
    Program::Unknown
}
#[cfg(all(unix, test))]
fn program(first: &str, _cwd: &str) -> Program { if first == "gimp" { Program::Gui } else { Program::Unknown } }

/// Run what was typed into the command line. Console programs get a new window.
pub fn run_typed(cmd: &str, cwd: &str) -> Result<(), String> {
    // "cmd" opens a console on every system
    if !cfg!(windows) && cmd.eq_ignore_ascii_case("cmd") && crate::config::which("cmd").is_none() { return terminal(cwd, None, false); }
    let start = start_for(cmd, cfg!(windows), &|p| program(p, cwd));
    // cmd.exe cannot work in \\server\share, the program itself can
    #[cfg(windows)]
    if start == Start::Hidden && util::is_unc(cwd) && !cmd.contains(['|', '<', '>', '&', '%']) && util::spawn_detached(&util::split_command(cmd), Some(cwd)).is_ok() { return Ok(()); }
    match start {
        Start::Hidden => util::run_shell(cmd, cwd),
        Start::System => util::run_shell(&format!("start \"\" {cmd}"), cwd),
        Start::Console { hold } => console(cmd, cwd, hold),
    }
}

fn terminal(cwd: &str, cmd: Option<&str>, hold: bool) -> Result<(), String> {
    if util::open_terminal(cwd, cmd, hold) { Ok(()) } else { Err(crate::trf!("Cannot start terminal:\n%s", crate::config::s("terminal"))) }
}
#[cfg(not(windows))]
fn console(cmd: &str, cwd: &str, hold: bool) -> Result<(), String> { terminal(cwd, Some(cmd), hold) }
/// Always cmd.exe, whatever terminal is set: the commands were run by it before as well.
#[cfg(windows)]
fn console(cmd: &str, cwd: &str, hold: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new("cmd");
    c.raw_arg(util::cmd_line(if hold { "/K" } else { "/C" }, &util::in_folder(cwd, cmd))).creation_flags(0x10); // CREATE_NEW_CONSOLE
    if !util::is_unc(cwd) { c.current_dir(cwd); }
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The folder of a typed "cd …" (empty: home). None for other commands.
pub fn cd_folder(cmd: &str) -> Option<String> { cd_of(cmd.trim(), cfg!(windows)) }
fn cd_of(cmd: &str, windows: bool) -> Option<String> {
    let word = cmd.get(..2)?;
    if !(word == "cd" || windows && word.eq_ignore_ascii_case("cd")) { return None; }
    let rest = &cmd[2..];
    // also without a space: "cd..", "cd\", "cd\\server\share"
    if !rest.is_empty() && !rest.starts_with([' ', '\t', '/', '\\']) && !rest.starts_with("..") { return None; }
    let mut rest = rest.trim();
    if windows && rest.get(..2).is_some_and(|d| d.eq_ignore_ascii_case("/d")) && rest[2..].chars().next().is_none_or(|c| c.is_whitespace()) { rest = rest[2..].trim(); }
    Some(rest.trim_matches('"').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_commands() {
        let kind = |p: &str| match p { "notepad" | "gimp" => Program::Gui, "ipconfig" | "powershell" | "dir" | "ls" => Program::Console, _ => Program::Unknown };
        let win = |c: &str| start_for(c, true, &kind);
        let lin = |c: &str| start_for(c, false, &kind);
        let (hold, close) = (Start::Console { hold: true }, Start::Console { hold: false });
        for c in ["cmd", "CMD.exe", r"C:\Windows\System32\cmd.exe", "cmd /k dir", "powershell"] { assert_eq!(win(c), close, "{c}"); }
        for c in ["ipconfig /all", "dir", "powershell -File x.ps1", "foo | more"] { assert_eq!(win(c), hold, "{c}"); }
        for c in ["notepad a.txt", "md x"] { assert_eq!(win(c), Start::Hidden, "{c}"); }
        for c in ["control", "ms-settings:"] { assert_eq!(win(c), Start::System, "{c}"); }
        for c in ["bash", "fish"] { assert_eq!(lin(c), close, "{c}"); }
        for c in ["ls -l", "make x", "bash x.sh", "mkdir a && ls"] { assert_eq!(lin(c), hold, "{c}"); }
        for c in ["gimp a.png", "mkdir a", "make &"] { assert_eq!(lin(c), Start::Hidden, "{c}"); }
    }
    #[test]
    fn programs_for_the_administrator() {
        let c = |p: &str| admin_call(p);
        let own = |p: &str| Some((p.to_string(), String::new()));
        for p in [r"C:\a b\Setup.EXE", r"C:\x.bat", r"C:\x.lnk", r"C:\compmgmt.msc"] { assert_eq!(c(p), own(p)); }
        assert_eq!(c(r"C:\a b\x.msi"), Some(("msiexec.exe".into(), r#"/i "C:\a b\x.msi""#.into())));
        assert_eq!(c(r"C:\a b\x.ps1"), Some(("powershell.exe".into(), r#"-NoExit -File "C:\a b\x.ps1""#.into())));
        assert_eq!((c(r"C:\x.txt"), c(r"C:\exe")), (None, None));
    }
    #[test]
    fn typed_cd() {
        let w = |c: &str| cd_of(c, true); let l = |c: &str| cd_of(c, false); let s = |x: &str| Some(x.to_string());
        assert_eq!((w("cd"), w(r"cd \\nas\a b"), w(r"cd\\nas\x"), w("cd //nas/x")), (s(""), s(r"\\nas\a b"), s(r"\\nas\x"), s("//nas/x")));
        assert_eq!((w("CD /D D:\\x"), w("cd /d"), w("cd.."), w(r"cd\"), w(r#"cd "C:\a b""#)), (s("D:\\x"), s(""), s(".."), s("\\"), s(r"C:\a b")));
        assert_eq!((l("cd /d"), l("cd ~/x"), l("CD x"), l("cdrecord x"), l("cde"), l("ü")), (s("/d"), s("~/x"), None, None, None, None));
    }
    #[test]
    fn program_header() {
        let p = std::env::temp_dir().join(format!("pc-test-{}-pe.exe", std::process::id()));
        let mut b = vec![0u8; 0x200]; b[0x3c] = 0x80; b[0x80..0x84].copy_from_slice(b"PE\0\0"); b[0x80 + 92] = 3;
        std::fs::write(&p, &b).unwrap(); assert_eq!(subsystem(p.to_str().unwrap()), Some(3));
        std::fs::write(&p, b"MZ").unwrap(); assert_eq!(subsystem(p.to_str().unwrap()), None);
        let _ = std::fs::remove_file(&p);
    }
}
