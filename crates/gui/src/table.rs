//! The hop table: painted by hand so a whole row is clickable and the columns line up.

use std::time::Duration;

use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Vec2};
use ttlens_core::Hop;

use crate::theme::Palette;

const ROW_HEIGHT: f32 = 26.0;
const HEADINGS: [&str; 11] = [
    "#",
    "Host",
    "IP address",
    "Loss",
    "Sent",
    "Recv",
    "Last",
    "Avg",
    "Best",
    "Worst",
    "StDev",
];
/// Share of the table width taken by each column; they add up to 1.
const WIDTHS: [f32; 11] = [
    0.04, 0.23, 0.15, 0.07, 0.06, 0.06, 0.08, 0.08, 0.08, 0.08, 0.07,
];

/// Text columns are left-aligned, numbers right-aligned.
fn left_aligned(column: usize) -> bool {
    matches!(column, 1 | 2)
}

/// `12.3 ms`, or `-` when there is no sample.
pub fn millis(value: Option<Duration>) -> String {
    value.map_or_else(
        || "-".to_string(),
        |d| format!("{:.1} ms", d.as_secs_f64() * 1000.0),
    )
}

/// The cells of one row, as shown in the table.
pub fn cells(index: usize, hop: &Hop, name: Option<String>) -> [String; 11] {
    let stats = &hop.stats;
    let first = hop.addrs.first();
    let more = hop.addrs.len().saturating_sub(1);
    let address = first.map_or_else(|| "-".to_string(), ToString::to_string);
    [
        (index + 1).to_string(),
        name.unwrap_or_else(|| first.map_or_else(|| "???".to_string(), ToString::to_string)),
        if more > 0 {
            format!("{address} (+{more})")
        } else {
            address
        },
        format!("{:.1}%", stats.loss_percent()),
        stats.sent().to_string(),
        stats.received().to_string(),
        millis(stats.last()),
        millis(stats.avg()),
        millis(stats.best()),
        millis(stats.worst()),
        millis(stats.stddev()),
    ]
}

/// The table as tab-separated text, ready to paste into a spreadsheet.
pub fn as_text(rows: &[[String; 11]]) -> String {
    let mut out = HEADINGS.join("\t");
    for row in rows {
        out.push('\n');
        out.push_str(&row.join("\t"));
    }
    out.push('\n');
    out
}

/// What the user did to the table in one frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Clicks {
    /// A row was clicked (it is also selected by a double-click).
    pub clicked: Option<usize>,
    /// A row was double-clicked: open its details.
    pub opened: Option<usize>,
}

/// Draw the table and report which row was clicked or double-clicked.
pub fn show(
    ui: &mut egui::Ui,
    palette: &Palette,
    rows: &[[String; 11]],
    losses: &[f64],
    selected: Option<usize>,
    destination: Option<usize>,
) -> Clicks {
    let width = ui.available_width();
    let mut x = Vec::with_capacity(WIDTHS.len() + 1);
    let mut at = 0.0;
    for share in WIDTHS {
        x.push(at);
        at += share * width;
    }
    x.push(width);

    let (head, _) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    for (column, heading) in HEADINGS.iter().enumerate() {
        paint_cell(
            ui,
            head,
            &x,
            column,
            heading,
            &FontId::proportional(12.0),
            palette.text_weak,
        );
    }
    let divider = head.bottom();
    ui.painter().line_segment(
        [
            Pos2::new(head.left(), divider),
            Pos2::new(head.right(), divider),
        ],
        egui::Stroke::new(1.0, palette.border),
    );

    let mut clicks = Clicks::default();
    for (index, cells) in rows.iter().enumerate() {
        let loss = losses.get(index).copied().unwrap_or(0.0);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::click());
        let fill = if selected == Some(index) {
            Some(palette.selected)
        } else if response.hovered() {
            Some(palette.muted)
        } else if index % 2 == 1 {
            Some(palette.row_alt)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 0, fill);
        }
        for (column, text) in cells.iter().enumerate() {
            let (font, color) = match column {
                0 => (FontId::monospace(12.5), palette.text_weak),
                1 => (FontId::proportional(13.0), palette.text),
                3 => (FontId::monospace(12.5), palette.loss(loss)),
                _ => (FontId::monospace(12.5), palette.text),
            };
            let font = if column == 1 && destination == Some(index) {
                FontId::proportional(13.5)
            } else {
                font
            };
            paint_cell(ui, rect, &x, column, text, &font, color);
        }
        if response.clicked() {
            clicks.clicked = Some(index);
        }
        if response.double_clicked() {
            clicks.opened = Some(index);
        }
    }
    clicks
}

fn paint_cell(
    ui: &egui::Ui,
    row: Rect,
    x: &[f32],
    column: usize,
    text: &str,
    font: &FontId,
    color: egui::Color32,
) {
    let (left, right) = (row.left() + x[column], row.left() + x[column + 1]);
    let cell = Rect::from_min_max(Pos2::new(left, row.top()), Pos2::new(right, row.bottom()));
    let painter = ui.painter().with_clip_rect(cell);
    let (anchor, pos) = if left_aligned(column) {
        (Align2::LEFT_CENTER, Pos2::new(left + 8.0, row.center().y))
    } else if column == 0 {
        (
            Align2::CENTER_CENTER,
            Pos2::new(cell.center().x, row.center().y),
        )
    } else {
        (Align2::RIGHT_CENTER, Pos2::new(right - 8.0, row.center().y))
    };
    painter.text(pos, anchor, text, font.clone(), color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttlens_core::HopStats;

    fn hop(addrs: &[&str], replies_ms: &[u64], timeouts: u32) -> Hop {
        let mut stats = HopStats::new();
        for ms in replies_ms {
            stats.record_reply(Duration::from_millis(*ms));
        }
        for _ in 0..timeouts {
            stats.record_timeout();
        }
        Hop {
            stats,
            addrs: addrs.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn column_widths_fill_the_table() {
        assert!((WIDTHS.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert_eq!(WIDTHS.len(), HEADINGS.len());
    }

    #[test]
    fn millis_formats_one_decimal_or_dash() {
        assert_eq!(millis(None), "-");
        assert_eq!(millis(Some(Duration::from_micros(2_350))), "2.4 ms");
        assert_eq!(millis(Some(Duration::from_millis(53))), "53.0 ms");
    }

    #[test]
    fn row_shows_name_address_and_extra_addresses() {
        let h = hop(&["192.0.2.1", "192.0.2.2"], &[10, 20], 0);
        let row = cells(4, &h, Some("router.example".into()));
        assert_eq!(row[0], "5");
        assert_eq!(row[1], "router.example");
        assert_eq!(row[2], "192.0.2.1 (+1)");
        assert_eq!(row[3], "0.0%");
        assert_eq!(row[7], "15.0 ms");
    }

    #[test]
    fn silent_hop_shows_placeholders() {
        let h = hop(&[], &[], 3);
        let row = cells(0, &h, None);
        assert_eq!(row[1], "???");
        assert_eq!(row[2], "-");
        assert_eq!(row[3], "100.0%");
        assert_eq!(row[6], "-");
    }

    #[test]
    fn text_export_has_a_header_and_one_line_per_row() {
        let rows = [cells(0, &hop(&["192.0.2.1"], &[5], 0), None)];
        let text = as_text(&rows);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("#\tHost\tIP address"));
        assert!(lines[1].starts_with("1\t192.0.2.1\t192.0.2.1\t0.0%"));
    }
}
