//! What files and folders look like here.

use crate::folder::Entry;
use kit::folder::known;
use kit::Sprite;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use windows::Win32::UI::Shell::*;

/// Files whose icon is their own, not that of their type.
pub const UNIQUE: &[&str] = &["desktop"];

/// For where there is no theme with one.
const FOLDER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><path d="M6 11a3 3 0 0 1 3-3h9.6a3 3 0 0 1 2.1.9L24 12h15a3 3 0 0 1 3 3v6H6z" fill="#cfd3d8"/><rect x="4" y="16" width="40" height="25" rx="3" fill="#f4f5f7"/><path d="M4 38.500a3 3 0 0 0 3 2.500h34a3 3 0 0 0 3-2.500v-1a3 3 0 0 1-3 2.500H7a3 3 0 0 1-3-2.500z" fill="#dfe2e6"/></svg>"##;

/// The folders that every desktop has a picture of their own for.
pub fn has_own(folder: &Entry) -> bool {
    static THOSE: LazyLock<Vec<PathBuf>> = LazyLock::new(|| [FOLDERID_Profile, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos].iter().filter_map(known).collect());
    THOSE.contains(&folder.path)
}

pub fn wears_accent(_: &Path) -> bool {
    false
}

pub fn shows_a_type(_: &str) -> bool {
    false
}

/// What the theme has for every folder without a look of its own.
pub fn usual_folder(size: i32) -> Option<Sprite> {
    kit::icon::named(&["folder".into(), "inode-directory".into()], size)
}

/// The white one.
pub fn own_folder(size: i32) -> Option<Sprite> {
    let Some(mut folder) = usual_folder(size) else { return kit::icon::lines(FOLDER.as_bytes(), size as usize) };
    whiten(&mut folder);
    Some(folder)
}

/// Turns the folders of any theme white, whatever colour they have, and leaves what is painted on them to be seen.
pub fn whiten(folder: &mut Sprite) {
    const WHITE: f32 = 238.0;
    let light = |p: u32| [16, 8, 0].map(|shift| (p >> shift & 255) as f32).iter().sum::<f32>() / 3.0 * 255.0 / (p >> 24).max(1) as f32;
    let solid: Vec<f32> = folder.px.iter().filter(|p| **p >> 24 > 200).map(|p| light(*p)).collect();
    let usual = solid.iter().sum::<f32>() / solid.len().max(1) as f32;
    for p in folder.px.iter_mut().filter(|p| **p >> 24 > 0) {
        let alpha = *p >> 24;
        let grey = (WHITE + (light(*p) - usual) * 0.8).clamp(40.0, 252.0) * alpha as f32 / 255.0 + 0.5;
        *p = alpha << 24 | grey as u32 * 0x0001_0101;
    }
}
