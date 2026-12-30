//! Leviak FG on the card: worlds of flat pieces, whose picture at any moment is known, are shown to it at two, and what it makes between is held against
//! the picture of that moment. `LEVIAK_PC_FG_PHOTO=<file.bmp>` (32 bits) paints the pieces with a photo, `LEVIAK_PC_FG_SAVE=<folder>` keeps the pictures,
//! (and what it takes long to paint, for the next time), `LEVIAK_PC_FG_WORLD=<name>` shows that one alone, `LEVIAK_FSR_PATH` lets AMD's make the same ones, `LEVIAK_PC_FG_SHADERS=<folder>` takes other programs.
use std::sync::Arc;

use super::super::fsr;
use super::super::fsr::generated as fsrg;
use super::super::generate::tests::{SAID_LARGE, view_turned};
use super::super::generate::{Copies, Said, plain, texture};
use super::super::testgpu::{Gpu, committed};
use super::*;

const SIZE: [u32; 2] = [1280, 720];
const DRAWN: [u32; 2] = [768, 432];
const TAN: f32 = 0.577_350_3;

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: V3, b: V3, by: f32) -> V3 {
    [a[0] + b[0] * by, a[1] + b[1] * by, a[2] + b[2] * by]
}

/// A flat piece: its middle and half its sides (at right angles), how it goes in a frame, and what is painted on it.
#[derive(Clone, Copy)]
struct Piece {
    at: V3,
    sides: [V3; 2],
    goes: V3,
    paint: [f32; 2],
    /// It is round.
    round: bool,
    /// Below one: seen through; the depth and the movement are of what is behind it.
    solid: f32,
    dark: f32,
}

const WALL: Piece = Piece { at: [0.0, 10.0, -60.0], sides: [[160.0, 0.0, 0.0], [0.0, 40.0, 0.0]], goes: [0.0; 3], paint: [0.0, 24.0], round: false, solid: 1.0, dark: 1.0 };
const ROAD: Piece = Piece { at: [0.0, -1.5, -40.0], sides: [[160.0, 0.0, 0.0], [0.0, 0.0, 60.0]], goes: [0.0; 3], paint: [300.0, 70.0], round: false, solid: 1.0, dark: 0.8 };

struct World {
    name: &'static str,
    pieces: Vec<Piece>,
    /// Where the eye goes in a frame, and how it turns.
    walks: V3,
    turns: f32,
    /// Letters that lie still in the picture itself.
    letters: bool,
}

struct Paint {
    size: [usize; 2],
    texels: Vec<[f32; 3]>,
}

impl Paint {
    fn get() -> Paint {
        if let Some(b) = std::env::var_os("LEVIAK_PC_FG_PHOTO").and_then(|f| std::fs::read(f).ok()) {
            let n = |at: usize| i32::from_le_bytes(b[at..at + 4].try_into().unwrap());
            let (start, w, h) = (n(10) as usize, n(18) as usize, n(22).unsigned_abs() as usize);
            return Paint { size: [w, h], texels: b[start..].chunks_exact(4).take(w * h).map(|c| [c[2], c[1], c[0]].map(|v| f32::from(v) / 255.0)).collect() };
        }
        // Tiles of tiles, in many colours.
        let mix = |x: usize, y: usize, s: u32| ((x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663) ^ s.wrapping_mul(83_492_791)).wrapping_mul(2_654_435_761) >> 24;
        let texel = |x: usize, y: usize| [0u32, 1, 2].map(|c| 0.15 + (mix(x / 64, y / 64, c) as f32 * 0.5 + mix(x / 16, y / 16, 7) as f32 * 0.25 + mix(x / 5, y / 5, 9) as f32 * 0.15) / 255.0);
        Paint { size: [1024, 1024], texels: (0..1024 * 1024).map(|i| texel(i % 1024, i / 1024)).collect() }
    }

    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let texel = |x: i64, y: i64| self.texels[y.rem_euclid(self.size[1] as i64) as usize * self.size[0] + x.rem_euclid(self.size[0] as i64) as usize];
        let (x, y) = (x.floor() as i64, y.floor() as i64);
        let (a, b, c, d) = (texel(x, y), texel(x + 1, y), texel(x, y + 1), texel(x + 1, y + 1));
        std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }
}

impl World {
    fn view(&self, time: f32) -> View {
        view_turned(add([0.0; 3], self.walks, time), self.turns * time, SIZE[0] as f32 / SIZE[1] as f32)
    }

    /// What is seen at a place of the picture (0 to 1) at a time: colour, depth, movement in pixels of the whole picture.
    fn seen(&self, paint: &Paint, view: &View, before: &View, uv: [f32; 2], time: f32) -> ([f32; 3], f32, [f32; 2]) {
        let [right, up, forward, eye] = view.axes();
        let ray = add(add(forward, right, (uv[0] * 2.0 - 1.0) * TAN * view.aspect), up, (1.0 - uv[1] * 2.0) * TAN);
        // (What is seen through is gone through from front to back.)
        let mut hits: Vec<(f32, [f32; 3], &Piece)> = Vec::new();
        for piece in &self.pieces {
            let middle = add(piece.at, piece.goes, time);
            let [a, b] = piece.sides;
            let normal = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            let far = dot(add(middle, eye, -1.0), normal) / dot(ray, normal);
            if !(far > 0.2 && far < 800.0) {
                continue;
            }
            let hit = add(eye, ray, far);
            let on = add(hit, middle, -1.0);
            let (x, y) = (dot(on, a) / dot(a, a), dot(on, b) / dot(b, b));
            if x.abs() > 1.0 || y.abs() > 1.0 || piece.round && x * x + y * y > 1.0 {
                continue;
            }
            let (wide, high) = (dot(a, a).sqrt(), dot(b, b).sqrt());
            let texels = piece.paint[1];
            let colour = paint.at(piece.paint[0] + x * wide * texels, 500.0 - y * high * texels).map(|c| c * piece.dark);
            hits.push((far, colour, piece));
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut colour, mut left, mut depth, mut moved) = ([0.0; 3], 1.0, 0.0, [0.0; 2]);
        for (far, c, piece) in hits {
            colour = add(colour, c, left * piece.solid);
            left *= 1.0 - piece.solid;
            if piece.solid == 1.0 {
                depth = (view.to_clip[3][2] / f64::from(far) - view.to_clip[2][2]) as f32;
                let [right, up, forward, was_eye] = before.axes();
                let was = add(add(add(eye, ray, far), piece.goes, -1.0), was_eye, -1.0);
                let far = dot(was, forward);
                let there = [dot(was, right) / far / (TAN * view.aspect) * 0.5 + 0.5, 0.5 - dot(was, up) / far / TAN * 0.5];
                moved = [(there[0] - uv[0]) * SIZE[0] as f32, (there[1] - uv[1]) * SIZE[1] as f32];
                break;
            }
        }
        if self.letters {
            let (x, y) = (uv[0] * SIZE[0] as f32, uv[1] * SIZE[1] as f32);
            if (100.0..400.0).contains(&x) && (500.0..540.0).contains(&y) && (x as u32 / 6 % 3 == 0 || (y as u32 / 8).is_multiple_of(4)) {
                colour = [0.95, 0.9, 0.3];
            }
        }
        (colour, depth, moved)
    }

    fn rows<T: Send + Clone + Default>(size: [u32; 2], of: impl Fn(u32, u32) -> T + Sync) -> Vec<T> {
        let mut all = vec![T::default(); (size[0] * size[1]) as usize];
        let next = std::sync::Mutex::new(all.chunks_mut(size[0] as usize).enumerate());
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| {
                    while let Some((y, row)) = { next.lock().unwrap().next() } {
                        row.iter_mut().enumerate().for_each(|(x, v)| *v = of(x as u32, y as u32));
                    }
                });
            }
        });
        all
    }

    /// Painted, or as it was painted before.
    fn picture(&self, paint: &Paint, time: f32) -> Vec<[u8; 4]> {
        self.kept(&format!("picture-{time}"), || self.painted(paint, time))
    }

    fn kept(&self, what: &str, make: impl FnOnce() -> Vec<[u8; 4]>) -> Vec<[u8; 4]> {
        let photo = std::env::var_os("LEVIAK_PC_FG_PHOTO").is_some();
        let file = std::env::var_os("LEVIAK_PC_FG_SAVE").map(|f| std::path::Path::new(&f).join(format!("{}-{what}-{photo}.raw", self.name)));
        if let Some(b) = file.as_ref().and_then(|f| std::fs::read(f).ok()) {
            return b.as_chunks::<4>().0.to_vec();
        }
        let made = make();
        if let Some(file) = file {
            std::fs::write(file, made.as_flattened()).unwrap();
        }
        made
    }

    fn painted(&self, paint: &Paint, time: f32) -> Vec<[u8; 4]> {
        let view = self.view(time);
        World::rows(SIZE, |x, y| {
            let mut sum = [0.0; 3];
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                sum = add(sum, self.seen(paint, &view, &view, [(x as f32 + dx) / SIZE[0] as f32, (y as f32 + dy) / SIZE[1] as f32], time).0, 0.25);
            }
            let [r, g, b] = sum.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8);
            [r, g, b, 255]
        })
    }

    /// Its depth, and behind that its movements.
    fn guides(&self, paint: &Paint, time: f32) -> [Vec<u8>; 2] {
        let words = self.kept(&format!("guides-{time}"), || {
            let all = self.guided(paint, time);
            all.iter().map(|g| g.0.to_le_bytes()).chain(all.iter().flat_map(|g| g.1).map(f32::to_le_bytes)).collect()
        });
        let (depth, moved) = words.as_flattened().split_at((DRAWN[0] * DRAWN[1] * 4) as usize);
        [depth.to_vec(), moved.to_vec()]
    }

    fn guided(&self, paint: &Paint, time: f32) -> Vec<(f32, [f32; 2])> {
        let (view, before) = (self.view(time), self.view(time - 1.0));
        World::rows(DRAWN, |x, y| {
            let (_, depth, moved) = self.seen(paint, &view, &before, [(x as f32 + 0.5) / DRAWN[0] as f32, (y as f32 + 0.5) / DRAWN[1] as f32], time);
            (depth, [0, 1].map(|i| moved[i] * DRAWN[i] as f32 / SIZE[i] as f32))
        })
    }
}

fn worlds() -> Vec<World> {
    let world = |name, pieces: &[Piece], walks, turns| World { name, pieces: [&[WALL, ROAD], pieces].concat(), walks, turns, letters: false };
    let car = Piece { at: [-2.0, -0.4, -7.0], sides: [[1.3, 0.0, 0.0], [0.0, 0.8, 0.0]], goes: [0.5, 0.0, 0.0], paint: [900.0, 260.0], round: true, solid: 1.0, dark: 1.2 };
    let post = Piece { at: [1.5, 0.0, -4.0], sides: [[0.12, 0.0, 0.0], [0.0, 2.0, 0.0]], goes: [0.0; 3], paint: [50.0, 300.0], round: false, solid: 1.0, dark: 0.5 };
    let shadow = Piece { at: [-2.0, -1.49, -7.0], sides: [[1.6, 0.0, 0.0], [0.0, 0.0, 1.0]], goes: [0.5, 0.0, 0.0], paint: [0.0, 1.0], round: true, solid: 0.6, dark: 0.0 };
    let smoke = Piece { at: [1.0, 0.5, -8.0], sides: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], goes: [-0.25, 0.1, 0.0], paint: [700.0, 90.0], round: true, solid: 0.5, dark: 1.3 };
    vec![
        world("sideways", &[post], [0.25, 0.0, 0.0], 0.0),
        world("turning", &[post], [0.0; 3], 0.045),
        world("driving", &[post, Piece { at: [-2.5, 0.0, -9.0], ..post }], [0.0, 0.0, -0.9], 0.004),
        world("a car crosses", &[car, post], [0.0; 3], -0.01),
        world("shadow and smoke", &[car, shadow, smoke], [0.05, 0.0, 0.0], 0.0),
        World { letters: true, ..world("letters stay", &[], [0.3, 0.0, 0.0], 0.0) },
    ]
}

/// How alike: decibels, and likeness of structure over windows of 8x8 of light.
fn alike(a: &[[u8; 4]], b: &[[u8; 4]]) -> [f64; 2] {
    let square: f64 = a.iter().zip(b).map(|(a, b)| (0..3).map(|i| (f64::from(a[i]) - f64::from(b[i])).powi(2)).sum::<f64>()).sum();
    let light = |p: &[u8; 4]| 0.25 * f64::from(p[0]) + 0.5 * f64::from(p[1]) + 0.25 * f64::from(p[2]);
    let (w, h, mut sum, mut n) = (SIZE[0] as usize, SIZE[1] as usize, 0.0, 0.0);
    for y in (0..h - 7).step_by(4) {
        for x in (0..w - 7).step_by(4) {
            let mut s = [0.0; 5];
            for i in 0..64 {
                let at = (y + i / 8) * w + x + i % 8;
                let (p, q) = (light(&a[at]), light(&b[at]));
                [p, q, p * p, q * q, p * q].iter().zip(&mut s).for_each(|(v, s)| *s += v / 64.0);
            }
            let (va, vb, c) = (s[2] - s[0] * s[0], s[3] - s[1] * s[1], s[4] - s[0] * s[1]);
            sum += (2.0 * s[0] * s[1] + 6.5) * (2.0 * c + 58.5) / ((s[0] * s[0] + s[1] * s[1] + 6.5) * (va + vb + 58.5));
            n += 1.0;
        }
    }
    [(65025.0 * 3.0 * a.len() as f64 / square.max(1.0)).log10() * 10.0, sum / n]
}

fn save(name: &str, picture: &[[u8; 4]]) {
    let Some(folder) = std::env::var_os("LEVIAK_PC_FG_SAVE") else { return };
    let mut b = vec![0u8; 54];
    b[..2].copy_from_slice(b"BM");
    let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for (at, v) in [(2, 54 + SIZE[0] * SIZE[1] * 4), (10, 54), (14, 40), (18, SIZE[0]), (22, (SIZE[1] as i32).wrapping_neg() as u32), (26, 1 | 32 << 16)] {
        put(at, v);
    }
    b.extend(picture.iter().flat_map(|p| [p[2], p[1], p[0], 255]));
    std::fs::write(std::path::Path::new(&folder).join(format!("{name}.bmp")), b).unwrap();
}

/// The textures of a frame, filled from here.
struct Stage {
    gpu: Gpu,
    buffer: ID3D12Resource,
    copies: Arc<Copies>,
    picture: ID3D12Resource,
    into: Vec<ID3D12Resource>,
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

impl Stage {
    fn new(size: [u32; 2], drawn: [u32; 2], format: DXGI_FORMAT, each: usize) -> Option<Stage> {
        let gpu = Gpu::get()?;
        let make = |size, format, flags| texture(&gpu.device, &plain(size, format, flags)).unwrap();
        Some(Stage {
            buffer: committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(size[0] * size[1]) * 8, D3D12_RESOURCE_FLAG_NONE),
            copies: Arc::new(Copies::for_tests(make(drawn, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE), make(drawn, DXGI_FORMAT_R32G32_FLOAT, D3D12_RESOURCE_FLAG_NONE))),
            picture: make(size, format, D3D12_RESOURCE_FLAG_NONE),
            into: (0..each).map(|_| make(size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)).collect(),
            gpu,
        })
    }

    fn fill(&self, to: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], bytes: &[u8]) {
        self.gpu.write_buffer(&self.buffer, 0, bytes);
        self.gpu.copy_rows(to, &self.buffer, format, size, bytes.len() as u32 / size[1], true);
        // (That copy leaves it where a copy writes.)
        // SAFETY: an open list, a texture that is there.
        self.gpu.run(|list| unsafe { fsrg::old(list, &[to], D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON) });
    }

    fn frame(&self, world: &World, paint: &Paint, time: f32) -> (Inputs, View) {
        let [depth, moved] = world.guides(paint, time);
        self.fill(&self.copies.depth, DXGI_FORMAT_R32_FLOAT, DRAWN, &depth);
        self.fill(&self.copies.vectors, DXGI_FORMAT_R32G32_FLOAT, DRAWN, &moved);
        self.fill(&self.picture, FORMAT, SIZE, world.picture(paint, time).as_flattened());
        let view = world.view(time);
        (self.inputs(DRAWN, view), view)
    }

    fn inputs(&self, drawn: [u32; 2], view: View) -> Inputs {
        Inputs { copies: self.copies.clone(), said: Said { render: drawn, vectors_size: drawn, ..SAID_LARGE }, view: Some(view), consumed: Default::default() }
    }

    fn made(&self, n: usize) -> Vec<[u8; 4]> {
        self.gpu.copy_rows(&self.into[n], &self.buffer, FORMAT, SIZE, SIZE[0] * 4, false);
        // SAFETY: as in `fill`.
        self.gpu.run(|list| unsafe { fsrg::old(list, &[&self.into[n]], D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON) });
        self.gpu.read_buffer(&self.buffer, 0, u64::from(SIZE[0] * SIZE[1] * 4)).chunks_exact(4).map(|c| c.try_into().unwrap()).collect()
    }
}

fn mixed(a: &[[u8; 4]], b: &[[u8; 4]], t: f32) -> Vec<[u8; 4]> {
    a.iter().zip(b).map(|(a, b)| std::array::from_fn(|i| (f32::from(a[i]) * (1.0 - t) + f32::from(b[i]) * t).round() as u8)).collect()
}

#[test]
fn what_it_makes_is_what_would_have_been_seen() {
    let paint = Paint::get();
    let Some(only) = Stage::new(SIZE, DRAWN, FORMAT, 0) else { return };
    if std::env::var_os("LEVIAK_FSR_PATH").is_some() {
        fsr::install(&only.gpu.device);
    }
    let mut worse = Vec::new();
    for each in [1usize, 3] {
        let stage = Stage::new(SIZE, DRAWN, FORMAT, each).unwrap();
        let one = std::env::var("LEVIAK_PC_FG_WORLD").unwrap_or_default();
        for world in worlds().into_iter().filter(|w| w.name.starts_with(&one)) {
            let maker = Maker::new(&stage.gpu.device, For { size: SIZE, format: FORMAT, render: [0; 2] }).unwrap();
            let amds = std::env::var_os("LEVIAK_FSR_PATH").filter(|_| each == 1).and_then(|_| {
                fsrg::Generation::new(&stage.gpu.device, For { size: SIZE, format: FORMAT, render: DRAWN }, fsrg::marks(&Said { render: DRAWN, vectors_size: DRAWN, ..SAID_LARGE }, FORMAT, false)).ok()
            });
            let (mut before, mut theirs) = (None, Vec::new());
            for time in [2.0, 3.0, 4.0] {
                let (inputs, view) = stage.frame(&world, &paint, time);
                if let Some(amds) = &amds {
                    let work = fsrg::Work { swap_chain: std::ptr::null_mut(), picture: &stage.picture, into: &stage.into, inputs: &inputs, view: &view, earlier: before.as_ref(), milliseconds: 25.0, reset: before.is_none(), bright: false };
                    // SAFETY: an open list; everything lives until it has run.
                    stage.gpu.run(|list| unsafe { amds.record(list, &work) }.unwrap());
                    theirs = stage.made(0);
                }
                let work = Work { picture: &stage.picture, into: &stage.into, inputs: &inputs, view: &view, earlier: before.as_ref() };
                // SAFETY: as above.
                stage.gpu.run(|list| unsafe { maker.record(&stage.gpu.device, list, &work) }.unwrap());
                before = Some(view);
            }
            let [first, last] = [3.0, 4.0].map(|time| world.picture(&paint, time));
            for n in 0..each {
                let t = (n + 1) as f32 / (each + 1) as f32;
                let truth = world.picture(&paint, 3.0 + t);
                let made = stage.made(n);
                let ours = alike(&made, &truth);
                let repeated = alike(if t < 0.5 { &first } else { &last }, &truth);
                let mix = alike(&mixed(&first, &last, t), &truth);
                let say = |[db, s]: [f64; 2]| format!("{db:5.2} dB {s:.4}");
                let fsrs = if theirs.is_empty() { String::new() } else { format!(" | FSR {}", say(alike(&theirs, &truth))) };
                println!("{:<17} {}x t={t:.2}: ours {} | repeated {} | mixed {}{fsrs}", world.name, each + 1, say(ours), say(repeated), say(mix));
                if each == 1 {
                    let name = world.name.replace(' ', "-");
                    save(&format!("{name}-made"), &made);
                    save(&format!("{name}-true"), &truth);
                    if !theirs.is_empty() {
                        save(&format!("{name}-fsr"), &theirs);
                    }
                }
                if ours[0] < repeated[0].max(mix[0]) + 3.0 || ours[1] < repeated[1].max(mix[1]) {
                    worse.push(format!("{} t={t}", world.name));
                }
            }
        }
        let said = stage.gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
    assert!(worse.is_empty() || std::env::var_os("LEVIAK_PC_FG_OFF").is_some(), "{worse:?}");
}

#[test]
fn another_scene_is_not_mixed_with_the_one_before() {
    let paint = Paint::get();
    let Some(stage) = Stage::new(SIZE, DRAWN, FORMAT, 1) else { return };
    let maker = Maker::new(&stage.gpu.device, For { size: SIZE, format: FORMAT, render: [0; 2] }).unwrap();
    let mut all = worlds();
    all[1].pieces[0].paint = [777.0, 60.0];
    all[1].pieces[1].paint = [99.0, 9.0];
    all[1].name = "another";
    let mut last = Vec::new();
    // (Nobody says that it is another: the camera stands where it was.)
    for (n, world) in all[..2].iter().enumerate() {
        let (inputs, view) = stage.frame(world, &paint, 0.0);
        let work = Work { picture: &stage.picture, into: &stage.into, inputs: &inputs, view: &view, earlier: (n > 0).then_some(&view) };
        // SAFETY: an open list; everything lives until it has run.
        stage.gpu.run(|list| unsafe { maker.record(&stage.gpu.device, list, &work) }.unwrap());
        last = world.picture(&paint, 0.0);
    }
    assert!(stage.made(0) == last, "{:?}", alike(&stage.made(0), &last));
}

#[test]
fn a_camera_that_jumps_leaves_nothing_between() {
    let view = |x, yaw| view_turned([x, 0.0, 0.0], yaw, 1.8);
    assert!(!is_cut(&view(1.0, 0.1), &view(0.0, 0.0)) && !is_cut(&view(10.0, 0.4), &view(0.0, 0.0)));
    assert!(is_cut(&view(60.0, 0.0), &view(0.0, 0.0)) && is_cut(&view(0.0, 1.2), &view(0.0, 0.0)) && is_cut(&view(0.0, 3.1), &view(0.0, 0.0)));
}

#[test]
fn parts_are_left_out_by_name() {
    assert_eq!(pieces(""), (63, vec![]));
    assert_eq!(pieces("flow, Sharp,what"), (63 & !1 & !16, vec!["what"]));
}

/// What a frame costs the card at sizes people play at: the part every frame has, and that of each picture.
#[test]
#[ignore = "a measurement: by name, alone"]
fn what_it_costs() {
    for (size, drawn, format) in [
        ([1920, 1080], [1280, 720], FORMAT),
        ([2560, 1440], [1707, 960], FORMAT),
        ([2560, 1440], [1707, 960], DXGI_FORMAT_R16G16B16A16_FLOAT),
        ([3440, 1440], [2293, 960], FORMAT),
        ([3840, 2160], [1920, 1080], FORMAT),
    ] {
        let mut took = Vec::new();
        for each in [1usize, 3] {
            let Some(stage) = Stage::new(size, drawn, format, each) else { return };
            // Noise that does not fit anywhere: the search has all there is to do; and a picture that fits: it has none.
            for noise in [false, true] {
                let maker = Maker::new(&stage.gpu.device, For { size, format, render: [0; 2] }).unwrap();
                let bytes = if format == FORMAT { 4 } else { 8 };
                let fill = |seed: u32| {
                    let texels = (0..size[0] * size[1] * bytes / 4).map(|i| if noise { (i / 7 ^ seed).wrapping_mul(2_654_435_761) & 0x3FFF_3FFF } else { 0x3030_3030 });
                    let rows: Vec<u8> = texels.flat_map(u32::to_le_bytes).collect();
                    let pitch = (size[0] * bytes).next_multiple_of(256) as usize;
                    let rows: Vec<u8> = rows.chunks((size[0] * bytes) as usize).flat_map(|r| r.iter().copied().chain(std::iter::repeat_n(0, pitch - r.len()))).collect();
                    let big = committed(&stage.gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
                    stage.gpu.write_buffer(&big, 0, &rows);
                    stage.gpu.copy_rows(&stage.picture, &big, format, size, pitch as u32, true);
                    // SAFETY: as in `fill`.
                    stage.gpu.run(|list| unsafe { fsrg::old(list, &[&stage.picture], D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON) });
                };
                let view = view_turned([0.0; 3], 0.0, 1.8);
                let inputs = stage.inputs(drawn, view);
                let times = Times::new(&stage.gpu);
                let mut all = Vec::new();
                for n in 0..40 {
                    if n % 10 == 0 {
                        fill(n);
                    }
                    let work = Work { picture: &stage.picture, into: &stage.into, inputs: &inputs, view: &view, earlier: (n > 0).then_some(&view) };
                    all.push(times.of(&stage.gpu, |list| {
                        // SAFETY: as above.
                        (0..4).for_each(|_| unsafe { maker.record(&stage.gpu.device, list, &work) }.unwrap());
                    }) / 4.0);
                }
                all.drain(..10);
                all.sort_by(f64::total_cmp);
                took.push(all[all.len() / 2]);
            }
        }
        let [quiet, noisy, quiet_3, noisy_3] = took[..] else { return };
        println!("{size:?} {format:?}: 2x {quiet:.2} to {noisy:.2} ms a frame, 4x {quiet_3:.2} to {noisy_3:.2}; each picture more {:.2}", (quiet_3 - quiet) / 2.0);
    }
}

struct Times {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
}

impl Times {
    fn new(gpu: &Gpu) -> Times {
        let mut heap = None;
        // SAFETY: a plain creation.
        unsafe { gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap) }.unwrap();
        Times { heap: heap.unwrap(), back: committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE) }
    }

    fn of(&self, gpu: &Gpu, f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> f64 {
        // SAFETY: an open list; all of it lives until it has run.
        gpu.run(|list| unsafe {
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            f(list);
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.back, 0);
        });
        let read = gpu.read_buffer(&self.back, 0, 16);
        let [a, b] = [0, 8].map(|at| u64::from_le_bytes(read[at..at + 8].try_into().unwrap()));
        // SAFETY: a plain question.
        (b - a) as f64 * 1000.0 / unsafe { gpu.queue.GetTimestampFrequency() }.unwrap() as f64
    }
}
