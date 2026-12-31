//! The bar that is there for as long as somebody else sees the screen.

use kit::window::{monitor_at_cursor, screen_at};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Style, Text, View, Win};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Sent to the window that the bar belongs to, with an `Order`.
pub const ORDER: u32 = WM_APP + 2;
/// Another `Sign` waits for the bar.
const NEW: u32 = WM_APP + 3;
const SHADE: f32 = 22.0;
const TALL: f32 = 46.0;
const WORDS: Style = Style::ui(14.0, 550);
const LABEL: Style = Style::ui(13.0, 600);
const GAP: f32 = 6.0;
/// The words start behind the dot.
const START: f32 = 36.0;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(usize)]
pub enum Order {
    Allow,
    Refuse,
    TakeBack,
    Hide,
    ShowAgain,
    Stop,
}

pub const ORDERS: [Order; 6] = [Order::Allow, Order::Refuse, Order::TakeBack, Order::Hide, Order::ShowAgain, Order::Stop];

impl Order {
    fn label(self) -> &'static str {
        match self {
            Order::Allow => "Let them",
            Order::Refuse => "No",
            Order::TakeBack => "Take it back",
            Order::Hide => "Hide my screen",
            Order::ShowAgain => "Show it again",
            Order::Stop => "Stop",
        }
    }
}

/// What there is to say about the one who helps.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sign {
    pub name: String,
    pub asks: bool,
    pub uses: bool,
    pub is_hidden: bool,
}

impl Sign {
    pub fn words(&self) -> String {
        let name = &self.name;
        match self {
            Sign { asks: true, .. } => format!("{name} asks for your mouse and keyboard"),
            Sign { is_hidden: true, .. } => format!("{name} does not see your screen right now"),
            Sign { uses: true, .. } => format!("{name} uses your mouse and keyboard"),
            _ => format!("{name} sees your screen"),
        }
    }

    pub fn orders(&self) -> Vec<Order> {
        let hide = if self.is_hidden { Order::ShowAgain } else { Order::Hide };
        match self {
            Sign { asks: true, .. } => vec![Order::Allow, Order::Refuse, Order::Stop],
            Sign { uses: true, .. } => vec![Order::TakeBack, hide, Order::Stop],
            _ => vec![hide, Order::Stop],
        }
    }
}

pub struct Bar {
    main: Win,
    sign: Sign,
    text: Text,
    seen: Spring,
    over: Option<Order>,
    held: Option<Order>,
}

impl Bar {
    pub fn show(main: Win, sign: Sign) -> Option<Win> {
        let mut bar = Self::new(main, sign);
        let wide = bar.wide();
        let win = Win::overlay("ksuite helped", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(bar)).ok()?;
        place(win, wide);
        win.show(SW_SHOWNA);
        Some(win)
    }

    fn new(main: Win, sign: Sign) -> Self {
        Self { main, sign, text: Text::new(), seen: Spring { to: 1.0, ..Default::default() }, over: None, held: None }
    }

    pub fn change(win: Win, sign: &Sign) {
        let sign = Box::new(sign.clone());
        win.post(NEW, 0, Box::into_raw(sign) as isize);
    }

    fn buttons(&mut self) -> Vec<(Rect, Order)> {
        let mut x = SHADE + START + self.text.width(&self.sign.words(), WORDS) + 16.0;
        let orders = self.sign.orders();
        orders.into_iter().map(|order| {
            let wide = self.text.width(order.label(), LABEL) + 26.0;
            let place = Rect::new(x, SHADE + (TALL - 32.0) / 2.0, wide, 32.0);
            x += wide + GAP;
            (place, order)
        }).collect()
    }

    /// How wide the whole window has to be.
    fn wide(&mut self) -> f32 {
        self.buttons().last().map_or(0.0, |(last, _)| last.right()) + 7.0 + SHADE
    }

    fn at(&mut self, x: f32, y: f32) -> Option<Order> {
        self.buttons().into_iter().find(|(place, _)| place.has(x, y)).map(|(_, order)| order)
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let pill = Rect::new(SHADE, SHADE, c.w as f32 - 2.0 * SHADE, TALL);
        c.shadow(Rect { y: pill.y + 5.0, ..pill }, TALL / 2.0, 14.0, rgba(0x000000, 80).fade(seen));
        c.fill(pill, TALL / 2.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(pill, TALL / 2.0, 1.0, theme::shade(26).fade(seen));
        let y = pill.centre().1;
        let dot = if self.sign.is_hidden && !self.sign.asks { theme::faint() } else { theme::danger() };
        c.fill(Rect::around(pill.x + 21.0, y, 10.0, 10.0), 5.0, dot.fade(seen));
        self.text.draw(c, &self.sign.words(), WORDS, (pill.x + START, y - 0.5), Align::Left, theme::ink().fade(seen));
        for (place, order) in self.buttons() {
            let (is_over, is_held) = (self.over == Some(order), self.held == Some(order));
            let ground = match order {
                Order::Stop => theme::danger().fade(if is_over { 1.0 } else { 0.9 }),
                Order::Allow => theme::accent().fade(if is_over { 1.0 } else { 0.9 }),
                _ => theme::shade(if is_held { 46 } else if is_over { 36 } else { 22 }),
            };
            c.fill(place, 16.0, ground.fade(seen));
            let ink = if matches!(order, Order::Stop | Order::Allow) { theme::WHITE } else { theme::ink() };
            self.text.draw(c, order.label(), LABEL, place.centre(), Align::Centre, ink.fade(seen));
        }
    }
}

/// In the middle of the upper edge, where it covers little.
fn place(win: Win, wide: f32) {
    let screen = monitor_at_cursor();
    let (area, scale) = screen_at(POINT { x: screen.centre().0 as i32, y: screen.centre().1 as i32 }, true);
    let x = area.x + (area.w - wide) / 2.0;
    win.lay(Rect::new(x.max(area.x).round(), area.y - SHADE + 8.0, wide.min(area.w), TALL + 2.0 * SHADE), scale);
}

impl View for Bar {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if self.over == over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(order) = self.held.take().filter(|order| self.at(x, y) == Some(*order)) {
                    self.main.post(ORDER, order as usize, 0);
                }
            }
            Event::User(NEW, _, sign) => {
                self.sign = *unsafe { Box::from_raw(sign as *mut Sign) };
                (self.over, self.held) = (None, None);
                place(win, self.wide());
            }
            Event::User(WM_DISPLAYCHANGE, ..) => place(win, self.wide()),
            // It only goes when nobody sees the screen anymore.
            Event::Close => self.main.post(ORDER, Order::Stop as usize, 0),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.26, 0.9);
        self.draw(canvas);
        moving
    }

    fn hit(&self, _: f32, _: f32) -> Hit {
        if self.over.is_none() { Hit::Drag } else { Hit::Client }
    }
}

/// How it looks, for checks.
pub fn picture(kind: &str, scale: f32) -> Canvas {
    let sign = Sign { name: "Kim".into(), asks: kind == "asks", uses: kind == "uses", is_hidden: kind == "hidden" };
    let mut bar = Bar::new(Win { hwnd: Default::default() }, sign);
    bar.seen.x = 1.0;
    let wide = bar.wide();
    let mut canvas = Canvas::with_margin((wide * scale).ceil() as i32, ((TALL + 2.0 * SHADE) * scale).ceil() as i32, 0, scale);
    bar.draw(&mut canvas);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_always_be_stopped() {
        for bits in 0..8 {
            let sign = Sign { name: "Kim".into(), asks: bits & 1 > 0, uses: bits & 2 > 0, is_hidden: bits & 4 > 0 };
            assert_eq!(sign.orders().last(), Some(&Order::Stop));
            assert!(sign.words().starts_with("Kim "));
        }
        for (i, order) in ORDERS.into_iter().enumerate() {
            assert_eq!(order as usize, i);
        }
    }

    #[test]
    fn its_buttons_lie_beside_each_other() {
        let mut bar = Bar::new(Win { hwnd: Default::default() }, Sign { name: "Kim".into(), uses: true, ..Default::default() });
        let buttons = bar.buttons();
        assert!(buttons.windows(2).all(|pair| pair[0].0.right() < pair[1].0.x) && buttons.len() == 3);
        assert!(bar.wide() > buttons[2].0.right());
    }
}
