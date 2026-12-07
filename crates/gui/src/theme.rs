//! Colours and widget styling for the dark and light themes.
//!
//! Every colour used by the window comes from [`Palette`], so both themes stay consistent and
//! no widget hard-codes a colour.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Theme};

/// The colours of one theme.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub bad: Color32,
    pub row_alt: Color32,
    pub selected: Color32,
    pub chart_hop: Color32,
}

impl Palette {
    pub fn of(dark: bool) -> Self {
        if dark {
            Self {
                bg: rgb(0x0F172A),
                panel: rgb(0x1B2336),
                muted: rgb(0x272F42),
                border: rgb(0x334155),
                text: rgb(0xF8FAFC),
                text_weak: rgb(0x94A3B8),
                primary: rgb(0x3B82F6),
                on_primary: Color32::WHITE,
                ok: rgb(0x22C55E),
                warn: rgb(0xF59E0B),
                bad: rgb(0xEF4444),
                row_alt: rgb(0x1F2A40),
                selected: rgb(0x1E3A5F),
                chart_hop: rgb(0xA78BFA),
            }
        } else {
            Self {
                bg: rgb(0xF1F5F9),
                panel: rgb(0xFFFFFF),
                muted: rgb(0xE2E8F0),
                border: rgb(0xCBD5E1),
                text: rgb(0x0F172A),
                text_weak: rgb(0x475569),
                primary: rgb(0x1D4ED8),
                on_primary: Color32::WHITE,
                ok: rgb(0x15803D),
                warn: rgb(0xB45309),
                bad: rgb(0xB91C1C),
                row_alt: rgb(0xF8FAFC),
                selected: rgb(0xDBEAFE),
                chart_hop: rgb(0x7C3AED),
            }
        }
    }

    /// Green when nothing is lost, amber for a little loss, red above 5 %.
    pub fn loss(&self, loss_percent: f64) -> Color32 {
        if loss_percent == 0.0 {
            self.ok
        } else if loss_percent < 5.0 {
            self.warn
        } else {
            self.bad
        }
    }
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Register the visuals of both themes; `Context::set_theme` then switches between them.
pub fn install(ctx: &egui::Context) {
    for theme in [Theme::Dark, Theme::Light] {
        let dark = theme == Theme::Dark;
        let p = Palette::of(dark);
        let mut v = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.panel_fill = p.bg;
        v.window_fill = p.panel;
        v.extreme_bg_color = p.panel;
        v.faint_bg_color = p.row_alt;
        v.hyperlink_color = p.primary;
        v.selection.bg_fill = p.selected;
        v.selection.stroke = Stroke::new(1.0, p.primary);

        let line = Stroke::new(1.0, p.border);
        v.widgets.noninteractive.bg_stroke = line;
        v.widgets.inactive.bg_fill = p.panel;
        v.widgets.inactive.weak_bg_fill = p.panel;
        v.widgets.inactive.bg_stroke = line;
        v.widgets.hovered.bg_fill = p.muted;
        v.widgets.hovered.weak_bg_fill = p.muted;
        v.widgets.active.bg_fill = p.muted;
        v.widgets.active.weak_bg_fill = p.muted;
        for widget in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(8);
        }
        ctx.set_visuals_of(theme, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_differ_and_text_contrasts_with_background() {
        let (dark, light) = (Palette::of(true), Palette::of(false));
        assert_ne!(dark.bg, light.bg);
        assert!(luma(dark.text) > luma(dark.bg) + 120.0);
        assert!(luma(light.text) + 120.0 < luma(light.bg));
    }

    #[test]
    fn loss_colour_follows_thresholds() {
        let p = Palette::of(true);
        assert_eq!(p.loss(0.0), p.ok);
        assert_eq!(p.loss(2.0), p.warn);
        assert_eq!(p.loss(5.0), p.bad);
    }

    fn luma(c: Color32) -> f32 {
        0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
    }
}
