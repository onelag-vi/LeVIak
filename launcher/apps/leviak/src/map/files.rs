//! The land and the roads of the title's world, read from the player's own files: the title keeps no picture of its map, but it does keep
//! how high the ground is (`common.rpf`) and the net of roads its traffic drives by (`levels.rpf`), and both are stored in the open. Only
//! those streams are read; nothing is written, and nothing of them comes with the launcher.
//!
//! How the two are laid out is what SixNG found out (GPL-3.0, see THIRD-PARTY.md).

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use libdeflater::Decompressor;

/// Where the title's 1.0.2.1 keeps them. Elsewhere the heights are looked for, and a file without these roads gives none.
const HEIGHTS_AT: [usize; 2] = [0x16_e000, 0x14_4000];
const NODES_AT: u64 = 0x10_98a5_0010;
const LINKS_AT: u64 = 0x10_9897_1010;
/// More than either takes, packed and unpacked.
const ROADS_PACKED: u64 = 4 << 20;
const ROADS: usize = 8 << 20;
/// A long stream of `common.rpf` is kept in pieces of this, each at the next multiple of 16.
const PIECE: usize = 64 << 10;
const MOST_HEIGHTS: usize = 64 << 20;

const NODES: u32 = 0x0c69_a100;
const LINKS: u32 = 0x0f2d_a4c2;
const NODE: usize = 60;
const LINK: usize = 20;

/// How high the ground is, cell by cell, the first row in the south and each row from west to east.
pub struct Heights {
    pub width: usize,
    pub height: usize,
    /// West, south, east and north, in metres.
    pub bounds: [f32; 4],
    /// A step up, in metres, from `lowest`.
    pub step: f32,
    pub lowest: f32,
    /// At or below this is the sea.
    pub sea: u8,
    pub cells: Vec<u8>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Road {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// From 0, a highway, over 4, a street, to paths and car parks: the title's own numbers.
    pub class: u8,
    /// Both ways together; 0 where the title does not say.
    pub lanes: u8,
    pub tunnel: bool,
    /// How high its two ends lie, in metres over the sea.
    pub high: [f32; 2],
}

/// What the title's traffic goes by.
#[derive(Debug, Default, PartialEq)]
pub struct Net {
    pub roads: Vec<Road>,
    /// Where boats go, with how high the water stands there: over a lake or a river that is not the sea's height.
    pub waters: Vec<[f32; 3]>,
}

/// A road no car drives on: railways, cycle paths and what has no name.
const LAST_ROAD: u8 = 10;

fn bytes<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(data: &[u8], at: usize) -> Option<usize> {
    bytes(data, at).map(|b| usize::from(u16::from_le_bytes(b)))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    bytes(data, at).map(u32::from_le_bytes)
}

fn f32_at(data: &[u8], at: usize) -> Option<f32> {
    bytes(data, at).map(f32::from_le_bytes)
}

/// A whole stream at the start of `packed`, whatever follows it, where it has no more than `most` bytes in it.
fn unpack(packed: &[u8], most: usize) -> Option<Vec<u8>> {
    let &[kind, check, ..] = packed else { return None };
    if kind & 0x0f != 8 || !u16::from_be_bytes([kind, check]).is_multiple_of(31) {
        return None;
    }
    let mut out = vec![0; most];
    let length = Decompressor::new().zlib_decompress(packed, &mut out).ok()?;
    out.truncate(length);
    Some(out)
}

/// The stream that begins at `at`, its pieces put together.
fn joined(file: &[u8], mut at: usize) -> Option<Vec<u8>> {
    let mut whole = unpack(file.get(at..)?, PIECE)?;
    let mut last = whole.len();
    while last == PIECE && whole.len() < MOST_HEIGHTS {
        // Where the next piece begins is not said: it is the next one that unpacks.
        let (next, piece) = (at + 16..file.len().min(at + 2 * PIECE)).step_by(16).find_map(|next| Some((next, unpack(&file[next..], PIECE)?)))?;
        last = piece.len();
        whole.extend(piece);
        at = next;
    }
    Some(whole)
}

fn read_heights(data: &[u8]) -> Option<Heights> {
    if data.get(..4)? != b"MHIU" || u16_at(data, 4)? != 1 {
        return None;
    }
    let (width, height) = (u16_at(data, 6)?, usize::try_from(u32_at(data, 8)?).ok()?);
    let [west, south, low, east, north, high] = [0, 1, 2, 3, 4, 5].map(|i| f32_at(data, 12 + 4 * i));
    let (bounds, low, high) = ([west?, south?, east?, north?], low?, high?);
    if !(16..=8192).contains(&width) || !(16..=8192).contains(&height) || !(bounds[2] > bounds[0] && bounds[3] > bounds[1] && high > low) {
        return None;
    }
    let sea = *data.get(0x28)?;
    let rows = 0x2c;
    let samples = data.get(rows + 8 * height..)?;
    let mut cells = vec![sea; width * height];
    for (row, out) in cells.chunks_exact_mut(width).enumerate() {
        let at = rows + 8 * row;
        let (first, count) = (u16_at(data, at)?, u16_at(data, at + 2)?);
        let from = i64::from(i32::from_le_bytes(bytes(data, at + 4)?)) + first as i64;
        if count > 0 {
            let from = usize::try_from(from).ok()?;
            out.get_mut(first..first + count)?.copy_from_slice(samples.get(from..from + count)?);
        }
    }
    Some(Heights { width, height, bounds, step: (high - low) / 255.0, lowest: low, sea, cells })
}

/// Both maps of heights the title keeps.
pub struct Maps {
    /// How high the ground lies.
    pub ground: Heights,
    /// How high whatever stands highest there reaches: a house, a bridge, or the ground itself.
    pub top: Heights,
}

fn find_heights(file: &[u8]) -> Option<Maps> {
    let [top, ground] = HEIGHTS_AT.map(|at| read_heights(&joined(file, at)?));
    if let (Some(top), Some(ground)) = (top, ground) {
        return Some(Maps { ground, top });
    }
    // Another version of the title: the two whose cells reach highest together, which are the whole world's, and the higher of them is the upper one.
    let begins = |at: &usize| unpack(&file[*at..], PIECE).is_some_and(|piece| piece.starts_with(b"MHIU"));
    let mut found: Vec<(u64, Heights)> = (0..file.len()).step_by(16).filter(begins).filter_map(|at| read_heights(&joined(file, at)?))
        .map(|heights| (heights.cells.iter().map(|&cell| u64::from(cell)).sum(), heights)).collect();
    found.sort_by_key(|(reaches, _)| std::cmp::Reverse(*reaches));
    let mut found = found.into_iter().map(|(_, heights)| heights);
    let top = found.next()?;
    let ground = found.find(|ground| (ground.width, ground.height, ground.bounds) == (top.width, top.height, top.bounds));
    let ground = ground.unwrap_or_else(|| Heights { cells: top.cells.clone(), ..top });
    Some(Maps { ground, top })
}

/// The block of `resource` whose kind is `wanted`.
fn block(resource: &[u8], wanted: u32) -> Option<&[u8]> {
    let pointer = |at: usize| bytes(resource, at).map(|b| (u64::from_le_bytes(b) & 0x0fff_ffff) as usize);
    let (table, count) = (pointer(0x38)?, u16_at(resource, 0x4c)?);
    (0..count).map(|i| table + 16 * i).find(|&at| u32_at(resource, at) == Some(wanted)).and_then(|at| {
        let (size, from) = (u32_at(resource, at + 4)? as usize, pointer(at + 8)?);
        resource.get(from..from.checked_add(size)?)
    })
}

/// The roads between the nodes of one resource, by the links of the other, each once, and the nodes on water.
fn read_net(nodes: &[u8], links: &[u8]) -> Option<Net> {
    let (nodes, links) = (block(nodes, NODES)?, block(links, LINKS)?);
    let nodes: Vec<&[u8]> = nodes.chunks_exact(NODE).collect();
    let by_name: std::collections::HashMap<u32, usize> = nodes.iter().enumerate().filter_map(|(i, node)| Some((u32_at(node, 0x14)?, i))).collect();
    let place = |node: &[u8]| Some([f32_at(node, 0)?, f32_at(node, 4)?]).filter(|at| at.iter().all(|v| v.is_finite()));
    let first = |i: usize| nodes.get(i).map_or(links.len() / LINK, |node| u32_at(node, 0x38).unwrap_or(0) as usize);
    let flags = |node: &[u8]| bytes(node, 0x0c).map_or(0, u64::from_le_bytes);
    let (water, tunnel) = (1 << 3, 1 << 5);
    let mut net = Net { roads: Vec::with_capacity(links.len() / LINK / 2), waters: Vec::new() };
    for (i, node) in nodes.iter().enumerate() {
        if flags(node) & water != 0 && let (Some([x, y]), Some(z)) = (place(node), f32_at(node, 8)) && z.is_finite() {
            net.waters.push([x, y, z]);
        }
        for link in first(i)..first(i + 1).min(links.len() / LINK) {
            let Some(&other) = u32_at(links, link * LINK).and_then(|name| by_name.get(&name)) else { continue };
            // A road both ways is told of at both its ends.
            if other < i && (first(other)..first(other + 1)).any(|back| u32_at(links, back * LINK) == u32_at(node, 0x14)) {
                continue;
            }
            let to = nodes[other];
            if (flags(node) | flags(to)) & water != 0 {
                continue;
            }
            // Where a large road meets a smaller one, the piece between them is the smaller one's.
            let class = node[0x2b].max(to[0x2b]);
            let lanes = links[link * LINK + 6].saturating_add(links[link * LINK + 7]);
            if let (Some(at), Some(there)) = (place(node), place(to)) && class <= LAST_ROAD {
                let high = [node, to].map(|node| f32_at(node, 8).filter(|z| z.is_finite()).unwrap_or(0.0));
                net.roads.push(Road { from: at, to: there, class, lanes, tunnel: flags(node) & tunnel != 0, high });
            }
        }
    }
    (!net.roads.is_empty()).then_some(net)
}

/// The heights of the title in `game`.
pub fn heights(game: &Path) -> std::io::Result<Option<Maps>> {
    Ok(find_heights(&std::fs::read(game.join("common.rpf"))?))
}

/// The roads of the title in `game`; none in a version that keeps them elsewhere.
pub fn net(game: &Path) -> std::io::Result<Option<Net>> {
    let mut file = std::fs::File::open(game.join("levels.rpf"))?;
    let mut get = |at: u64| -> std::io::Result<Option<Vec<u8>>> {
        file.seek(SeekFrom::Start(at))?;
        let mut packed = Vec::new();
        file.by_ref().take(ROADS_PACKED).read_to_end(&mut packed)?;
        Ok(unpack(&packed, ROADS))
    };
    let (Some(nodes), Some(links)) = (get(NODES_AT)?, get(LINKS_AT)?) else { return Ok(None) };
    Ok(read_net(&nodes, &links))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use libdeflater::{CompressionLvl, Compressor};

    fn pack(data: &[u8]) -> Vec<u8> {
        let mut compressor = Compressor::new(CompressionLvl::default());
        let mut out = vec![0; compressor.zlib_compress_bound(data.len())];
        let length = compressor.zlib_compress(data, &mut out).unwrap();
        out.truncate(length);
        out
    }

    /// A height map of `side` cells a side, in the title's own form, with land where `at` gives more than 23.
    fn stored(side: usize, at: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut data = b"MHIU".to_vec();
        data.extend(1u16.to_le_bytes());
        data.extend((side as u16).to_le_bytes());
        data.extend((side as u32).to_le_bytes());
        for edge in [-13000.0f32, -9000.0, -50.0, 7000.0, 11000.0, 500.0] {
            data.extend(edge.to_le_bytes());
        }
        data.extend([0; 4]);
        data.extend([23, 0, 0, 0]);
        let mut samples: Vec<u8> = Vec::new();
        for row in 0..side {
            let line: Vec<u8> = (0..side).map(|x| at(x, row)).collect();
            let first = line.iter().position(|&v| v > 23).unwrap_or(0);
            let count = line.iter().rposition(|&v| v > 23).map_or(0, |last| last + 1 - first);
            data.extend((first as u16).to_le_bytes());
            data.extend((count as u16).to_le_bytes());
            data.extend((samples.len() as i32 - first as i32).to_le_bytes());
            samples.extend(&line[first..first + count]);
        }
        data.extend(samples);
        data
    }

    fn noise(x: usize, y: usize) -> u8 {
        24 + (x.wrapping_mul(2_654_435_761).wrapping_add(y.wrapping_mul(40_503)) >> 7) as u8 % 200
    }

    #[test]
    fn heights_kept_in_pieces_are_found_wherever_they_are() {
        let side = 600;
        let land = |x: usize, y: usize| if (40..500).contains(&x) && (30..560).contains(&y) { noise(x, y) } else { 23 };
        let data = stored(side, land);
        assert!(data.len() > 3 * PIECE);
        let mut file = vec![0xab; 4096 + 32];
        for piece in data.chunks(PIECE) {
            file.extend(pack(piece));
            file.resize(file.len().next_multiple_of(16), 0);
        }
        file.extend([7; 100]);
        let found = find_heights(&file).unwrap();
        assert!(found.ground.cells == found.top.cells, "the only one is both");
        let heights = found.top;
        assert_eq!((heights.width, heights.height, heights.bounds), (side, side, [-13000.0, -9000.0, 7000.0, 11000.0]));
        for (x, y) in [(0, 0), (40, 30), (39, 30), (499, 559), (300, 200)] {
            assert_eq!(heights.cells[y * side + x], land(x, y), "{x} {y}");
        }
    }

    #[test]
    fn the_higher_of_two_maps_is_the_upper_one() {
        let ground = stored(64, |x, _| if x > 9 { 40 } else { 23 });
        let top = stored(64, |x, y| if x > 9 { 40 + u8::from(y > 30) * 20 } else { 23 });
        for pair in [[&ground, &top], [&top, &ground]] {
            let mut file = vec![0xab; 64];
            for data in pair {
                file.extend(pack(data));
                file.resize(file.len().next_multiple_of(16) + 32, 0);
            }
            let found = find_heights(&file).unwrap();
            assert_eq!([found.ground.cells[50 * 64 + 20], found.top.cells[50 * 64 + 20]], [40, 60]);
        }
    }

    #[test]
    fn a_file_without_heights_gives_none_and_a_cut_one_does_not_panic() {
        assert!(find_heights(&[0x78; 4000]).is_none());
        let data = stored(64, |_, _| 90);
        for length in 0..data.len().min(900) {
            let _ = read_heights(&data[..length]);
        }
        assert!(read_heights(&data).is_some());
    }

    /// Nodes `(x, y, class, flags)` and links `(from, to)` in the title's own form.
    pub fn net(nodes: &[(f32, f32, u8, u64)], links: &[(usize, usize)]) -> (Vec<u8>, Vec<u8>) {
        let resource = |kind: u32, body: Vec<u8>| {
            let mut data = vec![0; 0x60];
            data[0x38..0x40].copy_from_slice(&0x5000_0050u64.to_le_bytes());
            data[0x4c..0x4e].copy_from_slice(&1u16.to_le_bytes());
            data[0x50..0x54].copy_from_slice(&kind.to_le_bytes());
            data[0x54..0x58].copy_from_slice(&(body.len() as u32).to_le_bytes());
            data[0x58..0x60].copy_from_slice(&0x5000_0060u64.to_le_bytes());
            data.extend(body);
            data
        };
        let (mut places, mut ways) = (Vec::new(), Vec::new());
        for (i, &(x, y, class, flags)) in nodes.iter().enumerate() {
            let mut node = [0; NODE];
            node[..4].copy_from_slice(&x.to_le_bytes());
            node[4..8].copy_from_slice(&y.to_le_bytes());
            node[0x0c..0x14].copy_from_slice(&flags.to_le_bytes());
            node[0x14..0x18].copy_from_slice(&(100 + i as u32).to_le_bytes());
            node[0x2b] = class;
            node[0x38..0x3c].copy_from_slice(&((ways.len() / LINK) as u32).to_le_bytes());
            places.extend(node);
            for (_, to) in links.iter().filter(|(from, _)| *from == i) {
                let mut link = [0; LINK];
                link[..4].copy_from_slice(&(100 + *to as u32).to_le_bytes());
                link[6..8].copy_from_slice(&[2, 1]);
                ways.extend(link);
            }
        }
        (resource(NODES, places), resource(LINKS, ways))
    }

    #[test]
    fn a_road_is_told_once_whichever_way_it_runs() {
        let nodes = [(0.0, 0.0, 0, 0), (100.0, 0.0, 4, 0), (100.0, 50.0, 4, 1 << 5), (f32::NAN, 0.0, 4, 0), (0.0, 9.0, 11, 0), (5.0, 5.0, 4, 1 << 3)];
        let (places, ways) = net(&nodes, &[(0, 1), (1, 0), (2, 1), (1, 3), (1, 4), (4, 4), (1, 5)]);
        let net = read_net(&places, &ways).unwrap();
        let road = |from, to, tunnel| Road { from, to, class: 4, lanes: 3, tunnel, high: [0.0; 2] };
        assert_eq!(net.roads, [road([0.0, 0.0], [100.0, 0.0], false), road([100.0, 50.0], [100.0, 0.0], true)]);
        assert_eq!(net.waters, [[5.0, 5.0, 0.0]]);
        assert!(read_net(&places[..0x70], &ways).is_none());
        assert!(read_net(&ways, &places).is_none());
    }
}
