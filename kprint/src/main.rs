#![windows_subsystem = "windows"]

//! Shows how something will look on paper, and prints it: `kprint [--name NAME] [--font FONT] [--once] FILE...`

mod page;
mod printer;
mod view;
mod work;
mod worker;

use std::path::PathBuf;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use worker::Job;

#[derive(Default, PartialEq, Debug)]
struct Wish {
    name: String,
    font: String,
    /// Empty for the usual one.
    printer: String,
    /// The files were only made for this.
    once: bool,
    files: Vec<PathBuf>,
}

fn read(words: impl Iterator<Item = String>) -> Wish {
    let (mut wish, mut words) = (Wish::default(), words);
    while let Some(word) = words.next() {
        match word.as_str() {
            "--name" => wish.name = words.next().unwrap_or_default(),
            "--font" => wish.font = words.next().unwrap_or_default(),
            "--printer" => wish.printer = words.next().unwrap_or_default(),
            "--once" => wish.once = true,
            word if word.starts_with("--") => {}
            _ => wish.files.push(word.into()),
        }
    }
    if wish.name.is_empty() {
        wish.name = wish.files.first().and_then(|file| file.file_name()).unwrap_or_default().to_string_lossy().into_owned();
    }
    if wish.font.is_empty() {
        wish.font = kit::text::fixed_font().into();
    }
    wish
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if let [shot, kind, w, h, scale, out] = &words[..] {
        if shot == "--shot" {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
            return;
        }
    }
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let wish = read(words.into_iter());
    if wish.files.is_empty() {
        return;
    }
    let files: Vec<PathBuf> = wish.files.iter().filter_map(|file| std::path::absolute(file).ok()).collect();
    let is_text = !files.iter().any(|file| work::is_picture(file));
    if view::Sheet::open(Job { files: files.clone(), title: wish.name, font: wish.font }, is_text, wish.printer).is_ok() {
        kit::window::run();
    }
    if wish.once {
        files.iter().for_each(|file| _ = std::fs::remove_file(file));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wishes_are_read() {
        let words = |text: &str| read(text.split(' ').map(String::from));
        let wish = words("--name Letter --once a.png b.png");
        assert_eq!((wish.name.as_str(), wish.once, wish.files.len()), ("Letter", true, 2));
        assert_eq!(words(r"C:\x\a.txt --font Arial --unknown"), Wish { name: "a.txt".into(), font: "Arial".into(), printer: String::new(), once: false, files: vec![r"C:\x\a.txt".into()] });
    }
}
