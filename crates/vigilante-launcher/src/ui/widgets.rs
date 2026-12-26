#![allow(dead_code)]
//! Shared Steam Library UI primitives: flat dark surfaces, 6px controls, Red Hat type.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::Disableable;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::icons::Icon;
use super::theme;

pub fn icon(ic: Icon, size: Pixels, color: impl Into<Hsla>) -> Svg {
    svg()
        .path(ic.asset_path())
        .size(size)
        .flex_none()
        .text_color(color.into())
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(24.))
        .line_height(px(30.))
        .font_weight(theme::W_600)
        .text_color(theme::text_primary())
        .child(text.into())
}

pub fn page_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(15.))
        .line_height(px(20.))
        .font_weight(theme::W_600)
        .text_color(theme::text_primary())
        .child(text.into())
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .font_weight(theme::W_600)
        .text_color(theme::text_primary())
        .child(text.into())
}

pub fn item_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(theme::W_500)
        .text_color(theme::text_primary())
        .child(text.into())
}

pub fn body_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(22.))
        .text_color(theme::body_text())
        .child(text.into())
}

pub fn muted_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(theme::text_muted())
        .child(text.into())
}

pub fn meta_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(theme::text_muted())
        .child(text.into())
}

pub fn dialog_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(20.))
        .line_height(px(26.))
        .font_weight(theme::W_600)
        .text_color(theme::text_primary())
        .child(text.into())
}

pub fn field_label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(theme::W_500)
        .text_color(theme::text_secondary())
        .child(text.into())
}

// ---------------------------------------------------------------------------
// Buttons and small controls
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
    Primary,
    Outline,
    Ghost,
    Danger,
}

#[derive(Clone, Copy)]
pub struct ButtonSize {
    pub height: f32,
    pub padding_x: f32,
    pub text_size: f32,
}

pub const BTN_MD: ButtonSize = ButtonSize {
    height: 36.,
    padding_x: 16.,
    text_size: 13.,
};
pub const BTN_SM: ButtonSize = ButtonSize {
    height: 32.,
    padding_x: 14.,
    text_size: 13.,
};
pub const BTN_LG: ButtonSize = ButtonSize {
    height: 40.,
    padding_x: 24.,
    text_size: 14.,
};

pub fn button_styled(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    ic: Option<Icon>,
    label: SharedString,
    size: ButtonSize,
    enabled: bool,
) -> Stateful<Div> {
    let px_h = match kind {
        ButtonKind::Primary => size.padding_x,
        ButtonKind::Outline => size.padding_x - 2.,
        ButtonKind::Ghost => size.padding_x - 4.,
        ButtonKind::Danger => size.padding_x - 2.,
    };
    let b = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(size.height))
        .px(px(px_h))
        .rounded(px(theme::R_SM))
        .whitespace_nowrap()
        .text_size(px(size.text_size))
        .line_height(px(20.))
        .when_some(ic, |b, ic| {
            let color: Hsla = match kind {
                ButtonKind::Primary => theme::on_accent().into(),
                ButtonKind::Outline => theme::text_primary().into(),
                ButtonKind::Ghost => theme::text_secondary().into(),
                ButtonKind::Danger => theme::danger_text().into(),
            };
            b.child(icon(ic, px(16.), color))
        })
        .child(label);
    let b = match kind {
        ButtonKind::Primary => b
            .bg(theme::accent())
            .text_color(theme::on_accent())
            .font_weight(theme::W_600)
            .hover(|s| s.bg(theme::accent_hover())),
        ButtonKind::Outline => b
            .border_1()
            .border_color(theme::border_hsla())
            .text_color(theme::text_primary())
            .font_weight(theme::W_500)
            .hover(|s| s.bg(theme::nav_hover())),
        ButtonKind::Ghost => b
            .text_color(theme::text_secondary())
            .font_weight(theme::W_500)
            .hover(|s| s.bg(theme::nav_hover()).text_color(theme::text_primary())),
        ButtonKind::Danger => b
            .text_color(theme::danger_text())
            .font_weight(theme::W_500)
            .hover(|s| s.bg(theme::danger_fill())),
    };
    if !enabled {
        return b.opacity(0.45).cursor_not_allowed();
    }
    b.cursor_pointer()
}

pub fn button(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    button_styled(id, kind, None, label.into(), BTN_MD, true)
}

pub fn button_sm(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    button_styled(id, kind, None, label.into(), BTN_SM, true)
}

pub fn button_enabled(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_styled(id, kind, None, label.into(), BTN_MD, enabled)
}

pub fn button_sm_enabled(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_styled(id, kind, None, label.into(), BTN_SM, enabled)
}

pub fn action_button(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let b = button_styled(id, kind, None, label.into(), BTN_MD, enabled);
    if enabled {
        b.on_click(on_click)
    } else {
        b
    }
}

pub fn action_button_sm(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let b = button_styled(id, kind, None, label.into(), BTN_SM, enabled);
    if enabled {
        b.on_click(on_click)
    } else {
        b
    }
}

pub fn icon_action_button(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    ic: Icon,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    button_styled(id, kind, Some(ic), label.into(), BTN_MD, true).on_click(on_click)
}

pub fn icon_button_sm(
    id: impl Into<ElementId>,
    kind: ButtonKind,
    ic: Icon,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let b = button_styled(id, kind, Some(ic), label.into(), BTN_SM, enabled);
    if enabled {
        b.on_click(on_click)
    } else {
        b
    }
}

/// Square 32×32 flat icon button used in headers and toolbars.
pub fn icon_flat(
    id: impl Into<ElementId>,
    ic: Icon,
    active: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(32.))
        .rounded(px(theme::R_SM))
        .when(active, |d| {
            d.bg(theme::bar_fill()).text_color(theme::text_primary())
        })
        .when(!active, |d| d.text_color(theme::text_muted()))
        .when(!enabled, |d| d.opacity(0.35).cursor_not_allowed())
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(theme::nav_hover()))
                .on_click(on_click)
        })
        .child(icon(
            ic,
            px(16.),
            if active {
                Hsla::from(theme::text_primary())
            } else {
                Hsla::from(theme::text_muted())
            },
        ))
}

/// Flat text link in accent colour (or muted/given colour).
pub fn link_text(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    color: impl Into<Hsla>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(4.))
        .h(px(30.))
        .px(px(10.))
        .rounded(px(theme::R_SM))
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(theme::W_500)
        .text_color(color.into())
        .hover(|s| s.bg(theme::nav_hover()))
        .on_click(on_click)
        .child(label.into())
}

pub fn toggle(id: impl Into<ElementId>, on: bool, disabled: bool) -> Stateful<Div> {
    let knob_size = theme::TOGGLE_KNOB;
    let left = if on {
        theme::TOGGLE_W - knob_size - 3.
    } else {
        3.
    };
    div()
        .id(id)
        .relative()
        .flex_none()
        .w(px(theme::TOGGLE_W))
        .h(px(theme::TOGGLE_H))
        .rounded(px(theme::TOGGLE_H / 2.))
        .bg(if on {
            theme::accent()
        } else {
            theme::toggle_off()
        })
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| d.cursor_pointer())
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(left))
                .size(px(knob_size))
                .rounded_full()
                .bg(if on {
                    theme::toggle_knob_on()
                } else {
                    theme::toggle_knob_off()
                }),
        )
}

pub fn checkbox_small(
    id: impl Into<ElementId>,
    checked: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(18.))
        .rounded(px(4.))
        .border_1()
        .border_color(if checked {
            theme::accent().into()
        } else {
            theme::border_hsla()
        })
        .bg(if checked {
            theme::accent().into()
        } else {
            Hsla::from(rgb(0x1b1b1a))
        })
        .when(disabled, |d| d.opacity(0.45).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer().on_click(on_click))
        .when(checked, |d| {
            d.child(icon(Icon::Check, px(14.), theme::on_accent()))
        })
}

pub fn radio(
    id: impl Into<ElementId>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(if selected {
            theme::accent().into()
        } else {
            theme::border_hsla()
        })
        .cursor_pointer()
        .on_click(on_click)
        .when(selected, |d| {
            d.child(div().size(px(8.)).rounded_full().bg(theme::accent()))
        })
}

// ---------------------------------------------------------------------------
// Tabs & dropdowns
// ---------------------------------------------------------------------------

/// Flat tab strip used by game pages.
pub fn nav_tabs<T: Copy + PartialEq + 'static, L: Clone + Into<SharedString>>(
    id: &str,
    items: &[(T, L)],
    active: T,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let on_select = Rc::new(on_select);
    let mut row = div().flex().items_center().gap(px(2.)).min_w_0();
    for (i, (value, label)) in items.iter().enumerate() {
        let is_active = *value == active;
        let v = *value;
        let cb = on_select.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-tab-{i}")))
                .flex()
                .flex_none()
                .items_center()
                .h(px(32.))
                .px(px(12.))
                .rounded(px(theme::R_SM))
                .text_size(px(13.))
                .font_weight(theme::W_500)
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(if is_active {
                    theme::text_primary()
                } else {
                    theme::text_secondary()
                })
                .when(is_active, |d| d.bg(theme::bar_fill()))
                .when(!is_active, |d| {
                    d.hover(|s| s.bg(theme::nav_hover()).text_color(theme::text_primary()))
                })
                .on_click(move |_, w, cx| cb(v, w, cx))
                .child(label.clone().into()),
        );
    }
    row
}

/// Compact segmented options (filters, log level, etc.).
pub fn tabs<T: Copy + PartialEq + 'static, L: Clone + Into<SharedString>>(
    id: &str,
    items: &[(T, L)],
    active: T,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let on_select = Rc::new(on_select);
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(2.))
        .min_w_0();
    for (i, (value, label)) in items.iter().enumerate() {
        let is_active = *value == active;
        let v = *value;
        let cb = on_select.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-opt-{i}")))
                .flex()
                .flex_none()
                .items_center()
                .h(px(28.))
                .px(px(10.))
                .rounded(px(theme::R_SM))
                .text_size(px(12.5))
                .font_weight(theme::W_500)
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(if is_active {
                    theme::text_primary()
                } else {
                    theme::text_secondary()
                })
                .when(is_active, |d| d.bg(theme::bar_fill()))
                .when(!is_active, |d| {
                    d.hover(|s| s.bg(theme::nav_hover()).text_color(theme::text_primary()))
                })
                .on_click(move |_, w, cx| cb(v, w, cx))
                .child(label.clone().into()),
        );
    }
    row
}

/// Dropdown trigger that matches the design's dark select control.
pub fn dropdown(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    height: f32,
    enabled: bool,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> AnyElement {
    let id: SharedString = id.into();
    let trigger_id: ElementId = SharedString::from(format!("dd-{id}")).into();
    let mut b = Button::new(trigger_id)
        .label(label.into())
        .ghost()
        .h(px(height))
        .px(px(12.))
        .rounded(px(theme::R_SM))
        .bg(theme::bar_fill())
        .text_color(theme::text_primary())
        .text_size(px(13.))
        .font_weight(theme::W_500)
        .child(icon(Icon::ChevronDown, px(14.), theme::text_muted()));
    if !enabled {
        b = b.disabled(true).opacity(0.5);
    }
    b.dropdown_menu(menu).into_any_element()
}

pub fn menu_choice(
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    let label: SharedString = label.into();
    let label = if selected {
        SharedString::from(format!("• {label}"))
    } else {
        label
    };
    PopupMenuItem::new(label)
        .checked(selected)
        .on_click(on_click)
}

// ---------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------

pub fn input_surface() -> Div {
    div()
        .rounded(px(theme::R_INPUT))
        .bg(theme::input_fill())
        .border_1()
        .border_color(theme::border_hsla())
        .font_family(theme::font_body())
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(theme::text_primary())
}

pub fn new_input(
    window: &mut Window,
    cx: &mut App,
    value: &str,
    placeholder: &str,
) -> Entity<InputState> {
    new_input_with_mask(window, cx, value, placeholder, false)
}

pub fn new_input_with_mask(
    window: &mut Window,
    cx: &mut App,
    value: &str,
    placeholder: &str,
    masked: bool,
) -> Entity<InputState> {
    let (value, placeholder) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| {
        let mut s = InputState::new(window, cx);
        if masked {
            s.set_masked(true, window, cx);
        }
        s.set_placeholder(placeholder, window, cx);
        s.set_value(value, window, cx);
        s
    })
}

pub fn new_textarea(
    window: &mut Window,
    cx: &mut App,
    value: &str,
    rows: usize,
) -> Entity<TextareaState> {
    let value = value.to_string();
    cx.new(|cx| {
        let mut s = TextareaState::new(window, cx).rows(rows);
        s.set_value(value, window, cx);
        s
    })
}

pub fn on_commit<V: 'static>(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<V>,
    on_commit: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
) {
    cx.subscribe_in(
        input,
        window,
        move |this, state, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                let value = state.read(cx).value().trim().to_string();
                on_commit(this, value, window, cx);
            }
        },
    )
    .detach();
}

pub fn input_box(input: &Entity<InputState>, disabled: bool) -> Div {
    input_box_sized(input, disabled, theme::INPUT_H)
}

pub fn input_box_sized(input: &Entity<InputState>, disabled: bool, height: f32) -> Div {
    input_surface()
        .relative()
        .flex()
        .items_center()
        .w_full()
        .h(px(height))
        .px(px(12.))
        .when(disabled, |d| d.opacity(0.5))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).appearance(false).disabled(disabled)),
        )
}

pub fn search_box(input: &Entity<InputState>) -> Div {
    search_box_sized(input, false, theme::INPUT_H)
}

pub fn search_box_sized(input: &Entity<InputState>, filled: bool, height: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .w_full()
        .h(px(height))
        .px(px(10.))
        .rounded(px(theme::R_SM))
        .when(filled, |d| d.bg(theme::search_fill()))
        .when(!filled, |d| d.border_1().border_color(theme::border_hsla()))
        .text_color(theme::text_muted())
        .child(icon(Icon::Search, px(16.), theme::text_muted()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(input).appearance(false)),
        )
}

pub fn textarea_box(state: &Entity<TextareaState>, rows: usize) -> Div {
    input_surface()
        .relative()
        .w_full()
        .h(px(rows as f32 * 20. + 24.))
        .px(px(14.))
        .py(px(12.))
        .child(Textarea::new(state).appearance(false).h_full())
}

pub fn code_textarea(state: &Entity<TextareaState>) -> Div {
    div()
        .relative()
        .w_full()
        .flex_1()
        .min_h(px(120.))
        .rounded(px(theme::R_MD))
        .bg(theme::input_fill())
        .border_1()
        .border_color(theme::border_hsla())
        .px(px(16.))
        .py(px(14.))
        .font_family(theme::font_mono())
        .text_size(px(13.))
        .line_height(px(22.))
        .text_color(theme::body_text())
        .child(Textarea::new(state).appearance(false).size_full())
}

// ---------------------------------------------------------------------------
// Banners, progress, dividers, rows
// ---------------------------------------------------------------------------

pub fn divider() -> Div {
    div().h(px(1.)).w_full().bg(theme::line_color())
}

pub fn banner(text: impl Into<SharedString>, fg: Rgba, bg: Hsla, border: Hsla) -> Div {
    let text: SharedString = text.into();
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .w_full()
        .min_w_0()
        .px(px(12.))
        .py(px(9.))
        .rounded(px(theme::R_SM))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(fg)
        .child(div().flex_1().min_w_0().child(text))
}

pub fn error_banner(text: impl Into<SharedString>) -> Div {
    banner(
        text,
        theme::danger_text(),
        theme::danger_fill(),
        theme::danger_fill_hover(),
    )
}

pub fn success_banner(text: impl Into<SharedString>) -> Div {
    banner(
        text,
        theme::success(),
        theme::success_fill(),
        Hsla::from(theme::success()),
    )
}

pub fn info_banner(text: impl Into<SharedString>) -> Div {
    banner(
        text,
        theme::text_primary(),
        theme::accent_wash(),
        theme::accent_wash_border(),
    )
}

pub fn progress_bar(fraction: f32, label: Option<SharedString>) -> Div {
    let frac = fraction.clamp(0.0, 1.0);
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w_full()
        .children(label.map(|l| {
            div()
                .text_size(px(11.5))
                .text_color(theme::text_muted())
                .child(l)
        }))
        .child(
            div()
                .w_full()
                .h(px(4.))
                .rounded(px(2.))
                .bg(rgb(0x3a3a37))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(frac))
                        .rounded(px(2.))
                        .bg(theme::accent()),
                ),
        )
}

pub fn switch_row(
    id: &'static str,
    title: impl Into<SharedString>,
    description: Option<&str>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let title: SharedString = title.into();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .w_full()
        .min_h(px(60.))
        .py(px(8.))
        .border_t_1()
        .border_color(theme::line_hsla())
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(theme::text_primary())
                        .child(title),
                )
                .when_some(description.map(str::to_string), |d, desc| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme::text_muted())
                            .child(desc),
                    )
                }),
        )
        .child(toggle(SharedString::from(format!("{id}-sw")), on, false))
}

pub fn setting_row(
    title: impl Into<SharedString>,
    description: Option<String>,
    right: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .w_full()
        .min_h(px(60.))
        .py(px(8.))
        .border_t_1()
        .border_color(theme::line_hsla())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_1()
                .min_w(px(240.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(theme::text_primary())
                        .child(title.into()),
                )
                .when_some(description, |d, desc| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme::text_muted())
                            .child(desc),
                    )
                }),
        )
        .child(div().flex_none().child(right))
}

// ---------------------------------------------------------------------------
// Dialogs & overlays
// ---------------------------------------------------------------------------

/// Modal sheet matching the design: 28px padding, #2A2A28 fill, 12px radius.
pub fn dialog_sheet(
    id: SharedString,
    title: impl Into<SharedString>,
    width: f32,
    body: AnyElement,
    footer: Option<AnyElement>,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    show_close: bool,
) -> AnyElement {
    let on_close = Rc::new(on_close);
    let close_cb = on_close.clone();
    let close_id = SharedString::from(format!("{id}-close"));
    let mut card = div()
        .id(SharedString::from(format!("{id}-sheet")))
        .occlude()
        .flex()
        .flex_col()
        .w(px(width))
        .max_w(relative(0.94))
        .max_h(relative(0.92))
        .p(px(28.))
        .rounded(px(theme::R_SHEET))
        .bg(theme::panel_fill())
        .border_1()
        .border_color(theme::border_hsla())
        .shadow(theme::modal_shadow())
        .text_color(theme::text_primary())
        .font_family(theme::font_body())
        .text_size(px(13.))
        .line_height(px(20.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(12.))
                .child(div().flex_1().min_w_0().child(dialog_title(title)))
                .when(show_close, |d| {
                    let cb = close_cb.clone();
                    d.child(
                        div()
                            .id(close_id)
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(32.))
                            .mr(px(-8.))
                            .mt(px(-4.))
                            .rounded(px(theme::R_SM))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::nav_hover()))
                            .on_click(move |_, w, cx| cb(w, cx))
                            .child(icon(Icon::Close, px(16.), theme::text_muted())),
                    )
                }),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id}-content")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt(px(8.))
                .child(body),
        );
    if let Some(footer) = footer {
        card = card.child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .items_center()
                .gap(px(8.))
                .pt(px(24.))
                .child(footer),
        );
    }
    let backdrop_close = on_close;
    deferred(
        div()
            .id(SharedString::from(format!("{id}-backdrop")))
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(theme::veil())
            .on_mouse_down(MouseButton::Left, move |_, w, cx| backdrop_close(w, cx))
            .child(card),
    )
    .with_priority(30)
    .into_any_element()
}

pub fn dialog(
    id: SharedString,
    title: impl Into<SharedString>,
    width: f32,
    body: AnyElement,
    footer: Option<AnyElement>,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    dialog_sheet(id, title, width, body, footer, on_close, true)
}
