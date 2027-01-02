//! `ksuite-pack PROGRAMS OUT LICENCES`: puts the programs for Linux from a folder into packages for Debian and Mint, for
//! Arch, and for everything else.
//! `ksuite-pack --icons SIZE OUT`: shows all icons next to each other.

mod menu;
mod pack;

use menu::{HOME, PROGRAMS, RIGHTS};
use pack::{Item, Tree};
use resvg::{tiny_skia, usvg};
use std::error::Error;
use std::path::Path;

const SIZES: [u32; 8] = [16, 22, 24, 32, 48, 64, 128, 256];
const ICONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../icons");
const SIGNS: &str = include_str!("../../Fluent System Icons LICENSE.txt");

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match &words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--icons", size, out] => show(size.parse()?, out.as_ref()),
        [programs, out, licences] => pack(programs.as_ref(), out.as_ref(), licences.as_ref()),
        _ => Err("ksuite-pack PROGRAMS OUT LICENCES".into()),
    }
}

fn pack(programs: &Path, out: &Path, licences: &Path) -> Result<(), Box<dyn Error>> {
    let mut tree = Tree::default();
    for program in PROGRAMS.iter() {
        let Ok(bytes) = std::fs::read(programs.join(program.file)) else {
            println!("{} is not built", program.file);
            continue;
        };
        let id = program.id();
        tree.add(format!("{HOME}/{}", program.file), Item::Program(bytes));
        tree.add(format!("usr/bin/{id}"), Item::Link(format!("../lib/ksuite/{}", program.file)));
        tree.add(format!("usr/share/applications/{id}.desktop"), Item::File(program.entry().into()));
        let drawing = std::fs::read(Path::new(ICONS).join(format!("{id}.svg")))?;
        for size in SIZES {
            tree.add(format!("usr/share/icons/hicolor/{size}x{size}/apps/{id}.png"), Item::File(draw(&drawing, size)?.encode_png()?));
        }
        tree.add(format!("usr/share/icons/hicolor/scalable/apps/{id}.svg"), Item::File(drawing));
    }
    tree.add(RIGHTS.0.into(), Item::File(RIGHTS.1.into()));
    let licences = format!("{}\n\n{}\nThe signs in the windows are Fluent System Icons by Microsoft:\n\n{SIGNS}", std::fs::read_to_string(licences)?.trim_end(), "-".repeat(100));
    tree.add("usr/share/doc/ksuite/copyright".into(), Item::File(licences.clone().into()));
    tree.add("usr/share/licenses/ksuite/LICENSE".into(), Item::File(licences.into()));
    std::fs::create_dir_all(out)?;
    for (name, bytes) in [tree.for_debian()?, tree.for_arch()?, tree.for_all()?] {
        println!("{name}: {:.1} MB", bytes.len() as f32 / 1e6);
        std::fs::write(out.join(name), bytes)?;
    }
    Ok(())
}

fn draw(drawing: &[u8], size: u32) -> Result<tiny_skia::Pixmap, Box<dyn Error>> {
    let tree = usvg::Tree::from_data(drawing, &usvg::Options::default(), &usvg::Resolvers::default())?;
    let mut picture = tiny_skia::Pixmap::new(size, size).ok_or("too large")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(size as f32 / tree.size().width(), size as f32 / tree.size().height()), &mut picture.as_mut());
    Ok(picture)
}

fn show(size: u32, out: &Path) -> Result<(), Box<dyn Error>> {
    let gap = size / 4 + 2;
    let mut sheet = tiny_skia::Pixmap::new((size + gap) * PROGRAMS.len() as u32 + gap, (size + gap) * 2 + gap).ok_or("too large")?;
    sheet.fill(tiny_skia::Color::from_rgba8(0xF4, 0xF5, 0xF8, 0xFF));
    let dark = tiny_skia::Rect::from_xywh(0.0, (size + gap) as f32 + gap as f32 / 2.0, sheet.width() as f32, sheet.height() as f32).ok_or("empty")?;
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(0x22, 0x24, 0x2A, 0xFF);
    sheet.fill_rect(dark, &paint, tiny_skia::Transform::identity(), None);
    for (i, program) in PROGRAMS.iter().enumerate() {
        let picture = draw(&std::fs::read(Path::new(ICONS).join(format!("{}.svg", program.id())))?, size)?;
        for row in 0..2 {
            let (x, y) = (gap + i as u32 * (size + gap), gap + row * (size + gap));
            sheet.draw_pixmap(x as i32, y as i32, picture.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
        }
    }
    Ok(sheet.save_png(out)?)
}
