use std::collections::BTreeMap;
use std::fs::File;
use std::io::{PipeReader, PipeWriter};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::Serialize;

use super::failure::{At, Failure};
use super::vkbasalt::{self, Filter};
use crate::host::{self, Raw};

const DRIVER_PREFIXES: [&str; 5] = ["RADV_", "ACO_", "MESA_", "AMD_", "__GL_"];
const DRIVER_VARIABLES: [&str; 12] = [
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_ADD_DRIVER_FILES",
    "VK_INSTANCE_LAYERS",
    "VK_LOADER_DRIVERS_SELECT",
    "VK_LOADER_DRIVERS_DISABLE",
    "VK_LOADER_LAYERS_ENABLE",
    "VK_LOADER_LAYERS_DISABLE",
    "MANGOHUD",
    "MANGOHUD_CONFIG",
    "MANGOHUD_CONFIGFILE",
    "DISABLE_MANGOHUD",
];

pub fn driver_variable(key: &str) -> bool {
    DRIVER_PREFIXES.iter().any(|prefix| key.starts_with(prefix)) || DRIVER_VARIABLES.contains(&key)
}

pub(crate) fn clear_driver_env(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(driver_variable) {
            command.env_remove(key);
        }
    }
}

pub struct Unit {
    pub name: String,
    pub memory_mib: u64,
    pub swap: crate::settings::Memory,
    pub stop_within_s: Option<u32>,
}

pub struct Spec<H> {
    pub unit: Option<Unit>,
    pub exe: PathBuf,
    pub command: &'static str,
    pub env: BTreeMap<String, String>,
    pub handoff: H,
    pub channel: bool,
    pub inherit: Vec<Raw>,
    pub tail: Vec<String>,
}

pub struct Prepared {
    pub command: Command,
    /// What the child inherits, for [`host::spawn`].
    pub inherited: Vec<Raw>,
    pub files: Vec<File>,
    pub note: Option<&'static str>,
    pub channel: Option<(PipeReader, PipeWriter)>,
}

impl<H: Serialize> Spec<H> {
    pub fn prepare(&self) -> Result<Prepared, Failure> {
        let bytes = serde_json::to_vec(&self.handoff).map_err(|error| Failure::Tool(format!("the handoff: {error}")))?;
        let handoff = host::nameless(&bytes).at("the handoff")?;
        let channel = if self.channel { Some(std::io::pipe().at("a pipe")?) } else { None };
        let mut command = match &self.unit {
            Some(unit) => {
                // A missing program would look like a child that started and died
                // because the process we spawn here is the scope manager.
                if !self.exe.try_exists().at(self.exe.display())? {
                    return Err(Failure::Tool("Restart LeVIak because its executable is no longer available.".into()));
                }
                let mut command = Command::new("systemd-run");
                command
                    .args(["--user", "--scope", "--collect", "--quiet", "--unit", &unit.name])
                    .args(["-p", &format!("MemoryMax={}M", unit.memory_mib)])
                    .args(["-p", &format!("MemorySwapMax={}M", unit.swap.mib())]);
                if let Some(seconds) = unit.stop_within_s {
                    command.args(["-p", &format!("TimeoutStopSec={seconds}")]);
                }
                command.arg("--").arg(&self.exe);
                command
            }
            None => Command::new(&self.exe),
        };
        command.arg(self.command).arg("--handoff-fd").arg(host::raw(&handoff).to_string());
        let mut inherited = vec![host::raw(&handoff)];
        inherited.extend(&self.inherit);
        if let Some((_, writer)) = &channel {
            command.arg("--channel-fd").arg(host::raw(writer).to_string());
            inherited.push(host::raw(writer));
        }
        if !self.tail.is_empty() {
            command.arg("--").args(&self.tail);
        }
        clear_driver_env(&mut command);
        command.envs(&self.env).stdin(Stdio::null());
        #[cfg_attr(windows, expect(unused_mut, reason = "vkBasalt is not there"))]
        let mut files = vec![handoff];
        let mut note = None;
        if self.command == "title" && let Some(filter) = vkbasalt::filtered(&self.env) {
            match filter {
                Filter::Disable => {
                    command.env_remove("ENABLE_VKBASALT");
                }
                #[cfg(windows)]
                Filter::Keep(_) => {}
                #[cfg(not(windows))]
                Filter::Keep(config) => {
                    let file = host::nameless(config.as_bytes()).at("the vkBasalt settings")?;
                    let raw = host::raw(&file);
                    inherited.push(raw);
                    command.env("VKBASALT_CONFIG_FILE", format!("/proc/self/fd/{raw}"));
                    files.push(file);
                }
            }
            note = Some("Missing vkBasalt effects will be skipped.");
        }
        Ok(Prepared { command, inherited, files, note, channel })
    }
}

pub fn shown(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))] // scopes are systemd's
    #[test]
    fn a_removed_program_cannot_start_a_scope() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("leviak");
        std::os::unix::fs::symlink(std::env::current_exe().unwrap(), &exe).unwrap();
        let spec = Spec {
            unit: Some(Unit {
                name: "shaders".into(),
                memory_mib: 1024,
                swap: crate::settings::Memory::from_mib(0),
                stop_within_s: None,
            }),
            exe,
            command: "step",
            env: Default::default(),
            handoff: (),
            channel: true,
            inherit: Vec::new(),
            tail: Vec::new(),
        };

        let prepared = spec.prepare().unwrap();
        assert!(prepared.command.get_args().any(|arg| arg == spec.exe));
        std::fs::remove_file(&spec.exe).unwrap();
        assert!(matches!(spec.prepare(), Err(Failure::Tool(_))));
    }
}
