//! brand ENGINE FOLDER: puts the engine's files into FOLDER with Tangerine's name and fruit on them.

mod glyph;
mod pak;
mod program;

use pak::Pak;
use std::path::Path;

const NAME: &str = "Tangerine";
/// These speak about the people and the project behind the engine, who keep their name.
const CREDITS: [&str; 3] = ["The Chromium Authors", "open source", "chromium.org"];
/// Google's own things keep their names. These follow the word Chrome.
const PRODUCTS: [&str; 7] = [" Web Store", " OS", " Remote Desktop", " Enterprise", " Root", " Browser Cloud", " Education"];
/// Pages of the settings that are about Google's assistants only, and names.
const PAGES: [(&str, &str); 7] = [
    ("loadTimeData.getBoolean(\"showAiPage\")", "!1"),
    // A way to our own page, below the switch for the graphics card.
    ("    `:\"\"}\n  </settings-toggle-button>\n\n  ${this.showProcessIsolationSetting_?", "    `:\"\"}\n  </settings-toggle-button>\n  <div class=\"hr\"></div>\n  <cr-link-row label=\"WebGL\" sub-label=\"Games, maps and 3D models in pages\" external @click=\"${()=>window.open('tangerine://home/webgl')}\"></cr-link-row>\n\n  ${this.showProcessIsolationSetting_?"),
    // The list of all of the engine's pages, under the name that they have here.
    ("List of Chrome URLs", "Tangerine's pages"),
    ("<title>Chrome URLs</title>", "<title>Tangerine's pages</title>"),
    ("html`<li>${url}</li>`", "html`<li>${url.replace(\"chrome://\",\"tangerine://\")}</li>`"),
    (">chrome://chrome-urls</a>", ">tangerine://chrome-urls</a>"),
    ("html`<li><a href=\"${info.url}\">${info.url}</a></li>`:html`<li>${info.url}</li>`", "html`<li><a href=\"${info.url}\">${info.url.replace(\"chrome://\",\"tangerine://\")}</a></li>`:html`<li>${info.url.replace(\"chrome://\",\"tangerine://\")}</li>`"),
];
/// Logos in the engine's pictures: the fruit alone, and with room for a name next to it.
const LOGOS: [u16; 11] = [697, 15304, 15306, 15310, 15311, 15357, 15358, 15359, 41300, 41301, 41302];
/// The same among the pages: pictures, and drawings of which one moves.
const PAGE_LOGOS: [u16; 4] = [15150, 15151, 15152, 15188];
const PAGE_DRAWINGS: [u16; 2] = [15154, 15155];
/// Needed as they are. The engine is fine without the rest.
const FILES: [&str; 8] = ["chrome_elf.dll", "d3dcompiler_47.dll", "dxcompiler.dll", "icudtl.dat", "v8_context_snapshot.bin", "vk_swiftshader.dll", "vk_swiftshader_icd.json", "vulkan-1.dll"];

fn main() -> std::io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [engine, folder] = &arguments[..] else { panic!("brand ENGINE FOLDER") };
    let (engine, folder) = (Path::new(engine), Path::new(folder));
    std::fs::create_dir_all(folder.join("locales"))?;
    for file in FILES {
        link(&engine.join(file), &folder.join(file))?;
    }
    let mut texts = Pak::read(&engine.join("locales/en-US.pak"))?;
    let changed = texts.change(|_, text| rename(std::str::from_utf8(text).ok()?).map(String::into_bytes));
    texts.write(&folder.join("locales/en-US.pak"))?;
    let mut pictures = 0;
    for file in ["chrome_100_percent.pak", "chrome_200_percent.pak"] {
        let mut pak = Pak::read(&engine.join(file))?;
        pictures += pak.change(|id, picture| LOGOS.contains(&id).then(|| logo(picture)).flatten());
        pak.write(&folder.join(file))?;
    }
    let mut pages = Pak::read(&engine.join("resources.pak"))?;
    pictures += pages.change(|id, picture| PAGE_LOGOS.contains(&id).then(|| logo(picture)).flatten());
    let drawings = pages.change(|id, _| PAGE_DRAWINGS.contains(&id).then(|| fruit::SVG.into()));
    let signs = pages.change(|_, page| pak::pack(page, change_page));
    pages.write(&folder.join("resources.pak"))?;
    let mut own = std::fs::read(engine.join("libcef.dll"))?;
    assert_eq!(glyph::draw_into(&mut own), glyph::HOW_MANY, "this engine has other logos inside");
    let to = folder.join("libcef.dll");
    let _ = std::fs::remove_file(&to);
    std::fs::write(to, own)?;
    program::make(&engine.join("bootstrap.exe"), &folder.join("Tangerine.exe"))?;
    println!("{changed} texts, {pictures} pictures, {drawings} drawings, {signs} pages");
    Ok(())
}

fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(to);
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()))
}

fn rename(text: &str) -> Option<String> {
    if text == "You and Google" {
        return Some("You".into());
    }
    if CREDITS.iter().any(|credit| text.contains(credit)) {
        return None;
    }
    let mut new = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("Chrom") {
        new += before;
        let is_ours = |after: &str| !after.starts_with(|next: char| next.is_alphanumeric()) && !PRODUCTS.iter().any(|product| after.starts_with(product)) && !new.ends_with("Google ");
        rest = if let Some(after) = after.strip_prefix("ium").or_else(|| after.strip_prefix('e').filter(|after| is_ours(after))) {
            new += NAME;
            after
        } else {
            new += "Chrom";
            after
        };
    }
    new += rest;
    (new != text).then_some(new)
}

fn change_page(page: &str) -> Option<String> {
    let drawn = glyph::draw_into_page(page);
    let shown = drawn.as_deref().unwrap_or(page);
    let new = PAGES.iter().fold(shown.to_string(), |page, (old, new)| page.replace(old, new));
    (new != page).then_some(new)
}

/// The fruit in a picture of the same size, at its left end if there is room for more.
fn logo(picture: &[u8]) -> Option<Vec<u8>> {
    let (width, height) = png::Decoder::new(std::io::Cursor::new(picture)).read_info().ok()?.info().size();
    let (width, height) = (width as usize, height as usize);
    let (side, mut pixels) = (width.min(height), vec![0; width * height * 4]);
    let fruit = fruit::draw(side);
    for row in 0..side {
        pixels[row * width * 4..][..side * 4].copy_from_slice(&fruit[row * side * 4..][..side * 4]);
    }
    Some(encode(width, height, &pixels))
}

fn encode(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    encoder.write_header().and_then(|mut writer| writer.write_image_data(pixels)).expect("a picture in memory");
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_changes_and_the_credits_stay() {
        assert_eq!(rename("Restart Chromium to update").as_deref(), Some("Restart Tangerine to update"));
        assert_eq!(rename("The Chromium Authors"), None);
        assert_eq!(rename("Close window"), None);
        assert_eq!(rename("Set Chrome as default in Chrome settings").as_deref(), Some("Set Tangerine as default in Tangerine settings"));
        assert_eq!(rename("Get it from the Chrome Web Store on your Chromebook"), None);
        assert_eq!(rename("Google Chrome help"), None);
    }
}
