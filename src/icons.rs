//! Icons: the Windows-11 style SVGs of the Python version, rendered with resvg and cached per size.
use crate::icon_data as d;
use pixelui::Image;
use std::{cell::RefCell, collections::HashMap};

thread_local! { static CACHE: RefCell<HashMap<(String, u32), Option<Image>>> = RefCell::new(HashMap::new()); }

pub fn render_svg(svg: &str, size: u32) -> Option<Image> {
    // system fonts are loaded once, not per icon
    static FONTS: std::sync::OnceLock<std::sync::Arc<resvg::usvg::fontdb::Database>> = std::sync::OnceLock::new();
    let opt = resvg::usvg::Options { fontdb: FONTS.get_or_init(|| { let mut db = resvg::usvg::fontdb::Database::new(); db.load_system_fonts(); std::sync::Arc::new(db) }).clone(), ..Default::default() };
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
    let k = (key.to_string(), size);
    if let Some(v) = CACHE.with(|c| c.borrow().get(&k).cloned()) { return v; }
    let img = src().and_then(|s| render_svg(s, size));
    CACHE.with(|c| c.borrow_mut().insert(k, img.clone()));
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

pub fn tool(cmd: &str, size: u32) -> Option<Image> {
    let n = tool_name(cmd)?;
    cached(&format!("tool:{n}"), size, || d::TOOL.iter().find(|x| x.0 == n).map(|x| x.1))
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
/// Decoded once: the source PNG is large and child windows ask for it every frame.
pub fn app_icon() -> Option<(u32, u32, Vec<u8>)> {
    static ICON: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
    ICON.get_or_init(decode_app_icon).clone()
}
fn decode_app_icon() -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(include_bytes!("../assets/pixelcommander.png")).ok()?.to_rgba8();
    let img = image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Triangle);
    Some((64, 64, img.into_raw()))
}

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "ico", "tif", "tiff", "xpm", "pbm", "pgm", "ppm"];

pub fn is_image(name: &str) -> bool { IMAGE_EXT.contains(&crate::util::split_ext(name, false).1.to_lowercase().as_str()) }

/// Decode an image file (raster or SVG) into an Image, scaled to fit in max×max if given.
pub fn load_image(path: &str, max: Option<u32>) -> Result<Image, String> {
    if path.to_lowercase().ends_with(".svg") {
        let data = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let opt = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_str(&data, &opt).map_err(|e| e.to_string())?;
        let s = tree.size();
        let sc = max.map(|m| m as f32 / s.width().max(s.height())).unwrap_or(1.0).min(if max.is_some() { 1e9 } else { 1.0 });
        let (w, h) = (((s.width() * sc).ceil() as u32).max(1), ((s.height() * sc).ceil() as u32).max(1));
        if w > 16384 || h > 16384 || w as u64 * h as u64 > 1 << 27 { return Err(format!("Image too large: {w}×{h}")); }
        let mut pm = resvg::tiny_skia::Pixmap::new(w, h).ok_or("size")?;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sc, sc), &mut pm.as_mut());
        let mut rgba = pm.take();
        for px in rgba.as_chunks_mut::<4>().0 { let a = px[3] as u32; if a > 0 && a < 255 { for c in &mut px[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8; } } }
        return Image::from_rgba(w, h, &rgba).ok_or_else(|| "image".into());
    }
    // cap decoder memory so a hostile/huge image cannot exhaust RAM
    let mut rd = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut lim = image::Limits::default(); lim.max_alloc = Some(1 << 30); lim.max_image_width = Some(32768); lim.max_image_height = Some(32768);
    rd.limits(lim);
    let mut img = rd.decode().map_err(|e| e.to_string())?;
    if let Some(m) = max && (img.width() > m || img.height() > m) { img = img.thumbnail(m, m); }
    let rgba = img.to_rgba8();
    Image::from_rgba(rgba.width(), rgba.height(), rgba.as_raw()).ok_or_else(|| "image".into())
}
