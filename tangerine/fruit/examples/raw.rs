//! `cargo run -p fruit --example raw -- SIZE`: writes the picture as plain red, green, blue and opacity.
use std::io::Write;

fn main() -> std::io::Result<()> {
    let size = std::env::args().nth(1).and_then(|size| size.parse().ok()).expect("a size in pixels");
    std::io::stdout().write_all(&fruit::draw(size))
}
