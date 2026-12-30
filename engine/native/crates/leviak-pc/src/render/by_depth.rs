//! Pixels that a program leaves out, on AMD's RX 7000 cards.
//!
//! Such a card stops for good, once in some minutes or hours, at a draw of a mesh program whose pixel program leaves pixels out and reads many values:
//! no address it could not read, and nothing comes back until Windows takes the device away (0x887A0006). Players' records name at least nine such
//! pairs in the pass that draws the world: ropes, cables, trees, the bottom of the sea, common materials. Why it stops nobody knows; most likely it
//! is the driver or the card, for the programs are valid and several translators meet it. What quiet_orbit found out on an RX 7900 XT (issue 490):
//! `discard` and a coverage of nothing both stop it, the same program that keeps every pixel does not, and neither does one that gives the pixels it
//! drops a depth of 0, which the test against the depth throws away (36 runs, where five of five and three of four had stopped before).
//!
//! So a pack for these cards has such a form of every pixel program that leaves pixels out behind a mesh program (`leviak_pack::BY_DEPTH`,
//! `emit::with_kills_by_depth`), and it stands in the place of the usual one where the pipeline allows it ([`fits`]). The test becomes *greater*:
//! where nothing was drawn yet the depth is 0, which *greater or equal* would let pass. A pipeline that only tests and does not write (glass, decals)
//! stays as it is: there surfaces of one depth lie on each other.
//!
//! It is off since 3.4.1, and `LEVIAK_PC_KILL_BY_DEPTH=1` turns it on: players with 3.4 saw the skin of bodies black. With *greater* a surface that lies
//! exactly on another one is not drawn. The overhead cables are drawn without conservative rasterization on these cards besides, as in 3.1.1,
//! where that ended their stops (issue 181); `LEVIAK_PC_CABLES_WIDE=1` leaves it on.
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

use super::card::{self, Radeon};
use super::desc::Graphics;
use super::pack::Pack;
use super::pipelines::{Pixel, Programs};
use super::values;

/// The overhead cables' pixel program.
const CABLES: u64 = 0xd42a_2d8a_9d2c_954a;

/// Whether the variable `name` is not `0`.
fn is(cell: &'static OnceLock<bool>, name: &str, or: bool) -> bool {
    *cell.get_or_init(|| std::env::var(name).map_or(or, |v| v.trim() != "0"))
}

/// Whether a pixel of depth 0 fails in a pipeline with this state and does nothing there, and would be drawn with its own depth otherwise.
fn fits(g: &Graphics) -> bool {
    let d = &g.depth;
    let tests = d.DepthEnable.as_bool() && d.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ALL;
    let greater = matches!(d.DepthFunc, D3D12_COMPARISON_FUNC_GREATER | D3D12_COMPARISON_FUNC_GREATER_EQUAL);
    let quiet = !d.StencilEnable.as_bool() || [d.FrontFace, d.BackFace].iter().all(|f| f.StencilDepthFailOp == D3D12_STENCIL_OP_KEEP);
    // (A bias goes on the depth behind the program's back: what a program writes gets none.)
    let r = &g.rasterizer;
    let plain = r.DepthBias == 0 && r.SlopeScaledDepthBias == 0.0;
    let targets = &g.blend.RenderTarget[..if g.blend.IndependentBlendEnable.as_bool() { 8 } else { 1 }];
    let opaque = !g.blend.AlphaToCoverageEnable.as_bool() && targets.iter().all(|t| !t.BlendEnable.as_bool());
    tests && greater && quiet && plain && opaque && g.samples.Count <= 1
}

/// Takes what the card is spared into `programs` and their state: a word for each change, for the name the pipeline is kept under.
pub(super) fn spare(pack: &Pack, programs: &mut Programs, state: Option<&mut Graphics>) -> &'static str {
    static BY_DEPTH: OnceLock<bool> = OnceLock::new();
    static WIDE: OnceLock<bool> = OnceLock::new();
    let wide = card::radeon() != Some(Radeon::Rdna3) || is(&WIDE, "LEVIAK_PC_CABLES_WIDE", false);
    spare_with(pack, programs, state, is(&BY_DEPTH, "LEVIAK_PC_KILL_BY_DEPTH", false), wide)
}

/// [`spare`] with its two switches. (Which card it is stands in the pack: no other's has such forms.)
fn spare_with(pack: &Pack, programs: &mut Programs, state: Option<&mut Graphics>, by_depth: bool, wide: bool) -> &'static str {
    let (Some(g), Pixel::Of(pixel)) = (state, &mut programs.pixel) else { return "" };
    let narrow = !wide && pixel.hash == CABLES && g.rasterizer.ConservativeRaster == D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON;
    if narrow {
        g.rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
    }
    let mesh = programs.first.stage == super::desc::Stage::Mesh;
    let form = (by_depth && mesh && fits(g)).then(|| pack.by_depth(pixel.hash, pixel.stage)).flatten();
    // (Beside a mesh program that hands on too much stand the joined forms, of which there are none by the depth.)
    let form = form.filter(|code| {
        let both = values::handed_on(&programs.first.code).and_then(|handed| Ok((handed, values::taken(code)?)));
        both.is_ok_and(|(handed, taken)| values::misfit(&handed, &taken, true).is_none())
    });
    let is_by_depth = form.is_some();
    if let Some(code) = form {
        pixel.code = code;
        g.depth.DepthFunc = D3D12_COMPARISON_FUNC_GREATER;
    }
    match (is_by_depth, narrow) {
        (true, true) => "by depth, narrow",
        (true, false) => "by depth",
        (false, true) => "narrow",
        (false, false) => "",
    }
}

#[cfg(test)]
mod tests;
