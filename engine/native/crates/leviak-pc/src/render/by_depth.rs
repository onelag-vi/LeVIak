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
//! With *greater* a surface that lies exactly on another one is not drawn. In 3.4 every program had the form, those of people's bodies among them
//! (`PS_DeferredPedTextured...`), and players saw black skin. So now only [`LISTED`] have it: general materials of the world, none of them of people.
//! `LEVIAK_PC_KILL_BY_DEPTH`: `0` none, hashes with commas between them those as well, `all` every one as in 3.4 (black skin, to compare). The overhead cables are drawn without conservative rasterization on these cards besides, as in 3.1.1,
//! where that ended their stops (issue 181); `LEVIAK_PC_CABLES_WIDE=1` leaves it on.
use std::sync::{Once, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::card::{self, Radeon};
use super::desc::Graphics;
use super::pack::Pack;
use super::pipelines::{Pixel, Programs};
use super::values;

/// The overhead cables' pixel program.
const CABLES: u64 = 0xd42a_2d8a_9d2c_954a;

/// The pixel programs that have the form: those at which players' RX 7000 cards stopped, and those of the same materials that quiet_orbit ran in this form,
/// with this test, on an RX 7900 XT and saw nothing missing (issue 490). Behind each, what the game's own file calls it.
/// (`1af4a50c7fb40c97` and `5277115a95efdb8d`, at which cards stopped too, blend and write no depth: they cannot have it.)
const LISTED: [u64; 20] = [
    0xa565_0efa_ef27_41c6, // PS_DeferredTextured_AlphaClip: ropes, a carpet. Stopped 5 of 5 times, 0 of 16 in this form
    0x47ec_4323_5084_505f, // PS_DeferredTextured: under water. Stopped 3 of 4 times, 0 of 20 in this form
    0x7fcf_aebb_1382_fdc9, // PS_DeferredTextured_AlphaClip: plants a car throws up in a field. Stopped (490)
    0xb564_0b10_7548_3a54, // PS_DeferredTextured. Stopped (490)
    0xb8df_1385_9358_8098, // PS_DeferredTextured. Stopped (831)
    0x6590_393e_d93f_f071, // PS_DeferredTextured. Stopped (490)
    0x271a_87c5_4ac6_48a5, // PS_DeferredTextured: trees. Stopped (490)
    CABLES,                // PS_Cable_Deferred. Stopped (490, 728, Darner 1324)
    0x09eb_0a73_df63_b87d, // PS_DeferredTextured, behind the same kind of mesh program as b8df1385. Stopped (824, before 3.4). Not tried in this form
    // PS_DeferredTextured, not seen to stop a card.
    0xedd1_598d_58e3_3e4f,
    0xe122_9681_3da2_1b07,
    0xb0e2_93b1_b8fa_5a77,
    0x04c0_3f1f_bca6_e95a,
    0x1b76_a385_9a22_8436,
    0x2631_9e68_357c_ef57,
    0x3562_5827_a266_650a,
    0x7941_98ca_2f7c_9b67,
    0x8906_9e13_1eab_ee03,
    0xd5bd_4e47_430e_3b15,
    0xef11_1e39_488b_7561,
];

/// Which programs have the form.
#[derive(Debug, PartialEq, Eq)]
enum Which {
    None,
    /// [`LISTED`], and these.
    Listed(Vec<u64>),
    All,
}

impl Which {
    /// What the switch says. A word it does not know changes nothing: `Err` has it.
    fn asked(value: Option<&str>) -> Result<Which, String> {
        let value = value.map_or("", str::trim);
        match value {
            "" | "1" => Ok(Which::Listed(Vec::new())),
            "0" => Ok(Which::None),
            _ if value.eq_ignore_ascii_case("all") => Ok(Which::All),
            _ => {
                let hash = |w: &str| if w.len() == 16 { u64::from_str_radix(w, 16).ok() } else { None };
                value.split(',').map(|w| hash(w.trim())).collect::<Option<_>>().map(Which::Listed).ok_or_else(|| value.to_owned())
            }
        }
    }

    fn has(&self, pixel: u64) -> bool {
        match self {
            Which::None => false,
            Which::Listed(more) => LISTED.contains(&pixel) || more.contains(&pixel),
            Which::All => true,
        }
    }
}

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

/// What [`spare`] says of the form.
const BY_ITS_DEPTH: &str = "by depth";

/// Takes what the card is spared into `programs` and their state: a word for each change, for the name the pipeline is kept under.
pub(super) fn spare(pack: &Pack, programs: &mut Programs, state: Option<&mut Graphics>) -> &'static str {
    static BY_DEPTH: OnceLock<Which> = OnceLock::new();
    static SAID: Once = Once::new();
    static WIDE: OnceLock<bool> = OnceLock::new();
    let wide = card::radeon() != Some(Radeon::Rdna3) || is(&WIDE, "LEVIAK_PC_CABLES_WIDE", false);
    let which = BY_DEPTH.get_or_init(|| {
        Which::asked(std::env::var("LEVIAK_PC_KILL_BY_DEPTH").ok().as_deref()).unwrap_or_else(|word| {
            tracing::warn!("PC renderer: LEVIAK_PC_KILL_BY_DEPTH={word} is not understood: 0, all, or programs of 16 digits with commas between them");
            Which::Listed(Vec::new())
        })
    });
    let says = spare_with(pack, programs, state, which, wide);
    if says.starts_with(BY_ITS_DEPTH) {
        // (So that a player's record tells whether the card was spared when it stopped.)
        SAID.call_once(|| tracing::info!("PC renderer: pixel programs that stopped RX 7000 cards leave pixels out by their depth: {which:x?} (LEVIAK_PC_KILL_BY_DEPTH=0: not)"));
    }
    says
}

/// [`spare`] with its two switches. (Which card it is stands in the pack: no other's has such forms.)
fn spare_with(pack: &Pack, programs: &mut Programs, state: Option<&mut Graphics>, which: &Which, wide: bool) -> &'static str {
    let (Some(g), Pixel::Of(pixel)) = (state, &mut programs.pixel) else { return "" };
    let narrow = !wide && pixel.hash == CABLES && g.rasterizer.ConservativeRaster == D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON;
    if narrow {
        g.rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
    }
    let mesh = programs.first.stage == super::desc::Stage::Mesh;
    let form = (which.has(pixel.hash) && mesh && fits(g)).then(|| pack.by_depth(pixel.hash, pixel.stage)).flatten();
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
        (true, false) => BY_ITS_DEPTH,
        (false, true) => "narrow",
        (false, false) => "",
    }
}

#[cfg(test)]
mod tests;
