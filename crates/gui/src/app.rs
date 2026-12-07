//! The window: target and options, Start/Stop, and the live hop table.

use std::time::Duration;

use eframe::egui::{self, Color32, RichText};
use hoptrace_core::{Hop, Resolver};
use tokio::runtime::Handle;

use crate::trace::{Options, Phase, Trace};

/// How often the window redraws while a trace is running.
const REPAINT_EVERY: Duration = Duration::from_millis(250);

pub struct HopTraceApp {
    runtime: Handle,
    options: Options,
    trace: Option<Trace>,
    resolver: Resolver,
    /// A validation message for the user, shown under the controls.
    message: Option<String>,
}

impl HopTraceApp {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            options: Options::default(),
            trace: None,
            resolver: Resolver::system(),
            message: None,
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, active: bool) {
        let (mut start, mut stop) = (false, false);

        ui.label("Target (hostname / IP)");
        ui.horizontal(|ui| {
            let edit = ui.add_enabled(
                !active,
                egui::TextEdit::singleline(&mut self.options.host)
                    .hint_text("github.com")
                    .desired_width(420.0),
            );
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                start = !active;
            }
            if ui
                .add_enabled(!active, egui::Button::new("Start"))
                .clicked()
            {
                start = true;
            }
            if ui.add_enabled(active, egui::Button::new("Stop")).clicked() {
                stop = true;
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!active, |ui| {
                ui.label("Protocol");
                egui::ComboBox::from_id_salt("protocol")
                    .selected_text("ICMP")
                    .show_ui(ui, |ui| {
                        let _ = ui.selectable_label(true, "ICMP");
                    });
                ui.label("Max hops");
                ui.add(egui::DragValue::new(&mut self.options.max_hops).range(1..=255));
                ui.label("Interval");
                ui.add(
                    egui::DragValue::new(&mut self.options.interval_secs)
                        .range(0.2..=60.0)
                        .speed(0.1)
                        .suffix(" s"),
                );
                ui.label("Packet size");
                ui.add(
                    egui::DragValue::new(&mut self.options.packet_size)
                        .range(0..=1400)
                        .suffix(" bytes"),
                );
                ui.checkbox(&mut self.options.ipv6_only, "IPv6");
            });
            // Name resolution only changes what is shown, so it can change during a trace.
            ui.checkbox(&mut self.options.resolve_dns, "Resolve DNS");
        });

        if stop {
            if let Some(trace) = &self.trace {
                trace.stop();
            }
        }
        if start {
            match self.options.validate() {
                Ok(()) => {
                    self.message = None;
                    self.trace = Some(Trace::start(&self.runtime, &self.options));
                }
                Err(message) => self.message = Some(message),
            }
        }
    }

    fn status(&self, ui: &mut egui::Ui) {
        let error = ui.visuals().error_fg_color;
        if let Some(message) = &self.message {
            ui.colored_label(error, message);
        }
        let Some(trace) = &self.trace else {
            ui.label("Ready");
            return;
        };
        let target = trace.target().map_or(String::new(), |a| format!(" ({a})"));
        match trace.phase() {
            Phase::Resolving => ui.label(format!("Resolving {}...", trace.host())),
            Phase::Running => {
                ui.label(RichText::new(format!("Tracing {}{target}", trace.host())).strong())
            }
            Phase::Stopped => ui.label(format!("Stopped: {}{target}", trace.host())),
            Phase::Failed(message) => ui.colored_label(error, format!("Failed: {message}")),
        };
        if let Some(snapshot) = trace.snapshot() {
            ui.label(format!(
                "Elapsed: {}   Cycles: {}",
                clock(trace.elapsed()),
                snapshot.cycles_done
            ));
        }
    }

    fn table(&self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.trace.as_ref().and_then(Trace::snapshot) else {
            return;
        };
        if self.options.resolve_dns {
            for address in snapshot.hops.iter().flat_map(|h| h.addrs.iter()) {
                // Detach the lookup: the cache is filled in the background.
                drop(self.resolver.request(*address));
            }
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("hops")
                .striped(true)
                .num_columns(10)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    for heading in [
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
                    ] {
                        ui.strong(heading);
                    }
                    ui.end_row();
                    for (index, hop) in snapshot
                        .hops
                        .iter()
                        .take(snapshot.visible_len())
                        .enumerate()
                    {
                        self.row(ui, index, hop);
                    }
                });
        });
    }

    fn row(&self, ui: &mut egui::Ui, index: usize, hop: &Hop) {
        let stats = &hop.stats;
        let first = hop.addrs.first().copied();
        let name = first
            .filter(|_| self.options.resolve_dns)
            .and_then(|a| self.resolver.name(a));
        let address = first.map_or_else(|| "-".to_string(), |a| a.to_string());
        let more = hop.addrs.len().saturating_sub(1);

        ui.label((index + 1).to_string());
        ui.label(
            name.unwrap_or_else(|| first.map_or_else(|| "???".to_string(), |a| a.to_string())),
        );
        ui.label(if more > 0 {
            format!("{address} (+{more})")
        } else {
            address
        });
        let loss = stats.loss_percent();
        ui.label(RichText::new(format!("{loss:.1}%")).color(loss_color(ui, loss)));
        ui.label(stats.sent().to_string());
        ui.label(stats.received().to_string());
        for value in [stats.last(), stats.avg(), stats.best(), stats.worst()] {
            ui.label(millis(value));
        }
        ui.end_row();
    }
}

impl eframe::App for HopTraceApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Resolver lookups spawn tasks, which needs the runtime context.
        let _runtime = self.runtime.enter();
        let active = self.trace.as_ref().is_some_and(Trace::is_active);
        if active {
            ui.ctx().request_repaint_after(REPAINT_EVERY);
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Network Trace");
            ui.label("Analyze network path, latency and packet loss to a destination.");
            ui.add_space(8.0);
            self.controls(ui, active);
            ui.add_space(8.0);
            self.status(ui);
            ui.separator();
            self.table(ui);
        });
    }
}

/// `12.3 ms`, or `-` when there is no sample.
fn millis(value: Option<Duration>) -> String {
    value.map_or_else(
        || "-".to_string(),
        |d| format!("{:.1} ms", d.as_secs_f64() * 1000.0),
    )
}

/// `hh:mm:ss`.
fn clock(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Green when nothing is lost, then the theme's warning and error colours.
fn loss_color(ui: &egui::Ui, loss_percent: f64) -> Color32 {
    if loss_percent == 0.0 {
        Color32::from_rgb(46, 160, 67)
    } else if loss_percent < 5.0 {
        ui.visuals().warn_fg_color
    } else {
        ui.visuals().error_fg_color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats_hours_minutes_seconds() {
        assert_eq!(clock(Duration::from_secs(0)), "00:00:00");
        assert_eq!(clock(Duration::from_secs(92)), "00:01:32");
        assert_eq!(
            clock(Duration::from_secs(3 * 3600 + 5 * 60 + 9)),
            "03:05:09"
        );
    }

    #[test]
    fn millis_formats_one_decimal_or_dash() {
        assert_eq!(millis(None), "-");
        assert_eq!(millis(Some(Duration::from_micros(2_350))), "2.4 ms");
        assert_eq!(millis(Some(Duration::from_millis(53))), "53.0 ms");
    }
}
