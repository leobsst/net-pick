//! Courbes de débit avec curseur de lecture.

use std::{cell::Cell, rc::Rc};

use gpui::{
    Bounds, Div, MouseMoveEvent, PathBuilder, Pixels, Rgba, SharedString, Stateful, Window, canvas, div, fill, point,
    prelude::*, px, rgb, size,
};

use super::theme::{LINE, MUTED, TEXT, rate};

pub struct Series {
    pub color: Rgba,
    /// Du plus ancien au plus récent ; peut être plus court que la fenêtre.
    pub values: Vec<f32>,
}

/// Arrondit l'échelle à 1, 2 ou 5 × 10ⁿ pour des graduations lisibles.
fn ceiling(max: f32) -> f32 {
    let max = max.max(10_000.);
    let magnitude = 10f32.powf(max.log10().floor());
    [1., 2., 5., 10.].into_iter().map(|m| m * magnitude).find(|c| *c >= max).unwrap_or(max)
}

/// `hover` est la position du curseur, de 0 (ancien) à 1 (maintenant).
pub fn chart(
    id: SharedString,
    series: Vec<Series>,
    window_len: usize,
    height: f32,
    hover: Option<f32>,
    on_hover: impl Fn(Option<f32>, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let top = ceiling(series.iter().flat_map(|s| s.values.iter().copied()).fold(0., f32::max));
    let area = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let on_hover = Rc::new(on_hover);
    let (measured, leave) = (area.clone(), on_hover.clone());
    let axis = |value: f32| div().text_xs().text_color(rgb(MUTED)).child(rate(value.into()));

    div()
        .id(id)
        .flex()
        .gap_2()
        .w_full()
        .h(px(height))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .justify_between()
                .items_end()
                .w(px(68.))
                .child(axis(top))
                .child(axis(top / 2.))
                .child(axis(0.)),
        )
        .child(
            canvas(
                move |bounds, _, _| measured.set(bounds),
                move |bounds, (), window, _| paint(bounds, &series, window_len, top, hover, window),
            )
            .flex_1()
            .h_full(),
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            let bounds = area.get();
            if bounds.size.width > px(0.) {
                let at = (event.position.x - bounds.origin.x) / bounds.size.width;
                on_hover((0. ..=1.).contains(&at).then_some(at), window, cx);
            }
        })
        .on_hover(move |inside, window, cx| {
            if !inside {
                leave(None, window, cx);
            }
        })
}

/// Valeur sous le curseur, ou la plus récente.
pub fn value_at(values: &[f32], window_len: usize, hover: Option<f32>) -> f32 {
    let back = hover.map_or(0, |h| ((1. - h) * (window_len - 1) as f32).round() as usize);
    values.len().checked_sub(back + 1).map_or(0., |i| values[i])
}

fn paint(
    bounds: Bounds<Pixels>,
    series: &[Series],
    window_len: usize,
    top: f32,
    hover: Option<f32>,
    window: &mut Window,
) {
    let (left, bottom) = (bounds.origin.x, bounds.bottom());
    let (width, height) = (bounds.size.width, bounds.size.height);
    for step in [0., 0.5, 1.] {
        let line = Bounds::new(point(left, bottom - height * step), size(width, px(1.)));
        window.paint_quad(fill(line, rgb(LINE)));
    }

    let place = |back: f32, value: f32| {
        point(left + width * (1. - back / (window_len - 1) as f32), bottom - height * (value / top).clamp(0., 1.))
    };
    // Inutile de tracer plus d'un point tous les deux pixels ; on garde le
    // maximum de chaque groupe pour ne pas effacer les pics.
    let group = (window_len as f32 / (f32::from(width) / 2.).max(1.)).ceil().max(1.) as usize;
    for s in series {
        let shown = &s.values[s.values.len().saturating_sub(window_len)..];
        // Groupes comptés depuis la fin : le tracé ne tremble pas en défilant.
        let points: Vec<_> = shown
            .rchunks(group)
            .enumerate()
            .map(|(i, chunk)| place((i * group) as f32, chunk.iter().copied().fold(0., f32::max)))
            .collect();
        if points.len() < 2 {
            continue;
        }
        let mut wash = PathBuilder::fill();
        wash.move_to(point(points[0].x, bottom));
        points.iter().for_each(|p| wash.line_to(*p));
        wash.line_to(point(points[points.len() - 1].x, bottom));
        wash.close();
        if let Ok(path) = wash.build() {
            window.paint_path(path, Rgba { a: 0.1, ..s.color });
        }
        let mut stroke = PathBuilder::stroke(px(2.));
        stroke.move_to(points[0]);
        points[1..].iter().for_each(|p| stroke.line_to(*p));
        if let Ok(path) = stroke.build() {
            window.paint_path(path, s.color);
        }
    }

    if let Some(at) = hover {
        let cursor = Bounds::new(point(left + width * at, bounds.origin.y), size(px(1.), height));
        window.paint_quad(fill(cursor, Rgba { a: 0.6, ..rgb(TEXT) }));
    }
}
