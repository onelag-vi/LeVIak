use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::run::Event;
use crate::run::Reporter;
use crate::run::child::{self, Tracked};
use crate::run::failure::{Failure, MissingPackages};
use crate::run::plan::on_path;

const TAIL: usize = 30;

pub struct Need {
    what: &'static str,
    kind: Kind,
    arch: &'static str,
    fedora: &'static str,
    debian: &'static str,
}

enum Kind {
    Tool,
    Module,
    Library,
    Header,
}

pub const fn tool(what: &'static str, arch: &'static str, fedora: &'static str, debian: &'static str) -> Need {
    Need { what, kind: Kind::Tool, arch, fedora, debian }
}

pub const fn module(what: &'static str, arch: &'static str, fedora: &'static str, debian: &'static str) -> Need {
    Need { what, kind: Kind::Module, arch, fedora, debian }
}

/// A shared library the linker must find (`lib<what>.so`), checked via `pkg-config` or `cc -print-file-name`:
/// Fedora splits `vulkan-loader-devel` from `vulkan-headers` and `vulkan-loader`, and a host without `pkg-config`
/// still has `cc` to probe the unversioned `.so` symlink.
pub const fn library(what: &'static str, arch: &'static str, fedora: &'static str, debian: &'static str) -> Need {
    Need { what, kind: Kind::Library, arch, fedora, debian }
}

/// A C header the system compiler must find, for builds that include it without asking pkg-config:
/// on Arch the `vulkan` pkg-config module comes with the loader while the headers are a package of their own.
pub const fn header(what: &'static str, arch: &'static str, fedora: &'static str, debian: &'static str) -> Need {
    Need { what, kind: Kind::Header, arch, fedora, debian }
}

impl Need {
    fn there(&self, config: &PkgConfig) -> bool {
        match self.kind {
            Kind::Tool => on_path(self.what),
            Kind::Module => {
                let mut probe = Command::new("pkg-config");
                config.apply(&mut probe);
                !on_path("pkg-config") || quiet(probe.args(["--exists", self.what]))
            }
            Kind::Library => has_library(self.what),
            Kind::Header => !on_path("cc") || compiles(&format!("#include <{}>\n", self.what)),
        }
    }
}

fn resolved_library(soname: &str, output: &str) -> bool {
    let path = output.trim();
    !path.is_empty() && path != soname && Path::new(path).is_file()
}

fn cc_finds_library(name: &str) -> bool {
    let soname = format!("lib{name}.so");
    Command::new("cc")
        .arg(format!("-print-file-name={soname}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| {
            out.status.success()
                && resolved_library(&soname, &String::from_utf8_lossy(&out.stdout))
        })
}

fn has_library(name: &str) -> bool {
    let pkg = on_path("pkg-config");
    let cc = on_path("cc");
    if !pkg && !cc {
        return true;
    }
    (pkg && quiet(Command::new("pkg-config").args(["--exists", name])))
        || (cc && cc_finds_library(name))
}

fn quiet(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn compiles(source: &str) -> bool {
    let Ok(mut child) = Command::new("cc")
        .args(["-fsyntax-only", "-x", "c", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let written = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(source.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}

#[cfg_attr(test, derive(Debug, Clone, Copy, PartialEq, Eq))]
pub(super) enum Distro {
    Arch,
    Fedora,
    Debian,
    Immutable,
}

pub(crate) const IMMUTABLE_DISTROBOX_NOTE: &str = "Run LeVIak in a Distrobox (install.sh sets one up).";

fn os_release_values<'a>(text: &'a str, key: &str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(move |line| {
            let line = line.trim();
            if line.starts_with('#') {
                return None;
            }
            let (name, value) = line.split_once('=')?;
            (name.trim() == key).then(|| value.trim().trim_matches(['"', '\'']))
        })
        .flat_map(str::split_whitespace)
}

pub(crate) fn in_container() -> bool {
    Path::new("/run/.containerenv").exists() || Path::new("/.dockerenv").exists()
}

pub(crate) fn is_immutable_host(os_release: &str, ostree_booted: bool, contained: bool) -> bool {
    !contained
        && (ostree_booted || os_release_values(os_release, "ID").any(|id| matches!(id, "steamos" | "bazzite")))
}

fn detect_distro(os_release: &str, ostree_booted: bool, contained: bool) -> Option<Distro> {
    if is_immutable_host(os_release, ostree_booted, contained) {
        return Some(Distro::Immutable);
    }
    os_release_values(os_release, "ID")
        .chain(os_release_values(os_release, "ID_LIKE"))
        .find_map(|id| match id {
            "arch" | "cachyos" | "manjaro" | "endeavouros" => Some(Distro::Arch),
            "fedora" | "nobara" | "rhel" | "centos" => Some(Distro::Fedora),
            "debian" | "ubuntu" | "linuxmint" | "pop" => Some(Distro::Debian),
            _ => None,
        })
}

fn distro() -> Option<Distro> {
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let ostree_booted = Path::new("/run/ostree-booted").exists();
    detect_distro(&text, ostree_booted, in_container())
}

fn packages(lacking: &[&Need], of: fn(&Need) -> &'static str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in lacking.iter().flat_map(|need| of(need).split_whitespace()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(" ")
}

pub(super) fn missing_for(lacking: &[&Need], distro: Option<Distro>) -> Option<MissingPackages> {
    if lacking.is_empty() {
        return None;
    }
    let what: Vec<&str> = lacking.iter().map(|need| need.what).collect();
    let arch = packages(lacking, |need| need.arch);
    let fedora = packages(lacking, |need| need.fedora);
    let debian = packages(lacking, |need| need.debian);
    let command = match distro {
        Some(Distro::Arch) => Some(format!("sudo pacman -S --needed {arch}")),
        Some(Distro::Fedora) => Some(format!("sudo dnf install {fedora}")),
        Some(Distro::Debian) => Some(format!("sudo apt install {debian}")),
        Some(Distro::Immutable) | None => None,
    };
    let note = matches!(distro, Some(Distro::Immutable)).then(|| IMMUTABLE_DISTROBOX_NOTE.to_owned());
    let names = what.join(", ");
    let install = note.as_deref().or(command.as_deref()).map_or_else(
        || format!("Arch: {arch}\n  Fedora: {fedora}\n  Debian or Ubuntu: {debian}"),
        str::to_owned,
    );
    Some(MissingPackages {
        message: format!("install first: {names}\n  {install}"),
        names,
        command,
        note,
    })
}

pub(super) enum PkgConfig {
    Inherited,
    SystemWithExtras,
    System,
}

impl PkgConfig {
    pub(super) fn paths(&self) -> Vec<PathBuf> {
        match (self, std::env::var_os("PKG_CONFIG_PATH")) {
            (Self::System, _) | (_, None) => Vec::new(),
            (_, Some(paths)) => std::env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()).collect(),
        }
    }

    pub(super) fn apply(&self, command: &mut Command) {
        if !matches!(self, Self::Inherited) {
            command.env_remove("PKG_CONFIG_LIBDIR");
        }
        if matches!(self, Self::System) {
            command.env_remove("PKG_CONFIG_PATH");
        }
    }
}

fn check(needs: &[Need]) -> Result<PkgConfig, MissingPackages> {
    let missing = |config: &PkgConfig| needs.iter().filter(|need| !need.there(config)).collect::<Vec<_>>();
    let mut config = PkgConfig::Inherited;
    let mut lacking = missing(&config);
    for (name, candidate) in [("PKG_CONFIG_LIBDIR", PkgConfig::SystemWithExtras), ("PKG_CONFIG_PATH", PkgConfig::System)] {
        if !lacking.iter().any(|need| matches!(need.kind, Kind::Module)) {
            break;
        }
        if std::env::var_os(name).is_some() {
            let absent = missing(&candidate);
            if absent.len() < lacking.len() {
                config = candidate;
                lacking = absent;
            }
        }
    }
    match missing_for(&lacking, distro()) {
        Some(missing) => Err(missing),
        None => Ok(config),
    }
}

pub fn missing(needs: &[Need]) -> Option<String> {
    check(needs).err().map(|missing| missing.message)
}

pub(super) fn require(step: &str, needs: &[Need]) -> Result<PkgConfig, Failure> {
    check(needs).map_err(|mut missing| {
        missing.message = format!("{step}: {}", missing.message);
        Failure::Packages(Box::new(missing))
    })
}

fn spawn(command: &mut Command, reporter: &Reporter) -> std::io::Result<(std::process::Child, Option<Tracked>)> {
    if !reporter.listens() {
        return Ok((command.spawn()?, None));
    }
    let (child, group) = crate::host::spawn(command, &[])?;
    let tracked = child::track(&group);
    Ok((child, Some(tracked)))
}

fn shown(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|word| word.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn output(command: Command) -> Result<String, String> {
    bytes(command).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
}

pub fn bytes(mut command: Command) -> Result<Vec<u8>, String> {
    let shown = shown(&command);
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{shown}: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!("{shown}: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

pub fn status(mut command: Command, reporter: &Reporter) -> std::io::Result<std::process::ExitStatus> {
    status_of(&mut command, reporter)
}

fn status_of(command: &mut Command, reporter: &Reporter) -> std::io::Result<std::process::ExitStatus> {
    command.stdin(Stdio::null());
    if reporter.listens() {
        let (mut output, sink) = std::io::pipe()?;
        command.stdout(sink.try_clone()?).stderr(sink);
        let spawned = spawn(command, reporter);
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let (mut child, _tracked) = spawned?;
        let mut chunk = [0u8; 4096];
        while let Ok(read @ 1..) = output.read(&mut chunk) {
            reporter.output(&chunk[..read]);
        }
        child.wait()
    } else {
        command.status()
    }
}

pub fn shows(command: &mut Command, reporter: &Reporter) -> Result<(), String> {
    let shown = shown(command);
    if !reporter.listens() {
        command.stdout(Stdio::from(std::io::stderr()));
    }
    let status = status_of(command, reporter).map_err(|error| format!("{shown}: {error}"))?;
    if status.success() { Ok(()) } else { Err(format!("{shown}: {status}")) }
}

fn ninja_step(line: &str) -> Option<(u64, u64)> {
    let (step, _) = line.strip_prefix('[')?.split_once(']')?;
    let (done, total) = step.split_once('/')?;
    Some((done.parse().ok()?, total.parse().ok()?))
}

pub fn logged(mut command: Command, log: &mut File, what: &'static str, reporter: &Reporter) -> Result<(), String> {
    let shown = shown(&command);
    let failed = |error: std::io::Error| format!("{shown}: {error}");
    let _ = writeln!(log, "$ {shown}");
    reporter.detail(&format!("$ {shown}"));
    let (output, sink) = std::io::pipe().map_err(failed)?;
    command
        .stdin(Stdio::null())
        .stdout(sink.try_clone().map_err(failed)?)
        .stderr(sink);
    let (mut child, _tracked) = spawn(&mut command, reporter).map_err(failed)?;
    drop(command);
    let mut tail = VecDeque::with_capacity(TAIL);
    for line in BufReader::new(output).split(b'\n') {
        let Ok(line) = line else { break };
        let _ = log.write_all(&line).and_then(|()| log.write_all(b"\n"));
        let text = String::from_utf8_lossy(&line).into_owned();
        reporter.detail(&text);
        if let Some((done, total)) = ninja_step(&text) {
            reporter.event(Event::Building { what, done, total });
        }
        if tail.len() == TAIL {
            tail.pop_front();
        }
        tail.push_back(text);
    }
    let status = child.wait().map_err(failed)?;
    if status.success() {
        return Ok(());
    }
    let tail: Vec<String> = tail.into_iter().collect();
    Err(format!("{shown}: {status}\n{}", tail.join("\n")))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut hasher)?;
    Ok(hex(&hasher.finalize()))
}

pub fn sha1(parts: &[&[u8]]) -> String {
    let mut hasher = sha1::Sha1::new();
    for part in parts {
        hasher.update(part);
    }
    hex(&hasher.finalize())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Distro, detect_distro, missing_for, module, resolved_library, tool};

    #[test]
    fn resolved_library_requires_an_existing_resolved_path() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("libvulkan.so");
        fs::write(&lib, b"").unwrap();
        let existing = format!("{}\n", lib.display());
        let missing = format!("{}\n", dir.path().join("missing.so").display());

        let cases = [
            ("empty output", "", false),
            ("echoed soname when not found", "libvulkan.so\n", false),
            ("nonexistent path", missing.as_str(), false),
            ("existing library path", existing.as_str(), true),
        ];
        for (name, output, want) in cases {
            assert_eq!(resolved_library("libvulkan.so", output), want, "{name}");
        }
    }

    #[test]
    fn detect_distro_treats_immutable_hosts_as_immutable_outside_containers() {
        let cases = [
            ("bazzite host with ostree", "ID=bazzite\nID_LIKE=\"fedora\"\n", true, false, Some(Distro::Immutable)),
            ("bazzite host without ostree marker", "ID=bazzite\nID_LIKE=\"fedora\"\n", false, false, Some(Distro::Immutable)),
            ("fedora kinoite host", "ID=fedora\nVARIANT_ID=kinoite\n", true, false, Some(Distro::Immutable)),
            ("ostree host without os-release", "", true, false, Some(Distro::Immutable)),
            ("steamos host", "ID=steamos\nID_LIKE=arch\n", false, false, Some(Distro::Immutable)),
            ("steamos with ID_LIKE before ID", "ID_LIKE=arch\nID=steamos\n", false, false, Some(Distro::Immutable)),
            ("mutable fedora host", "ID=fedora\n", false, false, Some(Distro::Fedora)),
            ("mutable nobara host", "ID=nobara\nID_LIKE=\"fedora\"\n", false, false, Some(Distro::Fedora)),
            ("fedora container on ostree host", "ID=fedora\n", true, true, Some(Distro::Fedora)),
            ("arch distrobox on immutable host", "ID=arch\n", false, true, Some(Distro::Arch)),
            ("mutable ubuntu host", "ID=ubuntu\nID_LIKE=debian\n", false, false, Some(Distro::Debian)),
            ("unknown distro", "ID=nixos\n", false, false, None),
            ("commented immutable id ignored", "# ID=bazzite\nID=fedora\n", false, false, Some(Distro::Fedora)),
        ];
        for (name, os_release, ostree_booted, contained, want) in cases {
            assert_eq!(detect_distro(os_release, ostree_booted, contained), want, "{name}");
        }
    }

    #[test]
    fn missing_for_omits_package_manager_command_on_immutable_hosts() {
        let needs = [
            tool("c++", "gcc", "gcc-c++", "g++"),
            module("wayland-client >= 1.18", "wayland", "wayland-devel", "libwayland-dev"),
        ];
        let lacking: Vec<_> = needs.iter().collect();

        let immutable = missing_for(&lacking, Some(Distro::Immutable)).unwrap();
        assert_eq!(immutable.command, None);
        assert!(immutable.note.as_deref().is_some_and(|note| note.contains("Distrobox")));
        assert!(!immutable.message.contains("dnf") && !immutable.message.contains("pacman") && !immutable.message.contains("apt"));
        assert!(immutable.message.contains("Distrobox"));

        let fedora = missing_for(&lacking, Some(Distro::Fedora)).unwrap();
        assert_eq!(fedora.command.as_deref(), Some("sudo dnf install gcc-c++ wayland-devel"));
        assert_eq!(fedora.note, None);

        let arch = missing_for(&lacking, Some(Distro::Arch)).unwrap();
        assert_eq!(arch.command.as_deref(), Some("sudo pacman -S --needed gcc wayland"));
        assert_eq!(arch.note, None);

        let unknown = missing_for(&lacking, None).unwrap();
        assert_eq!(unknown.command, None);
        assert_eq!(unknown.note, None);
    }
}

/// What building needs on Windows beyond `PATH`: MSVC's environment, as Visual Studio's `vcvars64.bat` sets it (found
/// by `vswhere`), with the Vulkan SDK's tools in front, and where the SDK's headers are.
#[cfg(windows)]
pub mod windows {
    use std::ffi::OsString;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;

    use crate::run::failure::Failure;

    pub struct Kit {
        pub env: Vec<(OsString, OsString)>,
        /// The Vulkan SDK's folder (`VULKAN_SDK`): `Include`, `Bin`, `Lib`.
        pub vulkan: PathBuf,
    }

    impl Kit {
        /// `program` with this environment.
        pub fn command(&self, program: &str) -> Command {
            let mut command = Command::new(self.find(program).unwrap_or_else(|| program.into()));
            command.env_clear().envs(self.env.iter().map(|(k, v)| (k, v)));
            command
        }

        /// `program` as this environment's `PATH` finds it (`.exe` added).
        pub fn find(&self, program: &str) -> Option<PathBuf> {
            let path = self.env.iter().find(|(k, _)| k.eq_ignore_ascii_case("PATH")).map(|(_, v)| v.clone())?;
            let name = if program.ends_with(".exe") { program.to_owned() } else { format!("{program}.exe") };
            std::env::split_paths(&path).map(|dir| dir.join(&name)).find(|file| file.is_file())
        }
    }

    pub fn kit(step: &str) -> Result<Kit, Failure> {
        let vulkan = std::env::var_os("VULKAN_SDK")
            .map(PathBuf::from)
            .filter(|sdk| sdk.join("Include/vulkan/vulkan.h").is_file())
            .ok_or_else(|| Failure::Requirement(format!("{step}: needs the Vulkan SDK (vulkan.lunarg.com), installed with VULKAN_SDK set")))?;
        let studio = visual_studio().ok_or_else(|| {
            Failure::Requirement(format!(
                "{step}: needs Visual Studio or its Build Tools with \"Desktop development with C++\" (MSVC, CMake)"
            ))
        })?;
        let vcvars = studio.join(r"VC\Auxiliary\Build\vcvars64.bat");
        let output = Command::new("cmd")
            .raw_arg(format!("/d /s /c \"call \"{}\" >nul 2>nul & set\"", vcvars.display()))
            .output()
            .map_err(|error| Failure::Requirement(format!("{step}: {}: {error}", vcvars.display())))?;
        if !output.status.success() {
            return Err(Failure::Requirement(format!("{step}: {} failed", vcvars.display())));
        }
        let mut env: Vec<(OsString, OsString)> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        // The SDK's glslangValidator and spirv tools, and Visual Studio's own CMake and Ninja, ahead of the rest.
        let cmake = studio.join(r"Common7\IDE\CommonExtensions\Microsoft\CMake");
        let front = [vulkan.join("Bin"), cmake.join(r"CMake\bin"), cmake.join("Ninja")];
        for (key, value) in env.iter_mut().filter(|(k, _)| k.eq_ignore_ascii_case("PATH")) {
            let rest: Vec<PathBuf> = std::env::split_paths(value).collect();
            *value = std::env::join_paths(front.iter().cloned().chain(rest)).unwrap_or_else(|_| value.clone());
            let _ = key;
        }
        let kit = Kit { env, vulkan };
        if kit.find("cl").is_none() {
            return Err(Failure::Requirement(format!("{step}: Visual Studio has no MSVC compiler (cl.exe)")));
        }
        Ok(kit)
    }

    fn visual_studio() -> Option<PathBuf> {
        let base = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from)?;
        let vswhere = base.join(r"Microsoft Visual Studio\Installer\vswhere.exe");
        let output = Command::new(vswhere)
            .args(["-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"])
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&output.stdout).lines().next()?.trim().to_owned();
        (!path.is_empty()).then(|| PathBuf::from(path)).filter(|p| p.is_dir())
    }

    /// A Python 3 to run setup's scripts: `python`, as the python.org installer puts it on `PATH` (Windows' own
    /// `python3` is a shortcut to the Store).
    pub fn python(kit: &Kit) -> Option<PathBuf> {
        kit.find("python").filter(|p| !p.to_string_lossy().contains("WindowsApps"))
    }
}
