//! What the launcher reads: `catalog.json` beside the progress, with every achievement's texts in every language and how far it is. Only written
//! out of what is kept, never read back: the progress stays in `progress.txt`, which this does not touch. No paths, nothing of the player's.
//! (The format: `docs/achievements.md`.)

use std::fmt::Write as _;
use std::path::Path;

use leviak_core::i18n;

use super::{Progress, SECRET, WORTH, rarity, text_of};

/// The launcher's `schema`, and the engine's `version` of what it writes.
const VERSION: u32 = 1;
const NAME: &str = "catalog.json";

fn quoted(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// One achievement a line. `folder`: the progress's, where its pictures may lie.
fn json(progress: &Progress, language: &str, folder: &Path) -> String {
    let mut out = format!("{{\"schema\":{VERSION},\"version\":{VERSION},\"language\":");
    quoted(&mut out, language);
    out.push_str(",\"achievements\":[");
    for (i, e) in progress.0.iter().enumerate() {
        let id = i + 1;
        let unlocked = e.got > 0;
        let at = if unlocked { e.got.to_string() } else { "null".into() };
        let _ = write!(
            out,
            "{}\n{{\"id\":{id},\"points\":{},\"share\":{},\"secret\":{},\"unlocked\":{unlocked},\"unlocked_at\":{at},\"progress\":{},\"image\":",
            if i == 0 { "" } else { "," },
            WORTH[i],
            rarity::of(i),
            SECRET.contains(&id),
            if unlocked { 100 } else { e.percent },
        );
        let image = format!("icons/{id}.png");
        if folder.join(&image).is_file() {
            quoted(&mut out, &image);
        } else {
            out.push_str("null");
        }
        for (field, part) in [("name", "name"), ("desc", "desc")] {
            let _ = write!(out, ",\"{field}\":{{");
            for (n, (tag, _)) in i18n::languages().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                quoted(&mut out, tag);
                out.push(':');
                quoted(&mut out, &text_of(tag, &format!("achievements.{id:02}.{part}")));
            }
            out.push('}');
        }
        out.push('}');
    }
    out.push_str("\n]}\n");
    out
}

/// Puts the file beside `progress_file`, whole or not at all, and only if it says something else than it did. Whether it was written.
pub(super) fn write(progress_file: &Path, progress: &Progress, language: &str) -> std::io::Result<bool> {
    // (The launcher's news and the game's come on two threads, and both write the same file.)
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let file = progress_file.with_file_name(NAME);
    let folder = file.parent().unwrap_or(Path::new("."));
    let text = json(progress, language, folder);
    if std::fs::read(&file).is_ok_and(|now| now == text.as_bytes()) {
        return Ok(false);
    }
    std::fs::create_dir_all(folder)?;
    let new = file.with_extension("json.tmp");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, &file).inspect_err(|_| _ = std::fs::remove_file(&new))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `text` is JSON; what is left of it after the first value.
    fn value(text: &str) -> Option<&str> {
        let text = text.trim_start();
        let mut letters = text.char_indices();
        match letters.next()?.1 {
            '"' => loop {
                match letters.next()? {
                    (at, '"') => return Some(&text[at + 1..]),
                    (_, '\\') => _ = letters.next()?,
                    (_, c) if c < ' ' => return None,
                    _ => {}
                }
            },
            open @ ('{' | '[') => {
                let close = if open == '{' { '}' } else { ']' };
                let mut rest = text[1..].trim_start();
                if let Some(after) = rest.strip_prefix(close) {
                    return Some(after);
                }
                loop {
                    if open == '{' {
                        rest = value(rest.trim_start().starts_with('"').then_some(rest)?)?.trim_start().strip_prefix(':')?;
                    }
                    rest = value(rest)?.trim_start();
                    match rest.strip_prefix(',') {
                        Some(after) => rest = after,
                        None => return rest.strip_prefix(close),
                    }
                }
            }
            _ => {
                let end = text.find([',', '}', ']', '\n']).unwrap_or(text.len());
                let word = &text[..end];
                (matches!(word, "true" | "false" | "null") || word.parse::<u64>().is_ok()).then(|| &text[end..])
            }
        }
    }

    #[test]
    fn the_file_for_the_launcher() {
        let folder = std::env::temp_dir().join(format!("leviak-achievements-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let progress_file = folder.join("Achievements").join("progress.txt");
        let mut p = Progress::default();
        p.apply(1, 100, 1_800_000_000);
        p.apply(34, 74, 5);
        assert!(write(&progress_file, &p, "es").unwrap(), "the folder is made");
        assert!(!write(&progress_file, &p, "es").unwrap(), "nothing changed");
        assert!(!progress_file.exists(), "the progress is not its business");
        let file = progress_file.with_file_name(NAME);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(value(&text).map(str::trim), Some(""), "JSON");
        assert!(text.starts_with("{\"schema\":1,\"version\":1,\"language\":\"es\",\"achievements\":["));
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("{\"id\":")).collect();
        assert_eq!(lines.len(), WORTH.len());
        assert!(lines[0].starts_with("{\"id\":1,\"points\":5,\"share\":9952,\"secret\":false,\"unlocked\":true,\"unlocked_at\":1800000000,\"progress\":100,\"image\":null,"));
        assert!(lines[33].contains("\"unlocked\":false,\"unlocked_at\":null,\"progress\":74,"));
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(line.contains("\"secret\":true"), (46..=49).contains(&(i + 1)), "{line}");
            for (tag, _) in i18n::languages() {
                assert_eq!(line.matches(&format!("\"{tag}\":\"")).count(), 2, "{tag}: {line}");
            }
        }
        assert!(!text.to_ascii_lowercase().contains("darner") && !text.contains(&*folder.to_string_lossy()));
        // A picture that lies there, and another language.
        std::fs::create_dir_all(file.with_file_name("icons")).unwrap();
        std::fs::write(file.with_file_name("icons").join("2.png"), b"x").unwrap();
        assert!(write(&progress_file, &p, "tr").unwrap());
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"image\":\"icons/2.png\"") && text.contains("\"language\":\"tr\""));
        assert!(!file.with_extension("json.tmp").exists());
        // Where nothing can be written, that is said and no more.
        assert!(write(&file.join("progress.txt"), &p, "es").is_err());
        if let Some(keep) = std::env::var_os("LEVIAK_TEST_KEEP") {
            std::fs::create_dir_all(&keep).unwrap();
            std::fs::copy(&file, Path::new(&keep).join(NAME)).unwrap();
        }
        std::fs::remove_dir_all(&folder).unwrap();
        let mut quoted_text = String::new();
        quoted(&mut quoted_text, "a \"b\" \\ \n\u{1}");
        assert_eq!(quoted_text, "\"a \\\"b\\\" \\\\ \\n\\u0001\"");
    }
}
