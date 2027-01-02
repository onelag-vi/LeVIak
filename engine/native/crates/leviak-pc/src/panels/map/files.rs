//! The land and the roads of the title's world, read from the player's own files: the title keeps no picture of its map, but it does keep
//! how high the ground is (`common.rpf`) and the net of roads its traffic drives by (`levels.rpf`), and both are stored in the open. Only
//! those streams are read; nothing is written, and nothing of them comes with the engine.
//!
//! How the two are laid out is what SixNG found out (GPL-3.0, see NOTICE.md). The launcher has the same file (`apps/pengvin/src/map/files.rs`), with
//! its tests: what is changed in one is changed in the other.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use leviak_deflate::Decompressor;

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
    let length = Decompressor::new()?.zlib(packed, &mut out).ok()?;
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
