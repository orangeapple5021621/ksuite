//! Hyprland, Sway and everybody else who knows `wlr-screencopy`.

use super::{flat, upright, Flat};
use std::os::fd::{AsFd, OwnedFd};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::{self, WlShmPool};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::{self as manager, ZwlrScreencopyManagerV1};
use windows::core::Result;

struct One {
    output: WlOutput,
    name: String,
    /// Quarters of a turn to the left.
    turned: u32,
    /// Width, height, bytes in a line, and in which way pixels are stored.
    shape: Option<(u32, u32, u32, u32)>,
    memory: Option<OwnedFd>,
    from_below: bool,
    /// Whether it has worked, once that is known.
    done: Option<bool>,
}

struct Desk {
    shm: WlShm,
    all: Vec<One>,
}

/// The picture of each screen, by its name.
pub fn take() -> Result<Vec<(String, Flat)>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Desk>(&conn)?;
    let handle = queue.handle();
    let manager: ZwlrScreencopyManagerV1 = globals.bind(&handle, 1..=3, ())?;
    let mut desk = Desk { shm: globals.bind(&handle, 1..=1, ())?, all: Vec::new() };
    let outputs = globals.contents().clone_list().into_iter().filter(|global| global.interface == WlOutput::interface().name && global.version >= 4);
    desk.all = outputs.enumerate().map(|(i, global)| One { output: globals.registry().bind(global.name, 4, &handle, i), name: String::new(), turned: 0, shape: None, memory: None, from_below: false, done: None }).collect();
    queue.roundtrip(&mut desk)?;
    // All at once, so that they belong to the same moment.
    let frames: Vec<ZwlrScreencopyFrameV1> = desk.all.iter().enumerate().map(|(i, one)| manager.capture_output(0, &one.output, &handle, i)).collect();
    while desk.all.iter().any(|one| one.done.is_none()) {
        queue.blocking_dispatch(&mut desk)?;
    }
    frames.iter().for_each(ZwlrScreencopyFrameV1::destroy);
    desk.all.iter().map(|one| Ok((one.name.clone(), one.picture()?))).collect()
}

impl One {
    fn picture(&self) -> Result<Flat> {
        let (Some(true), Some((w, h, stride, kind)), Some(memory)) = (self.done, self.shape, &self.memory) else { return Err("the display does not show its screen".into()) };
        let mut bytes = vec![0; (stride * h) as usize];
        let mut read = 0;
        while read < bytes.len() {
            match rustix::io::pread(memory, &mut bytes[read..], read as u64)? {
                0 => break,
                more => read += more,
            }
        }
        let mut picture = flat(&bytes, w as usize, h as usize, stride as usize, kind)?;
        if self.from_below {
            picture.px = picture.px.chunks(w as usize).rev().flatten().copied().collect();
        }
        Ok(upright(picture, self.turned))
    }
}

impl Desk {
    fn copy(&mut self, i: usize, frame: &ZwlrScreencopyFrameV1, handle: &QueueHandle<Self>) {
        let one = &mut self.all[i];
        let memory = one.shape.and_then(|(_, h, stride, _)| crate::linux::screen::memory((stride * h) as usize));
        let (Some((w, h, stride, kind)), Some(memory)) = (one.shape, memory) else { return one.done = Some(false) };
        let Ok(kind) = wl_shm::Format::try_from(kind) else { return one.done = Some(false) };
        let pool = self.shm.create_pool(memory.as_fd(), (stride * h) as i32, handle, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, kind, handle, ());
        frame.copy(&buffer);
        pool.destroy();
        one.memory = Some(memory);
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for Desk {
    fn event(desk: &mut Self, own: &ZwlrScreencopyFrameV1, event: frame::Event, i: &usize, _: &Connection, handle: &QueueHandle<Self>) {
        match event {
            frame::Event::Buffer { format, width, height, stride } => {
                let kind = match format {
                    WEnum::Value(kind) => kind as u32,
                    WEnum::Unknown(kind) => kind,
                };
                desk.all[*i].shape = Some((width, height, stride, kind));
                // Later versions first tell of other ways to get it.
                if own.version() < 3 {
                    desk.copy(*i, own, handle);
                }
            }
            frame::Event::BufferDone => desk.copy(*i, own, handle),
            frame::Event::Flags { flags: WEnum::Value(flags) } => desk.all[*i].from_below = flags.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => desk.all[*i].done = Some(true),
            frame::Event::Failed => desk.all[*i].done = Some(false),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, usize> for Desk {
    fn event(desk: &mut Self, _: &WlOutput, event: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let Some(one) = desk.all.get_mut(*i) else { return };
        match event {
            wl_output::Event::Name { name } => one.name = name,
            wl_output::Event::Geometry { transform: WEnum::Value(turned), .. } => one.turned = turned as u32 % 4,
            _ => {}
        }
    }
}

macro_rules! nothing_to_hear {
    ($($from:ty => $event:ty, $with:ty);* $(;)?) => {
        $(impl Dispatch<$from, $with> for Desk {
            fn event(_: &mut Self, _: &$from, _: $event, _: &$with, _: &Connection, _: &QueueHandle<Self>) {}
        })*
    };
}

nothing_to_hear! {
    WlRegistry => wl_registry::Event, GlobalListContents;
    WlShm => wl_shm::Event, ();
    WlShmPool => wl_shm_pool::Event, ();
    WlBuffer => wl_buffer::Event, ();
    ZwlrScreencopyManagerV1 => manager::Event, ();
}
