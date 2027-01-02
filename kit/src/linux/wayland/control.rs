//! Filling the clipboard without a window that is typed into. Otherwise a display takes nothing from such a program.

use super::{in_kind, kinds_of, Copied, Desk, Source};
use std::fs::File;
use std::io::Write;
use wayland_client::{event_created_child, Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{self as device, ZwlrDataControlDeviceV1};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::{self as manager, ZwlrDataControlManagerV1};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::{self as offer, ZwlrDataControlOfferV1};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::{self as source, ZwlrDataControlSourceV1};

pub struct Control {
    all: ZwlrDataControlManagerV1,
    device: Option<ZwlrDataControlDeviceV1>,
}

impl Control {
    pub fn new(all: ZwlrDataControlManagerV1) -> Self {
        Self { all, device: None }
    }
}

impl Desk {
    /// Nothing if the display does not have this.
    pub fn offer_unseen(&mut self, what: &Copied) -> Option<Source> {
        let (control, seat) = (self.control.as_mut()?, self.seat.as_ref()?);
        // As soon as there is one, the display tells of everything that anybody copies.
        let device = control.device.get_or_insert_with(|| control.all.get_data_device(seat, &self.qh, ()));
        let source = control.all.create_data_source(&self.qh, ());
        kinds_of(what).into_iter().for_each(|kind| source.offer(kind));
        device.set_selection(Some(&source));
        Some(Source::Unseen(source))
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for Desk {
    fn event(desk: &mut Self, own: &ZwlrDataControlSourceV1, event: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some((_, what)) = desk.copied.as_ref().filter(|(source, _)| matches!(source, Source::Unseen(source) if source == own)) else { return };
        match event {
            source::Event::Send { mime_type, fd } => {
                let what = what.clone();
                std::thread::spawn(move || File::from(fd).write_all(in_kind(&what, &mime_type).unwrap_or_default()));
            }
            source::Event::Cancelled => {
                own.destroy();
                desk.copied = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for Desk {
    fn event(_: &mut Self, _: &ZwlrDataControlDeviceV1, event: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let device::Event::Selection { id: Some(offer) } | device::Event::PrimarySelection { id: Some(offer) } = event {
            offer.destroy();
        }
    }

    event_created_child!(Desk, ZwlrDataControlDeviceV1, [device::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ())]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for Desk {
    fn event(_: &mut Self, _: &ZwlrDataControlOfferV1, _: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for Desk {
    fn event(_: &mut Self, _: &ZwlrDataControlManagerV1, _: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
