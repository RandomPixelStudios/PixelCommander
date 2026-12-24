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

fn pack(sources: Vec<String>, base: String, archive: String, fmt: &str, mv: bool) -> Op {
    Op::Pack { sources, base, archive, fmt: fmt.into(), mv, level: 6, password: None }
}
fn extract(archive: String, inner: &[&str], dest: String, new_name: Option<&str>, mask: Option<&str>) -> Op {
    Op::Extract { archive, inner: inner.iter().map(|s| s.to_string()).collect(), base: String::new(), dest, new_name: new_name.map(String::from), mask: mask.map(String::from) }
}
/// No temporary files may be left over.
fn no_leftovers(dir: &str) { for e in fs::read_dir(dir).unwrap().flatten() { let n = e.file_name().to_string_lossy().into_owned(); assert!(!n.contains(".pc-"), "left over: {n}"); } }

/// A folder on another file system than the temporary one, None if this computer has none.
#[cfg(target_os = "linux")]
fn other_drive(name: &str) -> Option<Tmp> {
    use std::os::unix::fs::MetadataExt;
    let p = PathBuf::from(format!("/dev/shm/pc-test-{}-{name}", std::process::id()));
    fs::create_dir_all(&p).ok()?;
    let t = Tmp(p);
    (fs::metadata(&t.0).ok()?.dev() != fs::metadata(std::env::temp_dir()).ok()?.dev()).then_some(t)
}

#[cfg(target_os = "linux")]
#[test]
fn move_to_another_drive_replaces_only_after_copying() {
    let (t, Some(o)) = (Tmp::new("xdev"), other_drive("xdev")) else { eprintln!("no second file system, skipped"); return };
    t.write("a.txt", "new"); o.write("a.txt", "old");
    let (ok, msg, asked) = run(copy(vec![t.p("a.txt")], o.p(""), None, true), Answer::Overwrite);
    assert!(ok, "{msg}");
    assert_eq!(asked.len(), 1, "asked once, not again for the copy: {asked:?}");
    assert_eq!(o.read("a.txt"), "new");
    assert!(!t.exists("a.txt"));
    // the chosen new name must survive the change from renaming to copying
    t.write("b.txt", "two"); o.write("b.txt", "keep");
    let (ok, msg, _) = run(copy(vec![t.p("b.txt")], o.p(""), None, true), Answer::NewName("c.txt".into()));
    assert!(ok, "{msg}");
    assert_eq!((o.read("b.txt").as_str(), o.read("c.txt").as_str()), ("keep", "two"));
}

#[cfg(target_os = "linux")]
#[test]
fn failed_move_keeps_the_old_target() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::getuid() } == 0 { return; }
    let (t, Some(o)) = (Tmp::new("xdev-fail"), other_drive("xdev-fail")) else { return };
    t.write("a.txt", "new"); o.write("a.txt", "old");
    fs::set_permissions(t.p("a.txt"), fs::Permissions::from_mode(0o000)).unwrap(); // cannot be read, so it cannot be copied
    let (ok, _, _) = run(copy(vec![t.p("a.txt")], o.p(""), None, true), Answer::Overwrite);
    assert!(!ok);
    assert_eq!(o.read("a.txt"), "old", "the target was deleted although nothing was moved");
    assert!(t.exists("a.txt"));
}

#[cfg(unix)]
#[test]
fn copying_a_pipe_reports_an_error_instead_of_hanging() {
    let t = Tmp::new("fifo");
    fs::create_dir_all(t.p("dst")).unwrap();
    let c = std::ffi::CString::new(t.p("pipe")).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let (ok, msg, _) = run(copy(vec![t.p("pipe")], t.p("dst"), None, false), Answer::SkipAll);
    assert!(!ok && msg.contains("regular file"), "{msg}");
}

#[test]
fn large_files_are_copied_completely() {
    let t = Tmp::new("large");
    let data: Vec<u8> = (0..20_000_003u32).map(|i| (i ^ (i >> 9)) as u8).collect();
    fs::write(t.p("big"), &data).unwrap();
    fs::write(t.p("empty"), b"").unwrap();
    let (ok, msg, _) = run(copy(vec![t.p("big"), t.p("empty")], t.p("dst"), None, false), Answer::Cancel);
    assert!(ok, "{msg}");
    assert!(fs::read(t.p("dst/big")).unwrap() == data);
    assert_eq!(fs::metadata(t.p("dst/empty")).unwrap().len(), 0);
    no_leftovers(&t.p("dst"));
}

#[test]
fn packing_asks_before_replacing_and_keeps_the_sources_then() {
    let t = Tmp::new("pack-exists");
    t.write("src/a.txt", "alpha"); t.write("out.tar.gz", "something else");
    let op = || pack(vec![t.p("src/a.txt")], t.p("src"), t.p("out.tar.gz"), "tar.gz", true);
    let (_, _, asked) = run(op(), Answer::Skip);
    assert!(matches!(asked.first(), Some(Ask::Overwrite { .. })));
    assert_eq!(t.read("out.tar.gz"), "something else");
    assert!(t.exists("src/a.txt"), "nothing was packed, so nothing may be deleted");
    let (ok, msg, _) = run(op(), Answer::Overwrite);
    assert!(ok, "{msg}");
    assert!(!t.exists("src/a.txt"));
    no_leftovers(&t.p(""));
}

#[test]
fn failed_adding_leaves_the_zip_intact() {
    let t = Tmp::new("zip-add");
    t.write("src/a.txt", "alpha"); t.write("src/b.txt", "beta");
    let zip = t.p("out.zip");
    assert!(run(pack(vec![t.p("src/a.txt")], t.p("src"), zip.clone(), "zip", false), Answer::Cancel).0);
    let before = fs::read(&zip).unwrap();
    // the same name twice is refused by the zip writer
    let (ok, _, _) = run(pack(vec![t.p("src/b.txt"), t.p("src/a.txt")], t.p("src"), zip.clone(), "zip", true), Answer::Cancel);
    assert!(!ok);
    assert!(fs::read(&zip).unwrap() == before, "the archive changed");
    assert!(t.exists("src/a.txt") && t.exists("src/b.txt"));
    assert!(run(pack(vec![t.p("src/b.txt")], t.p("src"), zip.clone(), "zip", false), Answer::Cancel).0);
    let (ok, msg, _) = run(extract(zip, &["a.txt", "b.txt"], t.p("o"), None, None), Answer::Cancel);
    assert!(ok, "{msg}");
    assert_eq!(t.read("o/b.txt"), "beta");
}

#[cfg(target_os = "linux")]
#[test]
fn full_disk_is_an_error_when_packing() {
    use std::io::Write;
    for fmt in ["tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let mut p = crate::fileops::Packer::new(fs::OpenOptions::new().write(true).open("/dev/full").unwrap(), fmt, 6).unwrap();
        assert!(p.write_all(&[7; 5000]).and_then(|()| p.finish()).is_err(), "{fmt}: error lost");
    }
}

#[test]
fn unpacking_asks_restores_times_renames_and_filters() {
    for (fmt, ext) in [("zip", "zip"), ("tar", "tar"), ("tar.zst", "tar.zst")] {
        let t = Tmp::new(&format!("unpack-{fmt}"));
        t.write("src/a.txt", "alpha"); t.write("src/d/b.txt", "beta"); t.write("src/d/c.md", "gamma");
        util::set_mtime_secs(t.p("src/a.txt"), 1_000_000_000).unwrap();
        let arc = t.p(&format!("x.{ext}"));
        let (ok, msg, _) = run(pack(vec![t.p("src/a.txt"), t.p("src/d")], t.p("src"), arc.clone(), fmt, false), Answer::Cancel);
        assert!(ok, "{msg}");
        t.write("o/a.txt", "mine");
        let (_, _, asked) = run(extract(arc.clone(), &["a.txt"], t.p("o"), None, None), Answer::Skip);
        assert_eq!((asked.len(), t.read("o/a.txt").as_str()), (1, "mine"), "{fmt}");
        assert!(run(extract(arc.clone(), &["a.txt"], t.p("o"), None, None), Answer::Overwrite).0);
        assert_eq!(t.read("o/a.txt"), "alpha");
        assert_eq!(fs::metadata(t.p("o/a.txt")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_000_000_000, "{fmt}");
        assert!(run(extract(arc.clone(), &["d"], t.p("o"), Some("new"), Some("*.txt")), Answer::Cancel).0);
        assert!(t.exists("o/new/b.txt") && !t.exists("o/new/c.md") && !t.exists("o/d"), "{fmt}");
    }
}

#[cfg(unix)]
#[test]
fn hard_and_symbolic_links_in_archives() {
    let t = Tmp::new("links");
    fs::create_dir_all(t.p("s")).unwrap();
    t.write("s/a.txt", "alpha");
    let mut b = tar::Builder::new(fs::File::create(t.p("h.tar")).unwrap());
    b.append_path_with_name(t.p("s/a.txt"), "a.txt").unwrap();
    let mut h = tar::Header::new_gnu(); h.set_entry_type(tar::EntryType::Link); h.set_size(0); h.set_mode(0o644);
    b.append_link(&mut h, "same.txt", "a.txt").unwrap();
    b.finish().unwrap(); drop(b);
    let (ok, msg, _) = run(Op::Unpack { archives: vec![t.p("h.tar")], dest: t.p("o"), separate: false, mask: None }, Answer::Cancel);
    assert!(ok, "{msg}");
    assert_eq!(t.read("o/same.txt"), "alpha", "hard links were left out silently");
    // a link to a folder made packing a zip fail
    fs::create_dir_all(t.p("s/dir")).unwrap();
    std::os::unix::fs::symlink("dir", t.p("s/link")).unwrap();
    let (ok, msg, _) = run(pack(vec![t.p("s")], t.p(""), t.p("l.zip"), "zip", false), Answer::Cancel);
    assert!(ok, "{msg}");
    let (ok, msg, _) = run(Op::Unpack { archives: vec![t.p("l.zip")], dest: t.p("z"), separate: false, mask: None }, Answer::Cancel);
    assert!(ok, "{msg}");
    assert_eq!(fs::read_link(t.p("z/s/link")).unwrap(), Path::new("dir"));
}

/// Every column in both directions.
#[test]
fn panel_sorts_every_column() {
    let t = Tmp::new("sort");
    for n in ["file10.txt", "file2.txt", "File1.TXT", "b.md", "a.tar.gz", "noext", "Ä.txt", "x007.c", "x7.c", "x07b.c", ".hid"] { t.write(n, &"x".repeat(n.len() * 7 % 5)); }
    for d in ["dir10", "dir9", "Alpha"] { fs::create_dir_all(t.p(d)).unwrap(); }
    let mut p = crate::panel::Panel::new("sort-test");
    p.set_location(&t.p(""), None, true, false).unwrap();
    for col in 0..5 {
        for desc in [false, true] {
            p.sort_col = col; p.sort_desc = desc; p.apply();
            let e: Vec<_> = p.entries.iter().filter(|e| !e.is_up()).collect();
            assert_eq!(e.len(), 13);
            for w in e.windows(2) {
                let (a, b) = (w[0], w[1]);
                assert!(a.is_dir >= b.is_dir, "folders first");
                if a.is_dir != b.is_dir { continue; }
                let ext = |e: &crate::vfs::Entry| util::split_ext(&e.name, e.is_dir).1.to_lowercase();
                let by = match col { 1 => ext(a).cmp(&ext(b)), 2 => a.size.cmp(&b.size), 3 => a.mtime.cmp(&b.mtime), 4 => a.mode.cmp(&b.mode), _ => std::cmp::Ordering::Equal };
                let part = |e: &crate::vfs::Entry| { let (s, x) = util::split_ext(&e.name, e.is_dir); (s.to_string(), x.to_string()) };
                let ((sa, xa), (sb, xb)) = (part(a), part(b));
                let mut o = by.then_with(|| util::natural_cmp(&sa, &sb)).then_with(|| util::natural_cmp(&xa, &xb)).then_with(|| a.name.cmp(&b.name));
                if desc && !(a.is_dir && matches!(col, 1 | 4)) { o = o.reverse(); }
                assert!(o.is_le(), "column {col} desc {desc}: {} before {}", a.name, b.name);
            }
        }
    }
}

#[test]
fn history_stays_when_the_folder_is_gone() {
    let t = Tmp::new("hist");
    for d in ["a", "b", "c"] { fs::create_dir_all(t.p(d)).unwrap(); }
    let mut p = crate::panel::Panel::new("hist-test");
    for d in ["a", "b", "c"] { p.set_location(&t.p(d), None, true, false).unwrap(); }
    fs::remove_dir(t.p("b")).unwrap();
    assert!(p.hist_jump(p.hist_pos - 1).is_err());
    assert_eq!((p.hist_pos, p.location()), (2, t.p("c")), "position moved although the folder did not change");
    p.hist_jump(0).unwrap();
    assert_eq!(p.location(), t.p("a"));
}

#[test]
fn names_sort_as_people_expect() {
    let t = Tmp::new("sortnames");
    let want = ["_x.txt", "a.txt", "a b.txt", "a-b.txt", "a_b.txt", "Apfel.txt", "\u{c4}pfel.txt", "A\u{308}pfel2.txt", "file2.txt", "file10.txt", "Stra\u{df}e.txt", "Strasse2.txt", "\u{dc}bung.txt", "Zebra.txt"];
    for n in want { t.write(n, "x"); }
    let mut p = crate::panel::Panel::new("sortnames-test");
    p.set_location(&t.p(""), None, true, false).unwrap();
    let got: Vec<&str> = p.entries.iter().filter(|e| !e.is_up()).map(|e| e.name.as_str()).collect();
    assert_eq!(got, want);
}

/// Photos carry the camera position in their EXIF data.
#[test]
fn photos_are_turned_upright() {
    let t = Tmp::new("exif");
    let mut jpg = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(40, 20, image::Rgb([200, 10, 10])).write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
    let mut data = vec![0xff, 0xd8, 0xff, 0xe1, 0, exif.len() as u8 + 2];
    data.append(&mut exif); data.extend_from_slice(&jpg.into_inner()[2..]);
    fs::write(t.p("p.jpg"), data).unwrap();
    let i = crate::icons::load_image(&t.p("p.jpg"), None).unwrap();
    assert_eq!((i.width(), i.height()), (20, 40));
    assert_eq!(crate::icons::open_rgba(&t.p("p.jpg")).unwrap().dimensions(), (20, 40));
}

fn no_step(_: &str, _: u64) -> Result<(), String> { Ok(()) }

#[test]
fn split_and_combine() {
    use crate::dialogs::{combine_files, split_file};
    let t = Tmp::new("split");
    let data = "0123456789".repeat(1000);
    t.write("big.bin", &data);
    fs::create_dir_all(t.p("parts")).unwrap(); fs::create_dir_all(t.p("out")).unwrap();
    let mut sum = 0;
    assert_eq!(split_file(&t.p("big.bin"), &t.p("parts"), 3000, true, &mut |_, n| { sum += n; Ok(()) }).unwrap(), 4);
    assert_eq!(sum, 10000);
    combine_files(&t.p("parts/big.bin.001"), &t.p("out"), &mut no_step).unwrap();
    assert_eq!(fs::read_to_string(t.p("out/big.bin")).unwrap(), data);
    // existing parts are kept
    fs::write(t.p("parts/big.bin.001"), "mine").unwrap();
    fs::remove_file(t.p("parts/big.bin.002")).unwrap();
    assert!(split_file(&t.p("big.bin"), &t.p("parts"), 3000, true, &mut no_step).is_err());
    assert_eq!(fs::read_to_string(t.p("parts/big.bin.001")).unwrap(), "mine");
    // cancelled: nothing half-finished stays
    fs::create_dir_all(t.p("c")).unwrap();
    let mut n = 0;
    assert_eq!(split_file(&t.p("big.bin"), &t.p("c"), 3000, true, &mut |_, _| { n += 1; if n > 2 { Err("Cancelled".into()) } else { Ok(()) } }).unwrap_err(), "Cancelled");
    assert_eq!(fs::read_dir(t.p("c")).unwrap().count(), 0);
}

#[test]
fn checksums_are_verified() {
    use crate::dialogs::{checksum_total, verify_checksum_file};
    let t = Tmp::new("sums");
    t.write("a b.txt", "hello"); t.write("c.txt", "x");
    t.write("s.md5", "5d41402abc4b2a76b9719d911017c592 *a b.txt\n00 *c.txt\n00 *gone.txt\n");
    t.write("s.sfv", "; comment\na b.txt 3610A686\n");
    assert_eq!(checksum_total(&t.p("s.md5")), 6);
    assert!(verify_checksum_file(&t.p("s.md5"), &mut no_step).unwrap().starts_with("1 OK, 1 bad, 1 missing"));
    assert!(verify_checksum_file(&t.p("s.sfv"), &mut no_step).unwrap().starts_with("1 OK, 0 bad, 0 missing"));
    assert_eq!(verify_checksum_file(&t.p("s.md5"), &mut |_, _| Err("Cancelled".into())).unwrap_err(), "Cancelled");
}

#[test]
fn archive_test_finds_damage() {
    let t = Tmp::new("arctest");
    t.write("s/a.txt", &"some text ".repeat(500));
    for f in ["zip", "tar", "tar.gz"] {
        let arc = t.p(&format!("a.{f}"));
        let (ok, msg, _) = run(pack(vec![t.p("s")], t.p(""), arc.clone(), f, false), Answer::Cancel);
        assert!(ok, "{msg}");
        assert!(crate::archive::test(&arc, &mut no_step).unwrap().ends_with(": OK"), "{f}");
        assert!(crate::archive::test(&arc, &mut |_, _| Err("Cancelled".into())).is_err(), "{f}");
        if f == "tar" { continue; } // has no checksum of the contents
        let mut d = fs::read(&arc).unwrap(); let m = d.len() / 3; for b in &mut d[m..m + 8] { *b ^= 0x5a; } fs::write(&arc, d).unwrap();
        assert!(!crate::archive::test(&arc, &mut no_step).unwrap().ends_with(": OK"), "{f}");
    }
}

#[cfg(unix)]
#[test]
fn only_old_temp_folders_of_ours_are_removed() {
    use std::os::unix::fs::PermissionsExt;
    let t = Tmp::new("clean");
    let d = crate::archive::tempdir_in(Some(&t.p(""))).unwrap();
    assert_eq!(fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
    fs::write(util::join(&d, "f"), "x").unwrap();
    for n in ["pixelcommander-notes", "pixelcommander-1-2x", "other"] { fs::create_dir_all(t.p(n)).unwrap(); }
    let base = t.p("");
    crate::archive::clean_temp(Path::new(&base), 7);
    assert!(Path::new(&d).exists(), "still fresh");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    crate::archive::clean_temp(Path::new(&base), 0);
    assert!(!Path::new(&d).exists());
    for n in ["pixelcommander-notes", "pixelcommander-1-2x", "other"] { assert!(Path::new(&t.p(n)).exists(), "{n}"); }
}

/// Needs a server: PC_SFTP=sftp://user@host:port/folder (skipped otherwise).
#[test]
fn sftp_download_in_background() {
    let Ok(url) = std::env::var("PC_SFTP") else { return };
    let (spec, inner) = crate::remote::parse_url(&url).unwrap();
    if let Err(e) = spec.connect() { assert!(e.starts_with(crate::remote::UNKNOWN_HOST), "{e}"); spec.trust_host_key().unwrap(); }
    let conn = spec.connect().unwrap();
    crate::remote::register(spec.clone(), conn);
    assert!(crate::remote::is_connected(&spec));
    let (fs_, _) = crate::remote::resolve(&url).unwrap();
    let f = fs_.list(&inner, true).unwrap().into_iter().find(|e| !e.is_dir).unwrap();
    let mut got = 0;
    let p = crate::remote::fetch_temp(&spec, &f.path, &mut |_, n| { got += n; Ok(()) }).unwrap();
    assert_eq!((got, fs::metadata(&p).unwrap().len()), (f.size, f.size));
    fs::remove_dir_all(util::parent_dir(&p)).unwrap();
}

#[test]
fn a_new_name_that_is_taken_is_asked_again() {
    let t = Tmp::new("newname");
    t.write("src/a.txt", "new");
    t.write("dst/a.txt", "old");
    t.write("dst/b.txt", "other");
    let job = Job::start("test", copy(vec![t.p("src/a.txt")], t.p("dst"), None, false), pixelui::Waker::dummy());
    let (mut names, t0) = (vec!["b.txt", "c.txt"].into_iter(), Instant::now());
    loop {
        let st = job.state();
        if let Some((ok, msg)) = st.done { assert!(ok, "{msg}"); break; }
        if st.ask.is_some() { job.answer(names.next().map_or(Answer::Cancel, |n| Answer::NewName(n.into()))); }
        assert!(t0.elapsed() < Duration::from_secs(30), "job hangs");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((t.read("dst/a.txt"), t.read("dst/b.txt"), t.read("dst/c.txt")), ("old".into(), "other".into(), "new".into()));
}

#[test]
fn a_file_never_replaces_a_folder() {
    let t = Tmp::new("fileoverdir");
    t.write("src/x", "file");
    t.write("dst/x/inside.txt", "keep");
    let _ = run(copy(vec![t.p("src/x")], t.p("dst"), None, true), Answer::Overwrite);
    assert_eq!(t.read("dst/x/inside.txt"), "keep");
    assert_eq!(t.read("src/x"), "file");
}

#[test]
fn a_damaged_archive_keeps_the_existing_file() {
    let t = Tmp::new("damagedzip");
    let text: String = (0..20_000).map(|i| format!("{i} ")).collect();
    t.write("a.txt", &text);
    let (ok, msg, _) = run(pack(vec![t.p("a.txt")], t.p(""), t.p("a.zip"), "zip", false), Answer::Cancel);
    assert!(ok, "{msg}");
    let mut b = fs::read(t.p("a.zip")).unwrap();
    let mid = b.len() / 2;
    for x in &mut b[mid..mid + 40] { *x ^= 0x5a; }
    fs::write(t.p("a.zip"), b).unwrap();
    t.write("out/a.txt", "old");
    let op = Op::Unpack { archives: vec![t.p("a.zip")], dest: t.p("out"), separate: false, mask: None };
    let (ok, _, _) = run(op, Answer::Overwrite);
    assert!(!ok);
    assert_eq!(t.read("out/a.txt"), "old");
    no_leftovers(&t.p("out"));
}

/// Everything that belongs to the user (settings, trash, programs) is replaced in tests.
#[test]
fn tests_do_not_touch_the_desktop() {
    let tmp = std::env::temp_dir();
    assert!(crate::config::config_file().starts_with(&tmp), "{}", crate::config::config_file().display());
    let t = Tmp::new("isolated");
    t.write("x", "");
    util::move_to_trash(&t.p("x")).unwrap();
    assert!(!t.exists("x") && tmp.join(format!("pc-test-{}-trash/x", std::process::id())).exists());
    assert!(util::open_default("/x") && util::run_shell("true", "/").is_ok());
    assert_eq!(util::launched::take(), ["open|/x", "sh|true"]);
}
