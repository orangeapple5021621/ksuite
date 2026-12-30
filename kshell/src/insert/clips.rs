//! What was copied before. Windows keeps it, and leaves out what password managers mark as secret.

use kit::registry::{number, set_number, USER};
use kit::Sprite;
use windows::core::*;
use windows::ApplicationModel::DataTransfer::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;

const SETTING: &str = r"Software\Microsoft\Clipboard";
const SWITCH: &str = "EnableClipboardHistory";
/// More of a long text is of no use in a list.
const LETTERS: usize = 300;
const SIDE: u32 = 320;

pub enum Body {
    Words(String),
    /// With its width and height as parts of the longer side.
    Picture(Sprite, (f32, f32)),
    Files(String),
}

pub struct Clip {
    item: ClipboardHistoryItem,
    pub body: Body,
}

pub fn is_on() -> bool {
    number(USER, SETTING, SWITCH) == Some(1)
}

pub fn turn_on() {
    set_number(SETTING, SWITCH, 1);
}

/// The newest first. Windows only answers the window in front.
pub fn read() -> Result<Vec<Clip>> {
    let found = Clipboard::GetHistoryItemsAsync()?.join()?;
    if found.Status()? != ClipboardHistoryItemsResultStatus::Success {
        return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
    }
    Ok(found.Items()?.into_iter().filter_map(|item| Some(Clip { body: body(&item).ok()?, item })).collect())
}

fn body(item: &ClipboardHistoryItem) -> Result<Body> {
    let content = item.Content()?;
    if content.Contains(&StandardDataFormats::Bitmap()?)? {
        return picture(&content);
    }
    if content.Contains(&StandardDataFormats::StorageItems()?)? {
        let names: Vec<String> = content.GetStorageItemsAsync()?.join()?.into_iter().filter_map(|item| Some(item.Name().ok()?.to_string())).collect();
        return Ok(Body::Files(names.join(", ")));
    }
    let text = content.GetTextAsync()?.join()?.to_string();
    Ok(Body::Words(shortened(&text)))
}

/// One line without the gaps that only make sense where the text came from.
fn shortened(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().take(LETTERS / 2).collect();
    words.join(" ").chars().take(LETTERS).collect()
}

fn picture(content: &DataPackageView) -> Result<Body> {
    let stream = content.GetBitmapAsync()?.join()?.OpenReadAsync()?.join()?;
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let pictures: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = pictures.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let long = w.max(h).max(1) as f32;
        let (small, part) = (pictures.CreateBitmapScaler()?, (w as f32 / long, h as f32 / long));
        let (w, h) = (((part.0 * SIDE as f32) as u32).max(1), ((part.1 * SIDE as f32) as u32).max(1));
        small.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
        let ready = pictures.CreateFormatConverter()?;
        ready.Initialize(&small, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut pixels = vec![0u32; (SIDE * SIDE) as usize];
        let bytes = std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast(), pixels.len() * 4);
        ready.CopyPixels(std::ptr::null(), SIDE * 4, bytes)?;
        Ok(Body::Picture(Sprite::new(SIDE as usize, pixels), part))
    }
}

impl Clip {
    /// Puts it on the clipboard again.
    pub fn take(&self) -> bool {
        Clipboard::SetHistoryItemAsContent(&self.item).is_ok_and(|status| status == SetHistoryItemAsContentStatus::Success)
    }

    pub fn forget(&self) {
        let _ = Clipboard::DeleteItemFromHistory(&self.item);
    }

    pub fn fits(&self, wanted: &str) -> bool {
        match &self.body {
            Body::Words(text) | Body::Files(text) => text.to_lowercase().contains(&wanted.to_lowercase()),
            Body::Picture(..) => wanted.is_empty(),
        }
    }
}

pub fn forget_all() {
    let _ = Clipboard::ClearHistory();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_become_one_short_line() {
        assert_eq!(shortened("  fn main() {\r\n\t    go();\n}  "), "fn main() { go(); }");
        assert_eq!(shortened(&"a".repeat(5000)).len(), LETTERS);
        assert!(shortened("\u{1F600}".repeat(400).as_str()).chars().count() == LETTERS);
    }
}
