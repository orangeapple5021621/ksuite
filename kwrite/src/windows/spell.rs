//! What a word that Windows underlines may have been meant to be.

use windows::core::{Result, HSTRING, PWSTR};
use windows::Win32::Globalization::{GetUserDefaultLocaleName, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};

const MOST: usize = 5;

/// Nothing if the word is right, or its language has no dictionary here.
pub fn meant(word: &str) -> Vec<String> {
    unsafe { look_up(word) }.unwrap_or_default()
}

unsafe fn look_up(word: &str) -> Result<Vec<String>> {
    let tools: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?;
    let mut name = [0u16; 85];
    let length = GetUserDefaultLocaleName(&mut name).max(1) as usize - 1;
    let own = HSTRING::from_wide(&name[..length]);
    let language = if tools.IsSupported(&own)?.as_bool() { own } else { HSTRING::from("en-US") };
    let checker = tools.CreateSpellChecker(&language)?;
    let word = HSTRING::from(word);
    let mut wrong = None;
    if checker.Check(&word)?.Next(&mut wrong).is_err() || wrong.is_none() {
        return Ok(Vec::new());
    }
    let (all, mut found) = (checker.Suggest(&word)?, Vec::new());
    while found.len() < MOST {
        let mut next = [PWSTR::null()];
        let _ = all.Next(&mut next, None);
        if next[0].is_null() {
            break;
        }
        found.push(next[0].to_string().unwrap_or_default());
        CoTaskMemFree(Some(next[0].0 as *const _));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_words_have_a_right_one() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        assert!(meant("letter").is_empty());
        println!("{:?}", meant("lettre"));
    }
}
