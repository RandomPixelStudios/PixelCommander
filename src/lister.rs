//! Lister (F3): shows files of any size as text, hex, picture or 3D model. Large files are read in the background, text in parts.
use crate::{config, i18n::tr, icons, imageview::ImageWin, model::{self, ModelView}, trf, util, windows::{close_key, WinAction}};
use pixelui::*;
use std::{fs::File, io::{Read, Seek, SeekFrom}, sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc}, time::{Duration, Instant}};

const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };
const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };
/// A text is shown in parts of about this size.
pub const PART: u64 = 16 << 20;
/// Longer lines are broken: measuring them would take too long.
const MAX_LINE: usize = 10_000;

/// Name in the menu, name of the character set.
pub const ENCODINGS: &[(&str, &str)] = &[("UTF-8", "utf-8"), ("UTF-16 LE", "utf-16le"), ("UTF-16 BE", "utf-16be"), ("Windows-1252", "windows-1252"), ("ISO-8859-15", "iso-8859-15"),
    ("DOS (CP437)", "cp437"), ("DOS (CP850)", "cp850"), ("Windows-1250", "windows-1250"), ("Windows-1251", "windows-1251"), ("KOI8-R", "koi8-r"), ("Windows-1253", "windows-1253"),
    ("Windows-1254", "windows-1254"), ("Shift_JIS", "shift_jis"), ("EUC-JP", "euc-jp"), ("GB18030", "gb18030"), ("Big5", "big5"), ("EUC-KR", "euc-kr")];
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";
const CP850: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀ÓßÔÒõÕµþÞÚÛÙýÝ¯´\u{ad}±‗¾¶§÷¸°¨·¹³²■\u{a0}";

/// UTF-16 by its mark at the start, or because every other byte is 0 as in western text.
fn utf16(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\xff\xfe") { return Some("utf-16le"); }
    if head.starts_with(b"\xfe\xff") { return Some("utf-16be"); }
    let h = &head[..head.len().min(2000) & !1];
    if h.len() < 4 { return None; }
    let zeros = |o: usize| h.iter().skip(o).step_by(2).filter(|b| **b == 0).count() * 10;
    let n = h.len() / 2;
    match (zeros(0), zeros(1)) { (a, b) if a == 0 && b > n * 7 => Some("utf-16le"), (a, b) if b == 0 && a > n * 7 => Some("utf-16be"), _ => None }
}
fn head(path: &str) -> Vec<u8> { let mut v = Vec::new(); let _ = File::open(path).and_then(|f| f.take(8192).read_to_end(&mut v)); v }
/// Text that can be shown (UTF-16 has zero bytes too).
pub fn is_text(path: &str) -> bool { let h = head(path); !h.contains(&0) || utf16(&h).is_some() }

fn decode(data: &[u8], enc: &str) -> String {
    let dos = |t: &str| { let t: Vec<char> = t.chars().collect(); data.iter().map(|b| if *b < 128 { *b as char } else { t[*b as usize - 128] }).collect() };
    match enc {
        "cp437" => dos(CP437),
        "cp850" => dos(CP850),
        _ => {
            let e = encoding_rs::Encoding::for_label(enc.as_bytes()).unwrap_or(encoding_rs::UTF_8);
            e.decode_with_bom_removal(data).0.into_owned()
        }
    }
}

/// The first line starting at or after `off`: parts of a text begin there.
fn part_start(f: &mut File, off: u64, size: u64, enc: Option<&str>) -> std::io::Result<u64> {
    if off == 0 || off >= size { return Ok(off.min(size)); }
    let off = off & !1;
    f.seek(SeekFrom::Start(off))?;
    let mut b = Vec::new();
    f.take(1 << 16).read_to_end(&mut b)?;
    let i = match enc {
        Some("utf-16le") => b.chunks(2).position(|c| c == [10, 0]).map(|i| i * 2 + 2),
        Some("utf-16be") => b.chunks(2).position(|c| c == [0, 10]).map(|i| i * 2 + 2),
        _ => b.iter().position(|c| *c == 10).map(|i| i + 1)
            // no line end near: at least not inside of a UTF-8 character
            .or_else(|| b.iter().take(4).position(|c| c & 0xC0 != 0x80)),
    };
    Ok(off + i.unwrap_or(0) as u64)
}

struct Text { text: String, enc: &'static str, crlf: bool, broken: bool }

pub fn parts(size: u64) -> u64 { size.div_ceil(PART).max(1) }

fn read_part(path: &str, enc: Option<&'static str>, part: u64) -> std::io::Result<Text> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let enc = enc.or_else(|| utf16(&head(path)));
    let a = part_start(&mut f, part * PART, size, enc)?;
    // the size of special files (/proc) is 0
    let b = if part + 1 >= parts(size) { u64::MAX } else { part_start(&mut f, (part + 1) * PART, size, enc)? };
    f.seek(SeekFrom::Start(a))?;
    let mut data = Vec::with_capacity((b.min(size).saturating_sub(a)) as usize);
    f.take((b - a).min(PART * 2)).read_to_end(&mut data)?;
    let enc = enc.unwrap_or(if std::str::from_utf8(&data).is_ok_and(|_| true) { "utf-8" } else { "windows-1252" });
    let mut text = decode(&data, enc);
    drop(data);
    let crlf = text.contains("\r\n");
    if crlf { text = text.replace("\r\n", "\n"); }
    let mut broken = false;
    if text.split('\n').any(|l| l.len() > MAX_LINE) {
        broken = true;
        let mut out = String::with_capacity(text.len() + text.len() / MAX_LINE + 1);
        let mut n = 0;
        for c in text.chars() { if c == '\n' { n = 0; } else { if n >= MAX_LINE { out.push('\n'); n = 0; } n += 1; } out.push(c); }
        text = out;
    }
    Ok(Text { text, enc, crlf, broken })
}

/// Text for the quick view.
pub fn read_start(path: &str, limit: usize) -> String {
    let mut data = Vec::new();
    let _ = File::open(path).and_then(|f| f.take(limit as u64).read_to_end(&mut data));
    if let Err(e) = std::str::from_utf8(&data) && e.error_len().is_none() && data.len() == limit { data.truncate(e.valid_up_to()); }
    let enc = utf16(&data).unwrap_or(if std::str::from_utf8(&data).is_ok() { "utf-8" } else { "windows-1252" });
    decode(&data, enc).replace("\r\n", "\n")
}

/// "4D 5A" or "4d5a" as bytes.
fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let h: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if h.is_empty() || h.len() % 2 != 0 || !h.iter().all(|b| b.is_ascii_hexdigit()) { return None; }
    Some(h.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect())
}

/// Position of `needle` in the file, searching from `from` to the end (or the start), then the rest.
fn find_bytes(path: &str, needle: &[u8], case: bool, from: u64, back: bool, stop: &AtomicBool) -> Option<u64> {
    const BLOCK: u64 = 1 << 20;
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if needle.is_empty() || size < needle.len() as u64 { return None; }
    let low = |b: u8| if case { b } else { b.to_ascii_lowercase() };
    let needle: Vec<u8> = needle.iter().map(|b| low(*b)).collect();
    let mut buf = Vec::new();
    // a match starts in a..b
    let mut range = |a: u64, b: u64| -> Option<u64> {
        let mut blocks: Vec<u64> = (0..(b.saturating_sub(a)).div_ceil(BLOCK)).collect();
        if back { blocks.reverse(); }
        for i in blocks {
            if stop.load(Ordering::Relaxed) { return None; }
            let s = a + i * BLOCK;
            let n = (b - s).min(BLOCK) as usize;
            buf.clear();
            f.seek(SeekFrom::Start(s)).ok()?;
            f.by_ref().take(n as u64 + needle.len() as u64 - 1).read_to_end(&mut buf).ok()?;
            if !case { buf.make_ascii_lowercase(); }
            let hit = |p: &usize| *p < n && buf[*p] == needle[0] && buf[*p..].starts_with(&needle);
            let r = if back { (0..buf.len()).rev().find(hit) } else { (0..buf.len()).find(hit) };
            if let Some(p) = r { return Some(s + p as u64); }
        }
        None
    };
    let from = from.min(size);
    if back { range(0, from).or_else(|| range(from, size)) } else { range(from, size).or_else(|| range(0, from)) }
}

// ---------------------------------------------------------------- hex

/// Hex view that reads only what is on the screen.
struct Hex { file: Option<File>, size: u64, top: u64, rows: u64, sel: Option<(u64, u64)>, block: (u64, Vec<u8>) }

impl Hex {
    fn new(path: &str) -> Self { let file = File::open(path).ok(); let size = file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len()); Hex { file, size, top: 0, rows: 1, sel: None, block: (0, vec![]) } }
    fn read(&mut self, at: u64, n: usize) -> Vec<u8> {
        let mut v = Vec::new();
        if let Some(f) = &mut self.file && f.seek(SeekFrom::Start(at)).is_ok() { let _ = f.take(n as u64).read_to_end(&mut v); }
        v
    }
    fn last_top(&self) -> u64 { self.size.div_ceil(16).saturating_sub(self.rows) }
    fn scroll(&mut self, rows: i64) { self.top = self.top.saturating_add_signed(rows).min(self.last_top()); }
    fn show(&mut self, at: u64, len: u64) {
        self.sel = Some((at, (at + len.max(1) - 1).min(self.size.saturating_sub(1))));
        let row = at / 16;
        if row < self.top || row >= self.top + self.rows { self.top = row.saturating_sub(self.rows / 3).min(self.last_top()); }
    }
    fn range(&self) -> Option<(u64, u64)> { self.sel.map(|(a, b)| (a.min(b), a.max(b))) }
    /// The selected bytes, at most 16 MB.
    fn selected(&mut self) -> Vec<u8> { match self.range() { Some((a, b)) => self.read(a, (b - a + 1).min(16 << 20) as usize), None => vec![] } }
    fn draw(&mut self, ui: &mut Ui, id: Id, r: Rect, fs: f32) {
        let t = ui.theme().clone();
        ui.focusable(id);
        let resp = ui.interact(r, id);
        if resp.pressed { ui.request_focus(id); }
        ui.fill(r, t.base);
        let cw = text_width(FontId::Mono, fs, "0");
        let lh = (line_height(FontId::Mono, fs) + 2.0).round();
        self.rows = ((r.h - 4.0) / lh).floor().max(1.0) as u64;
        let (_, wy) = ui.take_wheel(r);
        if wy != 0.0 { self.scroll(-(wy * 3.0).round() as i64); }
        self.top = self.top.min(self.last_top());
        let digits = if self.size > u32::MAX as u64 { 12 } else { 8 };
        let x0 = r.x + 8.0;
        let hx = x0 + cw * (digits as f32 + 2.0);
        let col = |i: u64| hx + cw * (i * 3 + i / 8) as f32;
        let ax = hx + cw * 50.0;
        // mouse: select bytes, in the numbers or in the text
        if (resp.pressed || resp.dragging) && let Some((mx, my)) = ui.mouse() && mx < r.right() - 14.0 {
            let c = if mx >= ax { ((mx - ax) / cw) as u64 } else { (0..16).rev().find(|i| mx >= col(*i) - cw / 2.0).unwrap_or(0) }.min(15);
            let row = ((my - r.y - 2.0) / lh).floor() as i64;
            if row < 0 { self.scroll(-1); ui.repaint(); }
            if row >= self.rows as i64 && resp.dragging { self.scroll(1); ui.repaint(); }
            let at = (self.top.saturating_add_signed(row) * 16 + c).min(self.size.saturating_sub(1));
            if self.size > 0 { self.sel = Some(match self.sel { Some((a, _)) if resp.dragging || resp.mods.shift => (a, at), _ => (at, at) }); }
        }
        let (at, n) = (self.top * 16, (self.rows as usize + 1) * 16);
        if self.block.0 != at || self.block.1.len() < n { self.block = (at, self.read(at, n)); }
        let sel = self.range();
        let mut c = ui.child(r);
        for (i, chunk) in self.block.1.chunks(16).enumerate() {
            let (y, base) = (r.y + 2.0 + i as f32 * lh, at + i as u64 * 16);
            if let Some((a, b)) = sel && a < base + 16 && b >= base {
                let (f, l) = (a.max(base) - base, b.min(base + chunk.len() as u64 - 1) - base);
                c.fill(Rect::new(col(f), y, col(l) - col(f) + cw * 2.0, lh), t.highlight.with_alpha(110));
                c.fill(Rect::new(ax + f as f32 * cw, y, (l - f + 1) as f32 * cw, lh), t.highlight.with_alpha(110));
            }
            c.text_at(x0, y + 1.0, &format!("{base:0digits$X}"), FontId::Mono, fs, t.muted);
            for (h, part) in chunk.chunks(8).enumerate() {
                let s: Vec<String> = part.iter().map(|b| format!("{b:02X}")).collect();
                c.text_at(col(h as u64 * 8), y + 1.0, &s.join(" "), FontId::Mono, fs, t.text);
            }
            let s: String = chunk.iter().map(|b| if (32..127).contains(b) { *b as char } else { '.' }).collect();
            c.text_at(ax, y + 1.0, &s, FontId::Mono, fs, t.text);
        }
        let mut off = self.top as f32;
        if ui.scrollbar_v(id.with("vs"), Rect::new(r.right() - 13.0, r.y + 1.0, 12.0, r.h - 2.0), &mut off, self.size.div_ceil(16) as f32, self.rows as f32) { self.top = (off.round() as u64).min(self.last_top()); }
        ui.stroke_rounded(r, if ui.has_focus(id) { t.highlight } else { t.border }, 1.0, 4.0);
    }
}

// ---------------------------------------------------------------- window

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode { Text, Hex, Image, Model }
/// What to do when a part was read.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Then { Top, Keep(usize), End, At(f32), Find(bool) }
struct Find { text: String, open: bool, case: bool, word: bool, bytes: bool }
type Matches = (String, bool, bool, u64, Vec<(usize, usize)>);

pub struct Lister {
    pub id: u64, pub path: String, files: Vec<String>, mode: Mode,
    buf: TextBuffer, hex: Hex, img: Option<Box<ImageWin>>, model: Option<Box<ModelView>>,
    size: u64, stamp: Option<std::time::SystemTime>, looked: Instant,
    /// Chosen by the user; None: found out from the text.
    enc: Option<&'static str>, text_info: (&'static str, bool, bool), part: u64,
    loading: Option<(mpsc::Receiver<std::io::Result<Text>>, Then)>, version: u64,
    find: Find, matches: Option<Matches>,
    hunt: Option<(mpsc::Receiver<Option<u64>>, Arc<AtomicBool>, bool)>,
    goto: Option<String>, follow: bool, msg: String,
}

impl Lister {
    #[cfg(test)]
    pub fn model(&self) -> Option<&ModelView> { self.model.as_deref() }
    pub fn new(id: u64, path: &str, files: Vec<String>) -> Self {
        let mut l = Lister { id, path: String::new(), files, mode: Mode::Text, buf: TextBuffer::new(""), hex: Hex::new(""), img: None, model: None, size: 0, stamp: None, looked: Instant::now(),
            enc: None, text_info: ("utf-8", false, false), part: 0, loading: None, version: 0, find: Find { text: String::new(), open: false, case: false, word: false, bytes: false }, matches: None, hunt: None, goto: None, follow: false, msg: String::new() };
        l.open(path, None);
        l
    }
    fn body_id(&self) -> Id { Id::new(("lister", self.id)) }
    fn open(&mut self, path: &str, mode: Option<Mode>) {
        if self.path != path { self.enc = None; self.follow = false; self.part = 0; }
        self.path = path.to_string();
        self.stop_hunt(); self.msg.clear(); self.loading = None; self.img = None; self.model = None;
        self.look();
        self.mode = mode.unwrap_or(if icons::is_image(path) { Mode::Image }
            // compilers write .obj files too
            else if self.size > 0 && model::is_model(path) && (!path.to_lowercase().ends_with(".obj") || is_text(path)) { Mode::Model } else if self.size == 0 || is_text(path) { Mode::Text } else { Mode::Hex });
        match self.mode {
            Mode::Image => self.img = Some(Box::new(ImageWin::new(self.id, path, vec![]))),
            Mode::Model => self.model = Some(Box::new(ModelView::new(self.body_id().with("model"), path))),
            Mode::Hex => self.hex = Hex::new(path),
            Mode::Text => { self.set_text(""); self.load(self.part, Then::Top); }
        }
    }
    fn look(&mut self) { let m = std::fs::metadata(&self.path).ok(); self.size = m.as_ref().map_or(0, |m| m.len()); self.stamp = m.and_then(|m| m.modified().ok()); self.looked = Instant::now(); }
    fn set_text(&mut self, text: &str) { self.put(TextBuffer::new(text)); }
    fn put(&mut self, mut b: TextBuffer) {
        b.read_only = true; b.wrap = config::b("lister_wrap"); b.line_numbers = config::b("lister_line_numbers"); b.font_size = font_size();
        self.buf = b; self.version += 1;
    }
    /// Read a part of the text. Small ones at once, others in the background.
    fn load(&mut self, part: u64, then: Then) {
        self.part = part.min(parts(self.size) - 1);
        let (path, enc, part) = (self.path.clone(), self.enc, self.part);
        if self.size < 1 << 20 { let r = read_part(&path, enc, part); self.loaded(r, then); return; }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(read_part(&path, enc, part)); });
        self.loading = Some((rx, then));
    }
    fn loaded(&mut self, r: std::io::Result<Text>, then: Then) {
        match r {
            Ok(t) => { self.set_text(&t.text); self.text_info = (t.enc, t.crlf, t.broken); }
            Err(e) => { self.set_text(""); self.msg = e.to_string(); return; }
        }
        match then {
            Then::Top => {}
            Then::Keep(row) => self.buf.scroll_row = row,
            Then::End => self.buf.scroll_row = usize::MAX / 2,
            Then::At(f) => { let l = (self.buf.lines.len() as f32 * f) as usize; self.buf.goto_line(l + 1); }
            Then::Find(back) => { if back { let l = self.buf.lines.len(); self.buf.goto_line(l); let c = self.buf.lines[l - 1].chars().count(); self.buf.set_cursor((l - 1, c), false); } self.find_here(back); }
        }
    }
    fn stop_hunt(&mut self) { if let Some(h) = self.hunt.take() { h.1.store(true, Ordering::Relaxed); } }
    fn find_here(&mut self, back: bool) -> bool { self.buf.find(&self.find.text, self.find.case, self.find.word, back) }
    fn find_next(&mut self, back: bool) {
        self.msg.clear();
        self.stop_hunt();
        if self.find.text.is_empty() || self.loading.is_some() { return; }
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (st, path) = (stop.clone(), self.path.clone());
        if self.mode == Mode::Hex {
            let needle = if self.find.bytes { let Some(b) = parse_hex(&self.find.text) else { self.msg = tr("Not valid hex bytes (e.g. 4D 5A)"); return }; b } else { self.find.text.clone().into_bytes() };
            let case = self.find.case || self.find.bytes;
            let from = match self.hex.range() { Some((a, _)) => if back { a } else { a + 1 }, None => self.hex.top * 16 };
            std::thread::spawn(move || { let _ = tx.send(find_bytes(&path, &needle, case, from, back, &st)); });
            self.hunt = Some((rx, stop, back));
            return;
        }
        let (before, n) = (self.buf.selection(), parts(self.size));
        let ok = self.find_here(back);
        let round = ok && if back { self.buf.selection().0 >= before.0 } else { self.buf.selection().0 < before.1 };
        if ok && !round { return; }
        if n == 1 { self.msg = if ok { tr("Continued from the other end.") } else { tr("Not found") }; return; }
        // the other parts, in the background
        self.buf.anchor = before.0; self.buf.cursor = before.1; self.buf.scroll_to_cursor();
        let (enc, own, text, case, word) = (Some(self.text_info.0), self.part, self.find.text.clone(), self.find.case, self.find.word);
        std::thread::spawn(move || {
            let hit = (1..n).map(|i| if back { (own + n - i) % n } else { (own + i) % n }).find(|p| {
                !st.load(Ordering::Relaxed) && read_part(&path, enc, *p).is_ok_and(|t| TextBuffer::new(&t.text).find(&text, case, word, false))
            });
            let _ = tx.send(hit);
        });
        self.hunt = Some((rx, stop, back));
    }
    /// Matches in the shown text, for the counter. Only for texts that are searched quickly.
    fn count(&mut self) -> Option<String> {
        if self.mode != Mode::Text || self.find.text.is_empty() || self.size > 4 << 20 { return None; }
        let f = &self.find;
        if self.matches.as_ref().is_none_or(|m| (m.0.as_str(), m.1, m.2, m.3) != (f.text.as_str(), f.case, f.word, self.version)) {
            let norm = |s: &str| if f.case { s.to_string() } else { s.to_lowercase() };
            let n = norm(&f.text);
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            let mut v = Vec::new();
            for (i, l) in self.buf.lines.iter().enumerate() {
                let l = norm(l);
                for (b, _) in l.match_indices(&n) {
                    if f.word && (word(l[..b].chars().last()) || word(l[b + n.len()..].chars().next())) { continue; }
                    v.push((i, l[..b].chars().count()));
                }
            }
            self.matches = Some((f.text.clone(), f.case, f.word, self.version, v));
        }
        let v = &self.matches.as_ref()?.4;
        let at = self.buf.selection();
        let i = if at.0 != at.1 { v.binary_search(&at.0).map_or(0, |i| i + 1) } else { 0 };
        Some(if i > 0 { format!("{i} / {}", v.len()) } else { trf!("%d match(es)", v.len()) })
    }
    fn go_to(&mut self, s: &str) {
        let s = s.trim();
        self.msg.clear();
        let ok = if let Some(p) = s.strip_suffix('%') {
            p.trim().replace(',', ".").parse::<f64>().ok().filter(|p| (0.0..=100.0).contains(p)).map(|p| {
                if self.mode == Mode::Hex { let at = (self.size as f64 * p / 100.0) as u64; self.hex.top = (at / 16).min(self.hex.last_top()); return; }
                let x = p / 100.0 * parts(self.size) as f64;
                let part = (x as u64).min(parts(self.size) - 1);
                let rest = (x - part as f64) as f32;
                if part == self.part { let l = (self.buf.lines.len() as f32 * rest) as usize; self.buf.goto_line(l + 1); } else { self.load(part, Then::At(rest)); }
            })
        } else if self.mode == Mode::Hex {
            u64::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16).ok().filter(|a| *a < self.size).map(|a| self.hex.show(a, 1))
        } else { s.parse::<usize>().ok().filter(|l| *l > 0).map(|l| self.buf.goto_line(l)) };
        if ok.is_none() { self.msg = trf!("Not a valid position: %s", s); }
    }
    fn position(&self) -> f64 {
        let f = |a: f64, b: f64| if b <= 0.0 { 1.0 } else { (a / b).min(1.0) };
        match self.mode {
            Mode::Hex => f((self.hex.top + self.hex.rows) as f64, self.hex.size.div_ceil(16) as f64) * 100.0,
            _ => { let here = f((self.buf.scroll_row + self.buf.visible_rows) as f64, self.buf.total_rows() as f64); (self.part as f64 + here) / parts(self.size) as f64 * 100.0 }
        }
    }
    /// Results of background work, changes of the file.
    fn poll(&mut self, ui: &mut Ui) {
        if let Some((rx, then)) = &self.loading {
            let then = *then;
            match rx.try_recv() {
                Ok(r) => { self.loading = None; self.loaded(r, then); }
                Err(mpsc::TryRecvError::Empty) => ui.repaint_after(Duration::from_millis(15)),
                Err(_) => self.loading = None,
            }
        }
        if let Some((rx, _, back)) = &self.hunt {
            let back = *back;
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => ui.repaint_after(Duration::from_millis(20)),
                r => {
                    self.hunt = None;
                    match r.ok().flatten() {
                        Some(at) if self.mode == Mode::Hex => { let n = if self.find.bytes { parse_hex(&self.find.text).map_or(1, |b| b.len()) } else { self.find.text.len() }; self.hex.show(at, n as u64); }
                        Some(part) => self.load(part, Then::Find(back)),
                        None if self.mode == Mode::Text && self.find_here(back) => self.msg = tr("Continued from the other end."),
                        None => self.msg = tr("Not found"),
                    }
                }
            }
        }
        if self.follow {
            if self.looked.elapsed() > Duration::from_millis(400) && self.loading.is_none() {
                let old = (self.size, self.stamp);
                self.look();
                if (self.size, self.stamp) != old { self.reload(true); }
            }
            ui.repaint_after(Duration::from_millis(450));
        }
    }
    fn reload(&mut self, end: bool) {
        self.look();
        match self.mode {
            Mode::Text => { let p = if end { parts(self.size) - 1 } else { self.part }; let row = self.buf.scroll_row; self.load(p, if end { Then::End } else { Then::Keep(row) }); }
            Mode::Hex => { let top = self.hex.top; self.hex = Hex::new(&self.path); self.hex.top = if end { self.hex.last_top() } else { top }; }
            m @ (Mode::Image | Mode::Model) => { let p = self.path.clone(); self.open(&p, Some(m)); }
        }
    }
    fn find_bar(&mut self, ui: &mut Ui) {
        let id = Id::new(("lfind", self.id));
        let rh = ui.row_height();
        let r = ui.take_bottom(rh + 10.0).shrink2(6.0, 4.0);
        let hex = self.mode == Mode::Hex;
        let w = |ui: &Ui, s: &str| Len::Px(ui.checkbox_width(&tr(s)) + 4.0);
        let c = r.split_h(&[Len::Px(70.0), Len::Px(240.0), Len::Px(28.0), Len::Px(28.0), w(ui, "Case"), w(ui, if hex { "Hex bytes" } else { "Whole words" }), Len::Fill(1.0), Len::Px(26.0)], 4.0);
        ui.label(c[0], &tr("Find:"));
        let old = self.find.text.clone();
        let resp = ui.text_edit(id.with("find"), c[1], &mut self.find.text);
        if resp.submitted { let b = ui.mods().shift; self.find_next(b); }
        else if self.find.text != old && !hex && self.size <= 4 << 20 {
            // the first match while typing
            self.msg.clear();
            let at = self.buf.selection().0; self.buf.set_cursor(at, false);
            if !self.find.text.is_empty() && !self.find_here(false) { self.msg = tr("Not found"); }
        }
        if ui.button(c[2], "▲").clicked { self.find_next(true); }
        if ui.button(c[3], "▼").clicked { self.find_next(false); }
        ui.checkbox(c[4], &mut self.find.case, &tr("Case"));
        if hex { ui.checkbox(c[5], &mut self.find.bytes, &tr("Hex bytes")); } else { ui.checkbox(c[5], &mut self.find.word, &tr("Whole words")); }
        let info = if self.hunt.is_some() { tr("Searching…") } else if !self.msg.is_empty() { self.msg.clone() } else { self.count().unwrap_or_default() };
        ui.label(c[6], &info);
        if ui.tool_button(c[7], None, "✕", false, "").clicked || ui.key(Key::Escape, Mods::NONE) { self.close_find(ui); }
    }
    fn close_find(&mut self, ui: &mut Ui) { self.find.open = false; self.msg.clear(); self.stop_hunt(); let b = self.body_id(); ui.request_focus(b); }
    fn goto_bar(&mut self, ui: &mut Ui, mut text: String) {
        let id = Id::new(("lgoto", self.id));
        let rh = ui.row_height();
        let r = ui.take_bottom(rh + 10.0).shrink2(6.0, 4.0);
        let label = if self.mode == Mode::Hex { tr("Go to address (hex) or %:") } else { tr("Go to line or %:") };
        let c = r.split_h(&[Len::Px(ui.text_width(&label) + 8.0), Len::Px(140.0), Len::Fill(1.0)], 4.0);
        ui.label(c[0], &label);
        let done = ui.text_edit(id, c[1], &mut text).submitted;
        let esc = ui.key(Key::Escape, Mods::NONE);
        if done { self.go_to(&text); }
        if done || esc { let b = self.body_id(); ui.request_focus(b); } else { self.goto = Some(text); }
    }
    /// Cursor keys move the text, not an invisible cursor.
    fn scroll_keys(&mut self, ui: &mut Ui) {
        let page = if self.mode == Mode::Hex { self.hex.rows as i64 } else { self.buf.visible_rows as i64 };
        let page = (page - 1).max(1);
        let mut by = None;
        for (k, m, d) in [(Key::Up, Mods::NONE, -1), (Key::Down, Mods::NONE, 1), (Key::PageUp, Mods::NONE, -page), (Key::PageDown, Mods::NONE, page), (Key::Space, Mods::NONE, page), (Key::Space, SHIFT, -page),
            (Key::Home, Mods::NONE, i64::MIN / 4), (Key::End, Mods::NONE, i64::MAX / 4), (Key::Home, CTRL, i64::MIN / 4), (Key::End, CTRL, i64::MAX / 4)] { if ui.key(k, m) { by = Some(d); } }
        let side = if ui.key(Key::Left, Mods::NONE) { -60.0 } else if ui.key(Key::Right, Mods::NONE) { 60.0 } else { 0.0 };
        if self.mode == Mode::Hex { if let Some(d) = by { self.hex.scroll(d); } return; }
        if !self.buf.wrap { self.buf.scroll_x = (self.buf.scroll_x + side).max(0.0); }
        let Some(d) = by else { return };
        let (top, n) = (self.buf.scroll_row as i64, parts(self.size));
        let last = (self.buf.total_rows() as i64 - self.buf.visible_rows as i64).max(0);
        // over the edge: the next part
        if d > 0 && top >= last && self.part + 1 < n && self.loading.is_none() { self.load(self.part + 1, Then::Top); }
        else if d < 0 && top == 0 && self.part > 0 && self.loading.is_none() { self.load(self.part - 1, Then::End); }
        else { self.buf.scroll_row = (top + d).clamp(0, last) as usize; }
        ui.repaint();
    }
    pub fn draw(&mut self, ui: &mut Ui, actions: &mut Vec<WinAction>) -> bool {
        self.poll(ui);
        #[derive(Clone, Copy, PartialEq)]
        enum A { Next, Prev, Reload, Edit, Close, Copy, CopyText, All, Find, FindNext, FindPrev, Goto, Mode(Mode), Wrap, Lines, Follow, Font(i64), Enc(Option<&'static str>), Part(i64) }
        let mut act: Option<A> = None;
        let rh = ui.row_height();
        let menu = ui.take_top(rh + 2.0);
        let (mode, enc, n) = (self.mode, self.enc, parts(self.size));
        let (text, pic) = (mode == Mode::Text, matches!(mode, Mode::Image | Mode::Model));
        let (wrap, lines, follow) = (self.buf.wrap, self.buf.line_numbers, self.follow);
        ui.menu_bar(Id::new(("lister-menu", self.id)), menu, |bar| {
            let mut i = |m: &mut Menu, t: &str, k: &str, en: bool, on: Option<bool>, a: A| if m.item_ex(&tr(t), k, en, on) { act = Some(a); };
            bar.menu(&tr("File"), |m| {
                i(m, "Next file", "N", true, None, A::Next); i(m, "Previous file", "P", true, None, A::Prev);
                m.separator();
                i(m, "Reload", "F5", true, None, A::Reload); i(m, "Follow (new lines at the end)", "F", !pic, Some(follow), A::Follow); i(m, "Edit", "F4", true, None, A::Edit);
                m.separator();
                i(m, "Close", "Esc", true, None, A::Close);
            });
            bar.menu(&tr("Edit"), |m| {
                i(m, "Copy", "Ctrl+C", !pic, None, A::Copy);
                if mode == Mode::Hex { i(m, "Copy as text", "Ctrl+Shift+C", true, None, A::CopyText); }
                i(m, "Select all", "Ctrl+A", !pic, None, A::All);
                m.separator();
                i(m, "Find…", "F7", !pic, None, A::Find); i(m, "Find next", "F3", !pic, None, A::FindNext); i(m, "Find previous", "Shift+F3", !pic, None, A::FindPrev);
                i(m, "Go to…", "Ctrl+G", !pic, None, A::Goto);
            });
            bar.menu(&tr("Options"), |m| {
                i(m, "Text", "1", true, Some(text), A::Mode(Mode::Text)); i(m, "Hex", "3", true, Some(mode == Mode::Hex), A::Mode(Mode::Hex)); i(m, "Image", "4", true, Some(mode == Mode::Image), A::Mode(Mode::Image)); i(m, "3D model", "5", true, Some(mode == Mode::Model), A::Mode(Mode::Model));
                m.separator();
                i(m, "Word wrap", "W", text, Some(wrap), A::Wrap); i(m, "Line numbers", "L", text, Some(lines), A::Lines);
                m.separator();
                i(m, "Larger font", "Ctrl++", !pic, None, A::Font(1)); i(m, "Smaller font", "Ctrl+-", !pic, None, A::Font(-1)); i(m, "Normal font", "Ctrl+0", !pic, None, A::Font(0));
                if n > 1 && text { m.separator(); i(m, "Next part", "Ctrl+PgDn", true, None, A::Part(1)); i(m, "Previous part", "Ctrl+PgUp", true, None, A::Part(-1)); }
            });
            bar.menu(&tr("Encoding"), |m| {
                i(m, "Automatic", "A", text, Some(enc.is_none()), A::Enc(None));
                m.separator();
                for (name, e) in ENCODINGS { i(m, name, "", text, Some(enc == Some(*e)), A::Enc(Some(*e))); }
            });
        });
        // status line
        let status = ui.take_bottom(rh + 2.0).shrink2(6.0, 0.0);
        // messages first: a long path must not push them out of the window
        let mut info = vec![util::human_size(self.size)];
        if !self.find.open && !self.msg.is_empty() { info.insert(0, self.msg.clone()); }
        match mode {
            Mode::Text => {
                info.push(format!("{}{}", ENCODINGS.iter().find(|e| e.1 == self.text_info.0).map_or("", |e| e.0), if self.text_info.1 { " · CRLF" } else { "" }));
                if self.text_info.2 { info.push(tr("long lines broken")); }
                if n > 1 { info.push(trf!("Part %d of %d", self.part + 1, n)); }
                info.push(format!("{:.0}%", self.position()));
                if self.buf.has_selection() && !self.find.open { info.push(trf!("%d character(s) selected", self.buf.selected_text().chars().count())); }
            }
            Mode::Hex => { info.push("Hex".into()); info.push(format!("{:.0}%", self.position())); if let Some((a, b)) = self.hex.range() { info.push(format!("0x{a:X} ({a})")); if b > a { info.push(trf!("%d byte(s) selected", b - a + 1)); } } }
            Mode::Image => if let Some(i) = &self.img { info.push(i.status()); },
            Mode::Model => if let Some(m) = &self.model { let s = m.status(); if !s.is_empty() { info.push(s); info.push(tr("Drag: turn, Shift+drag: move, wheel: zoom, 0: reset")); } },
        }
        info.push(format!("[{}/{}]", self.files.iter().position(|f| *f == self.path).map_or(1, |i| i + 1), self.files.len().max(1)));
        if self.follow { info.push(tr("Following")); }
        info.push(self.path.clone());
        ui.label(status, &info.join("   "));
        if let Some(g) = self.goto.take() { self.goto_bar(ui, g); }
        if self.find.open && !pic { self.find_bar(ui); }
        // contents
        let (body, id) = (ui.rect, self.body_id());
        let in_field = ui.focused_id().is_some_and(|f| f == Id::new(("lfind", self.id)).with("find") || f == Id::new(("lgoto", self.id)));
        if !pic && ui.focused_id().is_none() { ui.request_focus(id); }
        if !pic && ui.mods().ctrl { let (_, wy) = ui.take_wheel(body); if wy != 0.0 { act = Some(A::Font(if wy > 0.0 { 1 } else { -1 })); } }
        if !in_field && !pic { self.scroll_keys(ui); }
        match mode {
            Mode::Image => if let Some(i) = &mut self.img { if !in_field { i.view_keys(ui); } i.view(ui, body); },
            Mode::Model => if let Some(m) = &mut self.model { if !in_field { m.keys(ui); } m.draw(ui, body); },
            Mode::Hex => self.hex.draw(ui, id, body, font_size()),
            Mode::Text => {
                self.buf.mark = (self.find.open && !self.find.text.is_empty()).then(|| (self.find.text.clone(), self.find.case));
                ui.text_area(id, body, &mut self.buf);
                if self.loading.is_some() { ui.spinner(body.centered(32.0, 32.0)); }
            }
        }
        // keys
        if !in_field {
            for (k, a) in [('n', A::Next), ('p', A::Prev), ('1', A::Mode(Mode::Text)), ('2', A::Mode(Mode::Hex)), ('3', A::Mode(Mode::Hex)), ('4', A::Mode(Mode::Image)), ('5', A::Mode(Mode::Model)), ('w', A::Wrap)] { if ui.key(Key::Char(k), Mods::NONE) { act = Some(a); } }
            if !pic { for (k, a) in [('l', A::Lines), ('f', A::Follow), ('a', A::Enc(None))] { if ui.key(Key::Char(k), Mods::NONE) { act = Some(a); } } }
            if mode == Mode::Hex { for (k, m, a) in [(Key::Char('c'), CTRL, A::Copy), (Key::Char('c'), Mods { shift: true, ..CTRL }, A::CopyText), (Key::Char('a'), CTRL, A::All)] { if ui.key(k, m) { act = Some(a); } } }
        }
        if !pic {
            for (k, m, a) in [(Key::F(7), Mods::NONE, A::Find), (Key::Char('f'), CTRL, A::Find), (Key::F(3), Mods::NONE, A::FindNext), (Key::F(3), SHIFT, A::FindPrev), (Key::Char('g'), CTRL, A::Goto),
                (Key::Char('+'), CTRL, A::Font(1)), (Key::Char('+'), Mods { shift: true, ..CTRL }, A::Font(1)), (Key::Char('='), CTRL, A::Font(1)), (Key::NumPlus, CTRL, A::Font(1)), (Key::Char('-'), CTRL, A::Font(-1)), (Key::NumMinus, CTRL, A::Font(-1)), (Key::Char('0'), CTRL, A::Font(0)),
                (Key::PageDown, CTRL, A::Part(1)), (Key::PageUp, CTRL, A::Part(-1))] { if ui.key(k, m) { act = Some(a); } }
        }
        for (k, a) in [(Key::F(4), A::Edit), (Key::F(5), A::Reload)] { if ui.key(k, Mods::NONE) { act = Some(a); } }
        if close_key(ui) { act = Some(A::Close); }
        let path = self.path.clone();
        match act {
            Some(A::Close) => { self.stop_hunt(); return false; }
            Some(a @ (A::Next | A::Prev)) => {
                let files: Vec<&String> = self.files.iter().filter(|f| std::path::Path::new(f).is_file()).collect();
                if let Some(i) = files.iter().position(|f| **f == path) {
                    let j = if a == A::Next { (i + 1).min(files.len() - 1) } else { i.saturating_sub(1) };
                    if j != i { let p = files[j].clone(); self.open(&p, None); }
                }
            }
            Some(A::Reload) => self.reload(false),
            Some(A::Edit) => actions.push(WinAction::Edit(path)),
            Some(A::Mode(m)) => if m != self.mode { self.follow = false; self.open(&path, Some(m)); },
            Some(A::Enc(e)) => if text { self.enc = e; self.load(self.part, Then::Keep(self.buf.scroll_row)); },
            Some(A::Wrap) => if text { self.buf.wrap = !self.buf.wrap; config::set("lister_wrap", self.buf.wrap); },
            Some(A::Lines) => { self.buf.line_numbers = !self.buf.line_numbers; config::set("lister_line_numbers", self.buf.line_numbers); }
            Some(A::Follow) => { self.follow = !self.follow; if self.follow { self.reload(true); } }
            Some(A::Font(d)) => { config::set("lister_font_size", if d == 0 { 0 } else { (font_size() as i64 + d).clamp(7, 48) }); self.buf.font_size = font_size(); }
            Some(A::Part(d)) => { let p = self.part.saturating_add_signed(d).min(n - 1); if text && p != self.part { self.load(p, Then::Top); } }
            Some(A::Copy) => if mode == Mode::Hex { let v: Vec<String> = self.hex.selected().iter().map(|b| format!("{b:02X}")).collect(); if !v.is_empty() { pixelui::set_clipboard(&v.join(" ")); } } else { self.buf.copy(); },
            Some(A::CopyText) => { let v = self.hex.selected(); if !v.is_empty() { pixelui::set_clipboard(&String::from_utf8_lossy(&v)); } }
            Some(A::All) => if mode == Mode::Hex { if self.size > 0 { self.hex.sel = Some((0, self.size - 1)); } } else { self.buf.select_all(); },
            Some(A::Find) => {
                let sel = self.buf.selected_text();
                if text && !sel.is_empty() && !sel.contains('\n') { self.find.text = sel; }
                self.find.open = true;
                let f = Id::new(("lfind", self.id)).with("find"); ui.request_focus(f); ui.text_edit_select_all(f, &self.find.text);
            }
            Some(a @ (A::FindNext | A::FindPrev)) => if self.find.text.is_empty() { self.find.open = true; ui.request_focus(Id::new(("lfind", self.id)).with("find")); } else { self.find_next(a == A::FindPrev); },
            Some(A::Goto) => { self.goto = Some(String::new()); ui.request_focus(Id::new(("lgoto", self.id))); }
            None => {}
        }
        if act.is_some() { ui.repaint(); }
        true
    }
}

fn font_size() -> f32 {
    let (own, ed) = (config::i("lister_font_size"), config::i("editor_font_size"));
    if own > 0 { own.min(60) as f32 } else if ed > 0 { ed.min(60) as f32 + 3.0 } else { 13.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(name: &str, data: &[u8]) -> String { let d = std::env::temp_dir().join(format!("pc-test-{}-lister", std::process::id())); std::fs::create_dir_all(&d).unwrap(); let p = d.join(name); std::fs::write(&p, data).unwrap(); p.to_string_lossy().into_owned() }

    #[test]
    fn encodings() {
        assert_eq!((CP437.chars().count(), CP850.chars().count()), (128, 128));
        for (_, e) in ENCODINGS { assert!(e.starts_with("cp") || encoding_rs::Encoding::for_label(e.as_bytes()).is_some(), "{e}"); }
        let le: Vec<u8> = "Grüße\r\nZwei".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        let be: Vec<u8> = [0xfe, 0xff].into_iter().chain("Grüße\r\nZwei".encode_utf16().flat_map(|c| c.to_be_bytes())).collect();
        for (n, d, enc) in [("le", le, "utf-16le"), ("be", be, "utf-16be"), ("u8", "\u{feff}Grüße\r\nZwei".into(), "utf-8"), ("1252", b"Gr\xfc\xdfe\r\nZwei".to_vec(), "windows-1252")] {
            let p = file(n, &d);
            assert!(is_text(&p), "{n}");
            let t = read_part(&p, None, 0).unwrap();
            assert_eq!((t.text.as_str(), t.enc, t.crlf), ("Grüße\nZwei", enc, true), "{n}");
        }
        assert_eq!(read_part(&file("dos", b"Gr\x81\xe1e"), Some("cp850"), 0).unwrap().text, "Grüße");
        assert!(!is_text(&file("bin", &[1, 0, 0, 7, 0, 9, 200, 0, 0, 0])));
    }

    #[test]
    fn parts_join_to_the_whole_text() {
        let text: String = (0..2_100_000).map(|i| format!("Zeile {i} äöü\n")).collect();
        assert!(text.len() as u64 > PART * 2);
        for (name, enc, data) in [("u8", None, text.clone().into_bytes()), ("u16", Some("utf-16le"), text.encode_utf16().flat_map(|c| c.to_le_bytes()).collect())] {
            let p = file(&format!("big-{name}"), &data);
            let got: String = (0..parts(data.len() as u64)).map(|i| read_part(&p, enc, i).unwrap().text).collect();
            assert!(got == text, "{name}: {} {}", got.len(), text.len());
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn bytes_are_found_over_block_borders() {
        let mut d = vec![b'.'; 3 << 20];
        for at in [10, (1 << 20) - 2, (2 << 20) + 5] { d[at..at + 4].copy_from_slice(b"NeeD"); }
        let p = file("find", &d);
        let go = |from, back, case, n: &[u8]| find_bytes(&p, n, case, from, back, &AtomicBool::new(false));
        assert_eq!((go(0, false, false, b"need"), go(11, false, false, b"need"), go(1 << 20, false, true, b"NeeD")), (Some(10), Some((1 << 20) - 2), Some((2 << 20) + 5)));
        assert_eq!((go((2 << 20) + 6, false, false, b"need"), go(10, true, false, b"need"), go(1 << 21, true, false, b"need")), (Some(10), Some((2 << 20) + 5), Some((1 << 20) - 2)));
        assert_eq!((go(0, false, true, b"need"), parse_hex("4d 5A"), parse_hex("4d5"), parse_hex("xy")), (None, Some(vec![0x4d, 0x5a]), None, None));
    }
}
