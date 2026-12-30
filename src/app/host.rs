//! The popup's window, which each system handles its own way: Windows keeps one
//! hidden and moves it into place, while Wayland gets a new layer-shell surface
//! every time, since a client cannot hide or place a window there.

use anyhow::{Context as _, Result};
use async_channel::Sender;
use gpui_kit::component::Root;
use gpui_kit::*;

use super::window_background;
use crate::{config::Config, platform::Event, store::SharedStore, ui::popup::Popup};

#[cfg(target_os = "linux")]
pub use linux::Host;
#[cfg(windows)]
pub use win::Host;

#[derive(Clone)]
struct Surface {
    window: AnyWindowHandle,
    view: Entity<Popup>,
}

impl Surface {
    async fn open(
        config: &Config,
        store: SharedStore,
        events: Sender<Event>,
        options: WindowOptions,
        cx: &mut AsyncApp,
    ) -> Result<Self> {
        let config = config.clone();
        let window = cx
            .open_window(options, move |window, cx| {
                let popup = cx.new(|cx| Popup::new(store, &config, events.clone(), window, cx));
                #[cfg(target_os = "linux")]
                linux::dismiss_when_left(&popup, events, window, cx);
                // The popup paints its own translucent background over the backdrop.
                cx.new(|cx| Root::new(popup, window, cx).bg(transparent_black()))
            })
            .await?;
        let view = window
            .read_with(cx, |root, _| root.view().clone().downcast::<Popup>().ok())?
            .context("the popup view was not built")?;
        Ok(Self {
            window: window.into(),
            view,
        })
    }

    fn update(
        &self,
        cx: &mut AsyncApp,
        update: impl FnOnce(&mut Popup, &mut Window, &mut Context<Popup>),
    ) -> Result<()> {
        self.window.update(cx, |_, window, cx| {
            self.view.update(cx, |view, cx| update(view, window, cx));
        })
    }
}

fn options(config: &Config, cx: &App) -> WindowOptions {
    let (width, height) = config.appearance.size.dimensions();
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        )),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // GPUI sees the popup as active, but never throttle it either way.
        inactive_frame_interval: None,
        window_background: window_background(config.appearance.backdrop),
        ..Default::default()
    }
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{HWND, RECT};

    use super::*;
    use crate::platform::{hook, window::PopupWindow};

    pub struct Host {
        surface: Surface,
        popup: PopupWindow,
    }

    impl Host {
        /// Creates the popup hidden; it is reused every time it opens.
        pub async fn new(
            config: &Config,
            takes_focus: bool,
            store: SharedStore,
            events: Sender<Event>,
            cx: &mut AsyncApp,
        ) -> Result<Self> {
            let options = WindowOptions {
                focus: false,
                show: false,
                ..cx.update(|cx| options(config, cx))
            };
            let surface = Surface::open(config, store, events, options, cx).await?;
            let popup = surface
                .window
                .update(cx, |_, window, _| PopupWindow::of(window, takes_focus))??;
            Ok(Self { surface, popup })
        }

        pub fn prepare(&self) -> Result<()> {
            self.popup.prepare()
        }

        /// Only while hidden.
        pub fn set_takes_focus(&mut self, takes_focus: bool) -> Result<()> {
            self.popup.set_takes_focus(takes_focus)
        }

        /// The window that owns what mocli puts on the clipboard.
        pub fn owner(&self) -> HWND {
            self.popup.handle()
        }

        pub async fn show(
            &mut self,
            config: &Config,
            anchor: Option<RECT>,
            cx: &mut AsyncApp,
        ) -> Result<()> {
            self.surface
                .update(cx, |view, window, cx| view.reset(window, cx))?;
            let (width, height) = config.appearance.size.dimensions();
            let rect = self.popup.show(anchor, width, height)?;
            hook::set_popup_rect(Some(rect));
            Ok(())
        }

        pub fn hide(&mut self, restore: bool, _cx: &mut AsyncApp) -> Result<()> {
            self.popup.hide(restore.then(hook::target))
        }

        pub fn with_view(
            &self,
            cx: &mut AsyncApp,
            update: impl FnOnce(&mut Popup, &mut Window, &mut Context<Popup>),
        ) -> Result<()> {
            self.surface.update(cx, update)
        }

        pub fn keystroke(&self, keystroke: Keystroke, cx: &mut AsyncApp) -> Result<()> {
            self.surface.window.update(cx, |_, window, cx| {
                window.dispatch_keystroke(keystroke, cx);
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};

    use super::*;
    use crate::platform::{self, Target, desktop};

    pub struct Host {
        /// Only while the popup is open.
        surface: Option<Surface>,
        store: SharedStore,
        events: Sender<Event>,
    }

    impl Host {
        pub async fn new(
            _config: &Config,
            _takes_focus: bool,
            store: SharedStore,
            events: Sender<Event>,
            _cx: &mut AsyncApp,
        ) -> Result<Self> {
            Ok(Self {
                surface: None,
                store,
                events,
            })
        }

        pub fn prepare(&self) -> Result<()> {
            Ok(())
        }

        /// The popup always takes focus on Wayland.
        pub fn set_takes_focus(&mut self, _takes_focus: bool) -> Result<()> {
            Ok(())
        }

        pub fn owner(&self) -> Target {
            platform::foreground()
        }

        pub async fn show(
            &mut self,
            config: &Config,
            _anchor: Option<platform::Anchor>,
            cx: &mut AsyncApp,
        ) -> Result<()> {
            self.hide(false, cx)?;
            let options = WindowOptions {
                focus: true,
                show: true,
                app_id: Some(desktop::APP_ID.into()),
                // Anchored to no edge, so the compositor centers it.
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: "mocli".into(),
                    layer: Layer::Overlay,
                    anchor: Anchor::empty(),
                    keyboard_interactivity: KeyboardInteractivity::OnDemand,
                    ..Default::default()
                }),
                ..cx.update(|cx| options(config, cx))
            };
            let surface =
                Surface::open(config, self.store.clone(), self.events.clone(), options, cx)
                    .await
                    .context("could not open the popup; it needs a compositor with layer-shell")?;
            surface.update(cx, |view, window, cx| view.reset(window, cx))?;
            self.surface = Some(surface);
            Ok(())
        }

        /// The compositor gives focus back to the app by itself.
        pub fn hide(&mut self, _restore: bool, cx: &mut AsyncApp) -> Result<()> {
            if let Some(surface) = self.surface.take() {
                surface
                    .window
                    .update(cx, |_, window, _| window.remove_window())?;
            }
            Ok(())
        }

        pub fn with_view(
            &self,
            cx: &mut AsyncApp,
            update: impl FnOnce(&mut Popup, &mut Window, &mut Context<Popup>),
        ) -> Result<()> {
            match &self.surface {
                Some(surface) => surface.update(cx, update),
                None => Ok(()),
            }
        }

        pub fn keystroke(&self, _keystroke: Keystroke, _cx: &mut AsyncApp) -> Result<()> {
            Ok(())
        }
    }

    /// Closes the popup once focus moves elsewhere.
    pub(super) fn dismiss_when_left(
        popup: &Entity<Popup>,
        events: Sender<Event>,
        window: &mut Window,
        cx: &mut App,
    ) {
        popup.update(cx, |_, cx| {
            let mut was_active = false;
            cx.observe_window_activation(window, move |_, window, _| {
                if window.is_window_active() {
                    was_active = true;
                } else if std::mem::take(&mut was_active) {
                    platform::hook::close();
                    let _ = events.try_send(Event::Dismiss);
                }
            })
            .detach();
        });
    }
}
