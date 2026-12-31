//! 3D models (STL, OBJ, PLY, 3MF): read into triangles and drawn without a graphics card, for the Lister, the quick view and thumbnails.
use crate::{i18n::tr, imageview::keep_visible, trf, util};
use pixelui::*;
use std::{collections::HashMap, f32::consts::FRAC_PI_2, io::Read, sync::{mpsc, Arc}, time::{Duration, Instant}};

pub const EXT: &[&str] = &["stl", "obj", "ply", "3mf"];
/// Larger files (and contents of 3MF files) are not read: they would fill the memory.
const MAX_BYTES: u64 = 1 << 30;
const MAX_TRIANGLES: usize = 30_000_000;

fn ext(path: &str) -> String { util::split_ext(&util::basename(path), false).1.to_lowercase() }
pub fn is_model(path: &str) -> bool { EXT.contains(&ext(path).as_str()) }

type V3 = [f32; 3];
#[derive(Default, Debug)]
pub struct Mesh {
    verts: Vec<V3>, tris: Vec<[u32; 3]>,
    /// Middle and half size of the box around the model.
    mid: V3, half: V3,
    /// Size as written in the file (the axes of OBJ are turned for drawing).
    pub size: V3, unit: &'static str,
}

impl Mesh {
    /// Drop broken triangles, measure the model.
    fn finish(mut self, y_up: bool) -> Result<Mesh, String> {
        let v = &self.verts;
        self.tris.retain(|t| t.iter().all(|i| v.get(*i as usize).is_some_and(|p| p.iter().all(|c| c.is_finite() && c.abs() < 1e15))));
        if self.tris.is_empty() { return Err(tr("The file contains no triangles.")); }
        if y_up { for p in &mut self.verts { *p = [p[0], -p[2], p[1]]; } }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for t in &self.tris { for i in t { let p = self.verts[*i as usize]; for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); } } }
        for k in 0..3 { self.mid[k] = (lo[k] + hi[k]) / 2.0; self.half[k] = (hi[k] - lo[k]) / 2.0; }
        let s = self.half.map(|h| h * 2.0);
        self.size = if y_up { [s[0], s[2], s[1]] } else { s };
        Ok(self)
    }
    fn radius(&self) -> f32 { self.half.iter().map(|h| h * h).sum::<f32>().sqrt().max(1e-20) }
    pub fn triangles(&self) -> usize { self.tris.len() }
}

// ---------------------------------------------------------------- reading

/// Read a model of at most `limit` bytes.
pub fn load(path: &str, limit: u64) -> Result<Mesh, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    if len > limit.min(MAX_BYTES) { return Err(trf!("The file is too large: %s", util::human_size(len))); }
    if ext(path) == "3mf" { return read_3mf(f); }
    let mut d = Vec::with_capacity(len as usize);
    f.take(MAX_BYTES).read_to_end(&mut d).map_err(|e| e.to_string())?;
    match ext(path).as_str() { "obj" => read_obj(&d), "ply" => read_ply(&d), _ => read_stl(&d) }
}

fn text(b: &[u8]) -> &str { std::str::from_utf8(b).unwrap_or("") }
fn num(b: &[u8]) -> f32 { text(b).trim().parse().unwrap_or(f32::NAN) }
fn words(l: &[u8]) -> impl Iterator<Item = &[u8]> { l.split(|b| b.is_ascii_whitespace()).filter(|w| !w.is_empty()) }
fn point<'a>(w: &mut impl Iterator<Item = &'a [u8]>) -> V3 { [0; 3].map(|_: i32| w.next().map_or(f32::NAN, num)) }

fn read_stl(d: &[u8]) -> Result<Mesh, String> {
    let mut m = Mesh::default();
    let count = d.get(80..84).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as u64);
    // binary files may start with "solid" too: the length tells
    if d.len() >= 84 && (84 + count * 50 == d.len() as u64 || !d.trim_ascii_start().starts_with(b"solid")) {
        for t in d[84..].chunks_exact(50).take((count as usize).min(MAX_TRIANGLES)) {
            let i = m.verts.len() as u32;
            for p in t[12..48].chunks_exact(12) { m.verts.push([0, 4, 8].map(|k| f32::from_le_bytes(p[k..k + 4].try_into().unwrap()))); }
            m.tris.push([i, i + 1, i + 2]);
        }
    } else {
        for l in d.split(|b| *b == b'\n' || *b == b'\r') {
            let mut w = words(l);
            if w.next().is_some_and(|k| k.eq_ignore_ascii_case(b"vertex")) { m.verts.push(point(&mut w)); }
        }
        m.tris = (0..m.verts.len() as u32 / 3).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect();
    }
    m.finish(false)
}

/// A face with any number of corners as triangles.
fn fan(tris: &mut Vec<[u32; 3]>, f: &[u32]) { for i in 2..f.len() { tris.push([f[0], f[i - 1], f[i]]); } }

fn read_obj(d: &[u8]) -> Result<Mesh, String> {
    let (mut m, mut f) = (Mesh::default(), Vec::new());
    for l in d.split(|b| *b == b'\n' || *b == b'\r') {
        let mut w = words(l);
        match w.next() {
            Some(b"v") => m.verts.push(point(&mut w)),
            Some(b"f") => {
                f.clear();
                // "corner/texture/normal", negative numbers count from the end
                f.extend(w.map(|c| {
                    let i: i64 = text(c.split(|b| *b == b'/').next().unwrap_or(b"")).parse().unwrap_or(0);
                    u32::try_from(if i < 0 { m.verts.len() as i64 + i } else { i - 1 }).unwrap_or(u32::MAX)
                }));
                fan(&mut m.tris, &f);
            }
            _ => {}
        }
        if m.tris.len() > MAX_TRIANGLES { break; }
    }
    m.finish(true)
}

#[derive(Clone, Copy, PartialEq)]
enum Num { I(usize), U(usize), F(usize) }
impl Num {
    fn parse(s: &str) -> Option<Num> {
        Some(match s { "char" | "int8" => Num::I(1), "uchar" | "uint8" => Num::U(1), "short" | "int16" => Num::I(2), "ushort" | "uint16" => Num::U(2), "int" | "int32" => Num::I(4), "uint" | "uint32" => Num::U(4),
            "float" | "float32" => Num::F(4), "double" | "float64" => Num::F(8), _ => return None })
    }
}
/// The values after the header of a PLY file, as text or binary.
struct Values<'a> { d: &'a [u8], ascii: bool, le: bool }
impl Values<'_> {
    fn next(&mut self, t: Num) -> Option<f64> {
        if self.ascii {
            let a = self.d.trim_ascii_start();
            let n = a.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(a.len());
            self.d = &a[n..];
            return text(&a[..n]).parse().ok();
        }
        let (Num::I(n) | Num::U(n) | Num::F(n)) = t;
        let (a, rest) = self.d.split_at_checked(n)?;
        self.d = rest;
        let mut b = [0u8; 8];
        for (i, x) in a.iter().enumerate() { b[if self.le { i } else { n - 1 - i }] = *x; }
        let u = u64::from_le_bytes(b);
        Some(match t { Num::U(_) => u as f64, Num::I(_) => { let s = 64 - 8 * n as u32; ((u << s) as i64 >> s) as f64 } Num::F(4) => f32::from_bits(u as u32) as f64, Num::F(_) => f64::from_bits(u) })
    }
}

fn read_ply(d: &[u8]) -> Result<Mesh, String> {
    struct Prop { name: String, count: Option<Num>, ty: Num }
    let bad = || tr("The file is damaged.");
    let mut elements: Vec<(String, u64, Vec<Prop>)> = Vec::new();
    let mut v = Values { d, ascii: false, le: true };
    if !d.starts_with(b"ply") { return Err(bad()); }
    loop {
        let n = v.d.iter().position(|b| *b == b'\n').ok_or_else(bad)?;
        let l: Vec<&str> = text(&v.d[..n]).split_whitespace().collect();
        v.d = &v.d[n + 1..];
        match l[..] {
            ["end_header"] => break,
            ["format", f, ..] => { v.ascii = f == "ascii"; v.le = f != "binary_big_endian"; }
            ["element", name, n] => elements.push((name.into(), n.parse().map_err(|_| bad())?, vec![])),
            ["property", "list", c, t, name] => elements.last_mut().ok_or_else(bad)?.2.push(Prop { name: name.into(), count: Some(Num::parse(c).ok_or_else(bad)?), ty: Num::parse(t).ok_or_else(bad)? }),
            ["property", t, name] => elements.last_mut().ok_or_else(bad)?.2.push(Prop { name: name.into(), count: None, ty: Num::parse(t).ok_or_else(bad)? }),
            _ => {}
        }
    }
    let (mut m, mut f) = (Mesh::default(), Vec::new());
    'all: for (name, n, props) in &elements {
        if props.is_empty() { continue; }
        for _ in 0..*n {
            let mut p = [f32::NAN; 3];
            for q in props {
                // a file that ends too early: show what is there
                let Some(first) = v.next(q.count.unwrap_or(q.ty)) else { break 'all };
                if q.count.is_none() { if let Some(k) = ["x", "y", "z"].iter().position(|a| *a == q.name) { p[k] = first as f32; } continue; }
                f.clear();
                for _ in 0..first as u64 { let Some(x) = v.next(q.ty) else { break 'all }; f.push(x as u32); }
                if name == "face" && q.name.starts_with("vertex_ind") { fan(&mut m.tris, &f); }
            }
            if name == "vertex" { m.verts.push(p); }
            if m.tris.len() > MAX_TRIANGLES { break 'all; }
        }
    }
    m.finish(false)
}

/// Calls `f` with the name and the attributes of every tag (without name spaces; "/name" for an end tag).
fn tags(d: &[u8], mut f: impl FnMut(&[u8], &[u8])) {
    let mut i = 0;
    while let Some(p) = d[i..].iter().position(|b| *b == b'<') {
        i += p + 1;
        if d[i..].starts_with(b"!--") { match d[i..].windows(3).position(|w| w == b"-->") { Some(e) => { i += e + 3; continue; } None => return } }
        let (mut quote, mut e) = (0u8, i);
        while e < d.len() && (quote != 0 || d[e] != b'>') { let b = d[e]; if quote != 0 { if b == quote { quote = 0; } } else if b == b'"' || b == b'\'' { quote = b; } e += 1; }
        let tag = &d[i..e];
        let n = tag.iter().skip(1).position(|b| b.is_ascii_whitespace() || *b == b'/').map_or(tag.len(), |n| n + 1);
        let (name, end) = match tag[..n].strip_prefix(b"/") { Some(r) => (r, true), None => (&tag[..n], false) };
        let name = name.rsplit(|b| *b == b':').next().unwrap_or(name);
        if end { f(&[b"/", name].concat(), b""); } else { f(name, &tag[n..]); }
        i = e;
    }
}
fn attrs(mut a: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let e = a.iter().position(|b| *b == b'=')?;
        let name = a[..e].trim_ascii();
        let v = a[e + 1..].trim_ascii_start();
        let (q, v) = v.split_first()?;
        let end = v.iter().position(|b| b == q)?;
        a = &v[end + 1..];
        Some((name.rsplit(|b| *b == b':').next().unwrap_or(name), &v[..end]))
    })
}
fn attr(a: &[u8], name: &str) -> Option<String> { attrs(a).find(|x| x.0 == name.as_bytes()).map(|x| String::from_utf8_lossy(x.1).into_owned()) }

/// Three rows for the axes and one for the shift, as 3MF files have it.
type Matrix = [f32; 12];
const ONE: Matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
fn matrix(a: &[u8]) -> Matrix {
    let v: Vec<f32> = attr(a, "transform").unwrap_or_default().split_whitespace().filter_map(|x| x.parse().ok()).collect();
    v.try_into().unwrap_or(ONE)
}
fn apply(m: &Matrix, p: V3) -> V3 { [0, 1, 2].map(|k| p[0] * m[k] + p[1] * m[3 + k] + p[2] * m[6 + k] + m[9 + k]) }
/// First `a`, then `b`.
fn join(a: &Matrix, b: &Matrix) -> Matrix {
    let mut r = ONE;
    for i in 0..4 { for k in 0..3 { r[i * 3 + k] = (0..3).map(|j| a[i * 3 + j] * b[j * 3 + k]).sum::<f32>() + if i == 3 { b[9 + k] } else { 0.0 }; } }
    r
}

/// Another object placed somewhere: file inside of the archive (None: the same), its number, where.
struct Part { file: Option<String>, id: String, at: Matrix }
#[derive(Default)]
struct Object { verts: Vec<V3>, tris: Vec<[u32; 3]>, parts: Vec<Part> }
#[derive(Default)]
struct ModelFile { objects: HashMap<String, Object>, build: Vec<Part>, scale: f32 }

fn read_model_file(d: &[u8]) -> ModelFile {
    let mut r = ModelFile { scale: 1.0, ..Default::default() };
    let (mut id, mut o) = (String::new(), Object::default());
    let part = |a: &[u8]| Part { file: attr(a, "path").map(|p| p.trim_start_matches('/').to_string()), id: attr(a, "objectid").unwrap_or_default(), at: matrix(a) };
    tags(d, |name, a| match name {
        b"vertex" => { let mut p = [f32::NAN; 3]; for (k, v) in attrs(a) { match k { b"x" => p[0] = num(v), b"y" => p[1] = num(v), b"z" => p[2] = num(v), _ => {} } } o.verts.push(p); }
        b"triangle" => { let mut t = [u32::MAX; 3]; for (k, v) in attrs(a) { let v = || text(v).parse().unwrap_or(u32::MAX); match k { b"v1" => t[0] = v(), b"v2" => t[1] = v(), b"v3" => t[2] = v(), _ => {} } } o.tris.push(t); }
        b"object" => { id = attr(a, "id").unwrap_or_default(); o = Object::default(); }
        b"/object" => { r.objects.insert(std::mem::take(&mut id), std::mem::take(&mut o)); }
        b"component" => o.parts.push(part(a)),
        b"item" => r.build.push(part(a)),
        b"model" => r.scale = match attr(a, "unit").as_deref() { Some("micron") => 0.001, Some("centimeter") => 10.0, Some("inch") => 25.4, Some("foot") => 304.8, Some("meter") => 1000.0, _ => 1.0 },
        _ => {}
    });
    r
}

fn read_3mf(f: std::fs::File) -> Result<Mesh, String> {
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let mut room = MAX_BYTES;
    let mut read = |name: &str| -> Result<Vec<u8>, String> {
        let f = z.by_name(name).map_err(|e| e.to_string())?;
        let mut d = Vec::new();
        f.take(room + 1).read_to_end(&mut d).map_err(|e| e.to_string())?;
        room = room.checked_sub(d.len() as u64).ok_or_else(|| trf!("The file is too large: %s", util::human_size(MAX_BYTES)))?;
        Ok(d)
    };
    let mut main = String::from("3D/3dmodel.model");
    if let Ok(d) = read("_rels/.rels") {
        tags(&d, |n, a| if n == b"Relationship" && attr(a, "Type").is_some_and(|t| t.ends_with("/3dmodel")) && let Some(t) = attr(a, "Target") { main = t.trim_start_matches('/').to_string(); });
    }
    let first = read_model_file(&read(&main)?);
    let scale = first.scale;
    let mut files = HashMap::from([(main.clone(), first)]);
    // slicers keep the objects in files of their own
    let mut open: Vec<String> = vec![main.clone()];
    while let Some(n) = open.pop() {
        let m = &files[&n];
        let more: Vec<String> = m.build.iter().chain(m.objects.values().flat_map(|o| &o.parts)).filter_map(|p| p.file.clone()).collect();
        for f in more { if !files.contains_key(&f) { let d = read(&f)?; files.insert(f.clone(), read_model_file(&d)); open.push(f); } }
    }
    let mut m = Mesh { unit: " mm", ..Default::default() };
    // `left`: a file whose objects contain each other must not keep us busy for ever
    fn place(files: &HashMap<String, ModelFile>, file: &str, p: &Part, at: &Matrix, depth: usize, left: &mut usize, m: &mut Mesh) {
        if depth > 32 || *left == 0 || m.tris.len() > MAX_TRIANGLES { return; }
        *left -= 1;
        let file = p.file.as_deref().unwrap_or(file);
        let Some(o) = files.get(file).and_then(|f| f.objects.get(&p.id)) else { return };
        let at = join(&p.at, at);
        let base = m.verts.len() as u32;
        m.verts.extend(o.verts.iter().map(|v| apply(&at, *v)));
        m.tris.extend(o.tris.iter().filter(|t| t.iter().all(|i| (*i as usize) < o.verts.len())).map(|t| t.map(|i| i + base)));
        for c in &o.parts { place(files, file, c, &at, depth + 1, left, m); }
    }
    let mut whole = ONE; for i in [0, 4, 8] { whole[i] = scale; }
    let mut left = 100_000;
    for p in &files[&main].build { place(&files, &main, p, &whole, 0, &mut left, &mut m); }
    m.finish(false)
}

// ---------------------------------------------------------------- drawing

/// From where the model is seen, in pixels of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View { yaw: f32, pitch: f32, scale: f32, pan: (f32, f32), w: u32, h: u32 }
/// From the front, a little from the right and above.
const START: (f32, f32) = (-0.6, 0.45);

/// Right, up and towards the eye. The z axis of the model points up.
fn turn(p: V3, (ys, yc): (f32, f32), (ps, pc): (f32, f32)) -> V3 {
    let (x, d) = (yc * p[0] - ys * p[1], ys * p[0] + yc * p[1]);
    [x, p[2] * pc + d * ps, p[2] * ps - d * pc]
}
/// Pixels per unit at which the whole model is seen from the start position.
fn fit(m: &Mesh, w: f32, h: f32) -> f32 {
    let (mut x, mut y) = (1e-20f32, 1e-20f32);
    for i in 0..4 {
        let c = [m.half[0], if i & 1 == 0 { m.half[1] } else { -m.half[1] }, if i & 2 == 0 { m.half[2] } else { -m.half[2] }];
        let q = turn(c, START.0.sin_cos(), START.1.sin_cos());
        x = x.max(q[0].abs()); y = y.max(q[1].abs());
    }
    (w / x).min(h / y) * 0.46
}

/// The model as RGBA on transparent ground.
pub fn render(m: &Mesh, v: &View, threads: usize) -> Vec<u8> {
    let (w, h) = (v.w.max(1) as usize, v.h.max(1) as usize);
    let mut out = vec![0u8; w * h * 4];
    let mut depth = vec![f32::MIN; w * h];
    let (yaw, pitch) = (v.yaw.sin_cos(), v.pitch.sin_cos());
    let (cx, cy) = (w as f32 / 2.0 + v.pan.0, h as f32 / 2.0 + v.pan.1);
    let threads = threads.max(1);
    let mut pts = vec![[0f32; 3]; m.verts.len()];
    let part = m.verts.len().div_ceil(threads).max(1);
    std::thread::scope(|s| for (a, b) in m.verts.chunks(part).zip(pts.chunks_mut(part)) {
        s.spawn(move || for (p, q) in a.iter().zip(b) {
            let r = turn([p[0] - m.mid[0], p[1] - m.mid[1], p[2] - m.mid[2]], yaw, pitch);
            *q = [cx + r[0] * v.scale, cy - r[1] * v.scale, r[2] * v.scale];
        });
    });
    // every thread draws its own stripe of the picture
    let rows = h.div_ceil(threads);
    std::thread::scope(|s| for (n, (out, depth)) in out.chunks_mut(rows * w * 4).zip(depth.chunks_mut(rows * w)).enumerate() {
        let pts = &pts;
        s.spawn(move || {
            let (y0, y1) = (n * rows, n * rows + depth.len() / w);
            for t in &m.tris {
                let [a, b, c] = t.map(|i| pts[i as usize]);
                let (lo, hi) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
                if hi < y0 as f32 || lo > y1 as f32 || a[0].max(b[0]).max(c[0]) < 0.0 || a[0].min(b[0]).min(c[0]) > w as f32 { continue; }
                let (u, q) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                // towards the eye, whatever the order of the corners is
                let mut nv = [u[1] * q[2] - u[2] * q[1], u[2] * q[0] - u[0] * q[2], u[0] * q[1] - u[1] * q[0]];
                let len = nv.iter().map(|x| x * x).sum::<f32>().sqrt();
                if nv[2].abs() <= len * 1e-6 || len == 0.0 || !len.is_finite() { continue; }
                let (zx, zy) = (-nv[0] / nv[2], -nv[1] / nv[2]);
                let k = if nv[2] < 0.0 { -1.0 / len } else { 1.0 / len };
                nv = nv.map(|x| x * k);
                // light from the upper left (y points down here) and a weak one from the right
                let l = (0.30 + 0.62 * (-0.40 * nv[0] - 0.60 * nv[1] + 0.69 * nv[2]).max(0.0) + 0.14 * (0.8 * nv[0] + 0.6 * nv[2]).max(0.0)).min(1.0);
                let col = [(150.0 * l + 18.0 * l * l) as u8, (184.0 * l + 18.0 * l * l) as u8, (232.0 * l + 18.0 * l * l) as u8, 255];
                let from = ((lo - 0.5).ceil().max(y0 as f32)) as usize;
                let to = ((hi - 0.5).floor() + 1.0).clamp(0.0, y1 as f32) as usize;
                for y in from..to {
                    // where the line through the middle of the pixels enters and leaves
                    let py = y as f32 + 0.5;
                    let (mut l, mut r) = (f32::MAX, f32::MIN);
                    for (p, q) in [(a, b), (b, c), (c, a)] {
                        // always from the upper to the lower corner: neighbours get exactly the same edge
                        let (p, q) = if (p[1], p[0]) <= (q[1], q[0]) { (p, q) } else { (q, p) };
                        if p[1] > py || q[1] < py { continue; }
                        let x = if q[1] > p[1] { p[0] + (q[0] - p[0]) * ((py - p[1]) / (q[1] - p[1])) } else { l = l.min(p[0]); q[0] };
                        l = l.min(x); r = r.max(x);
                    }
                    if l > r { continue; }
                    let (x0, x1) = ((l - 0.5).ceil().max(0.0) as usize, ((r - 0.5).floor() + 1.0).clamp(0.0, w as f32) as usize);
                    let row = (y - y0) * w;
                    for x in x0..x1 {
                        let z = a[2] + zx * (x as f32 + 0.5 - a[0]) + zy * (py - a[1]);
                        let i = row + x;
                        if z > depth[i] { depth[i] = z; out[i * 4..i * 4 + 4].copy_from_slice(&col); }
                    }
                }
            }
        });
    });
    out
}

/// Picture for the thumbnail view.
pub fn thumbnail(path: &str, size: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let m = load(path, 100 << 20)?;
    let v = View { yaw: START.0, pitch: START.1, scale: fit(&m, size as f32, size as f32), pan: (0.0, 0.0), w: size, h: size };
    Ok((size, size, render(&m, &v, 1)))
}

// ---------------------------------------------------------------- view

fn threads() -> usize { std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 12) }

/// A model that is turned with the mouse. Reading and drawing happen in the background.
pub struct ModelView {
    id: Id, path: String, born: Instant,
    reading: Option<mpsc::Receiver<Result<Mesh, String>>>, mesh: Option<Result<Arc<Mesh>, String>>,
    /// `zoom` 1: the ball around the model fills the window. None: not looked at yet.
    yaw: f32, pitch: f32, zoom: Option<f32>, pan: (f32, f32),
    /// Position when the mouse button went down.
    from: Option<(f32, f32, (f32, f32))>, changed: Instant, body: Rect,
    drawing: Option<(View, mpsc::Receiver<Vec<u8>>)>, shown: Option<(View, Image)>,
}

impl ModelView {
    pub fn new(id: Id, path: &str) -> Self {
        ModelView { id, path: path.to_string(), born: Instant::now(), reading: None, mesh: None, yaw: START.0, pitch: START.1, zoom: None, pan: (0.0, 0.0),
            from: None, changed: Instant::now(), body: Rect::default(), drawing: None, shown: None }
    }
    pub fn failed(&self) -> Option<&str> { match &self.mesh { Some(Err(e)) => Some(e), _ => None } }
    #[cfg(test)]
    pub fn ready(&self) -> bool { self.shown.is_some() }
    fn reset(&mut self) { (self.yaw, self.pitch) = START; self.zoom = None; self.pan = (0.0, 0.0); self.changed = Instant::now(); }
    fn zoom_by(&mut self, f: f32, at: Option<(f32, f32)>) {
        let Some(z) = self.zoom else { return };
        let new = (z * f).clamp(0.05, 200.0);
        let (f, c) = (new / z, self.body.center());
        let m = at.unwrap_or(c);
        // the point below the mouse stays where it is
        self.pan = (m.0 - c.0 - (m.0 - c.0 - self.pan.0) * f, m.1 - c.1 - (m.1 - c.1 - self.pan.1) * f);
        self.zoom = Some(new); self.changed = Instant::now();
    }
    pub fn keys(&mut self, ui: &mut Ui) {
        for (k, y, p) in [(Key::Left, -1.0, 0.0), (Key::Right, 1.0, 0.0), (Key::Up, 0.0, -1.0), (Key::Down, 0.0, 1.0)] {
            if ui.key(k, Mods::NONE) { self.yaw += y * 0.2; self.pitch = (self.pitch + p * 0.2).clamp(-FRAC_PI_2, FRAC_PI_2); self.changed = Instant::now(); }
        }
        if ui.key(Key::Char('+'), Mods::NONE) || ui.key(Key::NumPlus, Mods::NONE) { self.zoom_by(1.25, None); }
        if ui.key(Key::Char('-'), Mods::NONE) || ui.key(Key::NumMinus, Mods::NONE) { self.zoom_by(0.8, None); }
        if ui.key(Key::Char('0'), Mods::NONE) || ui.key(Key::NumMul, Mods::NONE) { self.reset(); }
    }
    /// Size and number of triangles.
    pub fn status(&self) -> String {
        let Some(Ok(m)) = &self.mesh else { return String::new() };
        let n = |v: f32| { let s = format!("{v:.2}"); s.trim_end_matches('0').trim_end_matches('.').to_string() };
        format!("{} × {} × {}{}   {}", n(m.size[0]), n(m.size[1]), n(m.size[2]), m.unit, trf!("%s triangles", util::group_thousands(m.triangles() as u64)))
    }
    pub fn draw(&mut self, ui: &mut Ui, body: Rect) {
        self.body = body;
        let t = ui.theme().clone();
        ui.fill(body, t.base);
        if self.mesh.is_none() {
            // moving quickly over a list of files must not read all of them
            if self.reading.is_none() && self.born.elapsed() > Duration::from_millis(80) {
                let (tx, rx) = mpsc::channel();
                let p = self.path.clone();
                std::thread::spawn(move || { let _ = tx.send(load(&p, MAX_BYTES)); });
                self.reading = Some(rx);
            }
            match self.reading.as_ref().map(|r| r.try_recv()) {
                Some(Ok(r)) => { self.mesh = Some(r.map(Arc::new)); self.reading = None; }
                Some(Err(mpsc::TryRecvError::Disconnected)) => { self.mesh = Some(Err(tr("The file is damaged."))); self.reading = None; }
                _ => { ui.spinner(body.centered(32.0, 32.0)); ui.repaint_after(Duration::from_millis(15)); return; }
            }
        }
        let mesh = match &self.mesh {
            Some(Ok(m)) => m.clone(),
            Some(Err(e)) => { ui.text_in(body, &format!("{}\n{e}", tr("This 3D model cannot be read.")), FontId::Sans, ui.font_size(), t.muted, 0.5); return; }
            None => return,
        };
        if body.w < 2.0 || body.h < 2.0 { return; }
        // ---- mouse
        let resp = ui.interact(body, self.id);
        if resp.dragging {
            let from = *self.from.get_or_insert((self.yaw, self.pitch, self.pan));
            let (dx, dy) = resp.drag_delta;
            let old = (self.yaw, self.pitch, self.pan);
            if ui.mods().shift { self.pan = (from.2.0 + dx, from.2.1 + dy); } else { self.yaw = from.0 + dx * 0.01; self.pitch = (from.1 + dy * 0.01).clamp(-FRAC_PI_2, FRAC_PI_2); }
            if old != (self.yaw, self.pitch, self.pan) { self.changed = Instant::now(); }
            ui.set_cursor(Cursor::Move);
        } else { self.from = None; }
        if resp.double_clicked { self.reset(); }
        let ball = body.w.min(body.h) / 2.0 / mesh.radius();
        if self.zoom.is_none() { self.zoom = Some(fit(&mesh, body.w, body.h) / ball); }
        let (_, wy) = ui.take_wheel(body);
        if wy != 0.0 { let m = ui.mouse(); self.zoom_by(1.2f32.powf(wy.clamp(-4.0, 4.0)), m); }
        let scale = self.zoom.unwrap_or(1.0) * ball;
        let d = mesh.radius() * scale * 2.0;
        self.pan = (keep_visible(self.pan.0, d, body.w), keep_visible(self.pan.1, d, body.h));
        // ---- picture: coarse while it moves, then with twice the pixels for smooth edges
        let still = self.changed.elapsed() > Duration::from_millis(150);
        let f = if still || self.shown.is_none() { 2.0 } else { 1.0f32 }.min(4096.0 / body.w.max(body.h));
        let want = View { yaw: self.yaw, pitch: self.pitch, scale: scale * f, pan: (self.pan.0 * f, self.pan.1 * f), w: (body.w * f) as u32, h: (body.h * f) as u32 };
        if let Some((v, rx)) = &self.drawing {
            match rx.try_recv() {
                Ok(p) => { if let Some(i) = Image::from_rgba(v.w, v.h, &p) { self.shown = Some((*v, i)); } self.drawing = None; }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => self.drawing = None,
            }
        }
        let current = self.shown.as_ref().is_some_and(|s| s.0 == want);
        if !current && self.drawing.is_none() {
            let (tx, rx) = mpsc::channel();
            let m = mesh.clone();
            std::thread::spawn(move || { let _ = tx.send(render(&m, &want, threads())); });
            self.drawing = Some((want, rx));
        }
        if !current { ui.repaint_after(Duration::from_millis(8)); } else if !still { ui.repaint_after(Duration::from_millis(160)); }
        if let Some((_, i)) = &self.shown { ui.child(body).image(body, i); } else { ui.spinner(body.centered(32.0, 32.0)); }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A box of 10 × 20 × 30 as OBJ.
    pub const BOX: &str = "# box\nv 0 0 0\nv 10 0 0\nv 10 20 0\nv 0 20 0\nv 0 0 30\nv 10 0 30\nv 10 20 30\nv 0 20 30\nf 4 3 2 1\nf 5/1/1 6/2/1 7/3/1 8/4/1\nf 1//1 2//1 6//1 5//1\nf 2 3 7 6\nf 3 4 8 7\nf -8 -4 -1 -5\n";
    fn cube() -> Mesh { read_obj(BOX.as_bytes()).unwrap() }
    fn stl(m: &Mesh, ascii: bool) -> Vec<u8> {
        let tri = |t: &[u32; 3]| t.map(|i| m.verts[i as usize]);
        if ascii { return format!("solid x\n{}endsolid x\n", m.tris.iter().map(|t| format!("facet normal 0 0 0\n outer loop\n{} endloop\nendfacet\n", tri(t).map(|p| format!("  vertex {:e} {} {}\r\n", p[0], p[1], p[2])).concat())).collect::<String>()).into_bytes(); }
        let mut d = b"solid but binary".to_vec(); d.resize(80, 0); d.extend((m.tris.len() as u32).to_le_bytes());
        for t in &m.tris { d.extend([0; 12]); for p in tri(t) { for c in p { d.extend(c.to_le_bytes()); } } d.extend([0; 2]); }
        d
    }
    fn zipped(files: &[(&str, &str)]) -> String {
        let p = std::env::temp_dir().join(format!("pc-test-{}-{:?}.3mf", std::process::id(), std::thread::current().id()));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        for (n, t) in files { z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap(); z.write_all(t.as_bytes()).unwrap(); }
        z.finish().unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn formats() {
        let m = cube();
        assert_eq!((m.triangles(), m.size), (12, [10.0, 20.0, 30.0]));
        for ascii in [true, false] { let s = read_stl(&stl(&m, ascii)).unwrap(); assert_eq!((s.triangles(), s.size), (12, [10.0, 30.0, 20.0]), "{ascii}"); }
        // PLY as text and binary in both byte orders, with a property that is not needed
        let head = |f: &str| format!("ply\nformat {f} 1.0\ncomment x\nelement vertex 4\nproperty float x\nproperty double y\nproperty uchar red\nproperty short z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n");
        let pts = [(0f32, 0f64, 0i16), (4.0, 0.0, 0), (4.0, 5.0, -6), (0.0, 5.0, 0)];
        let mut all = vec![(head("ascii") + "0 0 9 0\n4 0 9 0\n4 5 9 -6\n0 5 9 0\n4 0 1 2 3\n").into_bytes()];
        for le in [true, false] {
            let mut d = head(if le { "binary_little_endian" } else { "binary_big_endian" }).into_bytes();
            let mut put = |b: &[u8]| if le { d.extend(b) } else { d.extend(b.iter().rev()) };
            for (x, y, z) in pts { put(&x.to_le_bytes()); put(&y.to_le_bytes()); put(&[9]); put(&z.to_le_bytes()); }
            put(&[4]); for i in 0..4i32 { put(&i.to_le_bytes()); }
            all.push(d);
        }
        for d in &all { let p = read_ply(d).unwrap(); assert_eq!((p.triangles(), p.size), (2, [4.0, 5.0, 6.0])); }
        // damaged files give an error or a part of the model, never a crash
        all.extend([BOX.into(), stl(&m, true), stl(&m, false)]);
        for d in &all { for n in 0..d.len() { let mut x = d.clone(); x[n] = 0xff; for d in [&d[..n], &x] { let _ = (read_ply(d), read_stl(d), read_obj(d)); tags(d, |_, a| { attrs(a).count(); }); } } }
    }

    #[test]
    fn parts_of_3mf_files_are_put_together() {
        let object = |id: u32| format!(r#"<object id="{id}" type="model"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0" /><vertex x="0" y="2" z="0"/><vertex x='0' y='0' z='3'/></vertices><triangles><triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/><triangle v1="1" v2="2" v3="3"/><triangle v1="0" v2="3" v3="2"/><triangle v1="0" v2="3" v3="77"/></triangles></mesh></object>"#);
        let rels = r#"<?xml version="1.0"?><Relationships><Relationship Target="/3D/main.model" Id="r" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;
        // as slicers write it: the object lies in another file; turned by a quarter and moved; object 9 contains itself
        let main = format!(r#"<model unit="centimeter" xmlns:p="x"><!-- <item objectid="1"/> --><resources>{}<object id="2"><components><component objectid="1"/><component p:path="/3D/Objects/o.model" objectid="5" transform="0 1 0 -1 0 0 0 0 1 10 0 0"/></components></object><object id="9"><components><component objectid="9"/><component objectid="9"/></components></object></resources><build><item objectid="2" transform="1 0 0 0 1 0 0 0 2 5 5 5"/><item objectid="9"/></build></model>"#, object(1));
        let p = zipped(&[("_rels/.rels", rels), ("3D/main.model", &main), ("3D/Objects/o.model", &format!("<model>{}</model>", object(5)))]);
        let m = load(&p, u64::MAX).unwrap();
        assert_eq!((m.triangles(), m.unit), (8, " mm"));
        for (a, b) in m.size.iter().zip([100.0, 20.0, 60.0]) { assert!((a - b).abs() < 1e-3, "{:?}", m.size); }
        assert!(load(&p, 10).is_err());
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn picture() {
        let m = cube();
        let view = |yaw, pitch| View { yaw, pitch, scale: 2.0, pan: (0.0, 0.0), w: 100, h: 100 };
        let filled = |p: &[u8]| p.chunks(4).filter(|c| c[3] > 0).count();
        // straight from the front: 10 wide, 20 high; from above: 10 × 30; no holes, the same with any number of threads
        for (v, n) in [(view(0.0, 0.0), 20 * 40), (view(0.0, FRAC_PI_2), 20 * 60)] { let p = render(&m, &v, 1); assert_eq!(filled(&p), n); assert!(p == render(&m, &v, 7)); }
        // the side in front hides the one behind it: only three sides of a box are ever seen
        let p = render(&m, &view(0.6, 0.5), 3);
        let c: std::collections::HashSet<_> = p.chunks(4).filter(|c| c[3] > 0).collect();
        assert_eq!(c.len(), 3);
        for row in p.chunks(400) { let v: Vec<_> = row.chunks(4).map(|c| c[3] > 0).collect(); assert!(v.windows(2).filter(|w| w[0] != w[1]).count() <= 2); }
        // far outside and enlarged
        render(&m, &View { scale: 1e6, pan: (1e6, -3e5), ..view(1.0, 0.3) }, 4);
    }
}
