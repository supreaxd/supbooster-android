//! Vector icons drawn with the egui painter.
//!
//! The bundled fonts only contain a small emoji subset, so glyph-based icons
//! (▣, ⚖, 🛠 …) rendered as empty boxes on many devices. Drawing the icons as
//! shapes keeps them identical on every phone, independent of the font atlas,
//! and they stay crisp at every UI scale.

use eframe::egui::{
    self, Color32, FontId, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke, Ui, Vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Dashboard,
    Drop,
    Box,
    Trade,
    Settings,
    Plus,
    Search,
    Refresh,
    Shield,
    Globe,
    Palette,
    Wrench,
    Users,
    Clock,
    Card,
    Battery,
    Qr,
    Key,
    User,
    ChevronDown,
    ChevronUp,
    ChevronRight,
    Trash,
    Play,
    Stop,
    Restart,
    Check,
    Send,
    Lock,
    Star,
    Store,
    Chart,
    Coin,
    Link,
    Gift,
    Ban,
}

/// Allocates `size` points and paints the icon inside.
pub fn icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, icon, rect, color);
    response
}

/// A framed button with a vector icon and a text label.
pub fn button(ui: &mut Ui, icon_kind: Icon, label: &str, color: Color32) -> bool {
    let font = FontId::proportional(11.0);
    let galley = ui.fonts(|fonts| fonts.layout_no_wrap(label.to_owned(), font.clone(), color));
    let icon_size = 14.0;
    let gap = 6.0;
    let padding = egui::vec2(10.0, 6.0);
    let size = egui::vec2(
        icon_size + gap + galley.size().x + padding.x * 2.0,
        galley.size().y.max(icon_size) + padding.y * 2.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let visuals = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        Rounding::same(8.0),
        visuals.bg_fill,
        visuals.bg_stroke,
    );
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + padding.x + icon_size / 2.0, rect.center().y),
        Vec2::splat(icon_size),
    );
    paint(ui, icon_kind, icon_rect, color);
    ui.painter().text(
        egui::pos2(icon_rect.right() + gap, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        color,
    );
    response.clicked()
}

/// A small icon followed by a text label, laid out horizontally.
pub fn label(ui: &mut Ui, icon_kind: Icon, text: &str, size: f32, color: Color32) {
    ui.horizontal(|ui| {
        icon(ui, icon_kind, size, color);
        ui.label(egui::RichText::new(text).size(size).color(color));
    });
}

/// Same as [`label`] but stays inside the current row (no nested layout).
pub fn label_inline(ui: &mut Ui, icon_kind: Icon, text: &str, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, icon_kind, rect, color);
    ui.label(egui::RichText::new(text).size(size).color(color));
}

/// One bottom-navigation cell: icon above a fixed-size label.
pub fn nav_button(
    ui: &mut Ui,
    width: f32,
    height: f32,
    icon_kind: Icon,
    label: &str,
    selected: bool,
    accent: Color32,
    idle: Color32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if selected {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(2.0, 2.0)),
            Rounding::same(10.0),
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 34),
        );
    }
    let color = if selected { accent } else { idle };
    let icon_size = 19.0;
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 14.0),
        Vec2::splat(icon_size),
    );
    paint(ui, icon_kind, icon_rect, color);
    ui.painter().text(
        egui::pos2(rect.center().x, rect.bottom() - 12.0),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.0),
        color,
    );
    response
}

/// Paints `icon_kind` inside `rect`, using the smaller edge as the scale.
pub fn paint(ui: &Ui, icon_kind: Icon, rect: Rect, color: Color32) {
    let s = rect.width().min(rect.height());
    if s <= 0.5 {
        return;
    }
    let c = rect.center();
    let stroke = Stroke::new((s * 0.085).clamp(1.1, 2.2), color);
    let thin = Stroke::new((s * 0.065).clamp(0.9, 1.7), color);
    let p = |x: f32, y: f32| Pos2::new(c.x + x * s, c.y + y * s);
    let painter = ui.painter();
    let line = |a: Pos2, b: Pos2| painter.line_segment([a, b], stroke);
    let dot = |x: f32, y: f32, r: f32| painter.circle_filled(p(x, y), r * s, color);

    match icon_kind {
        Icon::Dashboard => {
            let cell = 0.28 * s;
            for (x, y) in [(-0.32, -0.32), (0.04, -0.32), (-0.32, 0.04), (0.04, 0.04)] {
                painter.rect_stroke(
                    Rect::from_min_size(p(x, y), Vec2::splat(cell)),
                    Rounding::same(0.07 * s),
                    thin,
                );
            }
        }
        Icon::Drop | Icon::Gift => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.30, -0.12), p(0.30, 0.34)),
                Rounding::same(0.05 * s),
                stroke,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(-0.34, -0.28), p(0.34, -0.12)),
                Rounding::same(0.05 * s),
                stroke,
            );
            line(p(0.0, -0.28), p(0.0, 0.34));
            painter.circle_stroke(p(-0.13, -0.35), 0.09 * s, thin);
            painter.circle_stroke(p(0.13, -0.35), 0.09 * s, thin);
        }
        Icon::Box => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.32, -0.18), p(0.32, 0.34)),
                Rounding::same(0.05 * s),
                stroke,
            );
            line(p(-0.34, -0.18), p(0.34, -0.18));
            line(p(-0.10, -0.02), p(0.10, -0.02));
            line(p(-0.10, -0.02), p(-0.10, 0.10));
            line(p(0.10, -0.02), p(0.10, 0.10));
        }
        Icon::Trade => {
            line(p(-0.34, -0.14), p(0.14, -0.14));
            painter.add(Shape::convex_polygon(
                vec![p(0.14, -0.24), p(0.34, -0.14), p(0.14, -0.04)],
                color,
                Stroke::NONE,
            ));
            line(p(0.34, 0.16), p(-0.14, 0.16));
            painter.add(Shape::convex_polygon(
                vec![p(-0.14, 0.06), p(-0.34, 0.16), p(-0.14, 0.26)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Settings => {
            painter.circle_stroke(c, 0.16 * s, stroke);
            for index in 0..8 {
                let angle = index as f32 * std::f32::consts::TAU / 8.0;
                let inner = 0.24;
                let outer = 0.36;
                painter.line_segment(
                    [
                        p(angle.cos() * inner, angle.sin() * inner),
                        p(angle.cos() * outer, angle.sin() * outer),
                    ],
                    stroke,
                );
            }
            dot(0.0, 0.0, 0.055);
        }
        Icon::Plus => {
            line(p(-0.28, 0.0), p(0.28, 0.0));
            line(p(0.0, -0.28), p(0.0, 0.28));
        }
        Icon::Search => {
            painter.circle_stroke(p(-0.06, -0.06), 0.23 * s, stroke);
            line(p(0.10, 0.10), p(0.34, 0.34));
        }
        Icon::Refresh | Icon::Restart => {
            let points = arc_points(c, 0.27 * s, -50.0, 230.0, 28);
            painter.add(Shape::line(points.clone(), stroke));
            if let Some(last) = points.last() {
                let before = points[points.len() - 2];
                let direction = (*last - before).normalized();
                let normal = egui::vec2(-direction.y, direction.x);
                painter.add(Shape::convex_polygon(
                    vec![
                        *last + direction * 0.12 * s,
                        *last + normal * 0.10 * s,
                        *last - normal * 0.10 * s,
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Shield => {
            let outline = vec![
                p(-0.30, -0.32),
                p(0.30, -0.32),
                p(0.30, 0.02),
                p(0.0, 0.36),
                p(-0.30, 0.02),
            ];
            painter.add(Shape::closed_line(outline, stroke));
            line(p(-0.13, -0.02), p(-0.03, 0.10));
            line(p(-0.03, 0.10), p(0.14, -0.12));
        }
        Icon::Globe => {
            painter.circle_stroke(c, 0.31 * s, stroke);
            line(p(-0.31, 0.0), p(0.31, 0.0));
            let ellipse = |rx: f32| {
                let mut points = Vec::new();
                for step in 0..=32 {
                    let angle = step as f32 / 32.0 * std::f32::consts::TAU;
                    points.push(p(rx * angle.cos(), 0.31 * angle.sin()));
                }
                painter.add(Shape::line(points, thin));
            };
            ellipse(0.14);
            let mut latitude = Vec::new();
            for step in 0..=16 {
                let x = -0.31 + 0.62 * step as f32 / 16.0;
                latitude.push(p(x, -0.155));
            }
            painter.add(Shape::line(latitude, thin));
            let mut latitude2 = Vec::new();
            for step in 0..=16 {
                let x = -0.31 + 0.62 * step as f32 / 16.0;
                latitude2.push(p(x, 0.155));
            }
            painter.add(Shape::line(latitude2, thin));
        }
        Icon::Palette => {
            painter.circle_stroke(c, 0.30 * s, stroke);
            dot(-0.12, -0.08, 0.05);
            dot(0.10, -0.12, 0.05);
            dot(0.14, 0.10, 0.05);
            painter.circle_stroke(p(-0.02, 0.16), 0.06 * s, thin);
        }
        Icon::Wrench => {
            painter.line_segment([p(-0.30, 0.30), p(0.10, -0.10)], stroke);
            painter.circle_stroke(p(0.18, -0.18), 0.15 * s, stroke);
            line(p(0.08, -0.08), p(0.02, -0.14));
        }
        Icon::Users => {
            painter.circle_stroke(p(-0.08, -0.10), 0.14 * s, stroke);
            painter.circle_stroke(p(0.18, -0.04), 0.10 * s, thin);
            painter.add(Shape::line(
                vec![p(-0.32, 0.30), p(-0.20, 0.10), p(0.02, 0.10), p(0.14, 0.30)],
                thin,
            ));
            painter.add(Shape::line(
                vec![p(0.12, 0.28), p(0.20, 0.12), p(0.34, 0.20)],
                thin,
            ));
        }
        Icon::Clock => {
            painter.circle_stroke(c, 0.31 * s, stroke);
            line(p(0.0, 0.0), p(0.0, -0.18));
            line(p(0.0, 0.0), p(0.14, 0.06));
        }
        Icon::Card => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.32, -0.22), p(0.32, 0.22)),
                Rounding::same(0.05 * s),
                stroke,
            );
            line(p(-0.32, -0.08), p(0.32, -0.08));
            line(p(-0.20, 0.10), p(-0.04, 0.10));
        }
        Icon::Battery => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.32, -0.14), p(0.18, 0.14)),
                Rounding::same(0.04 * s),
                stroke,
            );
            painter.rect_filled(
                Rect::from_min_max(p(0.21, -0.06), p(0.30, 0.06)),
                Rounding::same(0.02 * s),
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(-0.26, -0.08), p(-0.02, 0.08)),
                Rounding::same(0.02 * s),
                color,
            );
        }
        Icon::Qr => {
            for (x, y) in [(-0.32, -0.32), (0.10, -0.32), (-0.32, 0.10)] {
                painter.rect_stroke(
                    Rect::from_min_size(p(x, y), Vec2::splat(0.22 * s)),
                    Rounding::ZERO,
                    stroke,
                );
                painter.rect_filled(
                    Rect::from_min_size(p(x + 0.07, y + 0.07), Vec2::splat(0.08 * s)),
                    Rounding::ZERO,
                    color,
                );
            }
            for (x, y) in [
                (0.10, 0.10),
                (0.22, 0.10),
                (0.10, 0.22),
                (0.24, 0.24),
                (0.17, 0.17),
            ] {
                painter.rect_filled(
                    Rect::from_min_size(p(x, y), Vec2::splat(0.055 * s)),
                    Rounding::ZERO,
                    color,
                );
            }
        }
        Icon::Key => {
            painter.circle_stroke(p(-0.16, 0.0), 0.15 * s, stroke);
            line(p(-0.01, 0.0), p(0.34, 0.0));
            line(p(0.20, 0.0), p(0.20, 0.13));
            line(p(0.30, 0.0), p(0.30, 0.10));
        }
        Icon::User => {
            painter.circle_stroke(p(0.0, -0.12), 0.15 * s, stroke);
            let mut points = Vec::new();
            for step in 0..=16 {
                let angle = std::f32::consts::PI + step as f32 / 16.0 * std::f32::consts::PI;
                points.push(p(angle.cos() * 0.30, 0.10 + angle.sin() * -0.24));
            }
            painter.add(Shape::line(points, stroke));
        }
        Icon::ChevronDown => {
            line(p(-0.22, -0.10), p(0.0, 0.12));
            line(p(0.0, 0.12), p(0.22, -0.10));
        }
        Icon::ChevronUp => {
            line(p(-0.22, 0.10), p(0.0, -0.12));
            line(p(0.0, -0.12), p(0.22, 0.10));
        }
        Icon::ChevronRight => {
            line(p(-0.10, -0.22), p(0.12, 0.0));
            line(p(0.12, 0.0), p(-0.10, 0.22));
        }
        Icon::Trash => {
            line(p(-0.30, -0.22), p(0.30, -0.22));
            line(p(-0.10, -0.32), p(0.10, -0.32));
            line(p(-0.08, -0.32), p(-0.08, -0.22));
            line(p(0.08, -0.32), p(0.08, -0.22));
            painter.add(Shape::line(
                vec![
                    p(-0.22, -0.14),
                    p(-0.18, 0.32),
                    p(0.18, 0.32),
                    p(0.22, -0.14),
                ],
                stroke,
            ));
            line(p(-0.06, -0.02), p(-0.06, 0.22));
            line(p(0.06, -0.02), p(0.06, 0.22));
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![p(-0.20, -0.30), p(0.30, 0.0), p(-0.20, 0.30)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            painter.rect_filled(
                Rect::from_center_size(c, Vec2::splat(0.50 * s)),
                Rounding::same(0.05 * s),
                color,
            );
        }
        Icon::Check => {
            line(p(-0.26, 0.0), p(-0.06, 0.22));
            line(p(-0.06, 0.22), p(0.28, -0.22));
        }
        Icon::Send => {
            painter.add(Shape::closed_line(
                vec![p(-0.32, -0.26), p(0.34, 0.0), p(-0.32, 0.26), p(-0.18, 0.0)],
                stroke,
            ));
            line(p(-0.18, 0.0), p(-0.32, -0.26));
        }
        Icon::Lock => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.22, -0.02), p(0.22, 0.32)),
                Rounding::same(0.05 * s),
                stroke,
            );
            let mut shackle = Vec::new();
            for step in 0..=20 {
                let angle = std::f32::consts::PI + step as f32 / 20.0 * std::f32::consts::PI;
                shackle.push(p(angle.cos() * 0.16, -0.02 + angle.sin() * -0.20));
            }
            painter.add(Shape::line(shackle, stroke));
            dot(0.0, 0.15, 0.045);
        }
        Icon::Star => {
            let mut points = Vec::new();
            for index in 0..10 {
                let radius = if index % 2 == 0 { 0.34 } else { 0.15 };
                let angle =
                    -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::PI / 5.0;
                points.push(p(angle.cos() * radius, angle.sin() * radius));
            }
            painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Store => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.28, 0.0), p(0.28, 0.32)),
                Rounding::same(0.04 * s),
                stroke,
            );
            let mut handle = Vec::new();
            for step in 0..=18 {
                let angle = std::f32::consts::PI + step as f32 / 18.0 * std::f32::consts::PI;
                handle.push(p(angle.cos() * 0.15, -0.0 + angle.sin() * -0.18));
            }
            painter.add(Shape::line(handle, stroke));
        }
        Icon::Chart => {
            line(p(-0.32, 0.32), p(0.32, 0.32));
            for (x, top) in [(-0.20, 0.10), (0.0, -0.10), (0.20, -0.28)] {
                painter.rect_filled(
                    Rect::from_min_max(p(x - 0.06, top), p(x + 0.06, 0.32)),
                    Rounding::same(0.02 * s),
                    color,
                );
            }
        }
        Icon::Coin => {
            painter.circle_stroke(c, 0.31 * s, stroke);
            painter.circle_stroke(c, 0.20 * s, thin);
            line(p(0.0, -0.12), p(0.0, 0.12));
        }
        Icon::Link => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.34, -0.10), p(-0.02, 0.10)),
                Rounding::same(0.10 * s),
                stroke,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(0.02, -0.10), p(0.34, 0.10)),
                Rounding::same(0.10 * s),
                stroke,
            );
            line(p(-0.06, 0.0), p(0.06, 0.0));
        }
        Icon::Ban => {
            painter.circle_stroke(c, 0.31 * s, stroke);
            line(p(-0.22, -0.22), p(0.22, 0.22));
        }
    }
}

fn arc_points(center: Pos2, radius: f32, start_deg: f32, end_deg: f32, steps: usize) -> Vec<Pos2> {
    let mut points = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let angle = (start_deg + (end_deg - start_deg) * t).to_radians();
        points.push(Pos2::new(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
    points
}
