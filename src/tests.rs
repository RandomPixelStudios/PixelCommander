//! Integration tests: file operations on real folders (in a temporary directory) and helpers.
use crate::fileops::{Answer, Ask, Job, Op};
use crate::util;
use std::{fs, path::{Path, PathBuf}, time::{Duration, Instant}};

/// A fresh, empty temporary folder, removed at the end of the test.
struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("pc-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn p(&self, rel: &str) -> String { self.0.join(rel).to_string_lossy().into_owned() }
    fn write(&self, rel: &str, text: &str) { let p = self.0.join(rel); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, text).unwrap(); }
    fn read(&self, rel: &str) -> String { fs::read_to_string(self.0.join(rel)).unwrap() }
    fn exists(&self, rel: &str) -> bool { self.0.join(rel).exists() }
}
impl Drop for Tmp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

/// Run a job to the end, answering every question with `answer`. Returns (ok, message, questions asked).
fn run(op: Op, answer: Answer) -> (bool, String, Vec<Ask>) {
    let job = Job::start("test", op, pixelui::Waker::dummy());
    let mut asked = Vec::new();
    let t0 = Instant::now();
    loop {
        let st = job.state();
        if let Some((ok, msg)) = st.done { return (ok, msg, asked); }
        if let Some(a) = st.ask { asked.push(a); job.answer(answer.clone()); }
        assert!(t0.elapsed() < Duration::from_secs(30), "job hangs");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn copy(sources: Vec<String>, dest: String, mask: Option<&str>, mv: bool) -> Op {
    Op::Copy { sources, dest, new_name: None, mask: mask.map(String::from), mv }
}

#[test]
fn copy_files_and_folders_keeps_contents_and_mtime() {
    let t = Tmp::new("copy");
    t.write("src/a.txt", "alpha");
    t.write("src/dir/b.txt", "beta");
    util::set_mtime_secs(t.p("src/a.txt"), 1_000_000_000).unwrap();
    fs::create_dir_all(t.p("dst")).unwrap();
    let (ok, msg, _) = run(copy(vec![t.p("src/a.txt"), t.p("src/dir")], t.p("dst"), None, false), Answer::Cancel);
    assert!(ok, "{msg}");
    assert_eq!(t.read("dst/a.txt"), "alpha");
    assert_eq!(t.read("dst/dir/b.txt"), "beta");
    assert!(t.exists("src/a.txt"), "copy must keep the source");
    let m = fs::metadata(t.p("dst/a.txt")).unwrap().modified().unwrap();
    assert_eq!(m.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_000_000_000);
}

#[test]
fn move_removes_the_source() {
    let t = Tmp::new("move");
    t.write("src/a.txt", "alpha");
    t.write("src/dir/b.txt", "beta");
    fs::create_dir_all(t.p("dst")).unwrap();
    let (ok, msg, _) = run(copy(vec![t.p("src/a.txt"), t.p("src/dir")], t.p("dst"), None, true), Answer::Cancel);
    assert!(ok, "{msg}");
    assert_eq!(t.read("dst/dir/b.txt"), "beta");
    assert!(!t.exists("src/a.txt") && !t.exists("src/dir"));
}

#[test]
fn copy_with_mask_takes_only_matching_files() {
    let t = Tmp::new("mask");
    t.write("src/a.txt", "1");
    t.write("src/b.md", "2");
    fs::create_dir_all(t.p("dst")).unwrap();
    let (ok, msg, _) = run(copy(vec![t.p("src/a.txt"), t.p("src/b.md")], t.p("dst"), Some("*.txt"), false), Answer::Cancel);
    assert!(ok, "{msg}");
    assert!(t.exists("dst/a.txt"));
    assert!(!t.exists("dst/b.md"));
}

#[test]
fn existing_target_asks_and_skip_keeps_it() {
    let t = Tmp::new("overwrite");
    t.write("src/a.txt", "new");
    t.write("dst/a.txt", "old");
    let (_, _, asked) = run(copy(vec![t.p("src/a.txt")], t.p("dst"), None, false), Answer::Skip);
    assert!(matches!(asked.first(), Some(Ask::Overwrite { .. })), "expected an overwrite question, got {asked:?}");
    assert_eq!(t.read("dst/a.txt"), "old");
    let (ok, msg, _) = run(copy(vec![t.p("src/a.txt")], t.p("dst"), None, false), Answer::Overwrite);
    assert!(ok, "{msg}");
    assert_eq!(t.read("dst/a.txt"), "new");
}

#[test]
fn delete_without_trash() {
    let t = Tmp::new("delete");
    t.write("x/a.txt", "1");
    t.write("x/sub/b.txt", "2");
    let (ok, msg, _) = run(Op::Delete { sources: vec![t.p("x")], trash: false }, Answer::Cancel);
    assert!(ok, "{msg}");
    assert!(!t.exists("x"));
}

fn pack_unpack(fmt: &str, ext: &str) {
    let t = Tmp::new(&format!("pack-{fmt}"));
    t.write("src/a.txt", "alpha");
    t.write("src/dir/b.txt", "beta");
    let arc = t.p(&format!("out.{ext}"));
    let (ok, msg, _) = run(Op::Pack { sources: vec![t.p("src/a.txt"), t.p("src/dir")], base: t.p("src"), archive: arc.clone(), fmt: fmt.into(), mv: false, level: 6, password: None }, Answer::Cancel);
    assert!(ok, "pack {fmt}: {msg}");
    assert!(Path::new(&arc).is_file());
    fs::create_dir_all(t.p("unpacked")).unwrap();
    let (ok, msg, _) = run(Op::Unpack { archives: vec![arc], dest: t.p("unpacked"), separate: false, mask: None }, Answer::Cancel);
    assert!(ok, "unpack {fmt}: {msg}");
    assert_eq!(t.read("unpacked/a.txt"), "alpha");
    assert_eq!(t.read("unpacked/dir/b.txt"), "beta");
}

#[test]
fn zip_roundtrip() { pack_unpack("zip", "zip"); }

#[test]
fn tar_gz_roundtrip() { pack_unpack("tar.gz", "tar.gz"); }

#[test]
fn tar_xz_roundtrip() { pack_unpack("tar.xz", "tar.xz"); }

#[test]
fn seven_zip_roundtrip_if_installed() {
    if crate::archive::sevenzip().is_none() { eprintln!("7z not installed, skipped"); return; }
    pack_unpack("7z", "7z");
}

#[test]
fn helpers() {
    assert_eq!(util::split_ext("a.tar.gz", false), ("a.tar", "gz"));
    assert_eq!(util::split_ext(".bashrc", false), (".bashrc", ""));
    assert_eq!(util::split_ext("dir.d", true), ("dir.d", ""));
    assert!(util::fnmatch("report.txt", "*.txt"));
    assert!(!util::fnmatch("report.txt", "*.md"));
    assert!(util::natural_cmp("file2", "file10").is_lt());
    let m = util::Mask::new("*.txt *.md | b*");
    assert!(m.matches("a.txt", false));
    assert!(!m.matches("b.txt", false), "| starts excludes");
    assert!(!m.matches("a.rs", false));
    assert_eq!(util::parent_dir("/a/b/c"), "/a/b");
    assert_eq!(util::basename("/a/b/c.txt"), "c.txt");
    assert_eq!(util::group_thousands(1234567), "1.234.567".replace('.', &util::group_thousands(1000)[1..2]));
}

#[test]
fn unique_name_avoids_existing_files() {
    let t = Tmp::new("unique");
    t.write("a.txt", "1");
    let u = util::unique_name(&t.p("a.txt"));
    assert_ne!(u, t.p("a.txt"));
    assert!(!Path::new(&u).exists());
}

#[test]
fn move_skip_keeps_the_source() {
    // directory move goes through copy+delete; a skipped conflict must not delete the source
    let t = Tmp::new("move-skip");
    t.write("src/d/a.txt", "new");
    t.write("src/d/b.txt", "bee");
    t.write("dst/d/a.txt", "old");
    let (_, _, _) = run(copy(vec![t.p("src/d")], t.p("dst"), None, true), Answer::Skip);
    assert_eq!(t.read("src/d/a.txt"), "new", "skipped source was deleted");
    assert_eq!(t.read("dst/d/a.txt"), "old");
    assert_eq!(t.read("dst/d/b.txt"), "bee");
    assert!(!t.exists("src/d/b.txt"));
}

#[test]
fn move_into_own_folder_keeps_the_file() {
    let t = Tmp::new("move-self");
    t.write("x/a.txt", "data");
    let _ = run(copy(vec![t.p("x/a.txt")], t.p("x"), None, true), Answer::Overwrite);
    assert_eq!(t.read("x/a.txt"), "data");
    let _ = run(copy(vec![t.p("x/a.txt")], t.p("x"), Some("*.txt".into()), true), Answer::Overwrite);
    assert_eq!(t.read("x/a.txt"), "data");
}

#[test]
fn percent_decode_and_hex_do_not_panic() {
    assert_eq!(crate::remote::percent_decode("a%C3%A4"), "aä");
    let _ = crate::remote::percent_decode("%äb");
    let _ = crate::remote::percent_decode("%ä");
    assert!(pixelui::Color::from_hex("äa").is_none());
}
