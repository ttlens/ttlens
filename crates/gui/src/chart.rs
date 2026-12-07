//! The latency-over-time chart, drawn directly with the painter.

use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2};

use crate::history::History;
use crate::theme::Palette;

/// How a series is drawn, so it is not told apart by colour alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

/// One line on the chart: the last round-trip time of one hop.
pub struct Series {
    pub hop: usize,
    pub color: egui::Color32,
    pub style: LineStyle,
    pub label: String,
}

/// Axis maximum with four equal steps: the smallest 1, 2, 2.5 or 5 times a power of ten that covers
/// `peak`. Never below 4 so an idle chart still has a readable scale.
pub fn axis_max(peak: f32) -> f32 {
    let wanted = (peak.max(0.0) * 1.1 / 4.0).max(1.0);
    let magnitude = 10f32.powf(wanted.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= wanted)
        .unwrap_or(10.0 * magnitude);
    step * 4.0
}

/// `mm:ss`, for the time axis.
pub fn mmss(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Legend: a short sample of each line next to its name.
pub fn legend(ui: &mut egui::Ui, palette: &Palette, series: &[Series]) {
    for s in series {
        ui.label(
            egui::RichText::new(&s.label)
                .size(12.0)
                .color(palette.text_weak),
        );
        let (rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 10.0), Sense::hover());
        let y = rect.center().y;
        let path = [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)];
        draw_line(ui.painter(), &path, s, 2.0);
        ui.add_space(6.0);
    }
}

/// Draw the chart into the space left in `ui`.
pub fn show(ui: &mut egui::Ui, palette: &Palette, history: &History, series: &[Series]) {
    let (outer, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let painter = ui.painter_at(outer);
    let plot = Rect::from_min_max(
        outer.min + Vec2::new(34.0, 4.0),
        outer.max - Vec2::new(6.0, 20.0),
    );
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }

    let samples = history.samples();
    let peak = samples
        .iter()
        .flat_map(|s| {
            series
                .iter()
                .filter_map(|l| s.rtt_ms.get(l.hop).copied().flatten())
        })
        .fold(0.0_f32, f32::max);
    let top = axis_max(peak);
    let first = samples.front().map_or(0.0, |s| s.seconds);
    let last = samples.back().map_or(0.0, |s| s.seconds);
    let span = (last - first).max(10.0);

    let font = FontId::monospace(10.0);
    let y_of = |ms: f32| plot.bottom() - plot.height() * (ms / top);
    for step in 0..=4 {
        let ms = top * step as f32 / 4.0;
        let y = y_of(ms);
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(1.0, palette.border.gamma_multiply(0.6)),
        );
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{ms:.0}"),
            font.clone(),
            palette.text_weak,
        );
    }
    for tick in 0..=4 {
        let fraction = tick as f32 / 4.0;
        let anchor = match tick {
            0 => Align2::LEFT_TOP,
            4 => Align2::RIGHT_TOP,
            _ => Align2::CENTER_TOP,
        };
        painter.text(
            Pos2::new(plot.left() + plot.width() * fraction, plot.bottom() + 4.0),
            anchor,
            mmss(first + span * f64::from(fraction)),
            font.clone(),
            palette.text_weak,
        );
    }

    for (index, line) in series.iter().enumerate() {
        // Break the line where a cycle had no reply instead of joining across the gap.
        let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
        for sample in samples {
            match sample.rtt_ms.get(line.hop).copied().flatten() {
                Some(ms) => {
                    let x = plot.left() + plot.width() * ((sample.seconds - first) / span) as f32;
                    if let Some(run) = runs.last_mut() {
                        run.push(Pos2::new(x, y_of(ms)));
                    }
                }
                None => runs.push(Vec::new()),
            }
        }
        for run in runs.iter().filter(|r| !r.is_empty()) {
            if index == 0 {
                fill_under(
                    &painter,
                    run,
                    plot.bottom(),
                    line.color.gamma_multiply(0.14),
                );
            }
            draw_line(&painter, run, line, 2.0);
        }
    }
}

fn fill_under(painter: &egui::Painter, run: &[Pos2], baseline: f32, color: egui::Color32) {
    for pair in run.windows(2) {
        painter.add(Shape::convex_polygon(
            vec![
                pair[0],
                pair[1],
                Pos2::new(pair[1].x, baseline),
                Pos2::new(pair[0].x, baseline),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

fn draw_line(painter: &egui::Painter, path: &[Pos2], series: &Series, width: f32) {
    let stroke = Stroke::new(width, series.color);
    match series.style {
        LineStyle::Solid => {
            painter.add(Shape::line(path.to_vec(), stroke));
        }
        LineStyle::Dashed => {
            painter.extend(Shape::dashed_line(path, stroke, 6.0, 3.0));
        }
        LineStyle::Dotted => {
            painter.extend(Shape::dashed_line(path, stroke, 1.5, 3.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_max_has_four_round_steps() {
        assert_eq!(axis_max(0.0), 4.0);
        assert_eq!(axis_max(50.0), 80.0);
        assert_eq!(axis_max(53.6), 80.0);
        assert_eq!(axis_max(150.0), 200.0);
        assert_eq!(axis_max(900.0), 1000.0);
    }

    #[test]
    fn axis_max_always_covers_the_peak() {
        for peak in [0.3, 1.0, 7.0, 19.9, 42.0, 99.0, 310.0, 4800.0] {
            assert!(axis_max(peak) >= peak, "{peak}");
        }
    }

    #[test]
    fn time_axis_is_minutes_and_seconds() {
        assert_eq!(mmss(0.0), "00:00");
        assert_eq!(mmss(92.4), "01:32");
        assert_eq!(mmss(-3.0), "00:00");
    }
}
