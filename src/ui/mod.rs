//! Rune UI components for APICraft.

use anomaly_rune_ui::{Paint, Tone};
use rune::{Color, El, Icon, el};
use rune_kit::{ControlSize, IconButton, IconButtonVariant};

use crate::state::MethodChoice;

pub(crate) mod app_bar;
pub(crate) mod context_menu;
pub(crate) mod dialog;
pub(crate) mod pickers;
pub(crate) mod request;
pub(crate) mod response;
pub(crate) mod sidebar;

pub(crate) const SIDEBAR_WIDTH: f32 = 260.0;
pub(crate) const REQUEST_PANEL_H: f32 = 238.0;
pub(crate) const PRIMARY_KEY: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl"
};

pub(crate) fn status_tone(status: u16) -> Tone {
    match status {
        200..=299 => Tone::Success,
        300..=399 => Tone::Accent,
        400..=499 => Tone::Warning,
        _ => Tone::Danger,
    }
}

pub(crate) fn method_color(p: Paint, method: MethodChoice) -> Color {
    match method {
        MethodChoice::Get => p.tone(Tone::Success),
        MethodChoice::Post => p.k.c.text_accent,
        MethodChoice::Put => p.tone(Tone::Warning),
        MethodChoice::Delete => p.tone(Tone::Danger),
        MethodChoice::Head => p.tone(Tone::Accent),
        _ => p.muted(),
    }
}

pub(crate) fn hairline(p: Paint, key: &str) -> El {
    let ink = if p.dark() {
        Color::WHITE.alpha(0.06)
    } else {
        Color::BLACK.alpha(0.06)
    };
    el().key(key)
        .w_full()
        .h(p.hair.max(0.5))
        .fill(ink)
        .a11y_hidden()
}

/// A compact icon-only action with a tooltip and accessible name, replacing toolbar text buttons.
pub(crate) fn icon_btn(glyph: &'static Icon, help: &str, variant: IconButtonVariant) -> IconButton {
    IconButton::new(glyph)
        .control_size(ControlSize::Small)
        .variant(variant)
        .help(help)
}
