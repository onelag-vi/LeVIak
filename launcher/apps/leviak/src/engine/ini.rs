//! The engine's `settings.ini`: `key = value` lines under `[section]` headers, with `;` or `#` comments. The engine and
//! the launcher both write it, by one rule: each keeps every line it does not change, writes a new file beside the old
//! one, and puts it in place only while the old one is still what it read.

use std::io::{self, ErrorKind, Write};
use std::path::Path;

/// A line's key and value; none for a comment, a header or a blank line.
fn entry(line: &str) -> Option<(&str, &str)> {
    let line = line.trim().trim_start_matches('\u{feff}');
    if line.is_empty() || line.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.split([';', '#']).next().unwrap_or_default().trim()))
}

/// The value `key` has in `text`: its last line's, as the engine reads it.
pub fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().filter_map(entry).filter(|(name, _)| *name == key).last().map(|(_, value)| value)
}

/// `text` with `key = value` in place of the key's last line, or at the end of its section; of the file, where it names none.
fn with(text: &str, section: &str, key: &str, value: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let line = format!("{key} = {value}");
    if let Some(at) = lines.iter().rposition(|line| entry(line).is_some_and(|(name, _)| name == key)) {
        lines[at] = line;
    } else if section.is_empty() {
        lines.push(line);
    } else {
        let header = format!("[{section}]");
        let start = match lines.iter().position(|line| line.trim() == header) {
            Some(at) => at,
            None => {
                lines.extend([String::new(), header]);
                lines.len() - 1
            }
        };
        let end = lines[start + 1..].iter().position(|line| line.trim().starts_with('[')).map_or(lines.len(), |more| start + 1 + more);
        let after = (start + 1..end).rev().find(|&at| entry(&lines[at]).is_some()).unwrap_or(start);
        lines.insert(after + 1, line);
    }
    lines.join(newline) + newline
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}

/// The settings in `path`, or the ones a first start gets where there is no file yet.
pub fn load(path: &Path, first: &Path) -> io::Result<String> {
    match read(path)? {
        Some(text) => Ok(text),
        None => Ok(read(first)?.unwrap_or_default()),
    }
}

/// One change: the section, the key and the value written.
pub type Change = (String, String, String);

/// Writes `changes` to `path`, over the file as it is now. Another program's write in between is tried again over.
pub fn write(path: &Path, first: &Path, changes: &[Change]) -> io::Result<()> {
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder)?;
    let mut tries = 0;
    loop {
        let before = read(path)?;
        let start = match &before {
            Some(text) => text.clone(),
            None => read(first)?.unwrap_or_default(),
        };
        let text = changes.iter().fold(start, |text, (section, key, value)| with(&text, section, key, value));
        let mut file = tempfile::Builder::new().prefix("settings.ini.").suffix(".new").tempfile_in(folder)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        let result = if read(path)? == before {
            file.persist(path).map(drop).map_err(|why| why.error)
        } else {
            Err(ErrorKind::ResourceBusy.into())
        };
        tries += 1;
        match result {
            Ok(()) => return Ok(()),
            Err(why) if tries == 4 => return Err(why),
            // The engine, or a scan of the file it just wrote, holds it for a moment.
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(40 * tries)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "; Settings\n[picture]\n; The upscaler.\nupscaler = fsr ; not dlss\nframe_rate = default\n\n[textures]\nlod_scale = 1\n";

    fn change(section: &str, key: &str, value: &str) -> Change {
        (section.to_owned(), key.to_owned(), value.to_owned())
    }

    #[test]
    fn a_value_ends_at_its_comment_and_the_last_line_of_a_key_counts() {
        assert_eq!(value(TEXT, "upscaler"), Some("fsr"));
        assert_eq!(value("a = 1\na = 2\n", "a"), Some("2"));
        assert_eq!(value(TEXT, "Settings"), None);
    }

    #[test]
    fn a_change_replaces_its_line_and_keeps_every_other() {
        let changed = with(TEXT, "picture", "upscaler", "xess");
        assert_eq!(changed, TEXT.replace("upscaler = fsr ; not dlss", "upscaler = xess"));
    }

    #[test]
    fn a_new_key_goes_to_the_end_of_its_section_and_a_new_section_to_the_end() {
        assert!(with(TEXT, "picture", "hdr", "on").contains("frame_rate = default\nhdr = on\n\n[textures]"));
        assert!(with(TEXT, "controller", "pad_a", "B").ends_with("lod_scale = 1\n\n[controller]\npad_a = B\n"));
    }

    #[test]
    fn a_file_without_sections_gets_none() {
        assert_eq!(with("resolution_fitted = 1\n", "", "panel_corner", "top-right"), "resolution_fitted = 1\npanel_corner = top-right\n");
        assert_eq!(with("panel_corner = top-left\n", "", "panel_corner", ""), "panel_corner = \n");
    }

    #[test]
    fn line_ends_stay_as_they_are() {
        let text = TEXT.replace('\n', "\r\n");
        assert_eq!(with(&text, "picture", "hdr", "on").matches('\n').count(), with(&text, "picture", "hdr", "on").matches("\r\n").count());
    }

    #[test]
    fn a_first_write_starts_from_the_shipped_settings() {
        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("default-settings.ini");
        std::fs::write(&first, TEXT).unwrap();
        let path = folder.path().join("title").join("settings.ini");
        assert_eq!(load(&path, &first).unwrap(), TEXT);
        write(&path, &first, &[change("picture", "hdr", "on"), change("textures", "lod_scale", "2")]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!((value(&text, "hdr"), value(&text, "lod_scale"), value(&text, "upscaler")), (Some("on"), Some("2"), Some("fsr")));
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "no temporary file is left");
    }
}
