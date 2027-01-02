//! The PC a session ran on, for the player to tell others how the title runs there: its parts and nothing of the player's.
//! The card, the memory and the system come from the engine's log of that session, the processor from itself.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The engine tells of the PC as it starts.
const WITHIN: usize = 4000;
const LONGEST_LINE: u64 = 64 << 10;
/// Windows 11's first build.
const ELEVEN: u32 = 22000;

/// What is not known is empty, or 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machine {
    pub card: String,
    /// The card's memory and the PC's, in GB as they are sold.
    pub card_memory: u32,
    pub driver: String,
    pub processor: String,
    pub memory: u32,
    pub system: String,
}

/// `name` without the marks and words that tell nothing: `AMD Ryzen 7 5800X 8-Core Processor` is `AMD Ryzen 7 5800X`.
fn tidy(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "");
    let end = [" @ ", " with ", " w/ "].iter().filter_map(|from| name.find(from)).min().unwrap_or(name.len());
    let told = |word: &&str| !matches!(*word, "CPU" | "Processor") && !word.ends_with("-Core");
    name[..end].split_whitespace().filter(told).collect::<Vec<_>>().join(" ")
}

/// A part's name without its maker's, which the rest of it tells already.
pub fn short(name: &str) -> &str {
    ["AMD ", "NVIDIA ", "Intel "].iter().find_map(|maker| name.strip_prefix(maker)).unwrap_or(name)
}

#[cfg(target_arch = "x86_64")]
fn processor() -> String {
    use std::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return String::new();
    }
    let parts = (0x8000_0002..=0x8000_0004).map(__cpuid).flat_map(|part| [part.eax, part.ebx, part.ecx, part.edx]);
    let letters: Vec<u8> = parts.flat_map(u32::to_le_bytes).take_while(|letter| *letter != 0).collect();
    tidy(&String::from_utf8_lossy(&letters))
}

#[cfg(not(target_arch = "x86_64"))]
fn processor() -> String {
    String::new()
}

/// What stands for the Windows of build `build`. Under Wine the build is only what Wine says it is.
fn system(build: u32) -> String {
    #[cfg(windows)]
    if crate::desktop::on_wine() {
        return "Linux (Wine)".to_owned();
    }
    format!("Windows {}", if build >= ELEVEN { 11 } else { 10 })
}

impl Machine {
    /// Takes what `line` of the engine's log says of the PC.
    fn line(&mut self, line: &str) {
        if let Some((_, pc)) = line.split_once(" the PC: ") {
            // Windows keeps a little of the memory for itself, and no PC has an odd number of GB.
            let gib = pc.split_once(" GiB of memory").and_then(|(head, _)| head.rsplit(' ').next()?.parse::<f64>().ok());
            self.memory = gib.map_or(0, |gib| (gib / 2.0).ceil() as u32 * 2);
            let build = pc.split_once("Windows build ").and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
            self.system = build.map(system).unwrap_or_default();
        } else if let Some((_, card)) = line.split_once(" the card: ")
            && let Some((name, rest)) = card.split_once(", ")
            && let Some((mib, rest)) = rest.split_once(" MiB, driver ")
        {
            self.card = tidy(name);
            self.card_memory = mib.parse::<f64>().map_or(0, |mib| (mib / 1024.0).round() as u32);
            self.driver = rest.split(';').next().unwrap_or_default().trim().to_owned();
        }
    }

    /// The PC the engine's `log` tells of.
    pub fn of(log: &Path) -> std::io::Result<Self> {
        let mut input = BufReader::new(std::fs::File::open(log)?);
        let (mut machine, mut line) = (Self::default(), Vec::new());
        for _ in 0..WITHIN {
            line.clear();
            if input.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line)? == 0 {
                break;
            }
            machine.line(&crate::logging::line(String::from_utf8_lossy(&line).trim_end()).text);
            if !machine.card.is_empty() && !machine.system.is_empty() {
                break;
            }
        }
        // A log that says nothing of the PC may be from another one.
        if machine != Self::default() {
            machine.processor = processor();
        }
        Ok(machine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "2027-01-01T00:30:38.1Z  INFO leviak: something else, 12 GiB of memory\n\
        2027-01-01T00:30:38.2Z  INFO leviak_pc::start: the PC: AMD RYZEN 7 5800X 8-CORE, 16 threads, 3800 MHz (2 sticks, 3600 MT/s); 31.9 GiB of memory, 23.0 free, 67.9 with the page file; Windows build 26300; Windows started 2 days ago\n\
        2027-01-01T00:30:38.7Z  INFO leviak_pc::render::card: PC renderer: the card: AMD Radeon RX 9070 XT, 16191 MiB, driver 32.0.32031.5009; Can { model: 66, binding: 3 }\n";

    #[test]
    fn the_log_tells_the_pc() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("run.log");
        std::fs::write(&log, LOG).unwrap();
        let pc = Machine::of(&log).unwrap();
        assert_eq!((pc.card.as_str(), pc.card_memory, pc.driver.as_str()), ("AMD Radeon RX 9070 XT", 16, "32.0.32031.5009"));
        assert_eq!((pc.memory, pc.system.as_str()), (32, "Windows 11"));
        std::fs::write(&log, "nothing of the kind\n").unwrap();
        assert_eq!(Machine::of(&log).unwrap(), Machine::default());
    }

    #[test]
    fn the_memory_is_the_size_it_is_sold_as() {
        let sizes = |gib: &str, mib: &str| {
            let mut pc = Machine::default();
            pc.line(&format!("x the PC: y; {gib} GiB of memory, 1.0 free; Windows build 19045"));
            pc.line(&format!("x the card: NVIDIA GeForce RTX 3060, {mib} MiB, driver 1.2; Can"));
            (pc.memory, pc.card_memory, pc.system)
        };
        assert_eq!(sizes("15.3", "8176"), (16, 8, "Windows 10".to_owned()));
        assert_eq!(sizes("63.9", "12115"), (64, 12, "Windows 10".to_owned()));
    }

    #[test]
    fn names_lose_what_tells_nothing() {
        for (name, kept) in [
            ("AMD Ryzen 7 5800X 8-Core Processor             ", "AMD Ryzen 7 5800X"),
            ("AMD Ryzen 5 5600G with Radeon Graphics", "AMD Ryzen 5 5600G"),
            ("AMD Ryzen 7 7840HS w/ Radeon 780M Graphics", "AMD Ryzen 7 7840HS"),
            ("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz", "Intel Core i7-9700K"),
            ("12th Gen Intel(R) Core(TM) i5-12400F", "12th Gen Intel Core i5-12400F"),
            ("AMD Radeon(TM) Graphics", "AMD Radeon Graphics"),
        ] {
            assert_eq!(tidy(name), kept);
        }
        assert_eq!((short("AMD Radeon RX 7600"), short("NVIDIA GeForce RTX 4070"), short("Other")), ("Radeon RX 7600", "GeForce RTX 4070", "Other"));
    }
}
