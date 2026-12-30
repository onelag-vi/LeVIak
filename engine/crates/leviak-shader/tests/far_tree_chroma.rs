//! The far trees' photographs (PS_OctaSLODReZ) keep the chroma of an empty texture block within what the brightness
//! beside it can have: the rules of `emit/by_hash/code.rs` add three instructions to each of the three samples' sums.
//!
//! Here, not in `src/`, for the reason `shadow_atlas.rs` gives. The rules are read from the table's text.

use std::path::Path;

/// The text of each rule of `code.rs` for the program with this `fnv`, in table order.
fn rules(fnv: &str) -> Vec<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/emit/by_hash/code.rs");
    let table = std::fs::read_to_string(path).unwrap();
    table
        .split("Code {")
        .skip(1)
        .filter(|rule| rule.contains(&format!("fnv: {fnv},")))
        .map(|rule| {
            let mut bytes: Vec<u8> = rule
                .split("words: &[")
                .nth(1)
                .unwrap()
                .lines()
                .map(|l| l.split("//").next().unwrap().trim())
                .take_while(|l| !l.starts_with(']'))
                .flat_map(|l| l.split(',').map(str::trim).filter(|w| !w.is_empty()))
                .flat_map(|w| {
                    let hex = w.trim_start_matches("0x").replace('_', "");
                    u32::from_str_radix(&hex, 16).unwrap().to_le_bytes()
                })
                .collect();
            bytes.extend(0xBF81_0000u32.to_le_bytes()); // s_endpgm, so the decoder ends there
            let insts = leviak_shader::gfx10::decode(&bytes).unwrap();
            insts[..insts.len() - 1].iter().map(|i| i.text(false)).collect()
        })
        .collect()
}

#[test]
fn chroma_stays_within_half_the_brightness() {
    let rules = rules("0x0114_740c_fc2b_567d");
    let added = [("v34", "v20", "v39", "v37"), ("v46", "v29", "v44", "v32"), ("v30", "v16", "v21", "v22")];
    assert_eq!(rules.len(), added.len());
    for (rule, (floor, y, cb, cr)) in rules.iter().zip(added) {
        let want = [
            format!("v_fma_mix_f32 {floor}, -0.5, sel_lo({y}), 0"),
            format!("v_max_f32 {cb}, {floor}, {cb}"),
            format!("v_max_f32 {cr}, {floor}, {cr}"),
        ];
        let at = rule.iter().position(|i| *i == want[0]).unwrap_or_else(|| panic!("{rule:#?}"));
        assert_eq!(rule[at..at + 3], want);
        // Both are made before the floor and read only after it.
        let made = |reg: &str| {
            rule.iter().position(|i| i.starts_with(&format!("v_fma_mix_f32 {reg}, sel_"))).unwrap()
        };
        assert!(made(cb) < at && made(cr) < at, "{rule:#?}");
        let sums = |i: &&String| i.starts_with("v_fma_mix") && (i.contains(&format!(", {cb},")) || i.contains(&format!(", {cr},")));
        assert!(rule[..at].iter().filter(sums).count() == 0, "{rule:#?}");
    }
}
