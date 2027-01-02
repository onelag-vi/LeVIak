//! The title's world as the launcher's Map page shows it: the land and the roads out of the player's own files, the places that open data
//! knows of, the player's own marks, and the way each session went.

pub mod bends;
pub mod blocks;
pub mod draw;
pub mod files;
pub mod marks;
pub mod places;
pub mod trail;

#[cfg(test)]
mod tests {
    use super::{bends, blocks, draw, files};

    /// Draws the map of the title in `LEVIAK_MAP_GAME` into the folder `LEVIAK_MAP_OUT`: for a look at it, and its times.
    #[test]
    #[ignore = "needs the title's own files"]
    fn the_titles_own_map() {
        let game = std::path::PathBuf::from(std::env::var_os("LEVIAK_MAP_GAME").unwrap());
        let out = std::path::PathBuf::from(std::env::var_os("LEVIAK_MAP_OUT").unwrap());
        let timed = |what: &str, start: std::time::Instant| println!("{what}: {:?}", start.elapsed());
        let start = std::time::Instant::now();
        let maps = files::heights(&game).unwrap().unwrap();
        timed("heights", start);
        let start = std::time::Instant::now();
        let net = files::net(&game).unwrap().unwrap();
        timed("roads", start);
        let start = std::time::Instant::now();
        let mut roads = bends::bend(&net.roads);
        draw::lift(&mut roads, &maps.ground);
        timed("bends", start);
        println!("{} roads in {} pieces, {} places on water", net.roads.len(), roads.len(), net.waters.len());
        let start = std::time::Instant::now();
        let town = blocks::Town::new(&maps.ground, &maps.top, &net);
        timed("town", start);
        println!("{} buildings with {} corners", town.blocks.len(), town.blocks.iter().map(|block| block.corners.len()).sum::<usize>());
        let start = std::time::Instant::now();
        let land = draw::Land::new(&maps.ground, town, &net.roads, &net.waters);
        timed("land", start);
        for (name, x, y, scale) in [
            ("all", -3900.0, 1100.0, 0.05), ("city", 300.0, -700.0, 0.2), ("near", -250.0, -900.0, 0.6), ("north", -1500.0, 1500.0, 0.6),
            ("street", -400.0, -800.0, 2.5), ("country", -5294.0, 2949.0, 0.6), ("flat", -250.0, -900.0, 0.6),
        ] {
            let view = draw::View { x, y, scale: scale * 1.25, width: 1968, height: 1012, flat: name == "flat" };
            let mut pixels = vec![[0; 4]; (view.width * view.height) as usize];
            let start = std::time::Instant::now();
            draw::picture(Some(&land), &roads, &view, &draw::Colours::TITLE, &draw::Over { density: 1.25, ..Default::default() }, 4, &mut pixels);
            timed(name, start);
            image::save_buffer(out.join(format!("{name}.png")), pixels.as_flattened(), view.width, view.height, image::ColorType::Rgba8).unwrap();
        }
    }
}
