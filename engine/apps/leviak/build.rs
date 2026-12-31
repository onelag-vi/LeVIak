//! Exports the two data symbols the D3D12 loader reads to pick the Agility
//! SDK's runtime (`src/agility.rs`), and packs what the program carries: Microsoft's D3D12 runtime, the game's Windows program (`native/`) and the list
//! of its pipelines. (Our own shaders are compiled by `crates/leviak-pack/build.rs`.)
//!
//! The program's icon (`leviak.ico` beside this file) goes in as a compiled resource file
//! written here, so no resource compiler is needed: the icon of the file in Explorer and on
//! the taskbar.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The commit the program is built from, for the first line of its log
/// (`src/header.rs`): `LEVIAK_COMMIT` where the build sets it (a source
/// archive has no repository), else what git says of the checkout, with
/// `-dirty` when tracked files differ from it. "unknown" without either.
fn source_commit() {
    println!("cargo:rerun-if-env-changed=LEVIAK_COMMIT");
    println!("cargo:rerun-if-env-changed=LEVIAK_BUILD");
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").args(args).output().ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        (out.status.success() && !text.trim().is_empty()).then(|| text.trim().to_owned())
    };
    // A commit or a checkout moves HEAD's log (a linked worktree has its own).
    for file in ["HEAD", "logs/HEAD"] {
        if let Some(path) = git(&["rev-parse", "--git-path", file]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let commit = std::env::var("LEVIAK_COMMIT").ok().filter(|c| !c.trim().is_empty()).or_else(|| {
        let commit = git(&["rev-parse", "--short=12", "HEAD"])?;
        let dirty = Command::new("git").args(["diff", "--quiet", "HEAD"]).status().is_ok_and(|s| !s.success());
        Some(if dirty { format!("{commit}-dirty") } else { commit })
    });
    let commit = commit.unwrap_or_else(|| "unknown".to_owned());
    let commit: String = commit.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')).collect();
    println!("cargo:rustc-env=LEVIAK_COMMIT_BUILT={commit}");
}

/// `src` deflated (best compression) into `OUT_DIR/packed/<name>`, its path: the program
/// carries files this way and inflates them where it writes them out (`packed`), which keeps
/// leviak.exe under the 50 MB a chat upload takes.
fn pack(src: &Path, name: &str) -> PathBuf {
    use std::io::Write;
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("packed");
    std::fs::create_dir_all(&dir).expect("packed folder");
    let bytes = std::fs::read(src).unwrap_or_else(|e| panic!("{}: {e}", src.display()));
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&bytes).expect("deflate");
    let out = dir.join(name);
    std::fs::write(&out, z.finish().expect("deflate")).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    out
}

fn main() {
    println!("cargo:rerun-if-env-changed=LEVIAK_EMBED_DLSS_DIR");
    println!("cargo:rerun-if-env-changed=LEVIAK_EMBED_DLSS5");
    let mut models = String::from("const MODELS: &[(&str, &[u8])] = &[");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let release = std::env::var("PROFILE").as_deref() == Ok("release");
    let provided = std::env::var_os("LEVIAK_EMBED_DLSS_DIR").map(std::path::PathBuf::from);
    // The DLSS 5 compatibility runtime (276 MB) is handed out beside the executable, not in
    // it: only a build that asks (`LEVIAK_EMBED_DLSS5=1`) still carries it. Standard
    // upscaling continues to use the existing NVIDIA SDK installer.
    let embed = std::env::var("LEVIAK_EMBED_DLSS5").as_deref() == Ok("1");
    if windows && embed && (release || provided.is_some()) {
        let asked = provided.is_some();
        let dir = provided.unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/CompatInputs")
        });
        let input = dir.join("dlss5-compat/nvngx_dlssnr.dll");
        println!("cargo:rerun-if-changed={}", input.display());
        if asked || input.is_file() {
            let path = input.canonicalize().unwrap_or_else(|error| {
                panic!("DLSS 5 compatibility model {}: {error}", input.display())
            });
            let path = path.to_str().expect("runtime path must be UTF-8");
            models.push_str(&format!("(\"nvngx_dlssnr.dll\", include_bytes!({path:?})),"));
        } else {
            println!("cargo:warning=DLSS 5 compatibility model missing at {}", input.display());
        }
    }
    // NVIDIA's Frame Warp runtime, only where a build names the file (private test builds:
    // the runtime may not be handed out, so no release takes it from a folder by default).
    // Written out beside the program with the other models (`embedded_dlss`), where
    // `leviak_gpu::dlss::framewarp` looks for it.
    println!("cargo:rerun-if-env-changed=LEVIAK_EMBED_LATEWARP");
    if let Some(input) = std::env::var_os("LEVIAK_EMBED_LATEWARP").filter(|v| !v.is_empty()) {
        let input = std::path::PathBuf::from(input);
        println!("cargo:rerun-if-changed={}", input.display());
        let path = input.canonicalize().unwrap_or_else(|error| panic!("Frame Warp runtime {}: {error}", input.display()));
        let path = path.to_str().expect("runtime path must be UTF-8");
        models.push_str(&format!("(\"nvngx_latewarp.dll\", include_bytes!({path:?})),"));
    }
    models.push_str("];");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("embedded_dlss.rs"), models).expect("write embedded DLSS manifest");
    println!("cargo:rustc-check-cfg=cfg(leviak_profile_train)");
    println!("cargo:rerun-if-env-changed=LEVIAK_PROFILE_TRAIN");
    if std::env::var("LEVIAK_PROFILE_TRAIN").as_deref() == Ok("1") {
        println!("cargo:rustc-cfg=leviak_profile_train");
    }
    println!("cargo:rerun-if-changed=build.rs");
    source_commit();
    bundle_d3d12();
    bundle_native();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        icon();
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKPath,DATA");
        // A `winmm.dll` proxy beside the program is a mod's: the game's program loads it, not this one while Windows starts it.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:winmm.dll");
        // And the libraries Windows loads before this program runs come from Windows' folder alone: a mod's `dxgi.dll` beside it, made for
        // the game, had Windows refuse the start ("entry point CreateDXGIFactory2 not found"). (LOAD_LIBRARY_SEARCH_SYSTEM32.)
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        // Windows reads `D3D12SDKVersion` when `d3d12.dll` is loaded: on
        // its first use, after `agility::choose` set it in `main`.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:d3d12.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}

/// Writes `leviak.ico` as a `.res` (an empty first entry, each picture as RT_ICON, then the
/// RT_GROUP_ICON that lists them) and hands it to the linker.
fn icon() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let file = std::path::Path::new(&dir).join("leviak.ico");
    println!("cargo:rerun-if-changed={}", file.display());
    let Ok(ico) = std::fs::read(&file) else { return };
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]) as usize;
    let long = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]) as usize;
    if ico.len() < 6 || word(0) != 0 || word(2) != 1 || ico.len() < 6 + 16 * word(4) {
        println!("cargo:warning=leviak.ico is not an icon file: no icon");
        return;
    }
    fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(32u32.to_le_bytes());
        for n in [0xFFFF, kind, 0xFFFF, id] {
            out.extend(n.to_le_bytes());
        }
        out.extend(0u32.to_le_bytes()); // data version
        out.extend(0x1030u16.to_le_bytes()); // moveable, pure, discardable
        out.extend(0x0409u16.to_le_bytes()); // language
        out.extend([0u8; 8]); // version, characteristics
        out.extend(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    let mut res = Vec::new();
    entry(&mut res, 0, 0, &[]);
    let count = word(4);
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let at = 6 + 16 * i;
        let (size, offset) = (long(at + 8), long(at + 12));
        let Some(picture) = ico.get(offset..offset + size) else {
            println!("cargo:warning=leviak.ico is cut short: no icon");
            return;
        };
        entry(&mut res, 3, i as u16 + 1, picture);
        group.extend(&ico[at..at + 12]);
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(&mut res, 14, 1, &group);
    entry(&mut res, 16, 1, &version_info());
    let out = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("leviak-icon.res");
    std::fs::write(&out, res).expect("the .res is written into OUT_DIR");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// What Explorer and the Task Manager say of the program (`VS_VERSIONINFO`): its name, version, maker and licence.
fn version_info() -> Vec<u8> {
    const NUMBERS: [u32; 2] = [0 << 16 | 2, 3 << 16];
    const WORDS: [(&str, &str); 7] = [
        ("CompanyName", "LeVIak"),
        ("FileDescription", "LeVIak"),
        ("FileVersion", "0.2.3"),
        ("LegalCopyright", "GPL-3.0. Credits of every author in NOTICE.md"),
        ("OriginalFilename", "leviak-engine.exe"),
        ("ProductName", "LeVIak"),
        ("ProductVersion", "0.2.3"),
    ];
    let wide = |text: &str| text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    /// A block: its length, that of its value (in words where it is text), whether it is text, its name, the value and what stands in it.
    fn block(name: Vec<u8>, value: &[u8], text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
        let even = |out: &mut Vec<u8>| out.resize(out.len().next_multiple_of(4), 0);
        let mut out = vec![0; 2];
        out.extend((if text { value.len() / 2 } else { value.len() } as u16).to_le_bytes());
        out.extend(u16::from(text).to_le_bytes());
        out.extend(name);
        even(&mut out);
        out.extend(value);
        for one in inside {
            even(&mut out);
            out.extend(one);
        }
        let len = out.len() as u16;
        out[..2].copy_from_slice(&len.to_le_bytes());
        out
    }
    let [high, low] = NUMBERS;
    // (Signature, its version, the file's and the product's numbers, flags' mask, flags, Windows NT, a program.)
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0].iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
    let words: Vec<_> = WORDS.iter().map(|(name, value)| block(wide(name), &wide(value), true, &[])).collect();
    let strings = block(wide("StringFileInfo"), &[], true, &[block(wide("040904B0"), &[], true, &words)]);
    let language = block(wide("Translation"), &[0x09, 0x04, 0xB0, 0x04], false, &[]);
    block(wide("VS_VERSION_INFO"), &fixed, false, &[strings, block(wide("VarFileInfo"), &[], true, &[language])])
}

/// `LEVIAK_D3D12_DIR=<folder>` (release builds): the folder's `D3D12Core.dll`, Microsoft's
/// Agility SDK runtime, and its `microsoft-d3d12-license.txt` go into the program, which
/// writes them to `D3D12\` beside itself where none is (`agility::ensure`). Without the
/// variable none are carried.
fn bundle_d3d12() {
    println!("cargo:rerun-if-env-changed=LEVIAK_D3D12_DIR");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("bundled_d3d12.rs");
    let dir = std::env::var_os("LEVIAK_D3D12_DIR").map(PathBuf::from).filter(|d| d.join("D3D12Core.dll").is_file());
    let item = |name: &str, path: Option<PathBuf>| match path {
        Some(p) => {
            println!("cargo:rerun-if-changed={}", p.display());
            // Deflated (`packed::inflate` before use).
            let packed = pack(&p, &format!("{}.z", name.to_ascii_lowercase()));
            format!("pub static {name}: Option<&[u8]> = Some(include_bytes!({:?}));\n", packed.to_string_lossy())
        }
        None => format!("pub static {name}: Option<&[u8]> = None;\n"),
    };
    let core = dir.as_ref().map(|d| d.join("D3D12Core.dll"));
    let license = dir.as_ref().map(|d| d.join("microsoft-d3d12-license.txt")).filter(|p| p.is_file());
    let text = item("CORE", core) + &item("LICENSE", license);
    std::fs::write(&out, text).expect("writing bundled_d3d12.rs");
}

/// `LEVIAK_NATIVE_DIR=<folder>`: `leviak_native.dll` and `leviak-native.exe`, built from `native/`, go into the program with their BLAKE3; a start writes
/// them to `native\` beside itself (`src/native/parts.rs`). Without the variable none are carried; with it, one that is missing fails the build.
/// `LEVIAK_NATIVE_LIST=<file>`, the same for the list of the engine's pipelines that `darner pipeline-list --carry` made.
fn bundle_native() {
    println!("cargo:rerun-if-env-changed=LEVIAK_NATIVE_DIR");
    println!("cargo:rerun-if-env-changed=LEVIAK_NATIVE_LIST");
    let mut text = String::from("pub static PARTS: &[Part] = &[\n");
    if let Some(dir) = std::env::var_os("LEVIAK_NATIVE_DIR").filter(|d| !d.is_empty()).map(PathBuf::from) {
        for name in ["leviak_native.dll", "leviak-native.exe"] {
            let file = dir.join(name);
            println!("cargo:rerun-if-changed={}", file.display());
            let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("LEVIAK_NATIVE_DIR: {}: {e}", file.display()));
            let packed = pack(&file, &format!("{name}.z"));
            text.push_str(&format!("    Part {{ name: {name:?}, hash: \"{}\", packed: include_bytes!({:?}) }},\n", blake3::hash(&bytes), packed));
        }
    }
    text.push_str("];\n");
    text.push_str("pub static GIVEN: Option<Part> = ");
    match std::env::var_os("LEVIAK_NATIVE_LIST").filter(|file| !file.is_empty()).map(PathBuf::from) {
        Some(file) => {
            println!("cargo:rerun-if-changed={}", file.display());
            let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("LEVIAK_NATIVE_LIST: {}: {e}", file.display()));
            assert!(bytes.starts_with(b"VICPSOS1"), "LEVIAK_NATIVE_LIST: {} is no list of pipelines", file.display());
            let packed = pack(&file, "render.pipelines.z");
            text.push_str(&format!("Some(Part {{ name: \"render.pipelines\", hash: \"{}\", packed: include_bytes!({:?}) }});\n", blake3::hash(&bytes), packed));
        }
        None => text.push_str("None;\n"),
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("bundled_native.rs");
    std::fs::write(&out, text).expect("writing bundled_native.rs");
}
