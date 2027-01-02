use super::*;

const NOWHERE: Win = Win { hwnd: windows::Win32::Foundation::HWND(std::ptr::null_mut()) };

/// A window with panes that never start a shell of their own.
fn term(panes: usize) -> Term {
    let mut term = Term::new(Book::default());
    for _ in 0..panes {
        let shell = Shell { name: "Test".into(), command: "no-such-program.exe".into(), folder: String::new() };
        term.open(shell, None, None);
    }
    term
}

fn draw(term: &mut Term) {
    let mut c = Canvas::new(1000, 600);
    (0..90).for_each(|_| _ = term.draw(NOWHERE, &mut c, 1.0 / 60.0));
}

fn click(term: &mut Term, hot: Hot) {
    let (x, y) = term.hot.iter().rev().find(|(_, known)| *known == hot).unwrap_or_else(|| panic!("{hot:?} is not there")).0.centre();
    term.moved(NOWHERE, x, y);
    term.down(NOWHERE, Button::Left, x, y);
    term.up(NOWHERE, Button::Left, x, y);
    draw(term);
}

#[test]
fn tabs_are_opened_chosen_and_closed() {
    let mut term = term(3);
    draw(&mut term);
    let ids: Vec<usize> = term.tabs.iter().map(|tab| tab.focus).collect();
    click(&mut term, Hot::Tab(0));
    assert_eq!(term.at, 0);
    click(&mut term, Hot::Shut(0));
    assert_eq!(term.tabs.iter().map(|tab| tab.focus).collect::<Vec<_>>(), ids[1..]);
    term.act(NOWHERE, Action::LastTab);
    assert_eq!(term.at, 1);
    term.act(NOWHERE, Action::NextTab);
    assert_eq!(term.at, 0);
    term.close(Closing::Others(1));
    assert_eq!((term.tabs.len(), term.at, term.tab().focus), (1, 0, ids[2]));
}

#[test]
fn a_dragged_tab_trades_places() {
    let mut term = term(3);
    draw(&mut term);
    let first = term.tabs[0].focus;
    let (from, to) = (term.tabs[0].x.x + 40.0, term.tabs[2].x.x + 60.0);
    term.down(NOWHERE, Button::Left, from, 20.0);
    for step in 0..=20 {
        term.moved(NOWHERE, from + (to - from) * step as f32 / 20.0, 20.0);
        draw(&mut term);
    }
    term.up(NOWHERE, Button::Left, to, 20.0);
    draw(&mut term);
    assert_eq!((term.tabs[2].focus, term.at), (first, 2));
    assert!(term.tabs.windows(2).all(|two| two[0].x.x < two[1].x.x));
}

#[test]
fn panes_split_and_close() {
    let mut term = term(1);
    draw(&mut term);
    let first = term.tab().focus;
    term.split(false);
    let second = term.tab().focus;
    term.split(true);
    draw(&mut term);
    assert_eq!((term.tab().panes.len(), term.dividers.len()), (3, 2));
    term.beside(NOWHERE, (0.0, -1.0));
    // Without a window there is no size, so neighbours are looked for in the areas themselves.
    let areas = term.tab().areas(Rect::new(0.0, 40.0, 1000.0, 560.0)).0;
    assert_eq!(beside(&areas, second, (-1.0, 0.0)), Some(first));
    term.act(NOWHERE, Action::Zoom);
    draw(&mut term);
    assert!(term.tab().alone && term.dividers.is_empty());
    term.act(NOWHERE, Action::Zoom);
    term.remove(term.tab().focus);
    assert_eq!(term.tab().panes.len(), 2);
    term.remove(first);
    assert_eq!((term.tab().panes.len(), term.tab().focus), (1, second));
}

#[test]
fn a_divider_follows_the_mouse() {
    let mut term = term(1);
    term.split(false);
    draw(&mut term);
    let (x, y) = term.dividers[0].line.centre();
    term.moved(NOWHERE, x, y);
    assert!(term.pointer() == Pointer::Across);
    term.down(NOWHERE, Button::Left, x, y);
    term.moved(NOWHERE, 300.0, y);
    term.up(NOWHERE, Button::Left, 300.0, y);
    draw(&mut term);
    assert!((term.dividers[0].line.centre().0 - 300.0).abs() < 2.0);
}

#[test]
fn the_finder_takes_the_keys_and_gives_them_back() {
    let mut term = term(1);
    draw(&mut term);
    term.press(NOWHERE, VK_F, true, true, false);
    assert!(term.finding);
    term.letter(NOWHERE, 'a');
    assert_eq!(term.pane().finder.as_ref().unwrap().what.text(), "a");
    draw(&mut term);
    click(&mut term, Hot::Leave);
    assert!(!term.finding && term.pane().finder.is_none());
}

#[test]
fn questions_wait_for_an_answer() {
    let mut term = term(2);
    draw(&mut term);
    let ask = |term: &mut Term| term.question = Some((Question::Close(Closing::Tab(1), "ping".into()), Spring { x: 0.0, v: 0.0, to: 1.0 }));
    ask(&mut term);
    draw(&mut term);
    term.press(NOWHERE, VK_T, true, true, false);
    assert_eq!(term.tabs.len(), 2, "keys go to the question");
    click(&mut term, Hot::No);
    assert!(term.question.is_none() && term.tabs.len() == 2);
    ask(&mut term);
    draw(&mut term);
    click(&mut term, Hot::Yes);
    assert_eq!(term.tabs.len(), 1);
}

#[test]
fn settings_dress_every_pane() {
    let mut term = term(1);
    term.split(true);
    term.book.wear("", READY[1].1.iter().copied());
    term.dress();
    let back = term.book.look("").scheme.back;
    assert!(term.tab().panes.iter().all(|pane| pane.look.scheme.back == back));
    for (_, values) in READY {
        term.book.wear("", values.iter().copied());
        term.dress();
        draw(&mut term);
    }
}

#[test]
fn paths_fit_into_a_command() {
    if cfg!(windows) {
        assert_eq!((quoted(r"C:\a\b.txt"), quoted(r"C:\my files\b.txt")), (r"C:\a\b.txt".into(), "\"C:\\my files\\b.txt\"".into()));
    } else {
        assert_eq!((quoted("/a/b.txt"), quoted("/it's $5"), quoted("")), ("/a/b.txt".into(), r"'/it'\''s $5'".into(), "''".into()));
    }
}
