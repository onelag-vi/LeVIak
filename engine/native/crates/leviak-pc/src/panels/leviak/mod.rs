//! The looks of the F10 menu ([`view`], worked by `super::f1::leviak_menu`) and the F9 panel ([`hud`]): the launcher's, in its themes.
//!
//! The drawing code is that of VIctory Bogdy 3.2 (GPL-3), changed in its colours, type, icons and edges.
#![allow(dead_code, clippy::all, reason = "the drawing code of LeVIak 3.2")]
mod art;
pub(crate) mod card;
pub(in crate::panels) mod font;
mod perf;
pub(crate) mod scene;
pub(crate) mod splash;
pub(crate) mod theme;
pub(crate) mod unlock;
pub(in crate::panels) mod vector;
pub(crate) mod view;

use std::sync::Arc;

use super::{Pane, figures::Figures, overlay::{self, Asked, End, Part}};
use crate::render;
use scene::Scene;
use theme::neon;

/// The engine's release.
pub(crate) const VERSION: &str = "0.3.1";

/// Pixels of a drawn scene.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

pub(crate) fn raster(scene: &Scene, scale: f32) -> Picture {
    scene::raster(scene, scale)
}

/// An achievement's icon on its ground, `side` pixels square, as BGRA.
pub(crate) fn badge(glyph: &'static str, side: u32) -> Vec<u8> {
    let s = side as f32;
    let mut scene = Scene::new(s, s);
    scene.rect(scene::area(0.0, 0.0, s, s), 0.0, scene::Paint::Solid(neon::CONTROL));
    scene.icon(s / 2.0, s / 2.0, s * 0.54, glyph, neon::LINK);
    raster(&scene, 1.0).pixels.iter().flat_map(|&[r, g, b]| [b, g, r, 0xFF]).collect()
}

/// How much of the picture the F9 panel covers.
const HUD_COVERS: f32 = 0.90;
/// How high the graph can be at the least (milliseconds).
const GRAPH_LEAST_MS: f32 = 40.0;

/// The F9 panel: small (rate, frame time, 1% low) or `all` of it, at `place` (across, down), with what the page "Performance panel" asks of it.
pub(super) fn hud(numbers: &Figures, all: bool, picture: [u32; 2], percent: f32, place: [End; 2], asked: &Asked) -> Arc<Pane> {
    let scene = perf::draw(&readout(numbers, all, picture, asked));
    let [width, height] = picture.map(|n| n as f32);
    let scale = (height / 1440.0 * percent).max(0.56).min(0.94 * width / scene.width).min(0.94 * height / scene.height);
    let drawn = raster(&scene, scale);
    let margin = (14.0 * scale).round() as u32;
    let at = [place[0].begins(picture[0].saturating_sub(drawn.width), margin), place[1].begins(picture[1].saturating_sub(drawn.height), margin)];
    // (Where the player says how much one sees through it, that is the ground alone: words stay whole.)
    let texels = match asked.covers {
        None => card::laid(&drawn, perf::CUT * scale, HUD_COVERS),
        Some(ground) => card::laid_by(&drawn, perf::CUT * scale, |colour| scene::of_glass(ground, colour)),
    };
    Arc::new(Pane { at, size: [drawn.width, drawn.height], texels, glass: None, part_of: None })
}

fn tr(key: &str, en: &'static str) -> &'static str {
    leviak_core::i18n::lookup(key).unwrap_or(en)
}

fn readout(n: &Figures, all: bool, picture: [u32; 2], asked: &Asked) -> perf::Readout {
    let made = render::figures::made(picture);
    let last = &n.last[n.last.len().saturating_sub(perf::GRAPH)..];
    let top_ms = last.iter().copied().fold(GRAPH_LEAST_MS, f32::max).min(200.0);
    let usual = n.frame.unwrap_or(0.0);
    let kept = render::figures::kept();
    let [local, shared] = render::figures::memory().map_or([None, None], |m| m.map(Some));
    let vram = local.map(|[used, budget]| {
        let mut parts = vec![
            (tr("pool.streamed", "streamed"), kept.files, neon::POOL_STREAMED),
            (tr("pool.textures", "textures"), kept.drawn, neon::POOL_TEXTURES),
            (tr("pool.geometry", "geometry"), kept.buffers, neon::POOL_GEOMETRY),
            (tr("perf.free", "heaps' free space"), kept.free, neon::POOL_FREE),
        ];
        let named: u64 = parts.iter().map(|p| p.1).sum();
        parts.push((tr("perf.unnamed", "other"), used.saturating_sub(named), neon::POOL_OTHER));
        parts.retain(|p| p.1 >= 64 << 20);
        parts.sort_by_key(|p| std::cmp::Reverse(p.1));
        perf::Vram { used, target: None, budget, parts }
    });
    let mut extra = Vec::new();
    if n.waiting > 0 {
        extra.push((tr("perf.pipelines", "pipelines"), n.waiting.to_string(), neon::AMBER));
    }
    if all && asked.has(Part::Warm) && let Some((heat, hot)) = overlay::warm() {
        extra.push((tr("perf.gpu_temp", "GPU temp"), heat, if hot { neon::RED } else { neon::IVORY }));
    }
    perf::Readout {
        full: all,
        detail: asked.detail,
        graph: asked.has(Part::Graphs),
        memory: asked.has(Part::Memory),
        ground: asked.ground,
        rate: n.frame.map(|ms| (1000.0 / ms.max(0.001), ms)),
        shown: n.shown.map(f64::from),
        generating: None,
        sizes: asked.has(Part::Picture).then(|| match made.upscaler {
            Some((_, [w, h])) => [w, h, made.output[0], made.output[1]],
            None => [made.output[0], made.output[1], picture[0], picture[1]],
        }),
        bars: last.iter().map(|&ms| ((ms / top_ms).clamp(0.0, 1.0), usual > 0.0 && ms > 2.0 * usual)).collect(),
        top_ms,
        lows: n.slow,
        gpu: n.card.filter(|_| asked.has(Part::Gpu)).map(|busy| (busy, 0.0)),
        cpu: n.processor.filter(|_| asked.has(Part::Cpu)).map(|[own, pc]| (own, pc, None)),
        ram: n.resident.or(n.memory.map(|m| m[0])).unwrap_or(0),
        vram: vram.filter(|_| asked.has(Part::Memory)),
        shared: shared.filter(|s| s[0] > 0 && asked.has(Part::Memory)).map(|s| (s[0], s[1])),
        extra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sizes of the panel; as PNG files in `LEVIAK_UI_SNAPSHOT` if that says a folder.
    #[test]
    fn the_panel_is_painted_in_both_sizes() {
        let numbers = Figures {
            frame: Some(27.0),
            slow: Some([38.0, 46.0, 61.0]),
            last: (0..200).map(|i| if i % 37 == 36 { 61.0 } else { 26.0 + (i % 5) as f32 }).collect(),
            card: Some(97.0),
            processor: Some([61.0, 88.0]),
            memory: Some([9 << 30, 20 << 30]),
            waiting: 3,
            ..Figures::default()
        };
        leviak_core::i18n::initialize(Some("es"));
        for all in [false, true] {
            let usual = overlay::Look::default().asked(all);
            let mut r = readout(&numbers, all, [2560, 1440], &usual);
            r.vram = Some(perf::Vram { used: 10 << 30, target: None, budget: 15 << 30, parts: vec![(tr("pool.streamed", "streamed"), 5 << 30, neon::GOLD), (tr("pool.textures", "textures"), 3 << 30, neon::ACCENT)] });
            let scene = perf::draw(&r);
            assert!(scene.texts().contains("37") && scene.texts().contains(crate::branding::PRODUCT_NAME));
            if let Ok(dir) = std::env::var("LEVIAK_UI_SNAPSHOT") {
                std::fs::write(std::path::Path::new(&dir).join(format!("f9-{}.png", if all { "completo" } else { "simple" })), scene::snapshot(&scene, 1.0)).unwrap();
            }
            let pane = hud(&numbers, all, [2560, 1440], 1.0, [End::Near, End::Near], &usual);
            assert_eq!(pane.texels.len(), (pane.size[0] * pane.size[1]) as usize);
            assert_eq!(pane.at, [14, 14]);
        }
    }

    /// Every row of the page "Performance panel" that is there changes something of this panel.
    #[test]
    fn the_rows_of_the_panel_change_it() {
        let numbers = Figures {
            frame: Some(27.0),
            slow: Some([38.0, 46.0, 61.0]),
            last: vec![26.0; 200],
            card: Some(97.0),
            processor: Some([61.0, 88.0]),
            memory: Some([9 << 30, 20 << 30]),
            ..Figures::default()
        };
        let with = |all: bool, rows: &[(&str, &str)]| {
            let mut look = overlay::Look::default();
            assert!(rows.iter().all(|(row, value)| look.set(row, value)), "{rows:?}");
            let asked = look.asked(all);
            hud(&numbers, all, [2560, 1440], 1.0, asked.corner.unwrap_or([End::Near, End::Near]), &asked)
        };
        let same = |a: &Pane, b: &Pane| (a.at, a.size, &a.texels) == (b.at, b.size, &b.texels);
        let whole = with(true, &[]);
        for row in ["stats_picture", "stats_gpu", "stats_memory", "stats_cpu", "stats_graphs"] {
            assert!(!same(&with(true, &[(row, "0")]), &whole), "{row}");
        }
        for (row, value) in [("panel_opacity", "25"), ("panel_opacity", "100"), ("panel_color", "navy"), ("stats_see", "75"), ("panel_corner", "bottom-right")] {
            assert!(!same(&with(true, &[(row, value)]), &whole), "{row}");
        }
        let small = with(false, &[]);
        assert!(with(false, &[("panel_small_detail", "0")]).size[1] < small.size[1]);
        assert!(!same(&with(false, &[("panel_opacity", "50")]), &small));
        let low = with(true, &[("panel_corner", "bottom-right")]);
        assert_eq!([low.at[0] + low.size[0], low.at[1] + low.size[1]], [2546, 1426]);
        // (Words are whole on a ground that is not there.)
        let clear = with(true, &[("panel_opacity", "0")]);
        assert!(clear.texels.iter().any(|t| t >> 24 == 255) && clear.texels.iter().any(|t| t >> 24 == 0));
    }

    /// The panel and a notice as they lie on a picture, as raw texels in `LEVIAK_UI_LAID`.
    #[test]
    #[ignore = "pictures for people"]
    fn pictures_of_the_panel() {
        let Ok(dir) = std::env::var("LEVIAK_UI_LAID") else { return };
        let keep = |name: &str, at: [u32; 2], size: [u32; 2], texels: &[u32]| {
            let bytes: Vec<u8> = texels.iter().flat_map(|t| t.to_le_bytes()).collect();
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}_2560x1440_{}_{}_{}_{}.raw", at[0], at[1], size[0], size[1])), bytes).unwrap();
        };
        let numbers = Figures { frame: Some(17.2), slow: Some([24.0, 31.0, 41.0]), last: (0..200).map(|i| if i % 37 == 36 { 41.0 } else { 16.0 + (i * 7 % 5) as f32 }).collect(), card: Some(97.0), processor: Some([61.0, 92.0]), memory: Some([9 << 30, 20 << 30]), waiting: 3, ..Figures::default() };
        leviak_core::i18n::in_language("es", || {
            for all in [false, true] {
                let mut r = readout(&numbers, all, [2560, 1440], &overlay::Look::default().asked(all));
                r.shown = Some(116.0);
                r.shared = Some((1 << 30, 23 << 30));
                r.vram = Some(perf::Vram { used: 10 << 30, target: None, budget: 15 << 30, parts: vec![(tr("pool.streamed", "streamed"), 5 << 30, neon::GOLD), (tr("pool.textures", "textures"), 3 << 30, neon::ACCENT), (tr("pool.geometry", "geometry"), 1 << 30, neon::VIOLET), (tr("perf.unnamed", "other"), 1 << 30, neon::POOL_OTHER)] });
                let scale = 1440.0 / 1440.0;
                let drawn = raster(&perf::draw(&r), scale);
                keep(if all { "f9-completo" } else { "f9-pequeno" }, [if all { 14 } else { 480 }, 14], [drawn.width, drawn.height], &card::laid(&drawn, perf::CUT * scale, HUD_COVERS));
            }
            let notice = card::Card { kind: card::Kind::Warn, head: "Memoria de la tarjeta", text: "La tarjeta está casi llena: baja un punto las texturas para que no haya tirones.", foot: "9,8 / 10 GB", part: Some(0.6) };
            let s = card::scale([2560, 1440]);
            let (size, texels) = card::texels(&notice.scene(s, None), s);
            keep("aviso", [1000, 60], size, &texels);
        });
    }

    /// How long the F9 panel takes to be drawn, words already known (milliseconds, the middle one of many).
    #[test]
    #[ignore = "a measurement"]
    fn how_long_the_panel_takes() {
        let numbers = Figures { frame: Some(27.0), slow: Some([38.0, 46.0, 61.0]), last: vec![26.0; 200], card: Some(97.0), processor: Some([61.0, 88.0]), memory: Some([9 << 30, 20 << 30]), waiting: 3, ..Figures::default() };
        for all in [false, true] {
            for picture in [[1920, 1080], [2560, 1440], [3840, 2160]] {
                let mut took: Vec<f64> = (0..60)
                    .map(|_| {
                        let from = std::time::Instant::now();
                        std::hint::black_box(hud(&numbers, all, picture, 1.0, [End::Near, End::Near], &overlay::Look::default().asked(all)));
                        from.elapsed().as_secs_f64() * 1000.0
                    })
                    .collect();
                took.sort_by(f64::total_cmp);
                println!("F9 all={all} {picture:?}: {:.2} ms", took[30]);
            }
        }
    }
}
