//! The two clipboard manager protocols behind one set of types:
//! `ext-data-control` (Plasma 6 and newer compositors) and its predecessor
//! `wlr-data-control` (older ones). Their requests and events are the same.

use std::os::fd::{BorrowedFd, OwnedFd};

use anyhow::{Context as _, Result};
use wayland_client::{
    Proxy as _, QueueHandle, backend::ObjectId, globals::GlobalList, protocol::wl_seat::WlSeat,
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::ExtDataControlDeviceV1,
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
    ext_data_control_source_v1::ExtDataControlSourceV1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
};

/// What the compositor tells a clipboard manager.
pub enum Change {
    /// A new offer, whose types follow.
    Offer(Offer),
    Type(ObjectId, String),
    Selection(Option<Offer>),
    Primary(Option<Offer>),
    /// The device is gone.
    Finished,
    /// Someone reads content mocli offers.
    Send(ObjectId, String, OwnedFd),
    /// Other content replaced mocli's.
    Cancelled(ObjectId),
}

pub trait Listener {
    fn changed(&mut self, change: Change);
}

pub enum Offer {
    Ext(ExtDataControlOfferV1),
    Wlr(ZwlrDataControlOfferV1),
}

pub enum Source {
    Ext(ExtDataControlSourceV1),
    Wlr(ZwlrDataControlSourceV1),
}

pub enum Device {
    Ext(ExtDataControlDeviceV1),
    Wlr(ZwlrDataControlDeviceV1),
}

pub enum Manager {
    Ext(ExtDataControlManagerV1),
    Wlr(ZwlrDataControlManagerV1),
}

impl Offer {
    pub fn id(&self) -> ObjectId {
        match self {
            Self::Ext(offer) => offer.id(),
            Self::Wlr(offer) => offer.id(),
        }
    }

    pub fn receive(&self, name: String, pipe: BorrowedFd<'_>) {
        match self {
            Self::Ext(offer) => offer.receive(name, pipe),
            Self::Wlr(offer) => offer.receive(name, pipe),
        }
    }

    pub fn destroy(self) {
        match self {
            Self::Ext(offer) => offer.destroy(),
            Self::Wlr(offer) => offer.destroy(),
        }
    }
}

impl Source {
    pub fn id(&self) -> ObjectId {
        match self {
            Self::Ext(source) => source.id(),
            Self::Wlr(source) => source.id(),
        }
    }

    pub fn offer(&self, name: String) {
        match self {
            Self::Ext(source) => source.offer(name),
            Self::Wlr(source) => source.offer(name),
        }
    }

    pub fn destroy(&self) {
        match self {
            Self::Ext(source) => source.destroy(),
            Self::Wlr(source) => source.destroy(),
        }
    }
}

impl Device {
    pub fn set_selection(&self, source: &Source) {
        match (self, source) {
            (Self::Ext(device), Source::Ext(source)) => device.set_selection(Some(source)),
            (Self::Wlr(device), Source::Wlr(source)) => device.set_selection(Some(source)),
            _ => unreachable!("one manager makes both"),
        }
    }

    pub fn set_primary_selection(&self, source: &Source) {
        match (self, source) {
            (Self::Ext(device), Source::Ext(source)) => device.set_primary_selection(Some(source)),
            (Self::Wlr(device), Source::Wlr(source)) => device.set_primary_selection(Some(source)),
            _ => unreachable!("one manager makes both"),
        }
    }
}

impl Manager {
    /// The newer protocol if the compositor has it.
    pub fn bind<S>(globals: &GlobalList, qh: &QueueHandle<S>) -> Result<Self>
    where
        S: wayland_client::Dispatch<ExtDataControlManagerV1, ()>
            + wayland_client::Dispatch<ZwlrDataControlManagerV1, ()>
            + 'static,
    {
        if let Ok(manager) = globals.bind(qh, 1..=1, ()) {
            return Ok(Self::Ext(manager));
        }
        globals
            .bind(qh, 1..=2, ())
            .map(Self::Wlr)
            .context("the compositor does not let apps manage the clipboard")
    }

    pub fn has_primary(&self) -> bool {
        match self {
            Self::Ext(_) => true,
            Self::Wlr(manager) => manager.version() >= 2,
        }
    }

    pub fn device<S>(&self, seat: &WlSeat, qh: &QueueHandle<S>) -> Device
    where
        S: wayland_client::Dispatch<ExtDataControlDeviceV1, ()>
            + wayland_client::Dispatch<ZwlrDataControlDeviceV1, ()>
            + 'static,
    {
        match self {
            Self::Ext(manager) => Device::Ext(manager.get_data_device(seat, qh, ())),
            Self::Wlr(manager) => Device::Wlr(manager.get_data_device(seat, qh, ())),
        }
    }

    pub fn source<S>(&self, qh: &QueueHandle<S>) -> Source
    where
        S: wayland_client::Dispatch<ExtDataControlSourceV1, ()>
            + wayland_client::Dispatch<ZwlrDataControlSourceV1, ()>
            + 'static,
    {
        match self {
            Self::Ext(manager) => Source::Ext(manager.create_data_source(qh, ())),
            Self::Wlr(manager) => Source::Wlr(manager.create_data_source(qh, ())),
        }
    }
}

/// Turns one protocol's events into [`Change`]s for `$state`.
macro_rules! dispatch {
    ($state:ty, $variant:ident, $device_module:ident :: $device:ident,
     $offer_module:ident :: $offer:ident, $source_module:ident :: $source:ident,
     $manager:ident) => {
        impl wayland_client::Dispatch<$device, ()> for $state {
            fn event(
                state: &mut Self,
                _: &$device,
                event: $device_module::Event,
                (): &(),
                _: &wayland_client::Connection,
                _: &wayland_client::QueueHandle<Self>,
            ) {
                use crate::platform::linux::data_control::{Change, Listener as _, Offer};
                let change = match event {
                    $device_module::Event::DataOffer { id } => Change::Offer(Offer::$variant(id)),
                    $device_module::Event::Selection { id } => {
                        Change::Selection(id.map(Offer::$variant))
                    }
                    $device_module::Event::PrimarySelection { id } => {
                        Change::Primary(id.map(Offer::$variant))
                    }
                    $device_module::Event::Finished => Change::Finished,
                    _ => return,
                };
                state.changed(change);
            }

            wayland_client::event_created_child!($state, $device, [
                $device_module::EVT_DATA_OFFER_OPCODE => ($offer, ()),
            ]);
        }

        impl wayland_client::Dispatch<$offer, ()> for $state {
            fn event(
                state: &mut Self,
                offer: &$offer,
                event: $offer_module::Event,
                (): &(),
                _: &wayland_client::Connection,
                _: &wayland_client::QueueHandle<Self>,
            ) {
                use crate::platform::linux::data_control::{Change, Listener as _};
                if let $offer_module::Event::Offer { mime_type } = event {
                    let id = wayland_client::Proxy::id(offer);
                    state.changed(Change::Type(id, mime_type));
                }
            }
        }

        impl wayland_client::Dispatch<$source, ()> for $state {
            fn event(
                state: &mut Self,
                source: &$source,
                event: $source_module::Event,
                (): &(),
                _: &wayland_client::Connection,
                _: &wayland_client::QueueHandle<Self>,
            ) {
                use crate::platform::linux::data_control::{Change, Listener as _};
                let id = wayland_client::Proxy::id(source);
                match event {
                    $source_module::Event::Send { mime_type, fd } => {
                        state.changed(Change::Send(id, mime_type, fd));
                    }
                    $source_module::Event::Cancelled => state.changed(Change::Cancelled(id)),
                    _ => {}
                }
            }
        }

        wayland_client::delegate_noop!($state: $manager);
    };
}
pub(super) use dispatch;
