//! The places of the title's world that players and the people who read its files have gathered: shops, collectibles, landmarks.
//! They come with the engine in one packed text, the launcher's own (its `scripts/preparar-locais.py` writes it from the open data named in it).

use std::collections::HashMap;

/// The packed text; empty in a copy that was built without it.
const PACKED: &[u8] = include_bytes!("../../../data/places.z");
const MOST: usize = 16 << 20;
/// A district's name stands on the map when this many places lie in it.
const DISTRICT: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: String,
    pub licence: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Category {
    pub key: String,
    /// In English, as the data has it; the launcher's own words say it otherwise.
    pub name: String,
    pub group: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub at: [f32; 2],
    pub name: String,
    pub district: String,
    pub note: String,
    /// Placed by a picture or by words alone: the place is somewhere within a block of it.
    pub rough: bool,
    pub category: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct District {
    pub name: String,
    pub at: [f32; 2],
    pub places: usize,
}

#[derive(Debug, Default)]
pub struct Atlas {
    pub sources: Vec<Source>,
    pub groups: Vec<String>,
    pub categories: Vec<Category>,
    pub places: Vec<Place>,
    /// Those with many places first.
    pub districts: Vec<District>,
}

fn middle(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

impl Atlas {
    pub fn load() -> Self {
        let mut text = vec![0; if PACKED.is_empty() { 0 } else { MOST }];
        let length = leviak_deflate::Decompressor::new().and_then(|mut all| all.zlib(PACKED, &mut text).ok()).unwrap_or(0);
        Self::read(&String::from_utf8_lossy(&text[..length]))
    }

    /// Reads lines of fields parted by tabs: `S` a source, `G` a group, `C` a category of the group before it, `P` a place of the
    /// category before it, with a `~` at the end where it is only roughly there. A line of another kind, or short of fields, is passed over.
    pub fn read(text: &str) -> Self {
        let mut atlas = Self::default();
        for line in text.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            match fields[..] {
                ["S", name, licence, url] => atlas.sources.push(Source { name: name.into(), licence: licence.into(), url: url.into() }),
                ["G", name] => atlas.groups.push(name.into()),
                ["C", key, name] if !atlas.groups.is_empty() => atlas.categories.push(Category { key: key.into(), name: name.into(), group: atlas.groups.len() - 1 }),
                ["P", x, y, name, district, note, ref rest @ ..] if !atlas.categories.is_empty() => {
                    if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                        atlas.places.push(Place { at: [x, y], name: name.into(), district: district.into(), note: note.into(), rough: rest == ["~"], category: atlas.categories.len() - 1 });
                    }
                }
                _ => {}
            }
        }
        let mut districts: HashMap<&str, Vec<[f32; 2]>> = HashMap::new();
        for place in atlas.places.iter().filter(|place| !place.district.is_empty()) {
            districts.entry(&place.district).or_default().push(place.at);
        }
        let mut districts: Vec<District> = districts.into_iter().filter(|(_, places)| places.len() >= DISTRICT)
            .map(|(name, places)| District { name: name.to_owned(), at: [0, 1].map(|i| middle(places.iter().map(|at| at[i]).collect())), places: places.len() })
            .collect();
        districts.sort_by(|a, b| b.places.cmp(&a.places).then_with(|| a.name.cmp(&b.name)));
        atlas.districts = districts;
        atlas
    }

    /// The district of the place nearest to `at`, unless that is far away.
    pub fn district(&self, at: [f32; 2]) -> Option<&str> {
        const FAR: f32 = 1_500.0;
        self.places.iter().filter(|place| !place.district.is_empty())
            .map(|place| ((place.at[0] - at[0]).hypot(place.at[1] - at[1]), place))
            .filter(|(away, _)| *away < FAR)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, place)| place.district.as_str())
    }

    /// What keeps a place apart from the others in the launcher's own file, whatever order the data has them in.
    pub fn key(&self, index: usize) -> Option<String> {
        let place = self.places.get(index)?;
        Some(format!("{}@{:.0},{:.0}", self.categories.get(place.category)?.key, place.at[0], place.at[1]))
    }
}
