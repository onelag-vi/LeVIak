//! The problem report: one ZIP a player can send with a problem. It holds the newest runs' logs and records, the
//! config file and a few facts about the PC, every text with what is personal taken out ([`crate::redact`]). Never
//! title files, saved games or captures. It stays on the PC: nothing here sends anything.
//!
//! The idea and the crash lines follow victory-bogdy's launcher report (`launcher/src-tauri/src/report.rs`,
//! GPL-3.0-or-later).

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Runs taken (the newest), and how much of the end of each text file.
const RUNS: usize = 3;
const MOST_BYTES: u64 = 2 << 20;
/// Log lines that tell of a crash or a hang.
const CRASH_MARKS: [&str; 9] = [
    "panicked",
    "unhandled exception",
    "access violation",
    "EXCEPTION_",
    "device lost",
    "DEVICE_LOST",
    "out of memory",
    "stall",
    "ERROR",
];
const CRASH_LINES: usize = 80;

/// What goes in besides the run folder.
pub struct Parts<'a> {
    /// The runs folder (`paths.logs`): `last.json` and each run's `.json` and `.log`.
    pub logs: &'a Path,
    /// The config file the launcher reads.
    pub config: Option<&'a Path>,
    /// The graphics cards the launcher found, one per line.
    pub gpus: String,
}

/// Writes `folder/LeVIak report <time>.zip` and gives its path.
pub fn write(folder: &Path, parts: &Parts, now: i64) -> Result<PathBuf, String> {
    let names = crate::redact::own_names();
    let mut texts: Vec<(String, String)> = vec![("README.txt".into(), readme()), ("pc.txt".into(), pc(&parts.gpus))];
    if let Some(config) = parts.config
        && let Some(text) = end_of(config)
    {
        texts.push(("config.toml".into(), text));
    }
    for (name, path) in runs(parts.logs) {
        if let Some(text) = end_of(&path) {
            texts.push((name, text));
        }
    }
    texts.push(("crash.txt".into(), crash_info(&texts)));
    let entries: Vec<(String, Vec<u8>)> = texts
        .into_iter()
        .map(|(name, text)| (crate::redact::hidden(&name, &names), crate::redact::hidden(&text, &names).into_bytes()))
        .collect();
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let stamp = crate::run::clock::compact(now);
    let path = (0..100)
        .map(|n| folder.join(if n == 0 { format!("LeVIak report {stamp}.zip") } else { format!("LeVIak report {stamp}-{n}.zip") }))
        .find(|p| !p.exists())
        .ok_or("too many reports at once")?;
    let bytes = zip(&entries);
    if let Err(why) = std::fs::write(&path, bytes) {
        let _ = std::fs::remove_file(&path);
        return Err(why.to_string());
    }
    Ok(path)
}

/// Where reports go: beside the runs folder.
pub fn folder(logs: &Path) -> PathBuf {
    logs.parent().unwrap_or(logs).join("reports")
}

fn readme() -> String {
    format!(
        "LeVIak problem report\n\nBuild {} ({})\n\n\
Holds the newest runs' logs and records, the config file and the PC's facts.\n\
User and computer names, email addresses, keys and tokens were taken out.\n\
No title files, saved games or screenshots are in it.\n",
        crate::revision::SHORT,
        crate::revision::DATE
    )
}

fn pc(gpus: &str) -> String {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    format!(
        "os: {} {}\ncpu: {}\nlogical processors: {}\nbuild: {} {} ({})\ngraphics cards:\n{}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        var("PROCESSOR_IDENTIFIER"),
        var("NUMBER_OF_PROCESSORS"),
        crate::revision::SHORT,
        crate::revision::BRANCH,
        crate::revision::DATE,
        gpus
    )
}

/// The end of a plain file (not a link), at most [`MOST_BYTES`].
fn end_of(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(MOST_BYTES))).ok()?;
    let mut bytes = Vec::new();
    f.take(MOST_BYTES).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // A cut line could hold the end of a path: left out.
    Some(if len > MOST_BYTES { text.split_once('\n').map_or(String::new(), |(_, rest)| rest.to_string()) } else { text })
}

/// `last.json` and the newest runs' record and log, newest first, by the name each gets in the ZIP.
fn runs(logs: &Path) -> Vec<(String, PathBuf)> {
    let mut all: Vec<String> = std::fs::read_dir(logs)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".log").map(str::to_owned))
        // A run is named by when it started (`20261220-183407-2184`), so the name sorts by time.
        .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    std::iter::once(("runs/last.json".to_owned(), logs.join("last.json")))
        .chain(all.into_iter().take(RUNS).flat_map(|run| {
            [".json", ".log"].map(|end| (format!("runs/{run}{end}"), logs.join(format!("{run}{end}"))))
        }))
        .collect()
}

/// The lines of the runs' logs that tell how they ended.
fn crash_info(texts: &[(String, String)]) -> String {
    let mut out = String::new();
    for (name, text) in texts.iter().filter(|(name, _)| name.starts_with("runs/") && name.ends_with(".log")) {
        let found: Vec<&str> = text.lines().filter(|l| CRASH_MARKS.iter().any(|m| l.contains(m))).collect();
        let found = &found[found.len().saturating_sub(CRASH_LINES)..];
        if !found.is_empty() {
            out.push_str(&format!("== {name}\n{}\n\n", found.join("\n")));
        }
    }
    if out.is_empty() {
        out.push_str("Nothing about a crash found in the last runs.\n");
    }
    out
}

/// A ZIP of `entries`, each deflated: local headers, the data, then the central directory.
fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut compressor = libdeflater::Compressor::new(libdeflater::CompressionLvl::default());
    // 1980-01-01 00:00 in DOS time: the report's name says when it was made.
    let (time, date) = (0u16, (1u16 << 5) | 1);
    for (name, data) in entries {
        let crc = libdeflater::crc32(data);
        let mut packed = vec![0; compressor.deflate_compress_bound(data.len())];
        let (method, body): (u16, &[u8]) = match compressor.deflate_compress(data, &mut packed) {
            Ok(n) if n < data.len() => (8, &packed[..n]),
            _ => (0, data),
        };
        let offset = out.len() as u32;
        let head = |sig: u32, out: &mut Vec<u8>, central: bool| {
            out.extend(sig.to_le_bytes());
            if central {
                out.extend(20u16.to_le_bytes()); // made by
            }
            out.extend(20u16.to_le_bytes()); // needed to extract
            out.extend((1u16 << 11).to_le_bytes()); // names in UTF-8
            out.extend(method.to_le_bytes());
            out.extend(time.to_le_bytes());
            out.extend(date.to_le_bytes());
            out.extend(crc.to_le_bytes());
            out.extend((body.len() as u32).to_le_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes()); // extra
            if central {
                out.extend(0u16.to_le_bytes()); // comment
                out.extend(0u16.to_le_bytes()); // disk
                out.extend(0u16.to_le_bytes()); // internal attributes
                out.extend(0u32.to_le_bytes()); // external attributes
                out.extend(offset.to_le_bytes());
            }
            out.extend(name.as_bytes());
        };
        head(0x0403_4b50, &mut out, false);
        out.extend(body);
        head(0x0201_4b50, &mut central, true);
    }
    let at = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The entries of a ZIP as `zip` writes it, read back through its central directory.
    fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize;
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let end = bytes.len() - 22;
        assert_eq!(u32_at(end), 0x0605_4b50);
        let (count, mut at) = (u16_at(end + 10), u32_at(end + 16));
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(u32_at(at), 0x0201_4b50);
            let (method, packed, size, name_len, offset) = (u16_at(at + 10), u32_at(at + 20), u32_at(at + 24), u16_at(at + 28), u32_at(at + 42));
            let name = String::from_utf8(bytes[at + 46..at + 46 + name_len].to_vec()).unwrap();
            let start = offset + 30 + u16_at(offset + 26) + u16_at(offset + 28);
            let body = &bytes[start..start + packed];
            let data = if method == 8 {
                let mut data = vec![0; size];
                libdeflater::Decompressor::new().deflate_decompress(body, &mut data).unwrap();
                data
            } else {
                body.to_vec()
            };
            assert_eq!(libdeflater::crc32(&data), u32_at(at + 16) as u32, "{name}");
            out.push((name, data));
            at += 46 + name_len;
        }
        out
    }

    #[test]
    fn the_zip_reads_back_as_written() {
        let entries = vec![("a.txt".to_owned(), b"hello hello hello hello hello".to_vec()), ("runs/b.log".to_owned(), vec![7])];
        assert_eq!(unzip(&zip(&entries)), entries);
    }

    #[test]
    fn a_report_holds_the_newest_runs_with_names_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("runs");
        std::fs::create_dir_all(&logs).unwrap();
        for run in ["20261201-100000-1", "20261202-100000-2", "20261203-100000-3", "20261204-100000-4"] {
            std::fs::write(logs.join(format!("{run}.log")), format!("{run} started\nERROR device lost in C:\\Users\\pepe\\x\n")).unwrap();
            std::fs::write(logs.join(format!("{run}.json")), "{}").unwrap();
        }
        std::fs::write(logs.join("last.json"), r#"{"log":"C:\\Users\\pepe\\runs"}"#).unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "game = 'D:\\\\Games'\napi_key = 'abc123'\n").unwrap();
        let parts = Parts { logs: &logs, config: Some(&config), gpus: "AMD Radeon RX 9070 XT".into() };
        let path = write(&folder(&logs), &parts, 1_766_000_000).unwrap();
        let entries = unzip(&std::fs::read(&path).unwrap());
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"runs/20261204-100000-4.log") && names.contains(&"runs/20261202-100000-2.json"), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("20261201")), "only the newest three: {names:?}");
        for (name, data) in &entries {
            let text = String::from_utf8_lossy(data);
            assert!(!text.contains("pepe") && !text.contains("abc123"), "{name}: {text}");
        }
        let crash = entries.iter().find(|(n, _)| n == "crash.txt").unwrap();
        assert!(String::from_utf8_lossy(&crash.1).contains("device lost"));
    }
}

