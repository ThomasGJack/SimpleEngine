//! Thème **Forge Doux** (le même que l'éditeur) : sombre neutre, accent orange.

use tiny_skia::Color;

/// Couleur opaque depuis `0xRRGGBB`.
pub fn rgb(hex: u32) -> Color {
    rgba(hex, 1.0)
}

/// Couleur depuis `0xRRGGBB` et une opacité.
pub fn rgba(hex: u32, a: f32) -> Color {
    let r = ((hex >> 16) & 0xff) as u8;
    let g = ((hex >> 8) & 0xff) as u8;
    let b = (hex & 0xff) as u8;
    let a = if a <= 0.0 {
        0
    } else if a >= 1.0 {
        255
    } else {
        (a * 255.0 + 0.5) as u8
    };
    Color::from_rgba8(r, g, b, a)
}

pub fn bg() -> Color {
    rgb(0x18191c)
}
pub fn bg_deep() -> Color {
    rgb(0x15161a)
}
pub fn panel() -> Color {
    rgb(0x232428)
}
pub fn panel_header() -> Color {
    rgb(0x2a2b30)
}
pub fn border() -> Color {
    rgb(0x383a41)
}
pub fn border_soft() -> Color {
    rgb(0x2f3036)
}
pub fn border_strong() -> Color {
    rgb(0x4a4c53)
}
pub fn text() -> Color {
    rgb(0xe6e6e8)
}
pub fn muted() -> Color {
    rgb(0xa3a6ae)
}
pub fn accent() -> Color {
    rgb(0xf08a3c)
}
pub fn accent_hover() -> Color {
    rgb(0xf59d5a)
}
pub fn on_accent() -> Color {
    rgb(0x1c1d20)
}
pub fn ok() -> Color {
    rgb(0x7bd88f)
}
pub fn error() -> Color {
    rgb(0xff7b72)
}
pub fn white() -> Color {
    rgb(0xffffff)
}
