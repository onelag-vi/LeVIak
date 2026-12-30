//! The descriptors and mappings of this process, read from `/proc`.

use super::MapCensus;
use std::io::Read;

/// Open descriptors of this process, the one `read_dir` holds not counted.
pub(super) fn open_fds() -> Option<u64> {
    let entries = std::fs::read_dir("/proc/self/fd").ok()?;
    Some((entries.count() as u64).saturating_sub(1))
}

/// Lines of `/proc/self/maps`, counted in a fixed buffer.
pub(super) fn map_count() -> Option<u64> {
    let mut file = std::fs::File::open("/proc/self/maps").ok()?;
    newlines(&mut file)
}

/// Lines of `/proc/self/maps` in all, and those starting in each of `windows`.
pub(super) fn map_census(windows: &[(usize, usize); 2]) -> Option<MapCensus> {
    let text = std::fs::read_to_string("/proc/self/maps").ok()?;
    Some(census_of(&text, windows))
}

fn census_of(text: &str, windows: &[(usize, usize); 2]) -> MapCensus {
    let mut inside = [0u64; 2];
    let mut lines = 0u64;
    let mut by_name: std::collections::HashMap<&str, u64> = std::collections::HashMap::new();
    for line in text.lines() {
        lines += 1;
        let mut fields = line.splitn(6, ' ');
        let start = fields
            .next()
            .and_then(|range| range.split('-').next())
            .and_then(|hex| usize::from_str_radix(hex, 16).ok());
        let name = fields.nth(4).map_or("", str::trim);
        *by_name
            .entry(if name.is_empty() { "anon" } else { name })
            .or_default() += 1;
        let Some(start) = start else {
            continue;
        };
        for (n, &(from, to)) in inside.iter_mut().zip(windows) {
            *n += u64::from(from <= start && start < to);
        }
    }
    let mut top: Vec<_> = by_name.into_iter().collect();
    top.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let top = top
        .iter()
        .take(3)
        .map(|(name, n)| format!("{}:{n}", name.replace(' ', "_")))
        .collect::<Vec<_>>()
        .join(",");
    (lines, inside, top)
}

fn newlines(from: &mut impl Read) -> Option<u64> {
    let mut buffer = [0u8; 64 << 10];
    let mut lines = 0u64;
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Some(lines),
            Ok(n) => lines += buffer[..n].iter().filter(|&&b| b == b'\n').count() as u64,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_lines_are_counted_across_reads() {
        let text = "a\n".repeat(70_000);
        assert_eq!(newlines(&mut text.as_bytes()), Some(70_000));
        let text = "180400000-180600000 rw-s 0 0:1 2 /x\n780400000-780410000 ---p 0 0:0 0\n7f00-7f10 r-xp\n";
        let windows = [
            (0x1_8040_0000, 0x7_8040_0000),
            (0x7_8040_0000, 0xd_8040_0000),
        ];
        let (lines, inside, top) = census_of(text, &windows);
        assert_eq!((lines, inside), (3, [1, 1]));
        assert_eq!(top, "anon:2,/x:1");
    }
}
