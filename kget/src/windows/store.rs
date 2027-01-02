//! Links to Microsoft's Store, which cannot open without Explorer. Most of what they are for is in our list as well.

use crate::view::Page;
use kit::address::decoded;
use windows::core::HSTRING;
use windows::Data::Json::JsonObject;

pub const NAME: &str = "Microsoft's Store";
/// What is said where nothing was found.
pub const NOTHING: &str = "Nothing is called that. What is only in Microsoft's Store is not in this list.";
const LINK: &str = "ms-windows-store:";
/// More than any answer is long.
const MOST: usize = 1 << 20;

/// What a link asks for.
#[derive(PartialEq, Debug)]
pub enum Wish {
    Page(Page),
    Words(String),
    /// Something that only the Store knows by this number.
    Product(String),
}

/// What another program asks for, be it with such a link or with a word for a page.
pub fn read(text: &str) -> Wish {
    let Some(start) = text.get(..LINK.len()).filter(|start| start.eq_ignore_ascii_case(LINK)) else { return Wish::Page(Page::named(text)) };
    let (place, fields) = text[start.len()..].split_once('?').unwrap_or((&text[start.len()..], ""));
    let field = |wanted: &str| fields.split('&').filter_map(|field| field.split_once('=')).find(|(name, _)| name.eq_ignore_ascii_case(wanted)).map(|(_, text)| decoded(text));
    let is_number = |id: &String| (10..=16).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric());
    match place.trim_matches('/').to_ascii_lowercase().as_str() {
        "downloadsandupdates" | "updates" => Wish::Page(Page::Newer),
        "search" => field("query").filter(|words| !words.trim().is_empty()).map_or(Wish::Page(Page::Front), Wish::Words),
        "pdp" => field("productid").filter(is_number).map_or(Wish::Page(Page::Front), Wish::Product),
        _ => Wish::Page(Page::Front),
    }
}

/// Where the Store shows a product in the browser.
pub fn site(product: &str) -> String {
    format!("https://apps.microsoft.com/detail/{product}")
}

/// Asks the Store what a product is called.
pub fn name(product: &str) -> Option<String> {
    let answer = kit::fetch::whole(&format!("https://storeedgefd.dsx.mp.microsoft.com/v9.0/products/{product}?market=US&locale=en-us&deviceFamily=Windows.Desktop"), MOST).ok()??;
    title(&String::from_utf8(answer).ok()?)
}

fn title(answer: &str) -> Option<String> {
    let title = JsonObject::Parse(&HSTRING::from(answer)).ok()?.GetNamedObject(&"Payload".into()).ok()?.GetNamedString(&"Title".into()).ok()?;
    Some(title.to_string()).filter(|title| !title.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_say_what_they_want() {
        let product = |link: &str| read(link) == Wish::Product("9NKSQGP7F2NH".into());
        assert!(product("ms-windows-store://pdp/?ProductId=9NKSQGP7F2NH&mode=mini") && product("MS-Windows-Store:pdp?a=b&productid=9NKSQGP7F2NH"));
        assert_eq!(read("ms-windows-store://search/?query=vlc%20player"), Wish::Words("vlc player".into()));
        assert_eq!(read("ms-windows-store://downloadsandupdates"), Wish::Page(Page::Newer));
        for link in ["ms-windows-store:", "ms-windows-store://pdp/?ProductId=../x", "ms-windows-store://pdp/?PFN=a", "ms-windows-store://search/?query=", "ms-windows-store://home"] {
            assert_eq!(read(link), Wish::Page(Page::Front), "{link}");
        }
        assert_eq!((read(""), read("updates"), read("7zip.7zip")), (Wish::Page(Page::Front), Wish::Page(Page::Newer), Wish::Page(Page::One("7zip.7zip".into()))));
    }

    #[test]
    fn the_name_is_the_one_of_the_product() {
        assert_eq!(title(r#"{"Payload":{"Images":[{"Title":"Logo"}],"Title":"What \"is\" it"}}"#).as_deref(), Some("What \"is\" it"));
        assert!(title(r#"{"Payload":{"Title":" "}}"#).is_none() && title(r#"{"Title":"x"}"#).is_none() && title("<html>").is_none());
    }
}
