//! What the lists say about a program.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub id: String,
    pub version: String,
    pub name: String,
    pub maker: String,
    pub about: String,
    pub site: String,
    pub licence: String,
    pub licence_site: String,
    pub news: String,
    pub hint: String,
    /// What has to be agreed to: its name, and its words or where they are.
    pub agreements: Vec<(String, String)>,
}
