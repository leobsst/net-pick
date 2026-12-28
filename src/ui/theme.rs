//! Colors, formats and small components.

use gpui::{Div, ElementId, Rgba, SharedString, Stateful, div, prelude::*, px, rgb};

use crate::i18n::texts;

pub const BG: u32 = 0x111111;
pub const SURFACE: u32 = 0x191919;
pub const RAISED: u32 = 0x262626;
pub const LINE: u32 = 0x2e2e2e;
pub const TEXT: u32 = 0xefefef;
pub const MUTED: u32 = 0x9c9c9c;
pub const ACCENT: u32 = 0x2370cd;
pub const GOOD: u32 = 0x0aac23;
pub const WARNING: u32 = 0xfbb315;
pub const CRITICAL: u32 = 0xdc3c3d;

/// Colors that color-blind people can tell apart on this background. The order
/// matters.
const SERIES: [u32; 8] = [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263];

/// Beyond eight, interfaces share a gray rather than an ambiguous hue.
pub fn series(slot: usize) -> Rgba {
    rgb(SERIES.get(slot).copied().unwrap_or(0x707070))
}

pub fn bytes(value: f64) -> String {
    let t = texts();
    let [byte, larger @ ..] = t.byte_units;
    let (mut value, mut unit) = (value, byte);
    for next in larger {
        if value < 1000. {
            break;
        }
        value /= 1000.;
        unit = next;
    }
    let digits = if unit == byte || value >= 100. { 0 } else { 1 };
    format!("{value:.digits$} {unit}").replace('.', t.decimal_mark)
}

pub fn rate(value: f64) -> String {
    bytes(value) + "/s"
}

pub fn card() -> Div {
    div().flex().flex_col().gap_3().p_4().rounded_lg().bg(rgb(SURFACE)).border_1().border_color(rgb(LINE))
}

pub fn title(text: impl Into<SharedString>) -> Div {
    div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(text.into())
}

pub fn muted(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(MUTED)).child(text.into())
}

pub fn dot(color: Rgba) -> Div {
    div().flex_none().size(px(8.)).rounded(px(4.)).bg(color)
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, color: u32) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(color))
        .text_sm()
        .cursor_pointer()
        .hover(|s| s.opacity(0.85))
        .child(label.into())
}

/// Selectable option. The check mark backs up the color of the border.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, color: Option<Rgba>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded_md()
        .text_sm()
        .border_1()
        .border_color(rgb(if on { 0x338ced } else { LINE }))
        .bg(rgb(if on { RAISED } else { SURFACE }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(RAISED)))
        .children(color.map(dot))
        .child(label.into())
        .when(on, |d| d.child("✓"))
}

pub fn toggle(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .w(px(38.))
        .h(px(22.))
        .p(px(3.))
        .rounded(px(11.))
        .bg(rgb(if on { ACCENT } else { 0x4a4a4a }))
        .when(on, |d| d.justify_end())
        .cursor_pointer()
        .child(div().size(px(16.)).rounded(px(8.)).bg(rgb(TEXT)))
}
