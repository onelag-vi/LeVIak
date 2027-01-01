//! Pictures of every panel over a stand-in for the game, as PNG files in the folder `LEVIAK_UI_SNAPSHOT` names; without it the panels are only painted.
use super::*;
use crate::render::pictures::png;

/// A stand-in for the game's picture: a bright evening, the map's place in the lower left corner and two lines where subtitles are.
fn scene([w, h]: [u32; 2]) -> Vec<u8> {
    let (fw, fh) = (w as f32, h as f32);
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / fw, y as f32 / fh);
            let sky = [250.0 - 90.0 * v, 176.0 - 60.0 * v + 30.0 * u, 120.0 + 70.0 * u];
            let ground = [64.0 + 40.0 * u, 70.0 + 20.0 * v, 74.0];
            let mut c = if v < 0.55 { sky } else { ground };
            let (px, py) = (x as f32 / fh, (h - y) as f32 / fh);
            if (0.04..0.30).contains(&px) && (0.04..0.22).contains(&py) {
                c = [30.0, 60.0, 66.0];
            }
            let side = (x as f32 - fw / 2.0).abs() / fh;
            if side < 0.36 && (0.07..0.095).contains(&py) || side < 0.24 && (0.035..0.06).contains(&py) {
                c = [225.0, 225.0, 225.0];
            }
            out.extend(c.map(|n| n as u8));
        }
    }
    out
}

/// The panes over the stand-in.
pub(in crate::panels) fn save(name: &str, size: [u32; 2], panes: &[&Pane]) {
    let Some(dir) = std::env::var_os("LEVIAK_UI_SNAPSHOT") else { return };
    let mut picture = scene(size);
    for pane in panes {
        for (i, &t) in pane.texels.iter().enumerate() {
            let [x, y] = [pane.at[0] + i as u32 % pane.size[0], pane.at[1] + i as u32 / pane.size[0]];
            if x < size[0] && y < size[1] {
                for (c, shift) in picture[((y * size[0] + x) * 3) as usize..][..3].iter_mut().zip([16, 8, 0]) {
                    *c = (u32::from(*c) * (255 - (t >> 24)) / 255 + (t >> shift & 255)).min(255) as u8;
                }
            }
        }
    }
    std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png(size, &picture)).unwrap();
}

fn hub(prompts: awards::Prompts) -> awards::HubView {
    let row = |i: usize, name: &str, unlocked| awards::HubRow { index: i, name: name.into(), points: 15, share: "35.4%".into(), rare: i % 3 == 1, unlocked, pinned: i == 2 };
    awards::HubView {
        title: "Logros".into(),
        tabs: ["Todos", "Conseguidos", "Pendientes", "Fijados", "Raros"].map(String::from).to_vec(),
        tab: 0,
        count_left: "54 logros".into(),
        count_right: "12 conseguidos".into(),
        rows: (0..8).map(|i| row(i, ["Primer trabajo", "Noche en la playa", "Vuelta a casa", "Sin frenos", "Buenos vecinos", "Pesca mayor", "A cubierto", "Todo o nada"][i], i < 4)).collect(),
        selected: 1,
        page: 0,
        pages: 7,
        counter: "2 / 54".into(),
        empty: None,
        detail: Some(awards::HubDetail {
            index: 1,
            name: "Noche en la playa".into(),
            description: "Texto de ejemplo para ver cómo quedan dos líneas de descripción dentro de la página de logros.".into(),
            status: "Conseguido".into(),
            unlocked: true,
            points: 15,
            share: "35.4 % de los jugadores".into(),
            note: "Conseguido el 27-12-2026".into(),
        }),
        progress_label: "Progreso total".into(),
        progress: 0.22,
        score: "210 / 1000".into(),
        score_label: "Puntos".into(),
        earned: "12 / 54".into(),
        earned_label: "Conseguidos".into(),
        sort: "Ordenar".into(),
        primary: Some("Fijar".into()),
        back: "Volver".into(),
        prompts,
        note: String::new(),
    }
}

#[test]
fn the_awards_page_on_every_screen() {
    for size in [[1280, 720], [1920, 1080], [3440, 1440]] {
        let pane = awards::paint(&hub(if size[0] == 1280 { awards::Prompts::Xbox } else { awards::Prompts::Keys }), size).unwrap();
        save(&format!("logros-{}x{}", size[0], size[1]), size, &[&pane]);
    }
}

#[test]
fn the_frame_rate_in_its_corner() {
    for size in [[1920, 1080], [3440, 1440]] {
        let pane = overlay::line::Line::default().pane(&Figures { frame: Some(16.4), shown: Some(118), ..Figures::default() }, false, size).unwrap();
        save(&format!("linea-fps-{}x{}", size[0], size[1]), size, &[&pane]);
    }
}

#[test]
fn what_limits_the_frames() {
    let mut panels = Panels { picture: [1920, 1080], ..Default::default() };
    let page = limits::page(&Figures::of_frames(&[16.0; 200]), &limits::Also::now());
    let pane = panels.paint(&page, 1.0, &[Place::Left]).unwrap();
    save("limites", [1920, 1080], &[&pane]);
}

#[test]
fn notices() {
    let words = [("Graphics driver", "Its shader cache is off, so every start is slow. Set Shader Cache Size to Driver Default."), ("Screenshot", "LeVIak_2026-12-27_21-00-00.png")];
    for (i, (head, text)) in words.into_iter().enumerate() {
        notice::show(head, text);
        let mut panels = Panels { picture: [1920, 1080], ..Default::default() };
        panels.notices.turn(Instant::now());
        let pane = panels.notices.pane([1920, 1080]).unwrap();
        save(&format!("tarjeta-{i}"), [1920, 1080], &[&*pane]);
    }
}
