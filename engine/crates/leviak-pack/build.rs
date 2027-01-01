//! Compiles our own HLSL (`shaders/replace` of Darner) for the programs we wrote ourselves, so that a player's PC needs no compiler.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[path = "../../apps/leviak/build_support/dxc_path.rs"]
#[allow(dead_code, reason = "Leviak's own build uses all of it")]
mod dxc_path;

fn dxc() -> PathBuf {
    let named = std::env::var_os("DXC").filter(|d| !d.is_empty());
    if let Some(named) = named.as_ref().filter(|n| !dxc_path::is_bare(n)) {
        return named.into();
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let newest = std::fs::read_dir(kits).into_iter().flatten().flatten().map(|v| v.path().join(r"x64\dxc.exe")).filter(|p| p.is_file()).max();
    if let (None, Some(kit)) = (&named, newest) {
        return kit;
    }
    let name = named.unwrap_or_else(|| "dxc".into());
    let (path, ext) = (std::env::var_os("PATH").unwrap_or_default(), std::env::var("PATHEXT").unwrap_or_default());
    dxc_path::on_path(&name, &path, Some(ext.as_str()), Path::is_file).unwrap_or_else(|| name.into())
}

/// The forms a source of ours is compiled in.
struct Job<'a> {
    name: String,
    from: &'a Path,
    /// Its views at registers.
    tabled: bool,
    /// Its rays all miss (`no_rays.hlsli`), for a card that refuses a program that traces.
    no_rays: bool,
    /// See [`in_turns`].
    turns: bool,
    /// Without the `fast` flag on any operation (`-Gis`), for AMD's cards ([`guarded`]).
    exact: bool,
}

/// Whether a source asks if a number is none or infinite, itself or in what it includes. The `fast` flag on its other operations lets a driver's compiler
/// suppose that there is no such number, and take out the question; and most of these ask it of a ray, which a card may not come back from. (From
/// Mandy, MoonEyes, `d8c11fea`, GPL-3.0-or-later, which has all of ours so.)
fn guarded(root: &Path, from: &Path) -> bool {
    let text = std::fs::read_to_string(from).expect("a source");
    let asks = |text: &str| ["isnan(", "isinf(", "isfinite("].iter().any(|f| text.contains(f));
    let included = text.lines().filter_map(|l| l.trim_start().strip_prefix("#include \"")?.split('"').next());
    asks(&text) || included.into_iter().any(|name| std::fs::read_to_string(root.join(name)).is_ok_and(|t| asks(&t)))
}

/// Programs that only take the place of translations that are right already, to be faster on AMD's cards, lie in a folder of their own (`replace-amd`):
/// `crate::ours::has` gives them to those cards alone.
const FASTER: &str = "replace-amd";

/// What the sources of the sun's traced shadows have in common, and no other.
const SUNS: &str = "#include \"sun_uv_alpha.hlsli\"";

/// `text` with each read through a view that differs between lanes (`heap_X(NonUniformResourceIndex(slot)).Read(at)`) as a call of `turns.hlsli`:
/// the lanes take turns there, those with one view together, and the place in the heap is read of the first of them and bounded behind that.
///
/// RX 7000 cards were lost in one of these programs, thirteen times of thirteen (issues 714 and 733), at addresses a gigabyte behind the heap: the
/// heap's upper half, and below it what looks like a float between 0 and 1. Every place there is bounded, so the driver's own turns must have taken
/// a register nobody had written. Here what comes out of the register is bounded after it was read.
fn in_turns(name: &str, text: &str) -> String {
    const VIEW: &str = "(NonUniformResourceIndex(";
    const READS: [(&str, &str, &str); 3] = [
        ("heap_ByteAddressBuffer", ".Load<uint>(", "turns_word("),
        ("heap_Buffer_float4", ".Load(", "turns_texel("),
        ("heap_Texture2D_float4", ".SampleLevel(", "turns_sample("),
    ];
    /// Behind the bracket that closes the one `text` stands behind.
    fn closed(text: &str) -> usize {
        let mut open = 1;
        text.char_indices().find(|&(_, c)| {
            open += i32::from(c == '(') - i32::from(c == ')');
            open == 0
        }).expect("a bracket that closes").0 + 1
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(VIEW) {
        let (before, behind) = (&rest[..at], &rest[at + VIEW.len()..]);
        let slot = closed(behind);
        let read = behind[slot..].strip_prefix(')').unwrap_or_else(|| panic!("{name}: a view that differs, read some other way"));
        let (view, opens, call) = READS.into_iter().find(|r| before.ends_with(r.0) && read.starts_with(r.1)).unwrap_or_else(|| panic!("{name}: a read of a view that differs: {}", &read[..read.len().min(40)]));
        out += &before[..before.len() - view.len()];
        // (Places in the heap are read through other views that differ.)
        out += &format!("{call}{}, ", in_turns(name, &behind[..slot - 1]));
        rest = &read[opens.len()..];
    }
    out + rest
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dxc = dxc();
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-env-changed=DXC");
    // (`<hash>.<stage>.hlsl` alone: `.rooted.hlsl` is for lists behind root views, which this port has not.)
    let faster = root.with_file_name(FASTER);
    println!("cargo:rerun-if-changed={}", faster.display());
    let mut sources: Vec<(String, PathBuf)> = [&root, &faster]
        .into_iter()
        .flat_map(|folder| std::fs::read_dir(folder).expect("shaders/replace, shaders/replace-amd"))
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.strip_suffix(".hlsl")?.to_owned(), e.path())))
        .filter(|(name, _)| name.split('.').count() == 2)
        .collect();
    sources.sort();
    assert!(sources.windows(2).all(|two| two[0].0 != two[1].0), "a program of ours in both folders");
    // Each as it is, and those with a `.tabled` file with their views at registers too.
    let mut jobs: Vec<Job> = sources.iter().map(|(name, from)| Job { name: name.clone(), from, tabled: false, no_rays: false, turns: false, exact: false }).collect();
    jobs.extend(sources.iter().filter(|(name, _)| root.join(format!("{name}.tabled")).is_file()).map(|(name, from)| Job { name: format!("{name}.tabled"), from, tabled: true, no_rays: false, turns: false, exact: false }));
    // And those that trace once more without.
    let traces = |name: &str| root.join(format!("{name}.views")).is_file();
    jobs.extend(sources.iter().filter(|(name, _)| traces(name)).map(|(name, from)| Job { name: format!("{name}.no-rays"), from, tabled: false, no_rays: true, turns: false, exact: false }));
    // And the sun's with one view at a time.
    let suns = |from: &Path| std::fs::read_to_string(from).expect("a source").contains(SUNS);
    jobs.extend(sources.iter().filter(|(_, from)| suns(from)).map(|(name, from)| Job { name: format!("{name}.turns"), from, tabled: false, no_rays: false, turns: true, exact: false }));
    // And for AMD's cards those that guard against broken numbers, exact.
    let guards: Vec<&str> = sources.iter().filter(|(_, from)| guarded(&root, from)).map(|(name, _)| name.as_str()).collect();
    let exact: Vec<Job> = jobs.iter().filter(|j| !j.tabled && !j.no_rays && guards.contains(&j.name.trim_end_matches(".turns"))).map(|j| Job { name: format!("{}.exact", j.name), exact: true, ..*j }).collect();
    jobs.extend(exact);
    let (next, failed) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(Job { name, from, tabled, no_rays, turns, exact }) = jobs.get(next.fetch_add(1, Relaxed)) {
                    let profile = match name.split('.').nth(1).expect("two parts") {
                        "compute" => "cs_6_6",
                        "pixel" => "ps_6_6",
                        "vertex" => "vs_6_6",
                        "mesh" => "ms_6_6",
                        other => panic!("{name}: stage {other}"),
                    };
                    let to = out.join(format!("{name}.dxil"));
                    // (What Darner's ray programs count for its log: nobody binds a place for that here.)
                    let text = std::fs::read_to_string(from).expect("a source");
                    let kept: String = text.lines().filter(|l| !l.trim_start().starts_with("rt_counts.") && !l.contains("rt_counts : register(u252")).map(|l| l.to_owned() + "\n").collect();
                    let kept = if *no_rays { "#include \"no_rays.hlsli\"\n".to_owned() + &kept } else { kept };
                    let kept = if *turns {
                        let kept: String = kept.lines().map(|l| if l.trim_start().starts_with("//") { l.to_owned() + "\n" } else { in_turns(name, l) + "\n" }).collect();
                        kept.replacen(SUNS, "#include \"turns.hlsli\"\n#include \"sun_uv_alpha.hlsli\"", 1)
                    } else {
                        kept
                    };
                    let source = out.join(format!("{name}.hlsl"));
                    std::fs::write(&source, kept).expect("a source without its counts");
                    let run = Command::new(&dxc)
                        .args(["-nologo", "-T", profile, "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect", "-Qstrip_debug", "-DLEVIAK_VIEW_HEAP_SIZE=1000000u"])
                        .args(tabled.then_some("-DLEVIAK_PACK_TABLES"))
                        .args(turns.then_some("-DLEVIAK_IN_TURNS"))
                        .args(exact.then_some("-Gis"))
                        .arg("-I")
                        .arg(&root)
                        .arg("-I")
                        .arg(&faster)
                        .arg(&source)
                        .arg("-Fo")
                        .arg(&to)
                        .output();
                    match run {
                        Ok(run) if run.status.success() => {}
                        Ok(run) => failed.lock().unwrap().push(format!("{name}: {}", String::from_utf8_lossy(&run.stderr))),
                        Err(e) => failed.lock().unwrap().push(format!("{}: {e}; name the compiler in DXC", dxc.display())),
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "our programs:\n{}", failed.join("\n"));
    // All their code as one deflated file, and where each has its own in it. Forms of one program lie side by side.
    let mut all: Vec<u8> = Vec::new();
    let mut put = |name: String| {
        let code = std::fs::read(out.join(format!("{name}.dxil"))).expect("a compiled program");
        all.extend(&code);
        format!("&all[{}..{}]", all.len() - code.len(), all.len())
    };
    let mut list = String::from("fn ours(all: &'static [u8]) -> Vec<Ours> {\n    vec![\n");
    for (name, from) in &sources {
        let (hash, stage) = name.split_once('.').expect("two parts");
        // (The form with its views at registers, where the program has one.)
        let tabled = match root.join(format!("{name}.tabled")).is_file() {
            true => format!("Some({})", put(format!("{name}.tabled"))),
            false => "None".to_owned(),
        };
        let text = |kind: &str| {
            let at = root.join(format!("{name}.{kind}"));
            if at.is_file() { format!("Some(include_str!({at:?}))") } else { "None".to_owned() }
        };
        let no_rays = match traces(name) {
            true => format!("Some({})", put(format!("{name}.no-rays"))),
            false => "None".to_owned(),
        };
        let turns = match suns(from) {
            true => format!("Some({})", put(format!("{name}.turns"))),
            false => "None".to_owned(),
        };
        // (Where no operation has the flag anyway, as every one is `precise`, the exact form is the same code and is not kept.)
        let mut form = |kind: &str, of: &str| {
            let read = |name: String| std::fs::read(out.join(format!("{name}.dxil"))).expect("a compiled program");
            match jobs.iter().any(|j| j.name == format!("{name}{kind}")) && read(format!("{name}{kind}")) != read(format!("{name}{of}")) {
                true => format!("Some({})", put(format!("{name}{kind}"))),
                false => "None".to_owned(),
            }
        };
        let (exact, turns_exact) = (form(".exact", ""), form(".turns.exact", ".turns"));
        let code = put(name.clone());
        list += &format!("        Ours {{ hash: 0x{hash}, stage: {stage:?}, code: {code}, views: {}, interface: {}, tabled: {tabled}, no_rays: {no_rays}, turns: {turns}, exact: {exact}, turns_exact: {turns_exact}, faster: {}, registers: {} }},\n", text("views"), text("interface"), from.starts_with(&faster), text("tabled"));
    }
    list += "    ]\n}\n";
    let mut deflated = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    deflated.write_all(&all).expect("deflating to memory");
    std::fs::write(out.join("ours.z"), deflated.finish().expect("deflating to memory")).expect("our programs");
    list += &format!("/// All of their code, inflated: `ours.z`.\nconst SIZE: usize = {};\n", all.len());
    std::fs::write(out.join("ours.rs"), list).expect("the list of our programs");
}
