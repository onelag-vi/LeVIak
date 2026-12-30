//! The FSR multi-frame generation shim (`MFG_DLL`), built from the sources beside this file and the stock pass190
//! shaders of AMD's frame generation DLL, which the FSR step fetches: the shaders it edits stay AMD's, cut from the
//! user's own copy rather than carried here.

use std::fs;
use std::path::Path;
use std::process::Command;

use leviak_hle::modules::fidelityfx::{FRAMEGEN_DLL, MFG_DLL};

use super::tool::{self, tool};
use crate::run::Reporter;
use crate::run::failure::{At, Failure};

const SOURCES: [(&str, &str); 3] = [
    ("shim_vk.c", include_str!("mfg/shim_vk.c")),
    ("build_variants_vk.py", include_str!("mfg/build_variants_vk.py")),
    ("make_pass190_spv.py", include_str!("mfg/make_pass190_spv.py")),
];

#[cfg_attr(windows, allow(dead_code))]
const BUILD: &[tool::Need] = &[
    tool("python3", "python", "python3", "python3"),
    tool("spirv-as", "spirv-tools", "spirv-tools", "spirv-tools"),
    tool("x86_64-w64-mingw32-gcc", "mingw-w64-gcc", "mingw64-gcc", "gcc-mingw-w64-x86-64"),
    tool::header("vulkan/vulkan.h", "vulkan-headers", "vulkan-headers", "libvulkan-dev"),
];

/// Beside the shim: the sources it was built from, so a change to them builds it again.
const STAMP: &str = "amd_fidelityfx_framegeneration_vk_mfg.source";

fn source() -> String {
    tool::sha1(&SOURCES.map(|(_, text)| text.as_bytes()))
}

pub fn installed(dir: &Path) -> bool {
    dir.join(MFG_DLL).is_file() && fs::read_to_string(dir.join(STAMP)).is_ok_and(|stamp| stamp == source())
}

// On Windows the build returns early through `build_windows`; the rest is the Linux build.
#[cfg_attr(windows, allow(unreachable_code))]
pub fn build(dir: &Path, reporter: &Reporter) -> Result<(), Failure> {
    if installed(dir) {
        reporter.note(&format!("FSR multi-frame generation: current in {}", dir.display()));
        return Ok(());
    }
    #[cfg(windows)]
    return build_windows(dir, reporter);
    #[cfg(not(windows))]
    tool::require("FSR multi-frame generation", BUILD)?;
    let temp = tempfile::tempdir_in(dir).at(dir.display())?;
    let work = temp.path();
    reporter.installing("Building FSR multi-frame generation…");
    for (name, text) in SOURCES {
        fs::write(work.join(name), text).at(name)?;
    }
    // The system's Vulkan headers, alone: mingw must not see the rest of the host's include directory.
    // shortcut: assumes the headers in /usr/include, where every distro the BUILD packages name puts them.
    let include = work.join("include");
    fs::create_dir(&include).at(include.display())?;
    for headers in ["vulkan", "vk_video"] {
        crate::host::link_folder(&Path::new("/usr/include").join(headers), &include.join(headers)).at(headers)?;
    }
    let run = |cmd: &mut Command| tool::shows(cmd.current_dir(work), reporter).map_err(Failure::Build);
    run(Command::new("python3").arg("build_variants_vk.py").arg(dir.join(FRAMEGEN_DLL)).arg("."))?;
    run(Command::new("x86_64-w64-mingw32-gcc").args([
        "-O2", "-std=c11", "-isystem", "include", "-ffreestanding", "-fno-stack-protector", "-fno-builtin",
        "-mno-stack-arg-probe", "-shared", "-nostdlib", "-Wl,-e,DllMain", "-o", MFG_DLL, "shim_vk.c", "-lkernel32",
    ]))?;
    fs::rename(work.join(MFG_DLL), dir.join(MFG_DLL)).at(MFG_DLL)?;
    fs::write(dir.join(STAMP), source()).at(STAMP)
}

/// On Windows: the same shim, built by MSVC's `cl` with the Vulkan SDK's headers and spirv tools.
#[cfg(windows)]
fn build_windows(dir: &Path, reporter: &Reporter) -> Result<(), Failure> {
    let step = "FSR multi-frame generation";
    let kit = tool::windows::kit(step)?;
    let python = tool::windows::python(&kit)
        .ok_or_else(|| Failure::Requirement(format!("{step}: needs Python 3 from python.org on PATH")))?;
    let temp = tempfile::tempdir_in(dir).at(dir.display())?;
    let work = temp.path();
    reporter.installing("Building FSR multi-frame generation…");
    for (name, text) in SOURCES {
        fs::write(work.join(name), text).at(name)?;
    }
    let run = |mut cmd: Command| tool::shows(cmd.current_dir(work), reporter).map_err(Failure::Build);
    let mut variants = kit.command(&python.to_string_lossy());
    variants.arg("build_variants_vk.py").arg(dir.join(FRAMEGEN_DLL)).arg(".");
    run(variants)?;
    let mut cl = kit.command("cl");
    cl.args(["/nologo", "/O2", "/GS-", "/Gs1000000", "/Zl", "/std:c11", "/LD", "/I"])
        .arg(kit.vulkan.join("Include"))
        .args(["shim_vk.c", "/link", "/NODEFAULTLIB", "/ENTRY:DllMain", "kernel32.lib"])
        .arg(format!("/OUT:{MFG_DLL}"));
    run(cl)?;
    fs::rename(work.join(MFG_DLL), dir.join(MFG_DLL)).at(MFG_DLL)?;
    fs::write(dir.join(STAMP), source()).at(STAMP)
}
