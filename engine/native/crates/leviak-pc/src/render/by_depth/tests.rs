use super::super::bindings::tests::{Data, MESH, PIXEL};
use super::super::created;
use super::super::desc::{Pipeline, Stage};
use super::super::pack::tests::pack;
use super::super::pipelines::tests::compiled;
use super::*;

const M: u64 = 1;
const P: u64 = 2;
/// A pixel program that takes what the mesh program does not hand on.
const OTHER: u64 = 3;
/// One that could have the form and is not to.
const UNLISTED: u64 = 4;

const TRIANGLE: &str = "struct V { float4 at : SV_Position; float2 uv : TEXCOORD0; };
    [outputtopology(\"triangle\")] [numthreads(1, 1, 1)] void main(out vertices V v[3], out indices uint3 t[1]) {
        SetMeshOutputCounts(3, 1); t[0] = uint3(0, 1, 2);
        for (uint n = 0; n < 3; ++n) { float2 at = float2(n == 2 ? 3 : -1, n == 1 ? -3 : 1); v[n].at = float4(at, 0.5, 1); v[n].uv = at; } }";
const USUAL: &str = "float4 main(float4 at : SV_Position, float2 uv : TEXCOORD0) : SV_Target { clip(uv.x); return 1; }";
const DEPTH: &str = "float4 main(float4 at : SV_Position, float2 uv : TEXCOORD0, out float z : SV_Depth) : SV_Target { z = uv.x < 0 ? 0 : at.z; return 1; }";
const WANTS_MORE: &str = "float4 main(float4 at : SV_Position, float4 uv : TEXCOORD1, out float z : SV_Depth) : SV_Target { z = at.z; return uv; }";

fn world() -> Graphics {
    let mut g = created::plain();
    g.depth.DepthEnable = true.into();
    g.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL;
    g.depth.DepthFunc = D3D12_COMPARISON_FUNC_GREATER_EQUAL;
    g
}

#[test]
fn only_a_pipeline_that_writes_the_greater_depth_and_nothing_else_fits() {
    assert!(fits(&world()));
    let changes: [fn(&mut Graphics); 9] = [
        |g| g.depth.DepthEnable = false.into(),
        |g| g.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO,
        |g| g.depth.DepthFunc = D3D12_COMPARISON_FUNC_EQUAL,
        |g| g.depth.DepthFunc = D3D12_COMPARISON_FUNC_LESS_EQUAL,
        |g| g.rasterizer.DepthBias = 1,
        |g| g.rasterizer.SlopeScaledDepthBias = -1.0,
        |g| g.blend.RenderTarget[0].BlendEnable = true.into(),
        |g| g.blend.AlphaToCoverageEnable = true.into(),
        |g| (g.depth.StencilEnable, g.depth.BackFace.StencilDepthFailOp) = (true.into(), D3D12_STENCIL_OP_REPLACE),
    ];
    for (n, change) in changes.iter().enumerate() {
        let mut g = world();
        change(&mut g);
        assert!(!fits(&g), "change {n}");
    }
    // A stencil that stays where the depth fails does no harm, and neither does blending in a target nobody asks about.
    let mut g = world();
    (g.depth.StencilEnable, g.depth.FrontFace.StencilDepthFailOp, g.depth.BackFace.StencilDepthFailOp) = (true.into(), D3D12_STENCIL_OP_KEEP, D3D12_STENCIL_OP_KEEP);
    g.blend.RenderTarget[3].BlendEnable = true.into();
    assert!(fits(&g));
    g.blend.IndependentBlendEnable = true.into();
    assert!(!fits(&g));
}

/// People's bodies are not among them: with 3.4's test their skin was black.
#[test]
fn only_what_stopped_a_card_has_the_form_and_the_switch_says_otherwise() {
    let usual = Which::asked(None).unwrap();
    assert_eq!([Which::asked(Some("")), Which::asked(Some(" 1 "))], [Ok(Which::Listed(vec![])), Ok(Which::Listed(vec![]))]);
    assert!(LISTED.iter().all(|&h| usual.has(h)));
    assert_eq!(LISTED.iter().collect::<std::collections::BTreeSet<_>>().len(), LISTED.len(), "one stands in it twice");
    // PS_DeferredPedTextured_AlphaClipNC_Tint (twice), ..._AlphaClipNC, ...NC, PS_DeferredPedDecalTextured.
    let people = [0x47ae_fb67_8004_67e2, 0x441e_bca0_172d_741b, 0x8a52_ff75_b2ec_1c4f, 0xfcd3_29b2_c0f0_f141, 0x3812_2433_cfcd_8195];
    assert!(people.iter().all(|&h| !usual.has(h)));
    // Those that blend.
    assert!(!usual.has(0x1af4_a50c_7fb4_0c97) && !usual.has(0x5277_115a_95ef_db8d));
    let none = Which::asked(Some("0")).unwrap();
    assert!(LISTED.iter().all(|&h| !none.has(h)));
    let all = Which::asked(Some("All")).unwrap();
    assert!(people.iter().chain(&LISTED).all(|&h| all.has(h)));
    let more = Which::asked(Some("47aefb67800467e2, 0000000000000002")).unwrap();
    assert!(more.has(people[0]) && more.has(2) && more.has(CABLES) && !more.has(people[1]));
    for wrong in ["on", "47aefb67800467e", "47aefb67800467e2,", "-1"] {
        assert_eq!(Which::asked(Some(wrong)), Err(wrong.to_owned()));
    }
}

#[test]
fn the_form_by_the_depth_runs_where_the_pipeline_allows_it() {
    let made = |profile, source| compiled(profile, source);
    let (Some(mesh), Some(usual), Some(depth), Some(more)) = (made("ms_6_5", TRIANGLE), made("ps_6_0", USUAL), made("ps_6_0", DEPTH), made("ps_6_0", WANTS_MORE)) else { return };
    let of = |stage| Data::of(stage).written();
    let all = [
        (M, 4, 0, of(MESH), mesh),
        (P, 2, 0, of(PIXEL), usual.clone()),
        (P, 2, 5, Vec::new(), depth.clone()),
        (OTHER, 2, 0, of(PIXEL), usual.clone()),
        (OTHER, 2, 5, Vec::new(), more),
        (UNLISTED, 2, 0, of(PIXEL), usual.clone()),
        (UNLISTED, 2, 5, Vec::new(), depth.clone()),
        (CABLES, 2, 0, of(PIXEL), usual.clone()),
        (CABLES, 2, 5, Vec::new(), depth.clone()),
    ];
    let pack = pack("by_depth", &all);
    let spared = |pixel, mut g: Graphics, by_depth: bool, wide| {
        let which = if by_depth { Which::Listed(vec![P, OTHER]) } else { Which::None };
        let p = Pipeline { compute: None, mesh: Some(M), vertex: None, pixel: Some(pixel), graphics: Some(g.clone()) };
        let mut programs = Programs::of(&pack, &p, false).unwrap();
        let says = spare_with(&pack, &mut programs, Some(&mut g), &which, wide);
        let Pixel::Of(shader) = programs.pixel else { panic!("no pixel program") };
        assert_eq!(shader.stage, Stage::Pixel);
        (says, *shader.code == depth[..], g.depth.DepthFunc == D3D12_COMPARISON_FUNC_GREATER, g.rasterizer.ConservativeRaster == D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON)
    };
    assert_eq!(spared(P, world(), true, true), ("by depth", true, true, false));
    assert_eq!(spared(P, world(), false, true), ("", false, false, false));
    assert_eq!(spared(UNLISTED, world(), true, true), ("", false, false, false), "a program nobody named keeps its test: what lies on it is drawn");
    let mut glass = world();
    glass.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
    assert_eq!(spared(P, glass, true, false), ("", false, false, false));
    assert_eq!(spared(OTHER, world(), true, false), ("", false, false, false), "it takes what the mesh program does not hand on");
    let mut wide = world();
    wide.rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON;
    assert_eq!(spared(CABLES, wide.clone(), true, false), ("by depth, narrow", true, true, false));
    assert_eq!(spared(CABLES, wide.clone(), false, false), ("narrow", false, false, false));
    assert_eq!(spared(CABLES, wide.clone(), true, true), ("by depth", true, true, true));
    assert_eq!(spared(P, wide, true, false), ("by depth", true, true, true), "the cables alone");
}

/// On the card, with a pack for RX 7000 cards (`HUSTLER_TEST_PACK`) and a list of the game's pipelines (`HUSTLER_TEST_LIST`): the pairs players' cards
/// stopped at get the form, but for the one that blends, and a sample of all that do is made.
#[test]
#[ignore = "needs a pack for RX 7000 cards and the list of the game's pipelines"]
fn the_games_own_get_it_and_the_card_takes_them() {
    let Some(device) = crate::d3d::tests::device() else { return };
    let pack = std::sync::Arc::new(Pack::open(&super::super::pack::tests::real()).unwrap());
    let all = created::pipelines(&created::real()).unwrap();
    let behind = |p: &&Pipeline| p.mesh.is_some() && p.pixel.is_some_and(|h| pack.by_depth(h, Stage::Pixel).is_some());
    // (`HUSTLER_TEST_ALL=1`: as in 3.4, every program.)
    let which = if std::env::var_os("HUSTLER_TEST_ALL").is_some() { Which::All } else { Which::Listed(Vec::new()) };
    for hash in LISTED {
        assert!(pack.by_depth(hash, Stage::Pixel).is_some() && pack.by_depth(hash, Stage::Quad).is_some(), "{hash:016x}: no such form in the pack");
        let its: Vec<_> = all.iter().filter(|p| p.pixel == Some(hash)).filter_map(|p| p.graphics.as_ref()).collect();
        assert!(!its.is_empty() && its.iter().all(|g| fits(g)), "{hash:016x}: a pipeline of it cannot have the form");
    }
    let (mut spared, mut left) = (Vec::new(), std::collections::BTreeMap::<String, usize>::new());
    for p in all.iter().filter(behind) {
        let (Ok(mut programs), mut state) = (Programs::of(&pack, p, false), p.graphics.clone()) else { continue };
        let d = p.graphics.as_ref().unwrap();
        if spare_with(&pack, &mut programs, state.as_mut(), &which, false).starts_with("by depth") {
            spared.push(p);
        } else {
            let blends = d.blend.RenderTarget[0].BlendEnable.as_bool();
            *left.entry(format!("tests {} writes {} func {} blends {blends} fits {}", d.depth.DepthEnable.0, d.depth.DepthWriteMask.0, d.depth.DepthFunc.0, fits(d))).or_default() += 1;
        }
    }
    println!("{} pipelines behind mesh programs leave pixels out; {} get the form; the others: {left:#?}", all.iter().filter(behind).count(), spared.len());
    for pair in [(0x38ad_582f_523f_d7cf, CABLES), (0x7f7b_42a2_1c8e_68e3, 0xb564_0b10_7548_3a54), (0xb092_3317_5cb8_6373, 0x7fcf_aebb_1382_fdc9)] {
        let of = |p: &&&Pipeline| (p.mesh, p.pixel) == (Some(pair.0), Some(pair.1));
        println!("{pair:x?}: {} of {}", spared.iter().filter(of).count(), all.iter().filter(|p| of(&p)).count());
    }
    let pipelines = super::super::pipelines::Pipelines::new(&device, pack, 4).unwrap();
    let step = (spared.len() / 60).max(1);
    let made: Vec<_> = spared.iter().step_by(step).flat_map(|p| [false, true].map(|quad| (p, quad, pipelines.get(p, quad)))).collect();
    for (p, quad, made) in &made {
        assert!(made.wait(std::time::Duration::from_secs(120)).is_some(), "{:x?} {:x?} {quad}: {:?}", p.mesh, p.pixel, made.failed());
    }
    println!("{} made", made.len());
    assert_eq!(crate::d3d::tests::complaints(&device), Vec::<String>::new());
}
