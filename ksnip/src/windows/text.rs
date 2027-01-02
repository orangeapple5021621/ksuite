//! The reader that comes with Windows.

use crate::grab::Shot;
use crate::read::{joined, resized, Word};
use kit::Rect;
use windows::core::Result;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

pub fn nothing() -> &'static str {
    "No text found there"
}

/// All lines with their words, from the top to the bottom.
pub fn words(shot: &Shot) -> Result<Vec<Vec<Word>>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let most = OcrEngine::MaxImageDimension()?.min(5000) as f32 / shot.w.max(shot.h) as f32;
    Ok(read_at(&engine, shot, most.min(2.0))?.into_iter().map(joined).collect())
}

fn read_at(engine: &OcrEngine, shot: &Shot, by: f32) -> Result<Vec<Vec<Word>>> {
    let Shot { w, h, px } = resized(shot, by);
    let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bytes)?;
    let picture = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, w, h)?;
    let found = engine.RecognizeAsync(&picture)?.join()?;
    let mut lines = Vec::new();
    for line in found.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let at = word.BoundingRect()?;
            words.push(Word { text: word.Text()?.to_string_lossy(), place: Rect::new(at.X / by, at.Y / by, at.Width / by, at.Height / by) });
        }
        lines.push(words);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::{private, written};

    #[test]
    #[ignore = "needs a picture in KSNIP_PICTURE"]
    fn sizes_compared() {
        crate::with_com(|| {
            let shot = crate::save::open(std::path::Path::new(&std::env::var("KSNIP_PICTURE").unwrap())).unwrap();
            let engine = OcrEngine::TryCreateFromUserProfileLanguages().unwrap();
            for by in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0] {
                let start = std::time::Instant::now();
                let lines = read_at(&engine, &shot, by).unwrap();
                println!("== {by} in {} ms\n{}", start.elapsed().as_millis(), written(&lines));
            }
            let lines = words(&shot).unwrap();
            println!("== joined\n{}\nunread {:?}\nprivate {:?}", written(&lines), crate::unread::lines(&shot, &lines), private(&lines));
        });
    }
}
