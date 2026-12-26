//! Steam Library design tokens: flat dark surfaces, ice-blue accent, Red Hat type.

use gpui_kit::{hsla, px, rgb, BoxShadow, FontWeight, Hsla, Rgba, SharedString};

pub const FONT_BODY: &str = "Red Hat Text";
pub const FONT_MONO: &str = "Red Hat Mono";

pub const R_SM: f32 = 6.;
pub const R_MD: f32 = 8.;

pub const R_SHEET: f32 = 12.;
pub const R_INPUT: f32 = 6.;
pub const INPUT_H: f32 = 32.;
pub const TOGGLE_W: f32 = 38.;
pub const TOGGLE_H: f32 = 22.;
pub const TOGGLE_KNOB: f32 = 16.;

pub const W_400: FontWeight = FontWeight::NORMAL;
pub const W_500: FontWeight = FontWeight::MEDIUM;
pub const W_600: FontWeight = FontWeight::SEMIBOLD;
pub fn font_body() -> SharedString {
    FONT_BODY.into()
}
pub fn font_mono() -> SharedString {
    FONT_MONO.into()
}

pub fn rgb_a(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba {
        r: r as f32 / 255.,
        g: g as f32 / 255.,
        b: b as f32 / 255.,
        a,
    }
}
pub fn rgba_hsla(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    rgb_a(r, g, b, a).into()
}

pub fn accent() -> Rgba {
    rgb(0x8fc7db)
}
pub fn accent_hover() -> Rgba {
    rgb(0xa6d5e6)
}
pub fn on_accent() -> Rgba {
    rgb(0x12242b)
}
pub fn page_bg() -> Rgba {
    rgb(0x222221)
}
pub fn sidebar_fill() -> Rgba {
    rgb(0x1b1b1a)
}
pub fn search_fill() -> Rgba {
    rgb(0x272726)
}
pub fn input_fill() -> Rgba {
    rgb(0x1b1b1a)
}
pub fn panel_fill() -> Rgba {
    rgb(0x2a2a28)
}
pub fn bar_fill() -> Rgba {
    rgb(0x30302e)
}
pub fn raised_fill() -> Rgba {
    rgb(0x343432)
}
pub fn nav_hover() -> Rgba {
    rgb(0x272726)
}
pub fn border_hsla() -> Hsla {
    rgba_hsla(69, 69, 66, 1.)
}
pub fn line_color() -> Rgba {
    rgb(0x333331)
}
pub fn line_hsla() -> Hsla {
    rgba_hsla(51, 51, 49, 1.)
}
pub fn veil() -> Hsla {
    rgba_hsla(14, 14, 13, 0.66)
}
pub fn modal_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba_hsla(0, 0, 0, 0.45),
        offset: gpui_kit::point(px(0.), px(16.)),
        blur_radius: px(48.),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub fn text_primary() -> Rgba {
    rgb(0xecebe8)
}
pub fn text_secondary() -> Rgba {
    rgb(0xb3b1ab)
}
pub fn text_muted() -> Rgba {
    rgb(0x9a9893)
}
pub fn body_text() -> Rgba {
    rgb(0xcfcdc7)
}
pub fn danger_text() -> Rgba {
    rgb(0xe8958a)
}
pub fn danger_fill() -> Hsla {
    rgba_hsla(232, 149, 138, 0.12)
}
pub fn danger_fill_hover() -> Hsla {
    rgba_hsla(232, 149, 138, 0.20)
}
pub fn warning() -> Rgba {
    rgb(0xe3b86a)
}
pub fn success() -> Rgba {
    rgb(0x9bd8a6)
}
pub fn success_fill() -> Hsla {
    rgba_hsla(155, 216, 166, 0.12)
}

pub fn toggle_off() -> Rgba {
    rgb(0x4a4a46)
}
pub fn toggle_knob_on() -> Rgba {
    rgb(0x12242b)
}
pub fn toggle_knob_off() -> Rgba {
    rgb(0xcfcdc7)
}
pub fn card_fill() -> Hsla {
    rgba_hsla(48, 48, 46, 0.65)
}
pub fn accent_wash() -> Hsla {
    rgba_hsla(143, 199, 219, 0.08)
}
pub fn accent_wash_border() -> Hsla {
    rgba_hsla(143, 199, 219, 0.22)
}
pub fn stage_ink_a(a: f32) -> Hsla {
    rgba_hsla(34, 34, 33, a)
}
/// Keep gpui-component's Input/Textarea widgets in our palette.
pub fn apply_component_theme(cx: &mut gpui_kit::App) {
    use gpui_kit::component::theme::{Theme, ThemeMode};
    Theme::change(ThemeMode::Dark, None, cx);
    let t = Theme::global_mut(cx);
    t.font_family = font_body();
    t.mono_font_family = font_mono();
    t.font_size = px(13.);
    t.radius = px(6.);
    let foreground = text_primary().into();
    let highlight: Hsla = accent().into();
    let c = &mut t.colors;
    c.background = page_bg().into();
    c.foreground = foreground;
    c.input = input_fill().into();
    c.ring = highlight;
    c.caret = text_primary().into();
    c.selection = hsla(194. / 360., 0.52, 0.71, 0.35);
    c.primary = highlight;
    c.slider_bar = highlight;
    c.slider_thumb = highlight;
    c.popover = panel_fill().into();
    c.popover_foreground = foreground;
    c.border = border_hsla();
    c.muted_foreground = text_muted().into();
}
