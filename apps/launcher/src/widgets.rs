//! Painted controls: upper-case mono buttons, icons, chips and the square toggle.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::theme::{
    ACCENT, ACCENT_INK, BAD, CONTROL, INK, LINE, LINE_STRONG, MUTED, ON_WHITE, SUNKEN, WHITE,
    WHITE_HOVER, mono_bold,
};

/// Upper-case Geist Mono, widely spaced; one colour per span.
pub fn hud_job(spans: &[(&str, Color32)], size: f32, bold: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    let family = if bold {
        mono_bold()
    } else {
        FontFamily::Monospace
    };
    for (text, color) in spans {
        let format = TextFormat {
            font_id: FontId::new(size, family.clone()),
            color: *color,
            extra_letter_spacing: (size * 0.16).round(),
            ..Default::default()
        };
        job.append(&text.to_uppercase(), 0.0, format);
    }
    job
}

/// `text` wrapped to `max_width` in at most `max_rows` rows, ending in "…" when cut.
pub fn text_job(
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    max_rows: usize,
) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping {
        max_width,
        max_rows,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    job
}

pub fn galley(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
    ui.painter().layout_job(job)
}

/// Paints `galley` with its left edge at `x`, centred on `y`; returns where.
pub fn paint_left(ui: &Ui, x: f32, y: f32, galley: Arc<Galley>) -> Rect {
    let pos = pos2(x.round(), (y - galley.size().y / 2.0).round());
    let rect = Rect::from_min_size(pos, galley.size());
    ui.painter().galley(pos, galley, INK);
    rect
}

/// A mono label in the flow.
pub fn hud(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    let g = galley(ui, hud_job(&[(text, color)], size, false));
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(rect.min, g, color);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    resp
}

/// A 1-point line, drawn as a filled rectangle so shared card edges stay one line.
pub fn hline(painter: &Painter, x0: f32, x1: f32, y: f32, color: Color32) {
    painter.rect_filled(
        Rect::from_min_max(pos2(x0, y), pos2(x1, y + 1.0)),
        CornerRadius::ZERO,
        color,
    );
}

pub fn vline(painter: &Painter, x: f32, y0: f32, y1: f32, color: Color32) {
    painter.rect_filled(
        Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1)),
        CornerRadius::ZERO,
        color,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// White, for the action that matters (Update, Install).
    Solid,
    /// Hairline outline (Open, Cancel).
    Outline,
    /// A segment that is selected.
    TabOn,
    /// A segment that isn't.
    TabOff,
    /// A row in a menu.
    Menu,
    /// A menu row that removes something.
    MenuDanger,
}

fn colors(kind: Kind, hovered: bool, enabled: bool) -> (Color32, Option<Color32>, Color32) {
    let (fill, border, text) = match kind {
        Kind::Solid => (
            if hovered { WHITE_HOVER } else { WHITE },
            Some(WHITE),
            ON_WHITE,
        ),
        Kind::Outline => (
            if hovered {
                CONTROL
            } else {
                Color32::TRANSPARENT
            },
            Some(LINE_STRONG),
            INK,
        ),
        Kind::TabOn => (WHITE, None, ON_WHITE),
        Kind::TabOff => (
            if hovered {
                CONTROL
            } else {
                Color32::TRANSPARENT
            },
            None,
            MUTED,
        ),
        Kind::Menu => (
            if hovered {
                CONTROL
            } else {
                Color32::TRANSPARENT
            },
            None,
            INK,
        ),
        Kind::MenuDanger => (
            if hovered {
                CONTROL
            } else {
                Color32::TRANSPARENT
            },
            None,
            BAD,
        ),
    };
    if enabled {
        (fill, border, text)
    } else {
        (Color32::TRANSPARENT, Some(LINE), MUTED.gamma_multiply(0.7))
    }
}

/// A button filling `rect`, outside the layout flow; `id` must be unique in the window.
pub fn button_at(
    ui: &mut Ui,
    id: egui::Id,
    rect: Rect,
    label: &str,
    kind: Kind,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    paint_button(ui, rect, &resp, label, kind, enabled);
    resp
}

/// A button in the flow, at least `min_width` wide.
pub fn button(ui: &mut Ui, label: &str, kind: Kind, min_width: f32, height: f32) -> Response {
    let g = galley(ui, hud_job(&[(label, INK)], 12.0, true));
    let width = (g.size().x + 36.0).max(min_width).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    paint_button(ui, rect, &resp, label, kind, true);
    resp
}

fn paint_button(ui: &Ui, rect: Rect, resp: &Response, label: &str, kind: Kind, enabled: bool) {
    let (fill, border, text) = colors(kind, resp.hovered(), enabled);
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::ZERO,
        fill,
        border.map_or(Stroke::NONE, |c| Stroke::new(1.0, c)),
        StrokeKind::Inside,
    );
    let menu = matches!(kind, Kind::Menu | Kind::MenuDanger);
    let g = galley(ui, hud_job(&[(label, text)], 12.0, !menu));
    let pos = if menu {
        pos2(
            rect.left() + 12.0,
            (rect.center().y - g.size().y / 2.0).round(),
        )
    } else {
        (rect.center() - g.size() / 2.0).round()
    };
    painter.with_clip_rect(rect).galley(pos, g, text);
    focus_ring(ui, rect, resp);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
}

pub fn focus_ring(ui: &Ui, rect: Rect, resp: &Response) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(2.0, ACCENT_INK),
            StrokeKind::Inside,
        );
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Bell,
    Gear,
    /// Turned by this many radians, for the spinning refresh.
    Refresh(f32),
    Pin(bool),
    Grid,
    List,
    External,
}

/// A square icon button filling `rect`, outside the layout flow: `selected` draws it white like a
/// chosen segment, `outlined` gives it a hairline border. `id` must be unique in the window.
pub fn icon_button_at(
    ui: &mut Ui,
    id: egui::Id,
    rect: Rect,
    icon: Icon,
    label: &str,
    selected: bool,
    outlined: bool,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let (fill, color) = if selected {
        (WHITE, ON_WHITE)
    } else if resp.hovered() {
        (CONTROL, INK)
    } else {
        (Color32::TRANSPARENT, INK)
    };
    let stroke = if outlined {
        Stroke::new(1.0, LINE_STRONG)
    } else {
        Stroke::NONE
    };
    ui.painter()
        .rect(rect, CornerRadius::ZERO, fill, stroke, StrokeKind::Inside);
    paint_icon(ui.painter(), rect.center(), icon, color);
    focus_ring(ui, rect, &resp);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    resp
}

pub fn paint_icon(painter: &Painter, c: Pos2, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let p = |x: f32, y: f32| pos2(c.x + x, c.y + y);
    match icon {
        Icon::Bell => {
            let mut points: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = PI + PI * i as f32 / 12.0;
                    p(5.5 * a.cos(), -1.5 + 5.5 * a.sin())
                })
                .collect();
            points.extend([p(5.5, 3.5), p(7.0, 5.0), p(-7.0, 5.0), p(-5.5, 3.5)]);
            painter.add(Shape::closed_line(points, stroke));
            painter.line_segment([p(-1.8, 7.8), p(1.8, 7.8)], stroke);
        }
        Icon::Gear => {
            painter.circle_stroke(c, 2.6, stroke);
            painter.circle_stroke(c, 5.6, stroke);
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0;
                painter.line_segment(
                    [
                        p(5.6 * a.cos(), 5.6 * a.sin()),
                        p(8.2 * a.cos(), 8.2 * a.sin()),
                    ],
                    Stroke::new(2.2, color),
                );
            }
        }
        Icon::Refresh(turn) => {
            let (start, sweep) = (turn - 0.9, 5.0);
            let points: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = start + sweep * i as f32 / 24.0;
                    p(6.0 * a.cos(), 6.0 * a.sin())
                })
                .collect();
            let end = start + sweep;
            let tip = p(6.0 * end.cos(), 6.0 * end.sin());
            painter.add(Shape::line(points, stroke));
            // An arrowhead along the circle's direction at the end.
            let (tx, ty) = (-end.sin(), end.cos());
            let (nx, ny) = (end.cos(), end.sin());
            let back = pos2(tip.x - tx * 3.5, tip.y - ty * 3.5);
            painter.line_segment([tip, pos2(back.x + nx * 3.0, back.y + ny * 3.0)], stroke);
            painter.line_segment([tip, pos2(back.x - nx * 3.0, back.y - ny * 3.0)], stroke);
        }
        Icon::Pin(filled) => {
            let points = vec![
                p(-5.0, -7.0),
                p(5.0, -7.0),
                p(5.0, 7.0),
                p(0.0, 3.5),
                p(-5.0, 7.0),
            ];
            let fill = if filled { color } else { Color32::TRANSPARENT };
            painter.add(Shape::convex_polygon(points.clone(), fill, Stroke::NONE));
            painter.add(Shape::closed_line(points, stroke));
        }
        Icon::Grid => {
            for (x, y) in [(-7.0, -7.0), (1.0, -7.0), (-7.0, 1.0), (1.0, 1.0)] {
                painter.rect_filled(
                    Rect::from_min_size(p(x, y), vec2(6.0, 6.0)),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
        Icon::List => {
            for y in [-6.0, -1.0, 4.0] {
                painter.rect_filled(
                    Rect::from_min_size(p(-7.0, y), vec2(14.0, 2.0)),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
        Icon::External => {
            let s = Stroke::new(1.3, color);
            painter.line_segment([p(-3.0, 3.0), p(3.0, -3.0)], s);
            painter.line_segment([p(-1.0, -3.0), p(3.0, -3.0)], s);
            painter.line_segment([p(3.0, -3.0), p(3.0, 1.0)], s);
        }
    }
}

/// A status chip with its top-left at `pos`; returns its rectangle.
pub fn chip_at(ui: &Ui, pos: Pos2, text: &str, color: Color32, size: f32) -> Rect {
    let g = galley(ui, hud_job(&[(text, color)], size, true));
    let rect = Rect::from_min_size(pos.round(), g.size() + vec2(18.0, 8.0));
    ui.painter().rect(
        rect,
        CornerRadius::ZERO,
        SUNKEN,
        Stroke::new(1.0, LINE),
        StrokeKind::Inside,
    );
    ui.painter().galley(rect.min + vec2(9.0, 4.0), g, color);
    rect
}

/// The square on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, if *on { ACCENT } else { LINE });
    let x = if *on {
        rect.right() - 19.0
    } else {
        rect.left() + 3.0
    };
    painter.rect_filled(
        Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(16.0, 16.0)),
        CornerRadius::ZERO,
        INK,
    );
    focus_ring(ui, rect.expand(2.0), &resp);
    let on = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, label));
    resp
}
