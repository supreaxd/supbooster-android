#![allow(dead_code)]

//! Mobile theme engine.
//!
//! This is a compressed port of the desktop `ui/theme.rs`: same theme modes,
//! presets and custom colors, but without the Windows glass plumbing. The
//! phone build renders an opaque approximation of HyperGlass.

use eframe::egui::{self, Color32, Context, Rounding, Stroke, Ui, Visuals};
use supbooster_core::data::{CustomThemeColors, ThemeMode};

/// Resolves `System` into the concrete light/dark mode reported by the
/// platform. Android reports the system theme through winit.
pub fn resolved_mode(ctx: &Context, mode: ThemeMode) -> ThemeMode {
    match mode {
        ThemeMode::System => match ctx.system_theme() {
            Some(egui::Theme::Light) => ThemeMode::Light,
            _ => ThemeMode::Dark,
        },
        other => other,
    }
}

pub fn luminance(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32 * 299 + rgb[1] as u32 * 587 + rgb[2] as u32 * 114) / 1000
}

/// Applies the selected theme to the whole context.
pub fn apply(ctx: &Context, mode: ThemeMode, colors: &CustomThemeColors) {
    let mode = resolved_mode(ctx, mode);
    let raw_accent = Color32::from_rgb(colors.accent[0], colors.accent[1], colors.accent[2]);
    // A bright accent that reads well on dark glass is nearly invisible as text
    // on a light background. Darken it in light mode so both the selection fill
    // (with white text) and accent text keep a usable contrast ratio.
    let accent = if mode == ThemeMode::Light {
        Color32::from_rgb(
            (f32::from(raw_accent.r()) * 0.62).round() as u8,
            (f32::from(raw_accent.g()) * 0.62).round() as u8,
            (f32::from(raw_accent.b()) * 0.62).round() as u8,
        )
    } else {
        raw_accent
    };
    let surface = Color32::from_rgb(colors.surface[0], colors.surface[1], colors.surface[2]);

    let mut visuals = match mode {
        ThemeMode::Light => Visuals::light(),
        ThemeMode::HyperGlass => {
            let mut v = Visuals::dark();
            // Blend the configured surface towards black so the phone's opaque
            // window still reads as dark glass.
            let wash = 0.50 + f32::from(colors.hg_surface.min(100)) / 100.0 * 0.22;
            let shade = |c: u8| (f32::from(c) * wash).round().clamp(0.0, 255.0) as u8;
            v.panel_fill = Color32::from_rgb(
                shade(colors.surface[0]),
                shade(colors.surface[1]),
                shade(colors.surface[2]),
            );
            v.window_fill = v.panel_fill;
            v.extreme_bg_color = Color32::from_rgb(
                shade(colors.surface[0]).saturating_sub(6),
                shade(colors.surface[1]).saturating_sub(6),
                shade(colors.surface[2]).saturating_sub(6),
            );
            v.widgets.noninteractive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 14);
            v.widgets.noninteractive.bg_stroke = Stroke::NONE;
            v.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 22);
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 36);
            v.widgets.hovered.bg_stroke = Stroke::NONE;
            v.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 50);
            v.widgets.active.bg_stroke = Stroke::NONE;
            v.widgets.open.bg_stroke = Stroke::NONE;
            v
        }
        ThemeMode::Dark | ThemeMode::System => Visuals::dark(),
    };

    if mode == ThemeMode::Light {
        // Force dark text on the light theme so custom colors can never make
        // the UI unreadable.
        let black = Color32::from_rgb(16, 20, 26);
        visuals.override_text_color = Some(black);
        visuals.widgets.noninteractive.fg_stroke.color = black;
        visuals.widgets.inactive.fg_stroke.color = black;
        visuals.widgets.hovered.fg_stroke.color = Color32::BLACK;
        visuals.widgets.active.fg_stroke.color = Color32::BLACK;
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(214, 220, 230);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(230, 235, 242);
        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(242, 245, 249);
        visuals.window_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(220, 225, 232));
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.widgets.open.bg_stroke = Stroke::NONE;

        if luminance(colors.surface) < 160 {
            visuals.panel_fill = Color32::from_rgb(244, 246, 250);
            visuals.window_fill = Color32::from_rgb(244, 246, 250);
        } else {
            visuals.panel_fill = surface;
            visuals.window_fill = surface;
        }
    } else {
        let text = if luminance(colors.text) < 60 {
            Color32::from_rgb(220, 228, 238)
        } else {
            Color32::from_rgb(colors.text[0], colors.text[1], colors.text[2])
        };
        visuals.override_text_color = Some(text);

        if mode == ThemeMode::Dark {
            visuals.panel_fill = surface;
            visuals.window_fill = surface;
            visuals.extreme_bg_color = Color32::from_rgb(
                surface.r().saturating_sub(4),
                surface.g().saturating_sub(4),
                surface.b().saturating_sub(2),
            );
            visuals.window_stroke = Stroke::NONE;
            visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
            visuals.widgets.inactive.bg_stroke = Stroke::NONE;
            visuals.widgets.hovered.bg_stroke = Stroke::NONE;
            visuals.widgets.active.bg_stroke = Stroke::NONE;
            visuals.widgets.open.bg_stroke = Stroke::NONE;
            visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(
                surface.r().saturating_add(10),
                surface.g().saturating_add(12),
                surface.b().saturating_add(18),
            );
            visuals.widgets.inactive.bg_fill = Color32::from_rgb(
                surface.r().saturating_add(18),
                surface.g().saturating_add(21),
                surface.b().saturating_add(28),
            );
            visuals.widgets.hovered.bg_fill = Color32::from_rgb(
                surface.r().saturating_add(28),
                surface.g().saturating_add(32),
                surface.b().saturating_add(42),
            );
            visuals.widgets.active.bg_fill = Color32::from_rgb(
                surface.r().saturating_add(38),
                surface.g().saturating_add(42),
                surface.b().saturating_add(54),
            );
        }
    }

    visuals.hyperlink_color = accent;
    visuals.selection.bg_fill = accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, accent);

    let radius = if mode == ThemeMode::HyperGlass {
        10.0
    } else {
        8.0
    };
    visuals.widgets.noninteractive.rounding = Rounding::same(radius);
    visuals.widgets.inactive.rounding = Rounding::same(radius);
    visuals.widgets.hovered.rounding = Rounding::same(radius);
    visuals.widgets.active.rounding = Rounding::same(radius);
    visuals.widgets.open.rounding = Rounding::same(radius);
    visuals.window_rounding = Rounding::same(14.0);
    visuals.menu_rounding = Rounding::same(10.0);

    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.interact_size = egui::vec2(36.0, 30.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    });
}

/// Returns the configured surface for card backgrounds, slightly lifted from
/// the window fill so cards remain visible on both light and dark themes.
pub fn card_fill(ctx: &Context) -> Color32 {
    let visuals = ctx.style().visuals.clone();
    if visuals.dark_mode {
        visuals.panel_fill.linear_multiply(1.18)
    } else {
        Color32::from_rgb(255, 255, 255)
    }
}

/// Status colors used across the dashboard. Light mode needs much darker
/// variants so labels and small chips stay readable on white cards.
pub fn success(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(90, 220, 130)
    } else {
        Color32::from_rgb(18, 118, 62)
    }
}

pub fn danger(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(255, 115, 115)
    } else {
        Color32::from_rgb(186, 36, 52)
    }
}

pub fn warning(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(240, 190, 90)
    } else {
        Color32::from_rgb(146, 96, 8)
    }
}
