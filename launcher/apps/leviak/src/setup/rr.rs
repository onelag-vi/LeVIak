use super::sdk::{self, Download, FSR};
use super::tool::{self, tool};
use crate::run::Reporter;
use crate::run::failure::{At, Failure};
use leviak_gpu::external::rr::{DLL, LIB, SHA};
use std::fs;
use std::path::Path;
use std::process::Command;

#[cfg_attr(windows, allow(dead_code))]
const BUILD: &[tool::Need] = &[
    tool("curl", "curl", "curl", "curl"),
    tool("patch", "patch", "patch", "patch"),
    tool("tar", "tar", "tar", "tar"),
    tool("cmake", "cmake", "cmake", "cmake"),
    tool("ninja", "ninja", "ninja-build", "ninja-build"),
    tool("c++", "gcc", "gcc-c++", "g++"),
    tool("glslangValidator", "glslang", "glslang", "glslang-tools"),
    tool::library(
        "vulkan",
        "vulkan-icd-loader",
        "vulkan-loader-devel",
        "libvulkan-dev",
    ),
    tool::header(
        "vulkan/vulkan.h",
        "vulkan-headers",
        "vulkan-headers",
        "libvulkan-dev",
    ),
];

const SOURCES: &[(&str, &str)] = &[
    ("rdna4.patch", include_str!("rr/rdna4.patch")),
    ("CMakeLists.txt", include_str!("rr/CMakeLists.txt")),
    ("denoiser.cpp", include_str!("rr/denoiser.cpp")),
    ("dx12.hpp", include_str!("rr/dx12.hpp")),
    ("commands.hpp", include_str!("rr/commands.hpp")),
    ("pipeline.hpp", include_str!("rr/pipeline.hpp")),
    ("resources.hpp", include_str!("rr/resources.hpp")),
    ("prepare.comp", include_str!("rr/prepare.comp")),
    ("compose.comp", include_str!("rr/compose.comp")),
    ("diffuse.comp", include_str!("rr/diffuse.comp")),
    ("light.glsl", include_str!("rr/light.glsl")),
    ("surface.glsl", include_str!("rr/surface.glsl")),
    ("shadow.comp", include_str!("rr/shadow.comp")),
    ("visibility.comp", include_str!("rr/visibility.comp")),
];

const ARCHIVES: &[(&str, &str, &str, &str)] = &[
    (
        "HansKristian-Work/dxil-spirv",
        "53aac41815f8203dff4e081969438ed5063dbff3",
        "c44afc2acdefcfa9cef106eb93bdecc62c768f86467d132d57ff3066d0d5494e",
        "dxil-spirv",
    ),
    (
        "KhronosGroup/SPIRV-Headers",
        "c63848ecf2200425511319fd8bf2c17b751e501e",
        "e62af3ae847d3dd4b4cf87ee70a3180bd527594c9f18c20f7434224a2ab20139",
        "dxil-spirv/third_party/spirv-headers",
    ),
    (
        "doitsujin/dxbc-spirv",
        "d82d9eaa6cab5c7277a6839f328e1b4d2f146894",
        "3ff8a9c75845a9b9f3dd0f4fdb82fdbe9d8ee24a31cc6f13473ee62945966022",
        "dxil-spirv/subprojects/dxbc-spirv",
    ),
];

const HEADERS: &[(&str, &str)] = &[
    (
        "api/include/ffx_api.h",
        "4d9dcf243ef5efbf03340a02f16b51a22053243a22e8a9a0b3ce91c26982b4bf",
    ),
    (
        "api/include/ffx_api_types.h",
        "53f07c113a9ba493f297656e4481b6539aed0afc9f3cc8da682aa477d270c46c",
    ),
    (
        "denoisers/include/ffx_denoiser.h",
        "64deddd5482a302903b06d1a319b83e66d1792f493447204a2356de2d48f3ca5",
    ),
];

const STAMP: &str = "ray-regeneration.source";

fn header(&(path, digest): &(&str, &'static str)) -> Download {
    Download {
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        url: format!("{FSR}/{path}"),
        sha256: digest,
    }
}

fn library() -> Download {
    Download {
        name: DLL.to_owned(),
        url: format!("{FSR}/signedbin/{DLL}"),
        sha256: SHA,
    }
}

fn license() -> Download {
    Download {
        name: "license.md".to_owned(),
        url: format!("{FSR}/docs/license.md"),
        sha256: sdk::FSR_LICENSE,
    }
}

fn archive(&(repo, revision, hash, target): &(&str, &str, &'static str, &str)) -> Download {
    Download {
        name: format!("{}.tar.gz", target.rsplit('/').next().unwrap_or(target)),
        url: format!("https://codeload.github.com/{repo}/tar.gz/{revision}"),
        sha256: hash,
    }
}

pub fn downloads() -> Vec<Download> {
    HEADERS
        .iter()
        .map(header)
        .chain([library(), license()])
        .chain(ARCHIVES.iter().map(archive))
        .collect()
}

fn source() -> String {
    let parts: Vec<_> = SOURCES
        .iter()
        .map(|(_, s)| s.as_bytes())
        .chain(ARCHIVES.iter().map(|a| a.2.as_bytes()))
        .chain(HEADERS.iter().map(|h| h.1.as_bytes()))
        .collect();
    tool::sha1(&parts)
}

pub fn installed(dir: &Path) -> bool {
    dir.join(LIB).is_file()
        && dir.join("license.md").is_file()
        && sdk::verified(&dir.join(DLL), SHA)
        && fs::read_to_string(dir.join(STAMP)).is_ok_and(|s| s == source())
}

pub fn build(dir: &Path, reporter: &Reporter) -> Result<(), Failure> {
    if installed(dir) {
        return Ok(());
    }
    #[cfg(not(windows))]
    tool::require("AMD Ray Regeneration", BUILD)?;
    #[cfg(windows)]
    let kit = tool::windows::kit("AMD Ray Regeneration")?;
    // A program with what building needs: on Windows MSVC's environment, CMake and Ninja; on Linux the system's.
    let program = |name: &str| -> Command {
        #[cfg(windows)]
        return kit.command(name);
        #[cfg(not(windows))]
        Command::new(name)
    };
    fs::create_dir_all(dir).at(dir.display())?;
    let temp = tempfile::tempdir_in(dir).at(dir.display())?;
    let work = temp.path();
    reporter.installing("Downloading AMD Ray Regeneration…");
    for entry in HEADERS {
        let file = work.join(entry.0);
        fs::create_dir_all(file.parent().unwrap()).at(entry.0)?;
        let source = header(entry);
        sdk::fetch(&source.url, source.sha256, &file, reporter)?;
    }
    for (source, name) in [(library(), DLL), (license(), "license.md")] {
        sdk::fetch(&source.url, source.sha256, &work.join(name), reporter)?;
    }
    let run =
        |cmd: &mut Command| tool::shows(cmd.current_dir(work), reporter).map_err(Failure::Build);
    for entry in ARCHIVES {
        let target = entry.3;
        let source = archive(entry);
        fs::create_dir_all(work.join(target)).at(target)?;
        sdk::fetch(
            &source.url,
            source.sha256,
            &work.join("source.tar.gz"),
            reporter,
        )?;
        run(program("tar").args([
            "xzf",
            "source.tar.gz",
            "--strip-components=1",
            "-C",
            target,
        ]))?;
    }
    reporter.installing("Building AMD Ray Regeneration…");
    for (name, text) in SOURCES {
        fs::write(work.join(name), text).at(name)?;
    }
    // GNU patch: on Windows the one Git for Windows carries (`usr\bin\patch.exe`), which is on `PATH` only in Git's
    // own shell. `git apply` refuses this patch where GNU patch places it exactly.
    #[cfg(windows)]
    let mut patch = Command::new(gnu_patch().ok_or_else(|| {
        Failure::Requirement("AMD Ray Regeneration: needs Git for Windows (its GNU patch)".into())
    })?);
    #[cfg(not(windows))]
    let mut patch = program("patch");
    run(patch.args(["--batch", "--fuzz=0", "-s", "-p1", "-d", "dxil-spirv", "-i", "../rdna4.patch"]))?;
    run(program("cmake").args([
        "-S",
        ".",
        "-B",
        "build",
        "-G",
        "Ninja",
        "-DCMAKE_BUILD_TYPE=Release",
        "-DDXIL_SPIRV_CLI=OFF",
    ]))?;
    run(program("cmake").args(["--build", "build", "--target", "leviak_rr", "-j", "4"]))?;
    for file in [DLL, "license.md"] {
        fs::rename(work.join(file), dir.join(file)).at(file)?;
    }
    fs::rename(work.join("build").join(LIB), dir.join(LIB)).at(LIB)?;
    fs::write(dir.join(STAMP), source()).at(STAMP)
}

/// GNU patch on Windows: on `PATH`, or beside the `git` that is.
#[cfg(windows)]
fn gnu_patch() -> Option<std::path::PathBuf> {
    let on_path = |name: &str| {
        std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|dir| dir.join(name)).find(|f| f.is_file()))
    };
    on_path("patch.exe").or_else(|| {
        let git = on_path("git.exe")?;
        git.ancestors().map(|dir| dir.join(r"usr\bin\patch.exe")).find(|f| f.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::BUILD;
    use crate::setup::tool::{Distro, missing_for};

    #[test]
    fn build_requirements_include_vulkan_loader_and_headers_per_distro() {
        let all: Vec<_> = BUILD.iter().collect();
        let cases: [(&str, Distro, &[&str]); 3] = [
            ("fedora", Distro::Fedora, &["vulkan-loader-devel", "vulkan-headers"]),
            ("arch", Distro::Arch, &["vulkan-icd-loader", "vulkan-headers"]),
            ("debian", Distro::Debian, &["libvulkan-dev"]),
        ];
        for (name, distro, expected) in cases {
            let missing = missing_for(&all, Some(distro)).expect("non-empty BUILD");
            let command = missing.command.as_deref().expect("known distro command");
            let words: Vec<&str> = command.split_whitespace().collect();
            for pkg in expected {
                let count = words.iter().filter(|w| *w == pkg).count();
                assert_eq!(count, 1, "{name}: expected `{pkg}` once in `{command}`");
            }
        }
    }
}
