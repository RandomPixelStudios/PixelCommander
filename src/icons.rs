//! Icons: the Windows-11 style SVGs of the Python version, rendered with resvg and cached per size.
use crate::icon_data as d;
use pixelui::Image;
use std::{cell::RefCell, collections::HashMap};

// rendered icons: size → name → picture
thread_local! { static CACHE: RefCell<HashMap<u32, HashMap<String, Option<Image>>>> = RefCell::new(HashMap::new()); }

type Fonts = std::sync::Arc<resvg::usvg::fontdb::Database>;
/// All fonts of the system. Reading them can take a while, so only for pictures that contain text.
fn system_fonts() -> Fonts {
    static FONTS: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| { let mut db = resvg::usvg::fontdb::Database::new(); db.load_system_fonts(); std::sync::Arc::new(db) }).clone()
}
/// Fonts for the labels in our own icons ("PDF"). On Windows the two font files are enough instead of several hundred.
fn icon_fonts() -> Fonts {
    #[cfg(windows)]
    {
        static FONTS: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
        return FONTS.get_or_init(|| {
            let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
            let mut db = resvg::usvg::fontdb::Database::new();
            for f in ["arial.ttf", "arialbd.ttf", "times.ttf", "timesbd.ttf"] { let _ = db.load_font_file(dir.join(f)); }
            if db.is_empty() { return system_fonts(); }
            std::sync::Arc::new(db)
        }).clone();
    }
    #[cfg(not(windows))]
    system_fonts()
}

pub fn render_svg(svg: &str, size: u32) -> Option<Image> {
    let mut opt = resvg::usvg::Options::default();
    if svg.contains("<text") { opt.fontdb = icon_fonts(); }
    let tree = resvg::usvg::Tree::from_str(svg, &opt).ok()?;
    let mut pm = resvg::tiny_skia::Pixmap::new(size, size)?;
    let s = tree.size();
    let sc = size as f32 / s.width().max(s.height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sc, sc), &mut pm.as_mut());
    // tiny-skia stores premultiplied RGBA; Image::from_rgba expects straight alpha
    let mut rgba = pm.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a > 0 && a < 255 { for c in &mut px[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8; } }
    }
    Image::from_rgba(size, size, &rgba)
}

fn cached(key: &str, size: u32, src: impl FnOnce() -> Option<&'static str>) -> Option<Image> {
    if let Some(v) = CACHE.with(|c| c.borrow().get(&size).and_then(|m| m.get(key)).cloned()) { return v; }
    let img = src().and_then(|s| render_svg(s, size));
    CACHE.with(|c| c.borrow_mut().entry(size).or_default().insert(key.to_string(), img.clone()));
    img
}

/// Icon from a picture file (own buttons), read once.
pub fn from_file(path: &str, size: u32) -> Option<Image> {
    thread_local! { static FILES: RefCell<HashMap<(String, u32), Option<Image>>> = RefCell::new(HashMap::new()); }
    let k = (path.to_string(), size);
    if let Some(v) = FILES.with(|c| c.borrow().get(&k).cloned()) { return v; }
    let img = load_image(path, Some(size)).ok();
    FILES.with(|c| c.borrow_mut().insert(k, img.clone()));
    img
}

/// Name of the toolbar drawing for a command (keys of pixicons.DRAW).
pub fn tool_name(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "cm_RereadSource" | "cm_RereadF2" => "reread", "cm_BriefView" => "brief", "cm_FullView" => "full", "cm_ThumbnailsView" => "thumbs",
        "cm_TreeView" => "tree", "cm_QuickView" => "quickview", "cm_SelectAll" | "cm_SelectAllBoth" => "select_all",
        "cm_InvertSelection" | "cm_ExchangeSelBoth" => "invert", "cm_PackFiles" | "cm_TestArchive" => "pack", "cm_UnpackFiles" => "unpack",
        "cm_SearchFor" | "cm_QuickSearch" => "search", "cm_QuickFilter" | "cm_UserFilter" => "filter", "cm_MultiRenameFiles" | "cm_RenameOnly" => "multirename",
        "cm_CompareDirs" => "compare_dirs", "cm_SyncDirs" => "sync", "cm_CompareFilesByContent" => "compare_files", "cm_OpenTerminal" => "terminal",
        "cm_ConfigShowHidden" => "hidden", "cm_Config" => "config", "cm_Copy" | "cm_CopySamePanel" | "cm_CopyToClipboard" => "copy", "cm_RenMov" => "move",
        "cm_MkDir" => "mkdir", "cm_Delete" | "cm_DeletePermanent" => "delete", "cm_View" => "view", "cm_Edit" | "cm_EditNewFile" => "edit",
        "cm_ConnectNetwork" => "network", "cm_DisconnectNetwork" => "disconnect", "cm_DirHotlist" => "hotlist", "cm_SwapPanels" => "swap",
        "cm_TargetEqualSource" => "target_eq_source", "cm_OpenNewTab" => "new_tab", "cm_CopyNamesToClip" | "cm_CopyFullNamesToClip" => "clipboard_names",
        "cm_CalcSpace" => "calcspace", "cm_Properties" | "cm_ChangeAttributes" => "properties", "cm_PasteFromClipboard" => "paste",
        "cm_CutToClipboard" => "cut", "cm_Exit" => "exit", "cm_SplitFile" => "split", "cm_Keyboard" | "cm_About" | "cm_CheckUpdates" => "help",
        _ => return None,
    })
}

thread_local! { static DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// Line icons are drawn for a light or a dark background.
pub fn set_dark(dark: bool) { DARK.with(|d| d.set(dark)); }

pub fn tool(cmd: &str, size: u32) -> Option<Image> { line(tool_name(cmd)?, size) }

/// Line icon by its file name in icons/tool.
pub fn line(n: &str, size: u32) -> Option<Image> {
    let dark = DARK.with(|d| d.get());
    let key = format!("tool:{dark}:{n}");
    if let Some(v) = CACHE.with(|c| c.borrow().get(&size).and_then(|m| m.get(&key)).cloned()) { return v; }
    let (text, accent) = if dark { ("#CFCFD2", "#FFCF5C") } else { ("#45454A", "#C98500") };
    let img = d::TOOL.iter().find(|x| x.0 == n).and_then(|x| render_svg(&x.1.replace("currentColor", text).replace("#2F54EB", accent), size));
    CACHE.with(|c| c.borrow_mut().entry(size).or_default().insert(key, img.clone()));
    img
}

pub fn folder(size: u32) -> Option<Image> { cached("folder", size, || Some(d::FOLDER)) }
pub fn folder_remote(size: u32) -> Option<Image> { cached("folder-remote", size, || Some(d::FOLDER_REMOTE)) }
pub fn exe(size: u32) -> Option<Image> { cached("exe", size, || Some(d::EXE)) }
pub fn generic_file(size: u32) -> Option<Image> { cached("file", size, || Some(d::FILE)) }

pub fn drive(kind: &str, size: u32) -> Option<Image> {
    match kind {
        "user-home" => cached("home", size, || Some(d::HOME)),
        "drive-removable-media" => cached("usb", size, || Some(d::USB)),
        "folder-remote" => folder_remote(size),
        _ => cached("drive", size, || Some(d::DRIVE)),
    }
}

/// Icon for a file name (by extension).
pub fn for_name(name: &str, is_dir: bool, size: u32) -> Option<Image> {
    if is_dir { return folder(size); }
    let ext = crate::util::split_ext(name, false).1.to_lowercase();
    if !ext.is_empty()
        && let Some(i) = cached(&format!("ext:{ext}"), size, || d::EXT.iter().find(|x| x.0 == ext).map(|x| x.1)) { return Some(i); }
    generic_file(size)
}

/// The application icon as RGBA for the window.
/// `assets/pixelcommander-64.png` is `assets/pixelcommander.png` scaled down (decoding that took longer than anything else at the start).
pub fn app_icon() -> Option<(u32, u32, Vec<u8>)> {
    static ICON: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
    ICON.get_or_init(decode_app_icon).clone()
}
/// The application icon for drawing inside the window.
pub fn logo() -> Option<Image> {
    thread_local! { static LOGO: Option<Image> = app_icon().and_then(|(w, h, d)| Image::from_rgba(w, h, &d)); }
    LOGO.with(|l| l.clone())
}
fn decode_app_icon() -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(include_bytes!("../assets/pixelcommander-64.png")).ok()?.to_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "ico", "tif", "tiff", "xpm", "pbm", "pgm", "ppm"];

pub fn is_image(name: &str) -> bool { IMAGE_EXT.contains(&crate::util::split_ext(name, false).1.to_lowercase().as_str()) }

/// Width, height, RGBA.
type Pixels = (u32, u32, Vec<u8>);

/// Decode an image file (raster or SVG) into an Image, scaled to fit in max×max if given.
pub fn load_image(path: &str, max: Option<u32>) -> Result<Image, String> {
    let (w, h, rgba) = decode(path, max)?;
    Image::from_rgba(w, h, &rgba).ok_or_else(|| "image".into())
}

/// Pictures decoded in the background. The newest request is served first.
struct Loader { keep: usize, queue: usize, done: HashMap<Key, Option<Image>>, waiting: std::collections::HashSet<Key>, jobs: Jobs, rx: std::sync::mpsc::Receiver<(Key, Option<Pixels>)> }
/// Path and modification time.
type Key = (String, Option<i64>);
type Jobs = std::sync::Arc<(std::sync::Mutex<Vec<Key>>, std::sync::Condvar)>;

impl Loader {
    /// `max`: size in pixels, `keep`: finished pictures in memory, `queue`: waiting requests (older ones are dropped).
    fn new(max: u32, threads: usize, keep: usize, queue: usize) -> Self {
        let jobs = Jobs::default();
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..threads {
            let (jobs, tx) = (jobs.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let k = {
                    let mut q = jobs.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop { match q.pop() { Some(k) => break k, None => q = jobs.1.wait(q).unwrap_or_else(|e| e.into_inner()) } }
                };
                // a damaged file may make a decoder panic, the thread has to go on
                let r = std::panic::catch_unwind(|| decode(&k.0, Some(max)).ok()).unwrap_or(None);
                if tx.send((k, r)).is_err() { return; }
            });
        }
        Loader { keep, queue, done: HashMap::new(), waiting: Default::default(), jobs, rx }
    }
    fn get(&mut self, path: &str, mtime: Option<i64>, ui: &mut pixelui::Ui) -> Option<Option<Image>> {
        while let Ok((k, r)) = self.rx.try_recv() {
            self.waiting.remove(&k);
            if self.done.len() >= self.keep { self.done.clear(); }
            self.done.insert(k, r.and_then(|(w, h, p)| Image::from_rgba(w, h, &p)));
        }
        let k = (path.to_string(), mtime);
        if let Some(v) = self.done.get(&k) { return Some(v.clone()); }
        ui.repaint_after(std::time::Duration::from_millis(15));
        if self.waiting.insert(k.clone()) {
            let mut q = self.jobs.0.lock().unwrap_or_else(|e| e.into_inner());
            q.push(k);
            // passed long ago: forget it, it comes back when it is visible again
            if q.len() > self.queue { let old = q.remove(0); self.waiting.remove(&old); }
            self.jobs.1.notify_one();
        }
        None
    }
}

/// Small preview of a picture; None while it is being loaded, Some(None) if it is not readable.
pub fn thumb(path: &str, mtime: Option<i64>, ui: &mut pixelui::Ui) -> Option<Option<Image>> {
    thread_local! { static L: RefCell<Option<Loader>> = const { RefCell::new(None) }; }
    let n = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 4);
    L.with(|l| l.borrow_mut().get_or_insert_with(|| Loader::new(176, n, 2000, 400)).get(path, mtime, ui))
}

/// The same in the size for the quick view.
pub fn preview(path: &str, mtime: Option<i64>, ui: &mut pixelui::Ui) -> Option<Option<Image>> {
    thread_local! { static L: RefCell<Option<Loader>> = const { RefCell::new(None) }; }
    L.with(|l| l.borrow_mut().get_or_insert_with(|| Loader::new(1600, 2, 8, 1)).get(path, mtime, ui))
}

/// The whole picture, turned the way the camera was held.
pub fn open_rgba(path: &str) -> Option<image::RgbaImage> { let (w, h, p) = decode(path, None).ok()?; image::RgbaImage::from_raw(w, h, p) }

fn decode(path: &str, max: Option<u32>) -> Result<Pixels, String> {
    if path.to_lowercase().ends_with(".svg") {
        let data = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut opt = resvg::usvg::Options::default();
        if data.contains("<text") { opt.fontdb = system_fonts(); }
        let tree = resvg::usvg::Tree::from_str(&data, &opt).map_err(|e| e.to_string())?;
        let s = tree.size();
        let sc = max.map(|m| m as f32 / s.width().max(s.height())).unwrap_or(1.0).min(if max.is_some() { 1e9 } else { 1.0 });
        let (w, h) = (((s.width() * sc).ceil() as u32).max(1), ((s.height() * sc).ceil() as u32).max(1));
        if w > 16384 || h > 16384 || w as u64 * h as u64 > 1 << 27 { return Err(format!("Image too large: {w}×{h}")); }
        let mut pm = resvg::tiny_skia::Pixmap::new(w, h).ok_or("size")?;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sc, sc), &mut pm.as_mut());
        let mut rgba = pm.take();
        for px in rgba.as_chunks_mut::<4>().0 { let a = px[3] as u32; if a > 0 && a < 255 { for c in &mut px[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8; } } }
        return Ok((w, h, rgba));
    }
    // cap decoder memory so a hostile/huge image cannot exhaust RAM
    let mut rd = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut lim = image::Limits::default(); lim.max_alloc = Some(1 << 30); lim.max_image_width = Some(32768); lim.max_image_height = Some(32768);
    rd.limits(lim.clone());
    let err = |e: image::ImageError| e.to_string();
    let mut dec = rd.into_decoder().map_err(err)?;
    lim.reserve(image::ImageDecoder::total_bytes(&dec)).map_err(err)?;
    image::ImageDecoder::set_limits(&mut dec, lim).map_err(err)?;
    // photos: how the camera was held
    let turn = image::ImageDecoder::orientation(&mut dec).unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec).map_err(err)?;
    if let Some(m) = max && (img.width() > m || img.height() > m) { img = img.thumbnail(m, m); }
    img.apply_orientation(turn);
    let rgba = img.into_rgba8();
    Ok((rgba.width(), rgba.height(), rgba.into_raw()))
}
