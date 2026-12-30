//! Draws SVG files as PNG, with the renderer the launcher itself draws them with:
//! `cargo run --profile quick -p svg-png -- WIDTH IN.svg OUT.png [IN.svg OUT.png ...]`

fn main() {
    let mut args = std::env::args().skip(1);
    let width: u32 = args.next().and_then(|w| w.parse().ok()).expect("the width in pixels");
    while let (Some(from), Some(to)) = (args.next(), args.next()) {
        let started = std::time::Instant::now();
        let tree = resvg::usvg::Tree::from_data(&std::fs::read(&from).expect("read the SVG"), &resvg::usvg::Options::default()).expect("a valid SVG");
        let scale = width as f32 / tree.size().width();
        let height = (tree.size().height() * scale).round() as u32;
        let mut picture = resvg::tiny_skia::Pixmap::new(width, height).expect("a size of at least one pixel");
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut picture.as_mut());
        let mut file = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&to).expect("create the PNG")), width, height);
        file.set_color(png::ColorType::Rgba);
        file.set_depth(png::BitDepth::Eight);
        // PNG wants colours that are not multiplied by their opacity.
        let pixels: Vec<u8> = picture.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
        file.write_header().and_then(|mut w| w.write_image_data(&pixels)).expect("write the PNG");
        println!("{to}: {width}x{height} in {} ms", started.elapsed().as_millis());
    }
}
