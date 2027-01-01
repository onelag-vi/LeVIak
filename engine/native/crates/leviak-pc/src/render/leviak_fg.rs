//! Leviak FG, LeVIak's own generator, the fourth of [`super::generate`]: one to three pictures between two of the engine's (2x to 4x) on any card.
//! No library: ten small programs of ours (`shaders/leviak_fg.hlsl`, which says what each does). The interface is not in what they read, the window lays it
//! over each picture as it does with AMD's.
//!
//! What moves goes by the engine's own movements. Where the picture before does not fit by those (shadows, reflections, smoke, glass) the movement is
//! looked for by blocks. Each place goes to where it is at a picture's time (as the camera of that moment sees it), the nearest wins; what nobody comes to is what is behind, which only one of
//! the two pictures shows, and is taken from that one alone.
//!
//! `LEVIAK_PC_FG_OFF=<names>` leaves parts out, for comparing them: `flow`, `occlusion`, `fill`, `still`, `sharp`, `cuts`, `curve`, `shade`.
use std::sync::{LazyLock, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlssg::For;
use super::generate::{self, Inputs, Lie, View};
use super::passes::{self, Is, Pass, Seen};

/// The most to a frame.
pub(super) const MOST: u32 = 3;
const WORDS: usize = 60;
/// The program says at how much of a mark (`numthreads`) it works.
const GROUP: u32 = 8;

/// The parts by the names `LEVIAK_PC_FG_OFF` knows, each a bit of the program's `pieces`.
const PIECES: [&str; 8] = ["flow", "occlusion", "fill", "still", "sharp", "cuts", "curve", "shade"];
/// The picture's numbers are light itself, and go above one.
const LINEAR: u32 = 256;

/// What is on, if `off` names what is not, and the names in it that mean nothing.
fn pieces(off: &str) -> (u32, Vec<&str>) {
    let (mut on, mut unknown) = ((1 << PIECES.len()) - 1, Vec::new());
    for name in off.split([',', ' ']).filter(|n| !n.is_empty()) {
        match PIECES.iter().position(|p| p.eq_ignore_ascii_case(name)) {
            Some(bit) => on &= !(1 << bit),
            None => unknown.push(name),
        }
    }
    (on, unknown)
}

static ON: LazyLock<u32> = LazyLock::new(|| {
    let off = std::env::var("LEVIAK_PC_FG_OFF").unwrap_or_default();
    let (on, unknown) = pieces(&off);
    if !off.is_empty() {
        tracing::info!("frame generation: Leviak FG without {off} (LEVIAK_PC_FG_OFF){}", if unknown.is_empty() { String::new() } else { format!("; not known: {unknown:?}") });
    }
    on
});

/// It needs no files, and takes any card there is.
pub(super) fn install() {
    generate::offered(generate::Generator::Leviak, Ok(MOST));
}

/// From one picture to the next the camera went somewhere else (a cut, another place, a loaded game): there is nothing between the two.
pub(super) fn is_cut(now: &View, before: &View) -> bool {
    /// Metres in one frame: 40 are 1200 a second at 30 frames.
    const FAR: f32 = 40.0;
    let ([_, _, forward, at], [_, _, was_forward, was_at]) = (now.axes(), before.axes());
    let turned: f32 = forward.iter().zip(was_forward).map(|(a, b)| a * b).sum();
    let went = at.iter().zip(was_at).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
    // (Turned by more than half of what it sees from side to side, little is in both.)
    let half = ((now.fov / 2.0).tan() * now.aspect).atan().min(1.2);
    let zoomed = (now.fov / before.fov).max(before.fov / now.fov);
    turned < half.cos() || went > FAR || zoomed > 1.6
}

struct Programs {
    light: Pass,
    shrink: Pass,
    prepare: Pass,
    coarse: Pass,
    fine: Pass,
    choose: Pass,
    clear: Pass,
    scatter: Pass,
    resolve: Pass,
    picture: Pass,
}

macro_rules! program {
    ($device:expr, $name:literal, $reads:literal, $writes:literal) => {{
        let code: &[u8] = include_bytes!(concat!("../../shaders/leviak_fg_", $name, ".dxil"));
        // (Tests may try others without building all of this again.)
        #[cfg(test)]
        let other = std::env::var("LEVIAK_PC_FG_SHADERS").ok().and_then(|dir| std::fs::read(format!("{dir}/leviak_fg_{}.dxil", $name)).ok());
        #[cfg(test)]
        let code = other.as_deref().unwrap_or(code);
        Pass::new($device, code, WORDS as u32, $reads, $writes).map_err(|e| format!("Leviak FG's {}: {e}", $name))?
    }};
}

impl Programs {
    fn new(device: &ID3D12Device) -> Result<Programs, String> {
        Ok(Programs {
            light: program!(device, "light", 1, 2),
            shrink: program!(device, "shrink", 1, 1),
            prepare: program!(device, "prepare", 2, 1),
            coarse: program!(device, "coarse", 3, 1),
            fine: program!(device, "fine", 5, 2),
            choose: program!(device, "choose", 5, 2),
            // (A table without anything to read is none.)
            clear: program!(device, "clear", 1, 1),
            scatter: program!(device, "scatter", 1, 1),
            resolve: program!(device, "resolve", 6, 2),
            picture: program!(device, "picture", 5, 1),
        })
    }
}

/// A texture of ours, and as what programs see it.
struct Ours(ID3D12Resource, DXGI_FORMAT);

impl Ours {
    fn seen(&self) -> Seen<'_> {
        (&self.0, self.1)
    }
}

/// What is kept from frame to frame, and what is written anew in each.
struct Textures {
    /// By turns this frame's and the last one's.
    light: [Ours; 2],
    small: [Ours; 2],
    near: [Ours; 2],
    flow: [Ours; 2],
    counts: Ours,
    field: Ours,
    coarse: Ours,
    chosen: Ours,
    from: Ours,
    resolved: Ours,
    bend: Ours,
    /// The engine's picture of the frame before.
    before: Ours,
}

impl Textures {
    fn new(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Result<Textures, String> {
        let grid = grid(size);
        let part = |n: u32| grid.map(|v| v.div_ceil(n));
        let make = |size, format| passes::texture(device, size, format).map(|t| Ours(t, format));
        let two = |size, format| Ok::<_, String>([make(size, format)?, make(size, format)?]);
        let four = DXGI_FORMAT_R16G16B16A16_FLOAT;
        Ok(Textures {
            light: two(grid, DXGI_FORMAT_R16_UNORM)?,
            small: two(part(4), DXGI_FORMAT_R16_UNORM)?,
            near: two(grid, DXGI_FORMAT_R16_FLOAT)?,
            flow: two(part(8), four)?,
            counts: make([4, 1], DXGI_FORMAT_R32_UINT)?,
            field: make(grid, four)?,
            coarse: make(part(8), four)?,
            chosen: make(grid, four)?,
            from: make(grid, DXGI_FORMAT_R32_UINT)?,
            resolved: make(grid, four)?,
            bend: make(grid, DXGI_FORMAT_R16G16_FLOAT)?,
            before: Ours(generate::texture(device, &generate::plain(size, format, D3D12_RESOURCE_FLAG_NONE))?, passes::plain(format)),
        })
    }
}

fn grid(size: [u32; 2]) -> [u32; 2] {
    size.map(|v| v.div_ceil(2))
}

struct Inner {
    programs: Programs,
    textures: Textures,
    /// Which of each two is this frame's.
    turn: usize,
    /// The last frame left what the next needs.
    left: bool,
}

/// Goes when the last list that used it has run: whoever records with it keeps it until then.
pub(super) struct Maker {
    size: [u32; 2],
    inner: Mutex<Inner>,
}

/// What a frame's pictures are made of, and where they go.
pub(super) struct Work<'a> {
    pub(super) picture: &'a ID3D12Resource,
    pub(super) into: &'a [ID3D12Resource],
    pub(super) inputs: &'a Inputs,
    pub(super) view: &'a View,
    /// None: nothing is before this frame.
    pub(super) earlier: Option<&'a View>,
}

impl Maker {
    pub(super) fn new(device: &ID3D12Device, of: For) -> Result<Maker, String> {
        let began = std::time::Instant::now();
        let inner = Inner { programs: Programs::new(device)?, textures: Textures::new(device, of.size, of.format)?, turn: 0, left: false };
        tracing::info!("frame generation: Leviak FG is made for {:?}, format {}, in {} ms", of.size, of.format.0, began.elapsed().as_millis());
        Ok(Maker { size: of.size, inner: Mutex::new(inner) })
    }

    /// Records a frame.
    ///
    /// # Safety
    /// `list` is open; the textures are at home, where they are left, and live, as does this, until the list has run.
    pub(super) unsafe fn record(&self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, work: &Work) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Inner { programs, textures: x, turn, left } = &mut *inner;
        let (now, then) = (*turn, 1 - *turn);
        // SAFETY: plain questions.
        let formats = [work.picture, &work.inputs.copies.depth, &work.inputs.copies.vectors].map(|t| passes::plain(unsafe { t.GetDesc() }.Format));
        let picture = (work.picture, formats[0]);
        let grid = grid(self.size);
        let groups = |size: [u32; 2]| size.map(|v| v.div_ceil(GROUP));
        let (over_grid, blocks) = (groups(grid), grid.map(|v| v.div_ceil(8)));
        let linear = if formats[0] == DXGI_FORMAT_R16G16B16A16_FLOAT { LINEAR } else { 0 };
        let earlier = work.earlier.filter(|_| *left);
        let words = |t: f32| words(work, earlier.unwrap_or(work.view), self.size, t, *ON | linear);
        let frame = words(0.0);
        let to = |textures: &[&Ours], from, to| textures.iter().for_each(|t| passes::turn(list, &t.0, from, to));
        let reads = [work.picture, &work.inputs.copies.depth, &work.inputs.copies.vectors];
        reads.iter().for_each(|t| passes::turn(list, t, Is::Home, Is::Read));

        // This frame's light, small light and field.
        to(&[&x.light[now], &x.counts, &x.field], Is::Home, Is::Written);
        programs.light.run(device, list, &frame, &[Some(picture)], &[x.light[now].seen(), x.counts.seen()], over_grid);
        programs.prepare.run(device, list, &frame, &[Some((reads[1], formats[1])), Some((reads[2], formats[2]))], &[x.field.seen()], over_grid);
        to(&[&x.light[now], &x.field], Is::Written, Is::Read);
        to(&[&x.small[now]], Is::Home, Is::Written);
        programs.shrink.run(device, list, &frame, &[Some(x.light[now].seen())], &[x.small[now].seen()], groups(grid.map(|v| v.div_ceil(4))));
        to(&[&x.small[now]], Is::Written, Is::Read);

        // Where it goes by the engine's word, and where by its looks. (With nothing before it only the distances are of use.)
        let last = [&x.light[then], &x.small[then], &x.near[then], &x.flow[then]];
        to(&last, Is::Home, Is::Read);
        to(&[&x.coarse, &x.flow[now]], Is::Home, Is::Written);
        if earlier.is_some() {
            programs.coarse.run(device, list, &frame, &[&x.field, &x.small[now], &x.small[then]].map(|t| Some(t.seen())), &[x.coarse.seen()], groups(blocks));
        }
        to(&[&x.coarse], Is::Written, Is::Read);
        // (The counts were nought by `light`; the same use goes on, the one behind the other.)
        passes::turn(list, &x.counts.0, Is::Written, Is::Written);
        if earlier.is_some() {
            let reads = [&x.field, &x.coarse, &x.flow[then], &x.light[now], &x.light[then]].map(|t| Some(t.seen()));
            programs.fine.run(device, list, &frame, &reads, &[x.flow[now].seen(), x.counts.seen()], groups(blocks));
        }
        to(&[&x.flow[now], &x.counts], Is::Written, Is::Read);
        to(&[&x.chosen, &x.near[now]], Is::Home, Is::Written);
        let of = [&x.field, &x.flow[now], &x.light[now], &x.light[then], &x.near[then]].map(|t| Some(t.seen()));
        programs.choose.run(device, list, &frame, &of, &[x.chosen.seen(), x.near[now].seen()], over_grid);
        to(&[&x.chosen, &x.near[now]], Is::Written, Is::Read);

        if earlier.is_some() {
            passes::turn(list, &x.before.0, Is::Home, Is::Read);
            for (n, into) in work.into.iter().enumerate() {
                let words = words((n + 1) as f32 / (work.into.len() + 1) as f32);
                to(&[&x.from], Is::Home, Is::Written);
                programs.clear.run(device, list, &words, &[None], &[x.from.seen()], over_grid);
                passes::turn(list, &x.from.0, Is::Written, Is::Written);
                programs.scatter.run(device, list, &words, &[Some(x.chosen.seen())], &[x.from.seen()], over_grid);
                to(&[&x.from], Is::Written, Is::Read);
                to(&[&x.resolved, &x.bend], Is::Home, Is::Written);
                let reads = [&x.from, &x.chosen, &x.near[now], &x.near[then], &x.light[now], &x.light[then]].map(|t| Some(t.seen()));
                programs.resolve.run(device, list, &words, &reads, &[x.resolved.seen(), x.bend.seen()], over_grid);
                to(&[&x.resolved, &x.bend], Is::Written, Is::Read);
                passes::turn(list, into, Is::Home, Is::Written);
                let reads = [picture, x.before.seen(), x.resolved.seen(), x.counts.seen(), x.bend.seen()].map(Some);
                programs.picture.run(device, list, &words, &reads, &[(into, formats[0])], groups(self.size));
                passes::turn(list, into, Is::Written, Is::Home);
                to(&[&x.from, &x.resolved, &x.bend], Is::Read, Is::Home);
            }
            passes::turn(list, &x.before.0, Is::Read, Is::Home);
        }
        to(&last, Is::Read, Is::Home);
        to(&[&x.light[now], &x.small[now], &x.near[now], &x.flow[now], &x.counts, &x.field, &x.coarse, &x.chosen], Is::Read, Is::Home);
        reads.iter().for_each(|t| passes::turn(list, t, Is::Read, Is::Home));
        // SAFETY: an open list; both are at home, where copies read, and live until the list has run.
        unsafe {
            generate::turn(list, &[&x.before.0], Lie::Home, Lie::CopiedInto);
            list.CopyResource(&x.before.0, work.picture);
            generate::turn(list, &[&x.before.0], Lie::CopiedInto, Lie::Home);
        }
        (*turn, *left) = (then, true);
        Ok(())
    }
}

/// What the programs are told (`Frame` in the source).
fn words(work: &Work, earlier: &View, size: [u32; 2], t: f32, pieces: u32) -> [u32; WORDS] {
    let said = &work.inputs.said;
    let mut words = [0; WORDS];
    let way = generate::single(&work.view.to(earlier));
    words.iter_mut().zip(way.iter().flatten()).for_each(|(w, v)| *w = v.to_bits());
    words[16..18].copy_from_slice(&said.render);
    words[18..20].copy_from_slice(&said.vectors_size);
    words[20..22].copy_from_slice(&said.vectors_scale.map(|v| if v == 0.0 { 1f32 } else { v }.to_bits()));
    words[22..24].copy_from_slice(&size);
    words[24..26].copy_from_slice(&grid(size));
    // (Depth is `b / distance - a`.)
    words[26..28].copy_from_slice(&[work.view.to_clip[2][2], work.view.to_clip[3][2]].map(|v| (v as f32).to_bits()));
    words[28] = t.to_bits();
    words[29] = pieces;
    let back = generate::single(&earlier.to(work.view));
    // (A matrix begins at a row of four.)
    words[32..48].iter_mut().zip(back.iter().flatten()).for_each(|(w, v)| *w = v.to_bits());
    let then = generate::single(&work.view.to(&between(earlier, work.view, f64::from(t))));
    // (What makes x, y and w there: a column each.)
    for (words, column) in words[48..].chunks_exact_mut(4).zip([0, 1, 3]) {
        words.iter_mut().zip(then).for_each(|(w, row)| *w = row[column].to_bits());
    }
    words
}

/// The camera at a part `t` of the way: it turns evenly about one axis, and goes straight on.
fn between(before: &View, now: &View, t: f64) -> View {
    let (a, b) = (&before.to_world, &now.to_world);
    let three = |f: &dyn Fn(usize, usize) -> f64| -> [[f64; 3]; 3] { std::array::from_fn(|i| std::array::from_fn(|j| f(i, j))) };
    let times = |a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]| three(&|i, j| (0..3).map(|k| a[i][k] * b[k][j]).sum());
    // What turns the one's axes into the other's, and the part of it.
    let turn = three(&|i, j| (0..3).map(|k| a[k][i] * b[k][j]).sum());
    let whole = ((turn[0][0] + turn[1][1] + turn[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0).acos();
    let axes = if whole > 1e-5 && whole < 3.0 {
        let about = three(&|i, j| (turn[i][j] - turn[j][i]) / (2.0 * whole.sin()));
        let twice = times(&about, &about);
        let (s, c) = (whole * t).sin_cos();
        let part = three(&|i, j| f64::from(u8::from(i == j)) + s * about[i][j] + (1.0 - c) * twice[i][j]);
        times(&three(&|i, j| a[i][j]), &part)
    } else {
        three(&|i, j| b[i][j])
    };
    let mut view = *now;
    let at: [f64; 3] = std::array::from_fn(|j| a[3][j] + (b[3][j] - a[3][j]) * t);
    for i in 0..3 {
        for j in 0..3 {
            (view.to_world[i][j], view.from_world[j][i]) = (axes[i][j], axes[i][j]);
        }
        view.to_world[3][i] = at[i];
        view.from_world[3][i] = -(0..3).map(|j| at[j] * axes[i][j]).sum::<f64>();
    }
    // (It may come to see wider or narrower.)
    for i in 0..2 {
        view.to_clip[i][i] = before.to_clip[i][i] + (now.to_clip[i][i] - before.to_clip[i][i]) * t;
    }
    view
}

#[cfg(test)]
#[path = "leviak_fg_tests.rs"]
mod tests;
