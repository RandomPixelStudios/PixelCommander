//! Image viewer (F3 / Enter on a picture): pictures are read in the background, animations play, with full screen and slide show.
use crate::{config, i18n::tr, icons, trf, util, windows::{close_key, WinAction}};
use pixelui::*;
use std::{collections::HashMap, sync::mpsc, time::{Duration, Instant}};

// the viewer is always dark: colours of a picture look right beside dark grey only
const BACK: Color = Color::rgb(24, 24, 26);
const SURFACE: Color = Color::rgb(38, 38, 41);
const TEXT: Color = Color::rgb(236, 236, 238);
const MUTED: Color = Color::rgb(150, 150, 156);
const ACCENT: Color = Color::rgb(255, 207, 92);
const BTN: f32 = 34.0;

/// Round icon button on dark ground.
fn button(ui: &mut Ui, r: Rect, icon: &str, tip: &str, on: bool) -> bool {
    let id = Id::new(("iv-btn", icon, tip, r.x as i32, r.y as i32));
    let resp = ui.interact(r, id);
    let white = Color::rgb(255, 255, 255);
    if on { ui.fill_rounded(r, ACCENT.with_alpha(40), 9.0); }
    if resp.hovered { ui.fill_rounded(r, white.with_alpha(if resp.held { 50 } else { 26 }), 9.0); ui.set_cursor(Cursor::Pointer); }
    if let Some(i) = icons::line_on(icon, 40, true) { ui.image(r.centered(20.0, 20.0), &i); }
    ui.tooltip(&resp, id.with("tip"), tip);
    resp.clicked
}

const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };

/// How a picture is turned: first mirrored left to right, then `rot` quarter turns to the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Turn { pub rot: u8, pub flip: bool }
impl Turn {
    fn rotate(&mut self, quarters: u8) { self.rot = (self.rot + quarters) % 4; }
    /// Mirror what is on the screen, left to right or upside down.
    fn mirror(&mut self, vertical: bool) { self.rot = (4 - self.rot + if vertical { 2 } else { 0 }) % 4; self.flip = !self.flip; }
    fn apply(self, mut i: image::RgbaImage) -> image::RgbaImage {
        use image::imageops::*;
        if self.flip { flip_horizontal_in_place(&mut i); }
        match self.rot { 0 => i, 1 => rotate90(&i), 2 => { rotate180_in_place(&mut i); i } _ => rotate270(&i) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key_ { path: String, mtime: Option<i64>, turn: Turn }

/// A frame of an animation; the picture for drawing is made when it is shown for the first time.
struct Frame { raw: Option<image::RgbaImage>, img: Option<Image>, ms: u32 }
struct Pic { frames: Vec<Frame>, w: u32, h: u32, info: Vec<(&'static str, String)> }
impl Pic {
    fn image(&mut self, i: usize) -> Option<Image> {
        let f = self.frames.get_mut(i)?;
        if let Some(r) = f.raw.take() { f.img = Image::from_rgba(r.width(), r.height(), r.as_raw()); }
        f.img.clone()
    }
}
type Loaded = Result<Pic_, String>;
/// What the background thread delivers (an [`Image`] cannot be sent between threads).
struct Pic_ { frames: Vec<icons::Frame>, info: Vec<(&'static str, String)> }

/// What a button, key or menu entry does.
#[derive(Clone, Copy, PartialEq)]
enum A { Prev, Next, In, Out, One, Fit, Width, Left, Right, FlipH, FlipV, Copy, Full, Slide, Info, Strip, Enlarge, Delete, Pause, Show, First, Last, Secs(i64), Close }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom { Fit, Width, By(f32) }

pub struct ImageWin {
    pub id: u64, pub files: Vec<String>, pub idx: usize,
    turn: Turn, zoom: Zoom, pan: (f32, f32),
    /// `pan` when the mouse button went down
    pan_from: Option<(f32, f32)>,
    done: HashMap<Key_, Result<Pic, String>>, running: Vec<(Key_, mpsc::Receiver<Loaded>)>,
    /// The picture on the screen; it stays until the next one is ready.
    shown: Option<Key_>,
    dates: HashMap<String, (Option<i64>, Instant)>,
    frame: usize, frame_at: Instant, paused: bool,
    slide: Option<Instant>, ask_delete: bool, msg: String,
    /// Scale and size of the picture and the place it was drawn in (last frame).
    scale: f32, size: (f32, f32), body: Rect,
    /// Where the pointer was and since when: in full screen the controls disappear when it rests.
    pointer: (Option<(f32, f32)>, Instant),
}

/// Limits how far a picture of `size` is moved from the middle of the window, so that a part of it always stays in sight.
pub fn keep_visible(pan: f32, size: f32, window: f32) -> f32 {
    let max = ((size + window) / 2.0 - size.min(window).min(80.0)).max(0.0);
    pan.clamp(-max, max)
}

fn mtime(path: &str) -> Option<i64> { crate::vfs::local_entry(path, None).and_then(|e| e.mtime) }

impl ImageWin {
    pub fn new(id: u64, path: &str, siblings: Vec<String>) -> Self {
        let mut files: Vec<String> = siblings.into_iter().filter(|f| icons::is_image(f)).collect();
        if !files.iter().any(|f| f == path) { files = vec![path.to_string()]; }
        let idx = files.iter().position(|f| f == path).unwrap_or(0);
        ImageWin { id, files, idx, turn: Turn::default(), zoom: Zoom::Fit, pan: (0.0, 0.0), pan_from: None, done: HashMap::new(), running: vec![], shown: None,
            dates: HashMap::new(), frame: 0, frame_at: Instant::now(), paused: false, slide: None, ask_delete: false, msg: String::new(),
            scale: 1.0, size: (0.0, 0.0), body: Rect::default(), pointer: (None, Instant::now()) }
    }
    fn path(&self) -> &str { &self.files[self.idx] }
    /// The key of a file; its date is looked at once per second, so a picture changed by another program is read again.
    fn key(&mut self, i: usize, turn: Turn) -> Key_ {
        let path = self.files[i].clone();
        let d = self.dates.entry(path.clone()).or_insert_with(|| (mtime(&path), Instant::now()));
        if d.1.elapsed() > Duration::from_secs(1) { *d = (mtime(&path), Instant::now()); }
        Key_ { mtime: d.0, path, turn }
    }
    /// Collect finished pictures, start reading the current one and its neighbours.
    fn load(&mut self, ui: &mut Ui) -> Key_ {
        let cur = self.key(self.idx, self.turn);
        let mut want = vec![cur.clone()];
        for i in [self.idx + 1, self.idx.wrapping_sub(1)] {
            if i < self.files.len() && std::fs::metadata(&self.files[i]).is_ok_and(|m| m.len() < 30 << 20) { want.push(self.key(i, Turn::default())); }
        }
        let mut done = Vec::new();
        self.running.retain(|(k, rx)| match rx.try_recv() {
            Ok(r) => { done.push((k.clone(), r)); false }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(_) => { done.push((k.clone(), Err(tr("This picture cannot be read.")))); false }
        });
        for (k, r) in done {
            self.done.insert(k, r.map(|p| Pic {
                w: p.frames[0].0.width(), h: p.frames[0].0.height(), info: p.info,
                frames: p.frames.into_iter().map(|(i, ms)| Frame { raw: Some(i), img: None, ms }).collect(),
            }));
        }
        let shown = self.shown.clone();
        self.done.retain(|k, _| want.contains(k) || Some(k) == shown.as_ref());
        for k in want {
            if self.done.contains_key(&k) || self.running.iter().any(|r| r.0 == k) || self.running.len() >= if k == cur { 3 } else { 2 } { continue; }
            let (tx, rx) = mpsc::channel();
            let (path, turn) = (k.path.clone(), k.turn);
            std::thread::spawn(move || {
                // a damaged file may make a decoder panic: then nothing is sent
                let r = icons::frames(&path).map(|(f, info)| Pic_ { frames: f.into_iter().map(|(i, ms)| (turn.apply(i), ms)).collect(), info });
                let _ = tx.send(r);
            });
            self.running.push((k, rx));
        }
        if !self.running.is_empty() { ui.repaint_after(Duration::from_millis(10)); }
        if self.done.contains_key(&cur) && self.shown.as_ref() != Some(&cur) {
            if self.shown.as_ref().is_none_or(|s| s.path != cur.path) { self.frame = 0; self.paused = false; }
            self.frame_at = Instant::now();
            // the time of the slide show counts from when the picture is there
            if self.slide.is_some() { self.slide = Some(Instant::now()); }
            self.shown = Some(cur.clone());
        }
        cur
    }
    fn go(&mut self, by: i64) {
        let i = (self.idx as i64).saturating_add(by).clamp(0, self.files.len() as i64 - 1) as usize;
        if i != self.idx { self.idx = i; self.reset(); }
    }
    fn reset(&mut self) { self.turn = Turn::default(); self.zoom = Zoom::Fit; self.pan = (0.0, 0.0); self.msg.clear(); }
    /// Zoom so that the point `at` of the window stays where it is.
    fn zoom_by(&mut self, factor: f32, at: Option<(f32, f32)>) {
        let z = (self.scale * factor).clamp(0.01, 40.0);
        let (cx, cy) = self.body.center();
        let m = at.unwrap_or((cx, cy));
        let f = z / self.scale;
        self.pan = (m.0 - cx - (m.0 - cx - self.pan.0) * f, m.1 - cy - (m.1 - cy - self.pan.1) * f);
        self.zoom = Zoom::By(z);
    }
    /// The picture with pan, zoom and animation. Also used by the Lister.
    pub fn view(&mut self, ui: &mut Ui, body: Rect) {
        let cur = self.load(ui);
        self.body = body;
        ui.fill(body, BACK);
        let id = Id::new(("iv-pan", self.id));
        let resp = ui.interact(body, id);
        // drag_delta is the whole way since the button went down
        if resp.dragging {
            let from = *self.pan_from.get_or_insert(self.pan);
            self.pan = (from.0 + resp.drag_delta.0, from.1 + resp.drag_delta.1);
            ui.set_cursor(Cursor::Move);
        } else { self.pan_from = None; }
        let Some(k) = self.shown.clone() else { ui.spinner(body.centered(32.0, 32.0)); return };
        let (mut shown, mut next) = (None, None);
        if let Some(Ok(p)) = self.done.get_mut(&k) {
            let n = p.frames.len();
            if n > 1 && !self.paused {
                let mut ms = Duration::from_millis(p.frames[self.frame % n].ms as u64);
                if self.frame_at.elapsed() >= ms {
                    self.frame = (self.frame + 1) % n;
                    self.frame_at = Instant::now();
                    ms = Duration::from_millis(p.frames[self.frame].ms as u64);
                }
                next = Some(ms.saturating_sub(self.frame_at.elapsed()));
            }
            shown = p.image(self.frame % n).map(|i| (i, p.w as f32, p.h as f32));
        }
        if let Some(d) = next { ui.repaint_after(d); }
        if let Some((img, iw, ih)) = shown {
            let (_, wy) = ui.take_wheel(body);
            let fit = (body.w / iw).min(body.h / ih).min(if config::b("image_enlarge") { 1e3 } else { 1.0 });
            self.scale = match self.zoom { Zoom::Fit => fit, Zoom::Width => body.w / iw, Zoom::By(z) => z };
            if wy != 0.0 { let m = ui.mouse(); self.zoom_by(1.2f32.powf(wy.clamp(-4.0, 4.0)), m); }
            let z = if let Zoom::By(z) = self.zoom { z } else { self.scale };
            self.scale = z;
            let (w, h) = (iw * z, ih * z);
            self.size = (w, h);
            self.pan = (keep_visible(self.pan.0, w, body.w), keep_visible(self.pan.1, h, body.h));
            let r = Rect::new(body.x + (body.w - w) / 2.0 + self.pan.0, body.y + (body.h - h) / 2.0 + self.pan.1, w, h);
            let mut c = ui.child(body);
            // a soft shadow lifts the picture off the ground
            if w < body.w || h < body.h { for i in 1..=6 { c.fill_rounded(r.expand(i as f32 * 2.0), Color::rgb(0, 0, 0).with_alpha(16), 3.0 + i as f32 * 2.0); } }
            if icons::has_alpha(&k.path) {
                // chequered, so transparent parts can be told from white or black ones
                let v = r.intersect(&body);
                c.fill(v, Color::rgb(205, 205, 205));
                let s = 12.0;
                let (nx, ny) = ((v.w / s) as i32 + 1, (v.h / s) as i32 + 1);
                for y in 0..ny { for x in (y % 2..nx).step_by(2) { c.fill(Rect::new(v.x + x as f32 * s, v.y + y as f32 * s, s, s).intersect(&v), Color::rgb(165, 165, 165)); } }
            }
            if z >= 3.0 { c.image_pixelated(r, &img); } else { c.image(r, &img); }
        } else if let Some(Err(e)) = self.done.get(&k) {
            let c = body.centered(body.w.min(560.0), 130.0);
            if let Some(i) = icons::line_on("iv_broken", 96, true) { ui.image(Rect::new(c.x + c.w / 2.0 - 24.0, c.y, 48.0, 48.0), &i); }
            let fs = ui.font_size();
            ui.text_in(Rect::new(c.x, c.y + 62.0, c.w, 24.0), &tr("This picture cannot be read."), FontId::Bold, fs + 2.0, TEXT, 0.5);
            ui.text_in(Rect::new(c.x, c.y + 90.0, c.w, 20.0), e, FontId::Sans, fs, MUTED, 0.5);
        }
        if k != cur { ui.spinner(Rect::new(body.right() - 36.0, body.y + 12.0, 24.0, 24.0)); }
    }
    /// Size, zoom, frame for the status line.
    pub fn status(&self) -> String {
        let Some(Ok(p)) = self.shown.as_ref().and_then(|k| self.done.get(k)) else { return String::new() };
        let mut s = format!("{} × {}   {:.0}%", p.w, p.h, self.scale * 100.0);
        if p.frames.len() > 1 { s += &format!("   {} {}/{}", tr("Frame"), self.frame % p.frames.len() + 1, p.frames.len()); }
        s
    }
    /// Copies the shown picture (as it is turned) to the clipboard.
    fn copy_image(&mut self) {
        let Some(i) = icons::open_rgba(self.path()).map(|i| self.turn.apply(i)) else { return };
        pixelui::set_clipboard_image(i.width(), i.height(), i.as_raw());
        self.msg = tr("Copied.");
    }
    /// Keys for zoom and turning, shared with the Lister.
    pub fn view_keys(&mut self, ui: &mut Ui) {
        if ui.key(Key::Char('+'), Mods::NONE) || ui.key(Key::NumPlus, Mods::NONE) { self.zoom_by(1.25, None); }
        if ui.key(Key::Char('-'), Mods::NONE) || ui.key(Key::NumMinus, Mods::NONE) { self.zoom_by(0.8, None); }
        if ui.key(Key::Char('0'), Mods::NONE) || ui.key(Key::NumMul, Mods::NONE) { self.zoom = Zoom::Fit; self.pan = (0.0, 0.0); }
        if ui.key(Key::Char('r'), Mods::NONE) { self.turn.rotate(1); }
        if ui.key(Key::Char('l'), Mods::NONE) { self.turn.rotate(3); }
        // a picture larger than the window is moved with the cursor keys
        let wide = self.size.0 > self.body.w + 1.0; let high = self.size.1 > self.body.h + 1.0;
        if wide { if ui.key(Key::Left, Mods::NONE) { self.pan.0 += 80.0; } if ui.key(Key::Right, Mods::NONE) { self.pan.0 -= 80.0; } }
        if high { if ui.key(Key::Up, Mods::NONE) { self.pan.1 += 80.0; } if ui.key(Key::Down, Mods::NONE) { self.pan.1 -= 80.0; } }
    }
    fn delete(&mut self, actions: &mut Vec<WinAction>) -> bool {
        let p = self.path().to_string();
        let r = if config::b("use_trash") { util::move_to_trash(&p) } else { std::fs::remove_file(&p).map_err(|e| e.to_string()) };
        if let Err(e) = r { self.msg = e; return true; }
        actions.push(WinAction::Refresh);
        self.files.remove(self.idx);
        if self.files.is_empty() { return false; }
        self.idx = self.idx.min(self.files.len() - 1);
        self.reset();
        true
    }
    fn strip(&mut self, ui: &mut Ui, r: Rect) {
        let w = r.h + 14.0;
        let n = ((r.w / w).ceil() as usize + 1) | 1;
        let first = self.idx.saturating_sub(n / 2);
        let x0 = r.x + r.w / 2.0 - w / 2.0 - (self.idx - first) as f32 * w;
        let mut go = None;
        let mut c = ui.child(r);
        for i in first..(first + n).min(self.files.len()) {
            let cell = Rect::new(x0 + (i - first) as f32 * w, r.y, w, r.h).shrink(4.0);
            let resp = c.interact(cell, Id::new(("iv-strip", self.id, i)));
            let cur = i == self.idx;
            c.fill_rounded(cell, SURFACE, 7.0);
            let k = self.key(i, Turn::default());
            match icons::thumb(&k.path, k.mtime, &mut c) {
                Some(Some(img)) => { let (iw, ih) = img.fit(cell.w - 8.0, cell.h - 8.0, 1.0); c.image(cell.centered(iw, ih), &img); }
                Some(None) => if let Some(img) = icons::line_on("iv_broken", 48, true) { c.image(cell.centered(24.0, 24.0), &img); },
                None => {}
            }
            // the others step back a little
            if cur { c.stroke_rounded(cell, ACCENT, 2.0, 7.0); } else if resp.hovered { c.stroke_rounded(cell, MUTED, 1.0, 7.0); c.set_cursor(Cursor::Pointer); } else { c.fill_rounded(cell, BACK.with_alpha(110), 7.0); }
            if resp.clicked { go = Some(i as i64 - self.idx as i64); }
        }
        let (_, wy) = c.take_wheel(r);
        if wy != 0.0 { go = Some(if wy > 0.0 { -1 } else { 1 }); }
        if let Some(d) = go { self.go(d); }
    }
    /// Column on the right with everything known about the picture.
    fn info_panel(&self, ui: &mut Ui, r: Rect) {
        let mut rows: Vec<(String, String)> = vec![(tr("Name"), util::basename(self.path()))];
        if let Some(e) = crate::vfs::local_entry(self.path(), None) {
            rows.push((tr("Size"), util::human_size(e.size)));
            if let Some(t) = e.mtime.and_then(|t| chrono::DateTime::from_timestamp(t, 0)) { rows.push((tr("Date"), t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())); }
        }
        if let Some(Ok(p)) = self.shown.as_ref().filter(|k| k.path == self.path()).and_then(|k| self.done.get(k)) {
            rows.push((tr("Pixels"), format!("{} × {}  ({:.1} MP)", p.w, p.h, p.w as f64 * p.h as f64 / 1e6)));
            rows.extend(p.info.iter().map(|(k, v)| (tr(k), v.clone())));
        }
        rows.push((tr("Folder"), util::parent_dir(self.path())));
        ui.fill_rounded(r, SURFACE, 12.0);
        let fs = ui.font_size();
        let mut c = ui.child(r.shrink(18.0));
        let h = c.take_top(30.0);
        c.text_in(h, &tr("Photo details"), FontId::Bold, fs + 2.0, TEXT, 0.0);
        for (k, v) in &rows {
            c.take_top(8.0);
            let a = c.take_top(fs + 5.0);
            c.text_in(a, k, FontId::Sans, fs - 1.5, MUTED, 0.0);
            let area = c.rect;
            // paths have no spaces to wrap at
            let (mut v2, mut w) = (String::new(), 0.0);
            for ch in v.chars() { let a = c.text_width(ch.encode_utf8(&mut [0; 4])); if ch == ' ' { w = 0.0; } else if w + a > area.w - 4.0 { v2.push('\n'); w = 0.0; } w += a; v2.push(ch); }
            let h = c.label_wrapped(area, &v2, TEXT);
            c.take_top(h + 4.0);
        }
    }
    /// The bar at the bottom: turning, zoom, slide show.
    fn controls(&mut self, ui: &mut Ui, r: Rect, full: bool, act: &mut Option<A>) -> Rect {
        let items: [(&str, String, bool, A); 11] = [
            ("iv_prev", tr("Previous (PgUp)"), false, A::Prev), ("iv_next", tr("Next (PgDn / Space)"), false, A::Next),
            ("iv_left", tr("Rotate left (L)"), false, A::Left), ("iv_right", tr("Rotate right (R)"), false, A::Right), ("iv_mirror", tr("Mirror (H)"), false, A::FlipH),
            ("iv_minus", tr("Zoom out (-)"), false, A::Out), ("iv_plus", tr("Zoom in (+)"), false, A::In),
            ("iv_fit", tr("Fit to window (0)"), self.zoom == Zoom::Fit, A::Fit), ("iv_width", tr("Fit to width (W)"), self.zoom == Zoom::Width, A::Width), ("iv_one", tr("Original size (1)"), self.zoom == Zoom::By(1.0), A::One),
            (if self.slide.is_some() { "iv_pause" } else { "iv_play" }, tr("Slide show (S)"), self.slide.is_some(), A::Slide)];
        let (gap, percent) = (13.0, 54.0);
        let w = items.len() as f32 * (BTN + 2.0) + 3.0 * gap + percent + 10.0;
        let pill = Rect::new(r.x + ((r.w - w) / 2.0).max(4.0), r.y + (r.h - 44.0) / 2.0, w, 44.0);
        ui.fill_rounded(pill, SURFACE.with_alpha(if full { 225 } else { 255 }), 14.0);
        ui.stroke_rounded(pill, Color::rgb(255, 255, 255).with_alpha(18), 1.0, 14.0);
        let mut x = pill.x + 6.0;
        for (i, (icon, tip, on, a)) in items.iter().enumerate() {
            if [2, 5, 10].contains(&i) { ui.vline(x + gap / 2.0 - 1.0, pill.y + 12.0, pill.bottom() - 12.0, Color::rgb(255, 255, 255).with_alpha(30)); x += gap; }
            if button(ui, Rect::new(x, pill.y + 5.0, BTN, BTN), icon, tip, *on) { *act = Some(*a); }
            x += BTN + 2.0;
            if i == 5 { let fs = ui.font_size(); ui.text_in(Rect::new(x, pill.y, percent, pill.h), &format!("{:.0}%", self.scale * 100.0), FontId::Sans, fs, TEXT, 0.5); x += percent; }
        }
        pill
    }
    /// Name and size of the picture, buttons for the window.
    fn title_bar(&mut self, ui: &mut Ui, r: Rect, full: bool, act: &mut Option<A>) {
        let mut x = r.right() - 8.0 - BTN;
        for (icon, tip, on, a) in [
            (if full { "iv_window" } else { "iv_full" }, tr("Full screen (F11)"), false, A::Full), ("iv_info", tr("Photo details (I)"), config::b("image_info"), A::Info),
            ("iv_strip", tr("Film strip (T)"), config::b("image_strip"), A::Strip), ("copy", tr("Copy image (Ctrl+C)"), false, A::Copy), ("delete", format!("{} (Del)", tr("Delete")), false, A::Delete)] {
            if button(ui, Rect::new(x, r.y + (r.h - BTN) / 2.0, BTN, BTN), icon, &tip, on) { *act = Some(a); }
            x -= BTN + 2.0;
        }
        let fs = ui.font_size();
        let name = util::basename(self.path());
        let nw = (text_width(FontId::Bold, fs + 1.0, &name) + 2.0).min((x - r.x) * 0.6);
        ui.text_in(Rect::new(r.x + 16.0, r.y, nw, r.h), &name, FontId::Bold, fs + 1.0, TEXT, 0.0);
        let mut info = vec![format!("{} / {}", self.idx + 1, self.files.len())];
        if let Some(Ok(p)) = self.shown.as_ref().and_then(|k| self.done.get(k)) {
            info.push(format!("{} × {}", p.w, p.h));
            if p.frames.len() > 1 { info.push(format!("{} {}/{}", tr("Frame"), self.frame % p.frames.len() + 1, p.frames.len())); }
        }
        info.push(util::human_size(std::fs::metadata(self.path()).map_or(0, |m| m.len())));
        if !self.msg.is_empty() { info.push(self.msg.clone()); }
        let tx = r.x + 16.0 + nw + 16.0;
        ui.text_in(Rect::new(tx, r.y, (x + BTN - tx - 8.0).max(0.0), r.h), &info.join("   ·   "), FontId::Sans, fs, MUTED, 0.0);
    }
    pub fn draw(&mut self, ui: &mut Ui, actions: &mut Vec<WinAction>) -> bool {
        let mut t = Theme::dark();
        t.font_size = ui.theme().font_size; t.row_height = ui.theme().row_height;
        ui.with_theme(t, |ui| self.draw_dark(ui, actions))
    }
    fn draw_dark(&mut self, ui: &mut Ui, actions: &mut Vec<WinAction>) -> bool {
        let mut act: Option<A> = None;
        let full = ui.is_fullscreen();
        let animated = self.shown.as_ref().and_then(|k| self.done.get(k)).is_some_and(|p| p.as_ref().is_ok_and(|p| p.frames.len() > 1));
        let all = ui.rect;
        ui.fill(all, BACK);
        if self.pointer.0 != ui.mouse() { self.pointer = (ui.mouse(), Instant::now()); }
        let strip = config::b("image_strip") && self.files.len() > 1;
        // rectangles with controls on top of the picture
        let mut over: Vec<Rect> = Vec::new();
        if full {
            self.view(ui, all);
            let (top, bottom) = (Rect::new(all.x, all.y, all.w, 48.0), Rect::new(all.x, all.bottom() - 72.0, all.w, 60.0));
            let on_controls = ui.mouse().is_some_and(|m| top.contains(m.0, m.1) || bottom.contains(m.0, m.1));
            let rest = Duration::from_secs(2).saturating_sub(self.pointer.1.elapsed());
            if self.pointer.0.is_some() && (on_controls || !rest.is_zero()) {
                ui.fill(top, BACK.with_alpha(200));
                self.title_bar(ui, top, true, &mut act);
                over.push(top); over.push(self.controls(ui, bottom, true, &mut act));
                ui.repaint_after(rest.max(Duration::from_millis(50)));
            } else { ui.set_cursor(Cursor::Hidden); }
        } else {
            let top = ui.take_top(48.0);
            let bottom = ui.take_bottom(60.0);
            if strip { let r = ui.take_bottom(78.0).shrink2(8.0, 2.0); self.strip(ui, r); }
            if config::b("image_info") { let w = (ui.rect.w * 0.35).min(270.0); let r = ui.take_right(w); self.info_panel(ui, Rect::new(r.x + 4.0, r.y + 4.0, r.w - 12.0, r.h - 8.0)); }
            let b = ui.rect;
            self.view(ui, b);
            // after the picture, so that they are about the one on the screen
            self.title_bar(ui, top, false, &mut act);
            self.controls(ui, bottom, false, &mut act);
        }
        let body = self.body;
        if full && config::b("image_info") { let r = Rect::new(body.right() - 282.0, body.y + 60.0, 270.0, (body.h - 150.0).max(100.0)); self.info_panel(ui, r); over.push(r); }
        // arrows at the sides while the pointer is there
        for (left, icon, tip, a) in [(true, "iv_prev", tr("Previous (PgUp)"), A::Prev), (false, "iv_next", tr("Next (PgDn / Space)"), A::Next)] {
            if if left { self.idx == 0 } else { self.idx + 1 >= self.files.len() } { continue; }
            let zone = Rect::new(if left { body.x } else { body.right() - 90.0 }, body.y + body.h * 0.25, 90.0, body.h * 0.5);
            let r = zone.centered(46.0, 46.0);
            if ui.hover_allowed(zone) && self.pan_from.is_none() {
                ui.fill_rounded(r, SURFACE.with_alpha(240), 23.0);
                if button(ui, r, icon, &tip, false) { act = Some(a); }
                over.push(r);
            }
        }
        let hover_picture = ui.hover_allowed(body) && !ui.mouse().is_some_and(|m| over.iter().any(|r| r.contains(m.0, m.1)));
        // mouse: double click = full screen, right = menu
        let hover = hover_picture;
        if hover && ui.input().is_double() { act = Some(A::Full); }
        let menu = Id::new(("iv-menu", self.id));
        if hover && ui.input().is_pressed(Button::Right) { ui.open_popup_at_mouse(menu); }
        let secs = config::i("slideshow_seconds").clamp(1, 600);
        let (zoom, sliding, paused) = (self.zoom, self.slide.is_some(), self.paused);
        ui.popup_menu(menu, |m| {
            let mut i = |m: &mut Menu, t: &str, k: &str, on: Option<bool>, a: A| if m.item_ex(&tr(t), k, true, on) { act = Some(a); };
            i(m, "Next file", "PgDn", None, A::Next); i(m, "Previous file", "PgUp", None, A::Prev);
            m.separator();
            i(m, "Fit to window", "0", Some(zoom == Zoom::Fit), A::Fit); i(m, "Fit to width", "W", Some(zoom == Zoom::Width), A::Width); i(m, "Original size", "1", Some(zoom == Zoom::By(1.0)), A::One);
            i(m, "Enlarge small pictures", "E", Some(config::b("image_enlarge")), A::Enlarge);
            m.separator();
            i(m, "Rotate left", "L", None, A::Left); i(m, "Rotate right", "R", None, A::Right); i(m, "Mirror left-right", "H", None, A::FlipH); i(m, "Mirror upside down", "V", None, A::FlipV);
            m.separator();
            i(m, "Photo details", "I", Some(config::b("image_info")), A::Info); i(m, "Film strip", "T", Some(config::b("image_strip")), A::Strip);
            if animated { i(m, "Pause animation", "P", Some(paused), A::Pause); }
            i(m, "Full screen", "F11", Some(full), A::Full); i(m, "Slide show", "S", Some(sliding), A::Slide);
            m.submenu(&tr("Seconds per picture"), |m| for s in [2, 3, 5, 10, 20, 60] { if m.item_ex(&s.to_string(), "", true, Some(s == secs)) { act = Some(A::Secs(s)); } });
            m.separator();
            if m.item(&tr("Copy image"), "Ctrl+C") { act = Some(A::Copy); }
            if m.item(&tr("Show in panel"), "") { act = Some(A::Show); }
            if m.item(&tr("Delete"), "Del") { act = Some(A::Delete); }
        });
        // deleting asks first, as in the panels
        if self.ask_delete {
            let q = if config::b("use_trash") { trf!("Move \"%s\" to the trash?", util::basename(self.path())) } else { trf!("Delete \"%s\" PERMANENTLY?", util::basename(self.path())) };
            let a = ui.modal(Id::new(("iv-del", self.id)), &tr("Delete"), 460.0, 150.0, |ui| {
                let b = ui.take_bottom(30.0);
                let c = ui.theme().window_text; ui.label_wrapped(ui.rect, &q, c);
                ui.dialog_buttons(b, &[&tr("Yes"), &tr("No")])
            });
            match a { Some(0) => { self.ask_delete = false; return self.delete(actions); } Some(_) => self.ask_delete = false, None => {} }
            return !ui.close_requested();
        }
        self.view_keys(ui);
        let shift = Mods { shift: true, ..Mods::NONE };
        for (k, m, a) in [
            (Key::PageDown, Mods::NONE, A::Next), (Key::Space, Mods::NONE, A::Next), (Key::Right, Mods::NONE, A::Next), (Key::Down, Mods::NONE, A::Next), (Key::Char('n'), Mods::NONE, A::Next),
            (Key::PageUp, Mods::NONE, A::Prev), (Key::Backspace, Mods::NONE, A::Prev), (Key::Left, Mods::NONE, A::Prev), (Key::Up, Mods::NONE, A::Prev),
            (Key::Home, Mods::NONE, A::First), (Key::End, Mods::NONE, A::Last), (Key::Char('1'), Mods::NONE, A::One), (Key::Char('w'), Mods::NONE, A::Width),
            (Key::Char('h'), Mods::NONE, A::FlipH), (Key::Char('v'), Mods::NONE, A::FlipV), (Key::Char('i'), Mods::NONE, A::Info), (Key::Char('t'), Mods::NONE, A::Strip),
            (Key::Char('e'), Mods::NONE, A::Enlarge), (Key::Char('p'), Mods::NONE, A::Pause), (Key::Char('s'), Mods::NONE, A::Slide), (Key::Char('f'), Mods::NONE, A::Full),
            (Key::F(11), Mods::NONE, A::Full), (Key::Enter, Mods::NONE, A::Full), (Key::Delete, Mods::NONE, A::Delete), (Key::F(8), Mods::NONE, A::Delete),
            (Key::Char('c'), CTRL, A::Copy), (Key::Insert, CTRL, A::Copy), (Key::Tab, shift, A::Prev),
        ] { if ui.key(k, m) { act = Some(a); } }
        if close_key(ui) { act = Some(A::Close); }
        // slide show: the next picture when the time is over, from the start again at the end
        if let Some(t) = self.slide {
            let d = Duration::from_secs(secs as u64);
            let ready = self.shown.as_ref().is_some_and(|k| k.path == self.path());
            if ready && t.elapsed() >= d && act.is_none() {
                if self.idx + 1 < self.files.len() { self.go(1); } else { let n = self.files.len() as i64; self.go(-n); }
                self.slide = Some(Instant::now());
            }
            ui.repaint_after(d.saturating_sub(t.elapsed()).max(Duration::from_millis(20)));
        }
        let toggle = |k: &str| config::set(k, !config::b(k));
        match act {
            Some(A::Prev) => self.go(-1), Some(A::Next) => self.go(1), Some(A::First) => self.go(i64::MIN / 2), Some(A::Last) => self.go(i64::MAX / 2),
            Some(A::In) => self.zoom_by(1.25, None), Some(A::Out) => self.zoom_by(0.8, None),
            Some(A::One) => { let f = 1.0 / self.scale; self.zoom_by(f, None); self.zoom = Zoom::By(1.0); }
            Some(A::Fit) => { self.zoom = Zoom::Fit; self.pan = (0.0, 0.0); }
            // the top of the picture first
            Some(A::Width) => { self.zoom = Zoom::Width; self.pan = (0.0, ((self.size.1 / self.scale * self.body.w / (self.size.0 / self.scale) - self.body.h) / 2.0).max(0.0)); }
            Some(A::Left) => self.turn.rotate(3), Some(A::Right) => self.turn.rotate(1), Some(A::FlipH) => self.turn.mirror(false), Some(A::FlipV) => self.turn.mirror(true),
            Some(A::Copy) => self.copy_image(),
            Some(A::Full) => ui.set_fullscreen(!full),
            Some(A::Slide) => self.slide = if self.slide.is_some() { None } else { Some(Instant::now()) },
            Some(A::Secs(s)) => { config::set("slideshow_seconds", s); self.slide = Some(Instant::now()); }
            Some(A::Info) => toggle("image_info"), Some(A::Strip) => toggle("image_strip"), Some(A::Enlarge) => toggle("image_enlarge"),
            Some(A::Pause) => { self.paused = !self.paused; self.frame_at = Instant::now(); }
            Some(A::Show) => actions.push(WinAction::GoTo(self.path().to_string())),
            Some(A::Delete) => if config::b("confirm_delete") { self.ask_delete = true; } else { return self.delete(actions); },
            Some(A::Close) => {
                // Esc first leaves the full screen
                if full && !ui.close_requested() { ui.set_fullscreen(false); self.slide = None; } else { return false; }
            }
            None => {}
        }
        if act.is_some() { ui.repaint(); }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn turning_and_mirroring_fit_together() {
        // 1 2 3
        // 4 5 6
        let px = |v: u8| image::Rgba([v, 0, 0, 255]);
        let start = image::RgbaImage::from_fn(3, 2, |x, y| px((y * 3 + x + 1) as u8));
        let ops: [(&str, fn(&mut Turn), fn(&image::RgbaImage) -> image::RgbaImage); 4] = [
            ("right", |t| t.rotate(1), |i| image::imageops::rotate90(i)), ("left", |t| t.rotate(3), |i| image::imageops::rotate270(i)),
            ("mirror", |t| t.mirror(false), |i| image::imageops::flip_horizontal(i)), ("upside down", |t| t.mirror(true), |i| image::imageops::flip_vertical(i))];
        for n in 0..256usize {
            let (mut t, mut want, mut names) = (Turn::default(), start.clone(), vec![]);
            for j in 0..4 { let o = &ops[(n >> (2 * j)) & 3]; (o.1)(&mut t); want = (o.2)(&want); names.push(o.0); }
            assert_eq!(t.apply(start.clone()), want, "{names:?}");
        }
    }
}
