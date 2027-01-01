//! The performance panel of F9, as LeVIak draws it.
use super::scene::{Align, Corner, Item, Paint, Part, Rgb, Scene, Weight, area};
use super::theme::neon;

/// Bars of the graph.
pub(super) const GRAPH: usize = 128;

/// A label in the overlay's language (`locales/`), English without one.
fn tr(key: &str, en: &'static str) -> &'static str {
    leviak_core::i18n::lookup(key).unwrap_or(en)
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

/// The card memory's figure (used, and the target) and whether it is over
/// the budget.
fn vram_text(used: u64, target: Option<u64>, budget: u64) -> (String, bool) {
    let over = used > budget;
    let used = gb(used);
    let text = match target.map(gb) {
        Some(target) => format!("{used:.1} GB  /  {} {target:.1}", tr("perf.target", "target")),
        None => format!("{used:.1} GB"),
    };
    (text, over)
}

/// A size as the pools give it: GB with a decimal from 1 GB on, else MB.
fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
}

/// The card's memory: used, the target, the budget, and it by parts.
pub(super) struct Vram {
    pub(super) used: u64,
    pub(super) target: Option<u64>,
    pub(super) budget: u64,
    pub(super) parts: Vec<(&'static str, u64, Rgb)>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Without {
    pub(super) sizes: bool,
    pub(super) graph: bool,
    pub(super) gpu: bool,
    pub(super) cpu: bool,
    pub(super) memory: bool,
}

/// Everything one drawing of the panel shows.
#[derive(Default)]
pub(super) struct Readout {
    pub(super) full: bool,
    /// What the player leaves out of it: the small one's frame time and 1% low, the graph, all of the memory. And the ground's colours, if not its own.
    pub(super) detail: bool,
    pub(super) graph: bool,
    pub(super) memory: bool,
    pub(super) ground: Option<[Rgb; 2]>,
    /// The title's rate and frame time over the last second.
    pub(super) rate: Option<(f32, f32)>,
    /// The presented rate while frame generation runs.
    pub(super) shown: Option<f64>,
    /// V3.1 C: the multiplier in use and by what (`4x Leviak`), Leviak only.
    pub(super) generating: Option<String>,
    /// Render width and height, then output width and height.
    pub(super) sizes: Option<[u32; 4]>,
    /// The graph's bars: height (0 to 1) and whether it is a hitch.
    pub(super) bars: Vec<(f32, bool)>,
    /// The graph's top, milliseconds.
    pub(super) top_ms: f32,
    /// 1% low, 0.1% low and longest frame, milliseconds.
    pub(super) lows: Option<[f32; 3]>,
    /// Card busy percent and megabytes copied a frame.
    pub(super) gpu: Option<(f32, f32)>,
    /// This process, the whole PC, and the busiest thread.
    pub(super) cpu: Option<(f32, f32, Option<f32>)>,
    pub(super) ram: u64,
    pub(super) vram: Option<Vram>,
    /// Shared memory used and its budget, once it is used.
    pub(super) shared: Option<(u64, u64)>,
    /// Label, value and colour (pipelines).
    pub(super) extra: Vec<(&'static str, String, Rgb)>,
}

/// How much of the brand's light the panel keeps.
const BRAND_LIGHT: f32 = 0.6;
const WIDTH: f32 = 420.0;
const PAD: f32 = 18.0;
const INNER: f32 = WIDTH - 2.0 * PAD;

/// Cut off the panel's upper right and lower left corner.
pub(super) const CUT: f32 = 0.0;

/// Where a part of the panel begins: a hairline.
fn card(scene: &mut Scene, y: f32) {
    scene.rect(area(PAD + 4.0, y, INNER - 8.0, 1.0), 0.0, Paint::Solid(neon::LINE));
}

fn meter(scene: &mut Scene, y: f32, label: &str, value: String, share: f32, from: Rgb, to: Rgb) {
    scene.text(PAD + 4.0, y, label, 15.0, Weight::Semibold, neon::HUD_LABEL, Align::Left);
    scene.text(WIDTH - PAD - 4.0, y, value, 15.0, Weight::Semibold, neon::IVORY, Align::Right);
    scene.rect(area(PAD + 4.0, y + 12.0, INNER - 8.0, 4.0), 0.0, Paint::Solid(neon::LINE));
    let w = (INNER - 8.0) * share.clamp(0.0, 1.0);
    if w >= 1.0 {
        scene.rect(area(PAD + 4.0, y + 12.0, w, 4.0), 0.0, Paint::Horizontal(from, to));
    }
}

fn graph(s: &mut Scene, r: &Readout, y: f32) {
    card(s, y);
    let step = INNER / GRAPH as f32;
    let base = y + 72.0;
    // Where a frame at 30 fps reaches.
    let line = base - 62.0 * (1000.0 / 30.0 / r.top_ms.max(1.0)).min(1.0);
    s.rect(area(PAD, line, INNER, 1.0), 0.0, Paint::Solid(neon::LINE));
    s.text(WIDTH - PAD, line + 8.0, "33 ms", 11.0, Weight::Regular, neon::HUD_NOTE, Align::Right);
    let start = WIDTH - PAD - step * r.bars.len() as f32;
    for (i, &(tall, hitch)) in r.bars.iter().enumerate() {
        let h = (tall * 62.0).max(1.0);
        let paint = if hitch { Paint::Solid(neon::PINK) } else { Paint::Solid(neon::HUD_METAL) };
        s.rect(area(start + i as f32 * step, base - h, (step * 0.7).max(1.0), h), 0.0, paint);
    }
}

/// The panel of `r`.
pub(super) fn draw(r: &Readout) -> Scene {
    let mut s = Scene::new(WIDTH, 100.0);
    // The wordmark.
    // The brand stands still in the corner: half lit.
    s.items.push(Item::Logo { area: area(PAD - 4.0, 6.0, 34.0, 34.0), alpha: BRAND_LIGHT });
    s.items.push(Item::Wordmark { x: PAD + 38.0, y: 23.0, height: 16.0, alpha: BRAND_LIGHT });
    let mut y = 44.0;
    // The frame rate, large.
        match r.rate {
        Some((rate, ms)) => {
            s.flow(PAD + 4.0, y + 38.0, Align::Left, 8.0, vec![
                Part::Text { text: format!("{rate:.0}"), size: 64.0, weight: Weight::Display, colour: neon::IVORY, spacing: 0.0 },
                Part::Text { text: "FPS".into(), size: 18.0, weight: Weight::Bold, colour: neon::HUD_LABEL, spacing: 2.0 },
            ]);
            if r.full || r.detail {
                s.text(WIDTH - PAD - 4.0, y + 24.0, format!("{ms:.1} ms"), 22.0, Weight::Semibold, neon::CYAN, Align::Right);
            }
        }
        None => s.text(PAD + 4.0, y + 38.0, "-  FPS", 40.0, Weight::Display, neon::HUD_LABEL, Align::Left),
    }
    if let Some(shown) = r.shown {
        s.flow(WIDTH - PAD - 4.0, y + 55.0, Align::Right, 0.0, vec![Part::Chip {
            text: match &r.generating {
                Some(how) => format!("{} {how} {shown:.0} FPS", tr("perf.generated", "with frame gen")),
                None => format!("{} {shown:.0} FPS", tr("perf.generated", "with frame gen")),
            },
            size: 13.0,
            colour: neon::TEXT,
        }]);
    }
    if let Some([rw, rh, ow, oh]) = r.sizes {
        s.text(PAD + 4.0, y + 77.0, format!("{}  {rw}x{rh}  >  {ow}x{oh}", tr("perf.render", "RENDER")), 14.0, Weight::Semibold, neon::HUD_LABEL, Align::Left);
    }
    y += 100.0;
    let low_rows = |s: &mut Scene, y: f32, labels: &[(&str, Option<f32>)]| {
        let w = (WIDTH - 20.0 - 6.0 * (labels.len() as f32 - 1.0)) / labels.len() as f32;
        card(s, y);
        for (i, &(label, ms)) in labels.iter().enumerate() {
            let x = 10.0 + i as f32 * (w + 6.0);
            if i > 0 {
                s.rect(area(x - 3.0, y + 12.0, 1.0, 34.0), 0.0, Paint::Solid(neon::LINE));
            }
            s.text(x + w / 2.0, y + 17.0, label, 13.0, Weight::Semibold, neon::HUD_LABEL, Align::Center);
            let value = ms.map_or_else(|| "-".to_owned(), |ms| format!("{:.0} fps  {ms:.0} ms", 1000.0 / ms.max(0.001)));
            s.text(x + w / 2.0, y + 39.0, value, if labels.len() > 1 { 15.0 } else { 18.0 }, Weight::Bold, neon::IVORY, Align::Center);
        }
    };
    let one = (tr("perf.low1", "1% low"), r.lows.map(|l| l[0]));
    if !r.full {
        if r.detail {
            low_rows(&mut s, y, &[one]);
            y += 56.0;
        }
        return framed(s, y, r.ground);
    }
    // The frames' times, a bar each; a hitch in red.
    if r.graph {
        graph(&mut s, r, y);
        y += 86.0;
    }
    low_rows(&mut s, y, &[
        one,
        (tr("perf.low01", "0.1% low"), r.lows.map(|l| l[1])),
        (tr("perf.longest", "longest"), r.lows.map(|l| l[2])),
    ]);
    y += 62.0;
    // Processors.
    let mut meters: Vec<(&str, String, f32, bool)> = Vec::new();
    if let Some((busy, copied)) = r.gpu {
        meters.push(("GPU", if copied > 0.0 { format!("{busy:.0}%   {copied:.0} {}", tr("perf.per_frame", "MB/frame")) } else { format!("{busy:.0}%") }, busy / 100.0, false));
    }
    if let Some((own, pc, busiest)) = r.cpu {
        meters.push(("CPU", format!("{own:.0}%   PC {pc:.0}%"), pc / 100.0, pc >= 90.0));
        if let Some(b) = busiest {
            meters.push((tr("perf.busiest", "busiest thread"), format!("{b:.0}%"), b / 100.0, b >= 90.0));
        }
    }
    if !meters.is_empty() {
        card(&mut s, y);
        let mut at = y + 17.0;
        for (label, value, share, hot) in meters {
            let (from, to) = if hot || share >= 0.9 { (neon::HUD_STEEL, neon::HUD_FULL) } else { (neon::HUD_STEEL, neon::HUD_METAL) };
            meter(&mut s, at, label, value, share, from, to);
            at += 32.0;
        }
        y += 16.0 + 32.0 * ((r.gpu.is_some() as u8 + r.cpu.map_or(0, |c| 1 + c.2.is_some() as u8)) as f32);
    }
    // Memory: the card's by pools, the process's, and what is shared.
    if let Some(v) = &r.vram {
        let lines = v.parts.len().div_ceil(2) as f32;
        let h = 76.0 + 19.0 * lines;
        card(&mut s, y);
        let (text, over) = vram_text(v.used, v.target, v.budget);
        s.text(PAD + 4.0, y + 17.0, "VRAM", 15.0, Weight::Bold, neon::HUD_LABEL, Align::Left);
        s.text(WIDTH - PAD - 4.0, y + 17.0, text, 15.0, Weight::Semibold, if over { neon::RED } else { neon::IVORY }, Align::Right);
        let scale = v.budget.max(v.used).max(1) as f32;
        let bar = area(PAD + 4.0, y + 31.0, INNER - 8.0, 9.0);
        s.rect(bar, 0.0, Paint::Solid(neon::LINE));
        let mut x = bar.x;
        for &(_, bytes, c) in &v.parts {
            let w = (bytes as f32 / scale * bar.w).min(bar.x + bar.w - x);
            if w > 0.3 {
                s.rect(area(x, bar.y, w, bar.h), 0.0, Paint::Solid(c));
                x += w;
            }
        }
        let mark = bar.x + (v.budget as f32 / scale).min(1.0) * bar.w - 1.0;
        s.rect(area(mark, bar.y - 3.0, 2.0, bar.h + 6.0), 0.0, Paint::Solid(neon::HUD_STILL));
        s.text(PAD + 4.0, y + 54.0, format!("{} {:.1} GB", tr("perf.budget", "DXGI budget"), gb(v.budget)), 13.0, Weight::Regular, neon::HUD_NOTE, Align::Left);
        s.text(WIDTH - PAD - 4.0, y + 54.0, format!("RAM {:.1} GB", gb(r.ram)), 13.0, Weight::Semibold, neon::TEXT, Align::Right);
        for (i, &(name, bytes, c)) in v.parts.iter().enumerate() {
            let x = PAD + 4.0 + (i % 2) as f32 * (INNER / 2.0);
            let row = y + 74.0 + 19.0 * (i / 2) as f32;
            s.rhombus([x + 4.0, row], 4.5, c);
            s.text_max(x + 13.0, row, name, 13.0, Weight::Regular, neon::HUD_LABEL, 112.0);
            s.text(x + INNER / 2.0 - 14.0, row, size(bytes), 13.0, Weight::Semibold, neon::HUD_STILL, Align::Right);
        }
        y += h + 6.0;
    }
    // The rest, one line each.
    let mut rows = r.extra.clone();
    if let Some((used, budget)) = r.shared {
        let c = if used > budget { neon::RED } else { neon::IVORY };
        rows.insert(0, (tr("perf.shared", "shared"), format!("{:.1} / {:.1} GB", gb(used), gb(budget)), c));
    }
    if r.vram.is_none() && r.memory {
        rows.insert(0, ("RAM", format!("{:.1} GB", gb(r.ram)), neon::IVORY));
    }
    if !rows.is_empty() {
        let h = 12.0 + 22.0 * rows.len() as f32;
        card(&mut s, y);
        for (i, (label, value, c)) in rows.into_iter().enumerate() {
            let row = y + 17.0 + 22.0 * i as f32;
            s.text(PAD + 4.0, row, label, 14.0, Weight::Regular, neon::HUD_LABEL, Align::Left);
            s.text(WIDTH - PAD - 4.0, row, value, 14.0, Weight::Semibold, c, Align::Right);
        }
        y += h;
    }
    framed(s, y, r.ground)
}

/// The scene `body` ending at `bottom`, with its ground, a line around it, and the accent only where the panel begins: it stays for hours.
fn framed(body: Scene, bottom: f32, ground: Option<[Rgb; 2]>) -> Scene {
    let mut s = Scene::new(WIDTH, (bottom + 10.0).ceil());
    let all = area(0.0, 0.0, s.width, s.height);
    let [top, low] = ground.unwrap_or([neon::GROUND; 2]);
    s.rect(all, 0.0, if ground.is_some() { Paint::Vertical(top, low) } else { Paint::Solid(neon::GROUND) });
    s.items.push(Item::Border { area: all, radius: Corner::Round(0.0), width: 1.0, paint: Paint::Solid(neon::LINE), alpha: 1.0 });
    s.rect(area(0.0, 12.0, 3.0, 22.0), 1.5, Paint::Solid(neon::ACCENT));
    s.items.extend(body.items);
    s
}
