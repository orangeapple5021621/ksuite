//! Files that are dragged into a window and out of one, in the way that programs on X11 have agreed on.

use super::*;
use crate::linux::pointers::{names_of, Pointers, Shape};
use crate::linux::screen::{Drag, Fall, Load, Paths};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_ESCAPE};
use x11rb::protocol::render::{ConnectionExt as _, CreatePictureAux};
use x11rb::protocol::xproto::GrabStatus;

/// The latest way of talking about it.
const VERSION: u32 = 5;
/// How deep the windows of a program lie in those of the window manager, at the most.
const DEEPEST: usize = 16;

/// What is dragged over one of our windows.
pub(super) struct Visitor {
    from: Window_,
    to: Window_,
    id: Id,
    has_files: bool,
    paths: Option<Paths>,
    at: (f32, f32),
    how: Fall,
    /// The other side waits to hear what would happen here.
    owes: bool,
}

/// What is dragged out of one.
pub(super) struct Carried {
    window: Window_,
    load: Load,
    picture: Option<Shape>,
    pointers: HashMap<Fall, Cursor>,
    over: Option<Window_>,
    answer: Fall,
    /// Since when the window under it owes an answer.
    waits: Option<Instant>,
    place: (i16, i16, u32),
    has_moved: bool,
    let_go: Option<Instant>,
}

impl Carried {
    pub(super) fn what(&self) -> Copied {
        self.load.what.clone()
    }

    /// When to stop waiting for somebody who took it and then says nothing any more.
    pub(super) fn end(&self) -> Option<Instant> {
        self.let_go.map(|since| since + PATIENCE * 2)
    }
}

fn over(below: &mut [u32], wide: i32, shape: &Shape, at: (i32, i32)) {
    for (line, from) in shape.pixels.chunks_exact(shape.size.0.max(1) as usize).enumerate() {
        let start = ((at.1 + line as i32) * wide + at.0) as usize;
        for (to, from) in below[start..].iter_mut().zip(from) {
            let rest = 255 - (from >> 24);
            let part = |shift: u32| ((*to >> shift & 255) * rest / 255 + (from >> shift & 255)).min(255) << shift;
            *to = part(0) | part(8) | part(16) | part(24);
        }
    }
}

impl X11 {
    fn say(&self, to: Window_, about: Window_, kind: Atom, data: [u32; 5]) {
        let _ = self.conn.send_event(false, to, EventMask::NO_EVENT, ClientMessageEvent::new(32, about, kind, data));
        let _ = self.conn.flush();
    }

    fn named(&self, fall: Fall) -> Atom {
        match fall {
            Fall::Nothing => x11rb::NONE,
            Fall::Copy => self.atoms.XdndActionCopy,
            Fall::Move => self.atoms.XdndActionMove,
            Fall::Link => self.atoms.XdndActionLink,
        }
    }

    fn numbers(&self, window: Window_, property: Atom) -> Vec<u32> {
        let reply = self.conn.get_property(false, window, property, AtomEnum::ATOM, 0, 1024).ok().and_then(|asked| asked.reply().ok());
        reply.and_then(|reply| reply.value32().map(Iterator::collect)).unwrap_or_default()
    }

    /// Takes what programs say to each other about drags. Returns false if it is none of that.
    pub(super) fn hear_of_drag(&mut self, event: &ClientMessageEvent, id: Id, news: &mut Vec<News>) -> bool {
        let (atoms, data) = (self.atoms, event.data.as_data32());
        match event.type_ {
            kind if kind == atoms.XdndEnter => {
                let kinds = if data[1] & 1 != 0 { self.numbers(data[0], atoms.XdndTypeList) } else { data[2..].to_vec() };
                self.visitor = Some(Visitor { from: data[0], to: event.window, id, has_files: kinds.contains(&atoms.FILES), paths: None, at: (0.0, 0.0), how: Fall::Nothing, owes: false });
            }
            kind if kind == atoms.XdndPosition => self.visit(data, news),
            kind if kind == atoms.XdndLeave => news.extend(self.visitor.take().map(|visitor| News::Drag(visitor.id, Drag::Gone))),
            kind if kind == atoms.XdndDrop => {
                let Some(visitor) = self.visitor.take() else { return true };
                let is_taken = visitor.how != Fall::Nothing;
                self.say(data[0], data[0], atoms.XdndFinished, [event.window, is_taken as u32, self.named(visitor.how), 0, 0]);
                let (x, y) = visitor.at;
                news.push(News::Drag(id, if is_taken { Drag::Fell { x, y, paths: visitor.paths.unwrap_or_default(), how: visitor.how } } else { Drag::Gone }));
            }
            kind if kind == atoms.XdndStatus => self.hear_answer(data),
            kind if kind == atoms.XdndFinished => self.carried = self.carried.take().filter(|carried| carried.over != Some(data[0])),
            _ => return false,
        }
        true
    }

    fn visit(&mut self, data: [u32; 5], news: &mut Vec<News>) {
        let Some(mut visitor) = self.visitor.take().filter(|visitor| visitor.from == data[0]) else { return };
        let Some(corner) = self.by_x(visitor.to).map(|window| window.at) else { return };
        if visitor.paths.is_none() {
            // Nobody can wait for an answer from itself.
            let own = self.carried.as_ref().filter(|carried| carried.window == visitor.from).map(|carried| carried.load.paths.clone());
            let read = |own: &mut Self| own.received(own.atoms.XdndSelection, own.atoms.FILES, data[3]).map(|list| Paths::new(crate::uri::to_paths(&String::from_utf8_lossy(&list))));
            visitor.paths = Some(own.or_else(|| visitor.has_files.then(|| read(self)).flatten()).unwrap_or_default());
        }
        let place = |number: u32, from: i32| ((number & 0xFFFF) as i16 as i32 - from) as f32;
        visitor.at = (place(data[2] >> 16, corner.0), place(data[2], corner.1));
        visitor.owes = true;
        let (id, (x, y), paths) = (visitor.id, visitor.at, visitor.paths.clone().unwrap_or_default());
        self.visitor = Some(visitor);
        if paths.is_empty() {
            self.reply(Fall::Nothing);
        } else {
            news.push(News::Drag(id, Drag::Over { x, y, paths }));
        }
    }

    pub(super) fn reply(&mut self, fall: Fall) {
        /// It wants to hear of every move, not only of those out of some area.
        const ALWAYS: u32 = 2;
        let Some(visitor) = &mut self.visitor else { return };
        if std::mem::take(&mut visitor.owes) | (std::mem::replace(&mut visitor.how, fall) != fall) {
            let (from, to) = (visitor.from, visitor.to);
            self.say(from, from, self.atoms.XdndStatus, [to, ALWAYS | (fall != Fall::Nothing) as u32, 0, 0, self.named(fall)]);
        }
    }

    pub(super) fn begin_carry(&mut self, id: Id, load: Load, picture: Option<Shape>) -> bool {
        let Some(window) = self.window(id).map(|window| window.x) else { return false };
        let mask = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let grab = self.conn.grab_pointer(false, window, mask, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, CURRENT_TIME);
        if !grab.ok().and_then(|asked| asked.reply().ok()).is_some_and(|reply| reply.status == GrabStatus::SUCCESS) {
            return false;
        }
        let now = self.conn.query_pointer(self.root).ok().and_then(|asked| asked.reply().ok());
        // The button may be up again by now.
        let Some(now) = now.filter(|now| now.mask.intersects(KeyButMask::BUTTON1 | KeyButMask::BUTTON3)) else {
            let _ = self.conn.ungrab_pointer(CURRENT_TIME);
            return false;
        };
        let kinds: Vec<Atom> = kinds_of(&load.what).iter().map(|kind| self.atom(kind)).collect();
        let _ = self.conn.set_selection_owner(window, self.atoms.XdndSelection, CURRENT_TIME);
        let _ = self.conn.change_property32(PropMode::REPLACE, window, self.atoms.XdndTypeList, AtomEnum::ATOM, &kinds);
        let place = (now.root_x, now.root_y, self.last.1);
        self.carried = Some(Carried { window, load, picture, pointers: HashMap::new(), over: None, answer: Fall::Nothing, waits: None, place, has_moved: false, let_go: None });
        self.show_carried(Fall::Nothing);
        self.carry_to(place);
        true
    }

    /// Follows the pointer with what is dragged out of a window. Returns false for all that has nothing to do with it.
    pub(super) fn carry_on(&mut self, event: &Event) -> bool {
        match event {
            Event::MotionNotify(event) => {
                self.last = (event.event, event.time, event.root_x as i32, event.root_y as i32, self.last.4);
                self.carry_to((event.root_x, event.root_y, event.time));
            }
            Event::ButtonRelease(event) if matches!(event.detail, 1 | 3) => {
                let Some(carried) = &mut self.carried else { return false };
                carried.let_go = Some(Instant::now());
                if carried.waits.is_none() {
                    self.let_go();
                }
            }
            Event::KeyPress(event) => {
                if self.keys.press(event.detail as u32).key == VK_ESCAPE {
                    self.leave_carried();
                    self.carried = None;
                    let _ = self.conn.ungrab_pointer(CURRENT_TIME);
                } else {
                    self.tell_place();
                }
            }
            _ => return false,
        }
        true
    }

    fn carry_to(&mut self, place: (i16, i16, u32)) {
        let under = self.taker_at(place.0, place.1);
        let atoms = self.atoms;
        let Some(carried) = &mut self.carried else { return };
        carried.place = place;
        if carried.over != under {
            self.leave_carried();
            let Some(carried) = &mut self.carried else { return };
            (carried.over, carried.answer, carried.waits) = (under, Fall::Nothing, None);
            let window = carried.window;
            if let Some(to) = under {
                let kinds = self.numbers(window, atoms.XdndTypeList);
                let kind = |at: usize| kinds.get(at).copied().unwrap_or(x11rb::NONE);
                self.say(to, to, atoms.XdndEnter, [window, VERSION << 24 | 1, kind(0), kind(1), kind(2)]);
            }
            self.show_carried(Fall::Nothing);
        }
        match &mut self.carried {
            Some(carried) if carried.waits.is_some_and(|since| since.elapsed() < PATIENCE) => carried.has_moved = true,
            _ => self.tell_place(),
        }
    }

    /// The window under a point that takes what is dragged.
    fn taker_at(&self, x: i16, y: i16) -> Option<Window_> {
        let mut window = self.root;
        for _ in 0..DEEPEST {
            window = self.conn.translate_coordinates(self.root, window, x, y).ok()?.reply().ok()?.child;
            if window == x11rb::NONE {
                return None;
            }
            if !self.numbers(window, self.atoms.XdndAware).is_empty() {
                return Some(window);
            }
        }
        None
    }

    fn tell_place(&mut self) {
        let wanted = self.named(if self.keys.held().has(VK_CONTROL) { Fall::Copy } else { Fall::Move });
        let Some(carried) = &mut self.carried else { return };
        let Some(to) = carried.over else { return };
        let ((x, y, time), window) = (carried.place, carried.window);
        (carried.waits, carried.has_moved) = (Some(Instant::now()), false);
        self.say(to, to, self.atoms.XdndPosition, [window, 0, (x as u16 as u32) << 16 | y as u16 as u32, time, wanted]);
    }

    fn hear_answer(&mut self, data: [u32; 5]) {
        let falls = [Fall::Copy, Fall::Move, Fall::Link];
        let is_taken = data[1] & 1 != 0;
        let answer = falls.into_iter().find(|fall| is_taken && self.named(*fall) == data[4]).unwrap_or(if is_taken { Fall::Copy } else { Fall::Nothing });
        let Some(carried) = self.carried.as_mut().filter(|carried| carried.over == Some(data[0])) else { return };
        (carried.answer, carried.waits) = (answer, None);
        let (is_over, has_moved) = (carried.let_go.is_some(), carried.has_moved);
        if is_over {
            return self.let_go();
        }
        self.show_carried(answer);
        if has_moved {
            self.tell_place();
        }
    }

    fn leave_carried(&self) {
        let Some(carried) = &self.carried else { return };
        carried.over.iter().for_each(|to| self.say(*to, *to, self.atoms.XdndLeave, [carried.window, 0, 0, 0, 0]));
    }

    fn let_go(&mut self) {
        let _ = self.conn.ungrab_pointer(CURRENT_TIME);
        let Some(carried) = &self.carried else { return };
        match carried.over.filter(|_| carried.answer != Fall::Nothing) {
            Some(to) => self.say(to, to, self.atoms.XdndDrop, [carried.window, 0, carried.place.2, 0, 0]),
            None => {
                self.leave_carried();
                self.carried = None;
            }
        }
        let _ = self.conn.flush();
    }

    /// The pointer carries a picture of the files and says what would happen to them.
    fn show_carried(&mut self, fall: Fall) {
        let Some(carried) = &self.carried else { return };
        let known = carried.pointers.get(&fall).copied().or_else(|| self.pointer_with(carried.picture.as_ref(), fall));
        let Some(pointer) = known else { return };
        let _ = self.conn.change_active_pointer_grab(pointer, CURRENT_TIME, EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION);
        let _ = self.conn.flush();
        self.carried.iter_mut().for_each(|carried| _ = carried.pointers.insert(fall, pointer));
    }

    fn pointer_with(&self, picture: Option<&Shape>, fall: Fall) -> Option<Cursor> {
        let size = self.database.get_value("Xcursor.size", "").ok().flatten();
        let (_, arrow) = Pointers::new(self.database.get_string("Xcursor.theme", "").map(String::from), size).find(names_of(fall))?;
        let beside = (arrow.hot.0 + arrow.size.0 / 3, arrow.hot.1 + arrow.size.1 / 3);
        let (wide, tall) = picture.map_or((0, 0), |picture| picture.size);
        let (w, h) = (arrow.size.0.max(beside.0 + wide), arrow.size.1.max(beside.1 + tall));
        let mut pixels = vec![0; (w * h) as usize];
        picture.iter().for_each(|picture| over(&mut pixels, w, picture, beside));
        over(&mut pixels, w, &arrow, (0, 0));
        self.make_pointer(&Shape { size: (w, h), hot: arrow.hot, pixels }).ok()
    }

    fn make_pointer(&self, shape: &Shape) -> Result<Cursor, ReplyOrIdError> {
        const DEPTH: u8 = 32;
        let (conn, (w, h)) = (&self.conn, (shape.size.0 as u16, shape.size.1 as u16));
        let formats = conn.render_query_pict_formats()?.reply()?.formats;
        let is_ours = |format: &&x11rb::protocol::render::Pictforminfo| format.depth == DEPTH && (format.direct.alpha_mask, format.direct.alpha_shift, format.direct.red_shift) == (255, 24, 16);
        let format = formats.iter().find(is_ours).map_or(0, |format| format.id);
        let (pixmap, gc, picture, pointer) = (conn.generate_id()?, conn.generate_id()?, conn.generate_id()?, conn.generate_id()?);
        conn.create_pixmap(DEPTH, pixmap, self.root, w, h)?;
        conn.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let bytes: Vec<u8> = shape.pixels.iter().flat_map(|pixel| pixel.to_ne_bytes()).collect();
        conn.put_image(ImageFormat::Z_PIXMAP, pixmap, gc, w, h, 0, 0, 0, DEPTH, &bytes)?;
        conn.render_create_picture(picture, pixmap, format, &CreatePictureAux::new())?;
        conn.render_create_cursor(pointer, picture, shape.hot.0 as u16, shape.hot.1 as u16)?;
        conn.render_free_picture(picture)?;
        conn.free_gc(gc)?;
        conn.free_pixmap(pixmap)?;
        Ok(pointer)
    }
}
