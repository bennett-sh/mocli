use anyhow::Result;

/// Shows an ordinary window in front, as far as the compositor allows it.
pub fn bring_forward(
    window: &gpui_kit::AnyWindowHandle,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<()> {
    window.update(cx, |_, window, _| window.activate_window())
}
