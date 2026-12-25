//! The tray icon, as a `StatusNotifierItem`, which Plasma shows natively.

use anyhow::{Context as _, Result};
use async_channel::Sender;
use ksni::{
    Icon, MenuItem, ToolTip,
    blocking::{Handle, TrayMethods as _},
    menu::{CheckmarkItem, StandardItem},
};

use super::desktop;
use crate::{
    platform::{Event, OpenTarget},
    update,
};

const TOOLTIP: &str = "mocli: clipboard history";

struct Item {
    events: Sender<Event>,
    paused: bool,
    /// The newer version offered in the menu.
    offered: Option<String>,
}

impl Item {
    fn send(&self, event: Event) {
        let _ = self.events.try_send(event);
    }
}

fn entry(label: impl Into<String>, event: fn() -> Event) -> MenuItem<Item> {
    StandardItem {
        label: label.into(),
        activate: Box::new(move |item: &mut Item, _| item.send(event())),
        ..Default::default()
    }
    .into()
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        desktop::APP_ID.into()
    }

    fn title(&self) -> String {
        "mocli".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![icon()]
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: match &self.offered {
                Some(version) => format!("{TOOLTIP} (mocli {version} is available)"),
                None => TOOLTIP.into(),
            },
            ..Default::default()
        }
    }

    /// A left click.
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.send(Event::Show);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut menu = Vec::new();
        if let Some(version) = &self.offered {
            menu.push(entry(format!("Download mocli {version}…"), || {
                Event::Open(OpenTarget::Address(update::RELEASES_PAGE.into()))
            }));
            menu.push(MenuItem::Separator);
        }
        menu.extend([
            entry("Show clipboard history", || Event::Show),
            CheckmarkItem {
                label: "Pause capture".into(),
                checked: self.paused,
                activate: Box::new(|item: &mut Item, _| item.send(Event::TogglePrivate)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            entry("Settings…", || Event::OpenSettings),
            entry("Edit config file", || Event::OpenConfig),
            MenuItem::Separator,
            entry("Quit mocli", || Event::Quit),
        ]);
        menu
    }
}

/// The tray icon, which disappears when this is dropped.
pub struct Tray(Handle<Item>);

impl Tray {
    pub fn set_paused(&self, paused: bool) {
        self.0.update(|item| item.paused = paused);
    }

    pub fn set_update(&mut self, version: Option<&str>) {
        self.0
            .update(|item| item.offered = version.map(str::to_owned));
    }
}

pub fn create(events: Sender<Event>) -> Result<Tray> {
    let item = Item {
        events,
        paused: false,
        offered: None,
    };
    // At login mocli can start before the panel does.
    let handle = item
        .assume_sni_available(true)
        .spawn()
        .context("there is no session bus for the tray")?;
    Ok(Tray(handle))
}

/// A small clipboard, drawn in code like the application icon, as ARGB.
fn icon() -> Icon {
    const SIZE: i32 = 32;
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let clip = (11..21).contains(&x) && (2..8).contains(&y);
            let board = (5..27).contains(&x) && (5..30).contains(&y);
            let line = (9..23).contains(&x) && matches!(y, 13 | 14 | 18 | 19 | 23 | 24);
            let pixel: [u8; 4] = if clip {
                [255, 200, 200, 200]
            } else if line {
                [255, 255, 255, 255]
            } else if board {
                [255, 255, 122, 26]
            } else {
                [0, 0, 0, 0]
            };
            data.extend_from_slice(&pixel);
        }
    }
    Icon {
        width: SIZE,
        height: SIZE,
        data,
    }
}
