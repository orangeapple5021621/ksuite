//! Uses the pages the way a person does, and looks whether Windows followed. This changes the PC it runs on, so it is
//! only for one that is there to be tried on: `ksettings-test.exe tried --ignored --test-threads 1`.

use crate::pages::{display, tools};
use crate::rows::{Change, Control, Group, Row};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

struct Hand(fn() -> Vec<Group>);

impl Hand {
    fn new(page: fn() -> Vec<Group>) -> Self {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(page)
    }

    fn find(&self, title: &str) -> Option<Row> {
        self.0().into_iter().flat_map(|group| group.rows).find(|row| row.title == title)
    }

    fn row(&self, title: &str) -> Row {
        self.find(title).unwrap_or_else(|| panic!("no {title} among {:?}", self.titles()))
    }

    fn titles(&self) -> Vec<String> {
        self.0().into_iter().flat_map(|group| group.rows).map(|row| row.title).collect()
    }

    fn press(&self, title: &str, change: Change) {
        self.row(title).act.unwrap_or_else(|| panic!("{title} can't be changed"))(change);
    }

    fn is_on(&self, title: &str) -> bool {
        matches!(self.row(title).control, Control::Switch(true))
    }

    fn picked(&self, title: &str) -> (Vec<String>, usize) {
        match self.row(title).control {
            Control::Pick { options, chosen } => (options, chosen),
            _ => panic!("{title} is no choice"),
        }
    }

    /// Turns a switch over and back.
    fn turn(&self, title: &str) {
        let before = self.is_on(title);
        for on in [!before, before] {
            self.press(title, Change::On(on));
            assert_eq!(self.is_on(title), on, "{title}");
        }
        println!("ok  {title}");
    }

    /// Takes another choice, then the old one again.
    fn choose(&self, title: &str) {
        let (all, before) = self.picked(title);
        for i in [(before + 1) % all.len(), before] {
            self.press(title, Change::Pick(i));
            assert_eq!(self.picked(title).1, i, "{title}: {}", all[i]);
        }
        println!("ok  {title}, {} choices", all.len());
    }
}

#[test]
#[ignore = "changes the PC it runs on"]
fn sounds() {
    let hand = Hand::new(tools::sounds::read);
    for side in ["To hear with", "To talk into"] {
        let device = || tools::sounds::read().into_iter().find(|group| group.title == side).and_then(|group| group.rows.into_iter().next()).map(|row| row.title);
        let Some(name) = device() else {
            println!("--  nothing {side}");
            continue;
        };
        println!("{side}: {name}");
        hand.press(&name, Change::Press);
        hand.press("Volume", Change::Level(0.4));
        assert!(matches!(hand.row("Volume").control, Control::Level(at, _) if (at - 0.4).abs() < 0.01));
        ["Effects", "Programs may have it to themselves"].iter().for_each(|title| hand.turn(title));
        hand.choose("Quality");
        if side == "To talk into" {
            hand.turn("Hear it yourself");
        }
        hand.press("Name", Change::Text("Tried".into()));
        assert_eq!(device().as_deref().map(|name| name.starts_with("Tried")), Some(true), "{:?}", hand.titles());
        hand.press("Name", Change::Text(name.clone()));
        assert_eq!(device(), Some(name.clone()));
        hand.turn("On");
        hand.press(&name, Change::Press);
    }
    let first = |hand: &Hand| hand.0().into_iter().last().unwrap().rows.into_iter().find(|row| matches!(row.control, Control::Pick { .. })).unwrap().title;
    hand.choose(&first(&hand));
}

#[test]
#[ignore = "changes the PC it runs on"]
fn screens() {
    let hand = Hand::new(display::read);
    println!("{:?}", hand.titles());
    for title in ["Resolution", "Turned"].into_iter().filter(|title| hand.find(title).is_some()) {
        let (all, before) = hand.picked(title);
        let other = (before + 1) % all.len();
        hand.press(title, Change::Pick(other));
        assert!(display::seconds_left().is_some_and(|left| left > 5), "{title}: Windows refused {}", all[other]);
        assert_eq!(hand.picked(title).0[hand.picked(title).1], all[other]);
        display::go_back();
        assert_eq!((hand.picked(title).1, display::seconds_left()), (before, None), "{title}");
        println!("ok  {title}, {} choices, back again", all.len());
    }
    let (all, before) = hand.picked("Resolution");
    hand.press("Resolution", Change::Pick((before + 1) % all.len()));
    display::keep();
    display::go_back();
    assert_ne!(hand.picked("Resolution").1, before, "what was kept stays");
    hand.press("Resolution", Change::Pick(before));
    display::keep();
    println!("ok  Resolution, kept");
}

#[test]
#[ignore = "changes the PC it runs on"]
fn vpn() {
    let hand = Hand::new(tools::vpn_page);
    if hand.find("Server").is_none() {
        panic!("{:?}", hand.titles());
    }
    hand.press("Name", Change::Text("Tried".into()));
    hand.press("Server", Change::Text("127.0.0.1".into()));
    hand.press("User name", Change::Text("somebody".into()));
    hand.press("Password", Change::Text("secret".into()));
    hand.press("All set", Change::Press);
    hand.press("Tried", Change::Press);
    hand.turn("Send everything through it");
    hand.press("Connected", Change::On(true));
    println!("    {}", hand.row("Tried").note);
    assert!(!hand.is_on("Connected"));
    hand.press("Forget this VPN", Change::Press);
    assert!(hand.find("Tried").is_none());
    println!("ok  VPN");
}

#[test]
#[ignore = "changes the PC it runs on"]
fn variables() {
    let hand = Hand::new(tools::variables::read);
    hand.press("Name", Change::Text("KSUITE_TRIED".into()));
    hand.press("Value", Change::Text("one".into()));
    hand.press("All set", Change::Press);
    hand.press("KSUITE_TRIED", Change::Press);
    assert_eq!(kit::registry::string(kit::registry::USER, "Environment", "KSUITE_TRIED").as_deref(), Some("one"));
    hand.press("Remove it for good", Change::Press);
    assert!(hand.find("KSUITE_TRIED").is_none());
    println!("ok  variables");
}
