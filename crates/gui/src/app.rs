//! The window: sidebar, target and options, status cards, hop table, latency chart and details.

use std::net::IpAddr;
use std::time::Duration;

use eframe::egui::{
    self, Align, Color32, FontId, Layout, Margin, RichText, Sense, Stroke, TextStyle, Vec2,
};
use tokio::runtime::Handle;
use ttlens_core::report::Target;
use ttlens_core::{Resolver, Snapshot};

use crate::chart::{self, LineStyle, Series};
use crate::export::{self, Format};
use crate::history::History;
use crate::runs::{self, Run, RunLog};
use crate::settings::{self, BackendChoice, Settings, ThemeChoice};
use crate::table;
use crate::theme::Palette;
use crate::trace::{Options, Phase, Trace};
use crate::update::{Checker, Outcome, Status};

/// How often the window redraws while a trace is running.
const REPAINT_EVERY: Duration = Duration::from_millis(250);
const SIDEBAR_WIDTH: f32 = 208.0;
const DETAILS_WIDTH: f32 = 330.0;
const CHART_HEIGHT: f32 = 190.0;
const GAP: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Trace,
    History,
    Settings,
    About,
}

impl Page {
    const ALL: [Page; 4] = [Page::Trace, Page::History, Page::Settings, Page::About];

    fn label(self) -> &'static str {
        match self {
            Page::Trace => "Trace",
            Page::History => "History",
            Page::Settings => "Settings",
            Page::About => "About",
        }
    }
}

pub struct TtlensApp {
    runtime: Handle,
    options: Options,
    trace: Option<Trace>,
    resolver: Resolver,
    /// A validation message for the user, shown under the controls.
    message: Option<String>,
    page: Page,
    /// The hop picked in the table; the destination when `None`.
    selected: Option<usize>,
    history: History,
    logo: Option<egui::TextureHandle>,
    /// Defaults from the Settings page; saved on exit.
    settings: Settings,
    /// Finished traces, shown on the History page and saved on exit.
    runs: RunLog,
    /// Whether the current trace is already in `runs`.
    run_logged: bool,
    updates: Checker,
    /// The hop whose details window is open (opened by double-clicking its row).
    opened_hop: Option<usize>,
    /// Result of the last export: the message and whether it is an error.
    export_note: Option<(String, bool)>,
}

impl TtlensApp {
    pub fn new(
        runtime: Handle,
        ctx: &egui::Context,
        icon: Option<&egui::IconData>,
        settings: Settings,
        runs: RunLog,
    ) -> Self {
        let logo = icon.map(|icon| {
            let size = [icon.width as usize, icon.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
            ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
        });
        ctx.set_theme(settings.theme.preference());
        let mut options = Options::default();
        settings.apply_to(&mut options);
        let updates = Checker::default();
        if settings.check_updates {
            updates.start(&runtime);
        }
        Self {
            runtime,
            options,
            trace: None,
            resolver: Resolver::system(),
            message: None,
            page: Page::Trace,
            selected: None,
            history: History::default(),
            logo,
            settings,
            runs,
            run_logged: true,
            updates,
            opened_hop: None,
            export_note: None,
        }
    }

    /// A summary of the current trace, once it has probed at least one hop.
    fn current_run(&self) -> Option<Run> {
        let trace = self.trace.as_ref()?;
        Run::from_trace(trace, &trace.snapshot()?, runs::now())
    }

    /// Add the current trace to the History page, once.
    fn log_run(&mut self) {
        if self.run_logged {
            return;
        }
        if let Some(run) = self.current_run() {
            self.runs.push(run);
            self.run_logged = true;
        }
    }

    fn start(&mut self) {
        match self.options.validate() {
            Ok(()) => {
                self.log_run();
                self.message = None;
                self.history.clear();
                self.selected = None;
                self.opened_hop = None;
                self.trace = Some(Trace::start(&self.runtime, &self.options));
                self.run_logged = false;
            }
            Err(message) => self.message = Some(message),
        }
    }

    fn stop(&self) {
        if let Some(trace) = &self.trace {
            trace.stop();
        }
    }

    fn clear(&mut self) {
        self.log_run();
        self.stop();
        self.trace = None;
        self.history.clear();
        self.selected = None;
        self.opened_hop = None;
        self.export_note = None;
        self.message = None;
    }

    /// Short status text and its colour, shown in the sidebar and the status card.
    fn status(&self, p: &Palette) -> (&'static str, Color32) {
        match self.trace.as_ref().map(Trace::phase) {
            None => ("Ready", p.text_weak),
            Some(Phase::Resolving) => ("Resolving", p.warn),
            Some(Phase::Running) => ("Tracing", p.ok),
            Some(Phase::Stopped) => ("Stopped", p.text_weak),
            Some(Phase::Failed(_)) => ("Failed", p.bad),
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), Vec2::splat(34.0))));
            }
            ui.vertical(|ui| {
                ui.label(RichText::new("TTLens").size(17.0).strong());
                ui.label(
                    RichText::new("Path diagnostics")
                        .size(12.0)
                        .color(p.text_weak),
                );
            });
        });
        ui.add_space(14.0);
        for page in Page::ALL {
            if nav_item(ui, p, page.label(), self.page == page).clicked() {
                self.page = page;
            }
        }

        let (status, color) = self.status(p);
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            card(ui, p, 10, 8, |ui| {
                ui.horizontal(|ui| {
                    dot(ui, color);
                    ui.label(RichText::new(status).size(12.0).color(p.text_weak));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                .size(12.0)
                                .monospace()
                                .color(p.text_weak),
                        );
                    });
                });
            });
        });
    }

    fn header(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Network Trace").size(20.0).strong());
                ui.label(
                    RichText::new("Latency and packet loss along the path to a destination.")
                        .color(p.text_weak),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                // Right-to-left, so "Dark" is added first and appears on the right.
                for (choice, label) in [
                    (ThemeChoice::Dark, "Dark"),
                    (ThemeChoice::Light, "Light"),
                    (ThemeChoice::System, "Auto"),
                ] {
                    if ui
                        .selectable_label(self.settings.theme == choice, label)
                        .on_hover_text(choice.label())
                        .clicked()
                    {
                        self.settings.theme = choice;
                        ui.ctx().set_theme(choice.preference());
                    }
                }
            });
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui, p: &Palette, active: bool) {
        let (mut start, mut stop, mut restart) = (false, false, false);
        let can_restart = self.trace.is_some();
        ui.horizontal_wrapped(|ui| {
            field(ui, p, "Target (hostname / IP)", |ui| {
                let edit = ui.add_enabled(
                    !active,
                    egui::TextEdit::singleline(&mut self.options.host)
                        .hint_text("github.com")
                        .font(TextStyle::Monospace)
                        .margin(Margin::symmetric(8, 7))
                        .desired_width(240.0),
                );
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    start = !active;
                }
            });
            field(ui, p, " ", |ui| {
                let label = RichText::new("Start").color(p.on_primary).strong();
                let button = egui::Button::new(label)
                    .fill(p.primary)
                    .min_size(Vec2::new(76.0, 34.0));
                start |= ui.add_enabled(!active, button).clicked();
            });
            field(ui, p, " ", |ui| {
                let button = egui::Button::new("Stop").min_size(Vec2::new(64.0, 34.0));
                stop = ui.add_enabled(active, button).clicked();
            });
            field(ui, p, " ", |ui| {
                let button = egui::Button::new("Restart").min_size(Vec2::new(76.0, 34.0));
                restart = ui.add_enabled(can_restart, button).clicked();
            });
            ui.add_space(8.0);
            ui.add_enabled_ui(!active, |ui| {
                field(ui, p, "Protocol", |ui| {
                    egui::ComboBox::from_id_salt("protocol")
                        .selected_text("ICMP")
                        .width(80.0)
                        .show_ui(ui, |ui| {
                            let _ = ui.selectable_label(true, "ICMP");
                        });
                });
                field(ui, p, "Max hops", |ui| {
                    ui.add(egui::DragValue::new(&mut self.options.max_hops).range(1..=255));
                });
                field(ui, p, "Interval", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.options.interval_secs)
                            .range(0.2..=60.0)
                            .speed(0.1)
                            .suffix(" s"),
                    );
                });
                field(ui, p, "Packet size", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.options.packet_size)
                            .range(0..=1400)
                            .suffix(" bytes"),
                    );
                });
                field(ui, p, " ", |ui| {
                    ui.checkbox(&mut self.options.ipv6_only, "IPv6");
                });
            });
            // Name resolution only changes what is shown, so it can change during a trace.
            field(ui, p, " ", |ui| {
                ui.checkbox(&mut self.options.resolve_dns, "Resolve DNS");
            });
        });

        if stop {
            self.stop();
        }
        if start || restart {
            self.stop();
            self.start();
        }
        if let Some(message) = &self.message {
            ui.colored_label(p.bad, message);
        }
        if let Some(Phase::Failed(message)) = self.trace.as_ref().map(Trace::phase) {
            ui.colored_label(p.bad, format!("Failed: {message}"));
        }
    }

    fn kpis(&self, ui: &mut egui::Ui, p: &Palette, snapshot: Option<&Snapshot>) {
        let destination = snapshot.and_then(|s| s.hops.get(s.visible_len().checked_sub(1)?));
        let (status, status_color) = self.status(p);
        let target = self
            .trace
            .as_ref()
            .and_then(Trace::target)
            .map_or_else(|| "-".to_string(), |a| a.to_string());
        let loss = destination.map(|h| h.stats.loss_percent());
        let elapsed = self.trace.as_ref().map(|t| {
            let cycles = snapshot.map_or(0, |s| s.cycles_done);
            format!("{} / {cycles}", clock(t.elapsed()))
        });

        ui.columns(5, |columns| {
            kpi(&mut columns[0], p, "Status", status, status_color);
            kpi(&mut columns[1], p, "Target", &target, p.text);
            kpi(
                &mut columns[2],
                p,
                "Packet loss",
                &loss.map_or_else(|| "-".to_string(), |l| format!("{l:.1}%")),
                loss.map_or(p.text, |l| p.loss(l)),
            );
            kpi(
                &mut columns[3],
                p,
                "Avg latency",
                &table::millis(destination.and_then(|h| h.stats.avg())),
                p.text,
            );
            kpi(
                &mut columns[4],
                p,
                "Elapsed / cycles",
                elapsed.as_deref().unwrap_or("-"),
                p.text,
            );
        });
    }

    fn hop_table(&mut self, ui: &mut egui::Ui, p: &Palette, rows: &[[String; 11]], losses: &[f64]) {
        let destination = rows.len().checked_sub(1);
        let host = self.trace.as_ref().map_or("", Trace::host).to_owned();
        // Leave room for the card heading, the chart row and the footer below the table.
        let height = (ui.available_height() - (CHART_HEIGHT + 36.0 + 3.0 * GAP) - 30.0).max(110.0);
        card(ui, p, 14, 10, |ui| {
            ui.horizontal(|ui| {
                let title = if host.is_empty() {
                    "Path".to_string()
                } else {
                    format!("Path to {host}")
                };
                ui.label(RichText::new(title).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} hops", rows.len()))
                            .size(12.0)
                            .monospace()
                            .color(p.text_weak),
                    );
                });
            });
            ui.add_space(4.0);
            if rows.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Enter a host name or address and press Start.")
                        .color(p.text_weak),
                );
                ui.add_space(8.0);
                return;
            }
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let selected = self.selected.or(destination);
                    let clicks = table::show(ui, p, rows, losses, selected, destination);
                    if let Some(index) = clicks.clicked {
                        self.selected = Some(index);
                    }
                    if let Some(index) = clicks.opened {
                        self.selected = Some(index);
                        self.opened_hop = Some(index);
                    }
                });
        });
    }

    fn chart_and_details(
        &self,
        ui: &mut egui::Ui,
        p: &Palette,
        snapshot: Option<&Snapshot>,
        rows: &[[String; 11]],
    ) {
        let visible = snapshot.map_or(0, Snapshot::visible_len);
        let destination = visible.checked_sub(1);
        let selected = self.selected.filter(|i| *i < visible).or(destination);

        let mut series = Vec::new();
        if let Some(d) = destination {
            series.push(Series {
                hop: d,
                color: p.primary,
                style: LineStyle::Solid,
                label: "Destination".into(),
            });
            if let Some(s) = selected.filter(|s| *s != d) {
                series.push(Series {
                    hop: s,
                    color: p.chart_hop,
                    style: LineStyle::Dashed,
                    label: format!("Hop {}", s + 1),
                });
            }
            if d != 0 && selected != Some(0) {
                series.push(Series {
                    hop: 0,
                    color: p.ok,
                    style: LineStyle::Dotted,
                    label: "Hop 1".into(),
                });
            }
        }

        ui.horizontal_top(|ui| {
            let total = ui.available_width();
            let chart_width = (total - DETAILS_WIDTH - GAP).max(240.0);
            ui.allocate_ui_with_layout(
                Vec2::new(chart_width, CHART_HEIGHT),
                Layout::top_down(Align::Min),
                |ui| {
                    card(ui, p, 14, 10, |ui| {
                        ui.set_height(CHART_HEIGHT - 22.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Latency over time").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut reversed: Vec<&Series> = series.iter().collect();
                                reversed.reverse();
                                for line in reversed {
                                    chart::legend(ui, p, std::slice::from_ref(line));
                                }
                            });
                        });
                        chart::show(ui, p, &self.history, &series);
                    });
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(DETAILS_WIDTH, CHART_HEIGHT),
                Layout::top_down(Align::Min),
                |ui| {
                    card(ui, p, 14, 10, |ui| {
                        ui.set_height(CHART_HEIGHT - 22.0);
                        ui.set_width(ui.available_width());
                        match (selected, snapshot) {
                            (Some(index), Some(snapshot)) => {
                                let hop = &snapshot.hops[index];
                                ui.label(
                                    RichText::new(format!("Hop {} details", index + 1)).strong(),
                                );
                                ui.add_space(4.0);
                                let names: Vec<Option<String>> =
                                    hop.addrs.iter().map(|a| self.name_of(*a)).collect();
                                details(ui, p, &rows[index], &hop.addrs, &names);
                            }
                            _ => {
                                ui.label(RichText::new("Hop details").strong());
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("Select a hop in the table.").color(p.text_weak),
                                );
                            }
                        }
                    });
                },
            );
        });
    }

    /// The name of an address when names are on and one is known.
    fn name_of(&self, address: IpAddr) -> Option<String> {
        self.options
            .resolve_dns
            .then(|| self.resolver.name(address))
            .flatten()
    }

    /// Save the table in `format` to the Downloads folder and remember what happened.
    fn export(&mut self, format: Format, snapshot: &Snapshot) {
        let note = (|| {
            let trace = self.trace.as_ref()?;
            let address = trace.target()?;
            let target = Target {
                host: trace.host(),
                address,
            };
            let content = format.render(snapshot, &target, &|ip| self.name_of(ip));
            let result = export::target_dir()
                .ok_or_else(|| "No home folder to save to.".to_string())
                .and_then(|dir| {
                    let name = export::file_name(trace.host(), format, runs::now());
                    export::save(&dir, &name, &content)
                        .map_err(|error| format!("Could not save the file: {error}"))
                });
            Some(match result {
                Ok(path) => (format!("Saved to {}", path.display()), false),
                Err(message) => (message, true),
            })
        })();
        self.export_note = note;
    }

    fn footer(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        snapshot: Option<&Snapshot>,
        rows: &[[String; 11]],
    ) {
        let mut export = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!rows.is_empty(), |ui| {
                ui.menu_button("Export", |ui| {
                    for format in Format::ALL {
                        if ui.button(format!("Save as {}", format.label())).clicked() {
                            export = Some(format);
                            ui.close();
                        }
                    }
                });
            });
            let button = egui::Button::new("Copy table").min_size(Vec2::new(0.0, 32.0));
            if ui.add_enabled(!rows.is_empty(), button).clicked() {
                ui.ctx().copy_text(table::as_text(rows));
            }
            if let Some((message, is_error)) = &self.export_note {
                let color = if *is_error { p.bad } else { p.text_weak };
                ui.add(egui::Label::new(RichText::new(message).size(12.0).color(color)).truncate());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = egui::Button::new("Clear").min_size(Vec2::new(0.0, 32.0));
                if ui.add_enabled(self.trace.is_some(), button).clicked() {
                    self.clear();
                }
            });
        });
        if let (Some(format), Some(snapshot)) = (export, snapshot) {
            self.export(format, snapshot);
        }
    }

    /// The details window of a double-clicked hop: every address, the counters and its
    /// round-trip history.
    fn hop_window(&mut self, ctx: &egui::Context, p: &Palette, snapshot: Option<&Snapshot>) {
        let Some(index) = self.opened_hop else {
            return;
        };
        let Some(snapshot) = snapshot.filter(|s| index < s.visible_len()) else {
            self.opened_hop = None;
            return;
        };
        let hop = &snapshot.hops[index];
        let stats = &hop.stats;
        let mut open = true;
        egui::Window::new(format!("Hop {} details", index + 1))
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("Addresses").strong());
                if hop.addrs.is_empty() {
                    ui.label(RichText::new("No reply yet.").color(p.text_weak));
                }
                for address in &hop.addrs {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(address.to_string()).monospace());
                        if let Some(name) = self.name_of(*address) {
                            ui.label(RichText::new(name).color(p.text_weak));
                        }
                    });
                }
                ui.add_space(GAP);
                egui::Grid::new("hop-counters")
                    .num_columns(4)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        let loss = stats.loss_percent();
                        let counters = [
                            ("Sent", stats.sent().to_string(), p.text),
                            ("Received", stats.received().to_string(), p.text),
                            ("Loss", format!("{loss:.1}%"), p.loss(loss)),
                            ("Last", table::millis(stats.last()), p.text),
                            ("Average", table::millis(stats.avg()), p.text),
                            ("Best", table::millis(stats.best()), p.text),
                            ("Worst", table::millis(stats.worst()), p.text),
                            ("StDev", table::millis(stats.stddev()), p.text),
                        ];
                        for (position, (name, value, color)) in counters.into_iter().enumerate() {
                            ui.label(RichText::new(name).color(p.text_weak));
                            ui.label(RichText::new(value).monospace().color(color));
                            if position % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                ui.add_space(GAP);
                ui.label(RichText::new("Round-trip time").strong());
                let series = [Series {
                    hop: index,
                    color: p.primary,
                    style: LineStyle::Solid,
                    label: format!("Hop {}", index + 1),
                }];
                ui.allocate_ui(Vec2::new(ui.available_width(), 150.0), |ui| {
                    chart::show(ui, p, &self.history, &series);
                });
            });
        if !open {
            self.opened_hop = None;
        }
    }

    fn trace_page(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        snapshot: Option<&Snapshot>,
        active: bool,
    ) {
        // One row per visible hop; lookups are requested here and filled in the background.
        let mut rows = Vec::new();
        let mut losses = Vec::new();
        if let Some(snapshot) = snapshot {
            for (index, hop) in snapshot
                .hops
                .iter()
                .take(snapshot.visible_len())
                .enumerate()
            {
                let name = hop
                    .addrs
                    .first()
                    .filter(|_| self.options.resolve_dns)
                    .and_then(|address| {
                        drop(self.resolver.request(*address));
                        self.resolver.name(*address)
                    });
                rows.push(table::cells(index, hop, name));
                losses.push(hop.stats.loss_percent());
            }
        }

        self.header(ui, p);
        ui.add_space(GAP);
        self.controls(ui, p, active);
        ui.add_space(GAP);
        self.kpis(ui, p, snapshot);
        ui.add_space(GAP);
        self.hop_table(ui, p, &rows, &losses);
        ui.add_space(GAP);
        self.chart_and_details(ui, p, snapshot, &rows);
        ui.add_space(GAP);
        self.footer(ui, p, snapshot, &rows);
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, p: &Palette, active: bool) {
        ui.label(RichText::new("Settings").size(20.0).strong());
        ui.label(
            RichText::new("Defaults for new traces. Changes are saved automatically.")
                .color(p.text_weak),
        );
        ui.add_space(GAP);

        let before = self.settings.clone();
        let s = &mut self.settings;
        card(ui, p, 16, 14, |ui| {
            ui.label(RichText::new("Probing").strong());
            ui.add_space(6.0);
            egui::Grid::new("settings-probing")
                .num_columns(2)
                .spacing([24.0, 10.0])
                .show(ui, |ui| {
                    ui.label("Interval");
                    ui.add(
                        egui::DragValue::new(&mut s.interval_secs)
                            .range(0.2..=60.0)
                            .speed(0.1)
                            .suffix(" s"),
                    );
                    ui.end_row();
                    ui.label("Packet size");
                    ui.add(
                        egui::DragValue::new(&mut s.packet_size)
                            .range(0..=1400)
                            .suffix(" bytes"),
                    );
                    ui.end_row();
                    ui.label("Max hops");
                    ui.add(egui::DragValue::new(&mut s.max_hops).range(1..=255));
                    ui.end_row();
                    ui.label("Backend");
                    egui::ComboBox::from_id_salt("settings-backend")
                        .selected_text(s.backend.label())
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for choice in BackendChoice::ALL {
                                ui.selectable_value(&mut s.backend, choice, choice.label());
                            }
                        });
                    ui.end_row();
                    ui.label("Resolve DNS");
                    ui.checkbox(&mut s.resolve_dns, "Show host names");
                    ui.end_row();
                });
            if s.backend == BackendChoice::Raw {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Raw sockets need Administrator on Windows (CAP_NET_RAW on Linux). \
                         On Windows, router replies may not arrive; see the README.",
                    )
                    .color(p.warn),
                );
            }
        });
        ui.add_space(GAP);
        card(ui, p, 16, 14, |ui| {
            ui.label(RichText::new("Appearance").strong());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Theme");
                ui.add_space(24.0);
                for choice in ThemeChoice::ALL {
                    ui.selectable_value(&mut s.theme, choice, choice.label());
                }
            });
        });
        ui.add_space(GAP);
        card(ui, p, 16, 14, |ui| {
            ui.label(RichText::new("Updates").strong());
            ui.add_space(6.0);
            ui.checkbox(&mut s.check_updates, "Check for updates when TTLens starts");
            ui.label(
                RichText::new(
                    "Asks GitHub for the latest release. This sends your IP address and the \
                     program name and version to github.com. Nothing is downloaded or \
                     installed; the About page shows the result.",
                )
                .size(12.0)
                .color(p.text_weak),
            );
        });
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            if ui.button("Reset to defaults").clicked() {
                *s = Settings::default();
            }
            if active {
                ui.label(
                    RichText::new("A trace is running; new values apply to the next one.")
                        .color(p.text_weak),
                );
            }
        });

        if self.settings != before {
            self.settings = self.settings.clone().sanitized();
            if self.settings.theme != before.theme {
                ui.ctx().set_theme(self.settings.theme.preference());
            }
            if !active {
                self.settings.apply_to(&mut self.options);
            }
        }
    }

    fn history_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("History").size(20.0).strong());
                ui.label(RichText::new("Recent traces, newest first.").color(p.text_weak));
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let clear = egui::Button::new("Clear history").min_size(Vec2::new(0.0, 32.0));
                if ui.add_enabled(!self.runs.is_empty(), clear).clicked() {
                    self.runs.clear();
                }
            });
        });
        ui.add_space(GAP);

        let mut again = None;
        let now = runs::now();
        card(ui, p, 16, 12, |ui| {
            if self.runs.is_empty() {
                ui.label(
                    RichText::new("No traces yet. Finished traces appear here.").color(p.text_weak),
                );
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (index, run) in self.runs.runs().iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&run.host).strong());
                            ui.label(
                                RichText::new(format!(
                                    "{} - {} hops - {}",
                                    if run.address.is_empty() {
                                        "-"
                                    } else {
                                        &run.address
                                    },
                                    run.hops,
                                    runs::ago(now.saturating_sub(run.started)),
                                ))
                                .size(12.0)
                                .color(p.text_weak),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Trace again").clicked() {
                                again = Some(run.host.clone());
                            }
                            let loss = run.loss_percent;
                            let summary = format!(
                                "loss {}   avg {}   {} cycles",
                                loss.map_or_else(|| "-".to_string(), |l| format!("{l:.1}%")),
                                run.avg_ms
                                    .map_or_else(|| "-".to_string(), |ms| format!("{ms:.1} ms")),
                                run.cycles,
                            );
                            ui.label(
                                RichText::new(summary)
                                    .size(12.5)
                                    .monospace()
                                    .color(loss.map_or(p.text, |l| p.loss(l))),
                            );
                        });
                    });
                }
            });
        });

        if let Some(host) = again {
            self.stop();
            self.options.host = host;
            self.page = Page::Trace;
            self.start();
        }
    }

    /// The "Check now" button and the result of the last check.
    fn update_status(&self, ui: &mut egui::Ui, p: &Palette) {
        let status = self.updates.status();
        ui.horizontal(|ui| {
            let checking = status == Status::Checking;
            if ui
                .add_enabled(!checking, egui::Button::new("Check now"))
                .clicked()
            {
                self.updates.start(&self.runtime);
            }
            match &status {
                Status::Idle => {}
                Status::Checking => {
                    ui.label(RichText::new("Checking...").color(p.text_weak));
                    ui.ctx().request_repaint_after(REPAINT_EVERY);
                }
                Status::Done(Outcome::UpToDate(version)) => {
                    ui.label(RichText::new(format!("Up to date (v{version})")).color(p.ok));
                }
                Status::Done(Outcome::Available(release)) => {
                    ui.label(
                        RichText::new(format!("Version {} is available", release.version))
                            .color(p.warn),
                    );
                    ui.hyperlink_to("Download", &release.url);
                }
                Status::Failed(message) => {
                    ui.label(RichText::new(message).color(p.bad));
                }
            }
        });
    }

    fn about_page(&self, ui: &mut egui::Ui, p: &Palette) {
        ui.label(RichText::new("About").size(20.0).strong());
        ui.add_space(GAP);
        card(ui, p, 20, 16, |ui| {
            ui.horizontal(|ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::new((logo.id(), Vec2::splat(56.0))));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new("TTLens").size(22.0).strong());
                    ui.label(
                        RichText::new("Traceroute and ping in one live view.").color(p.text_weak),
                    );
                });
            });
            ui.add_space(GAP);
            egui::Grid::new("about")
                .num_columns(2)
                .spacing([24.0, 8.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Version").color(p.text_weak));
                    ui.label(RichText::new(env!("CARGO_PKG_VERSION")).monospace());
                    ui.end_row();
                    ui.label(RichText::new("License").color(p.text_weak));
                    ui.label("MIT");
                    ui.end_row();
                    ui.label(RichText::new("Project").color(p.text_weak));
                    ui.hyperlink("https://github.com/ttlens/ttlens");
                    ui.end_row();
                    ui.label(RichText::new("Updates").color(p.text_weak));
                    self.update_status(ui, p);
                    ui.end_row();
                });
            ui.add_space(GAP);
            ui.label(
                "TTLens is WinMTR ported to Rust. It is a clean-room rewrite written from public \
                 documentation and WinMTR's behaviour, and it contains no WinMTR source code. \
                 WinMTR is licensed under GPL v2; TTLens is licensed separately under the MIT License.",
            );
        });
    }
}

impl eframe::App for TtlensApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, settings::KEY, &self.settings);
        // A trace still running at exit is saved as it stands, without marking it as logged.
        let mut runs = self.runs.clone();
        if !self.run_logged {
            runs.push_some(self.current_run());
        }
        eframe::set_value(storage, runs::KEY, &runs);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Resolver lookups spawn tasks, which needs the runtime context.
        let _runtime = self.runtime.enter();
        let p = Palette::of(ui.visuals().dark_mode);
        let active = self.trace.as_ref().is_some_and(Trace::is_active);
        if active {
            ui.ctx().request_repaint_after(REPAINT_EVERY);
        }

        if !active {
            // A trace that ended on its own (or was stopped) belongs on the History page.
            self.log_run();
        }

        let snapshot = self.trace.as_ref().and_then(Trace::snapshot);
        if let (Some(trace), Some(snapshot)) = (&self.trace, &snapshot) {
            self.history.record(snapshot, trace.elapsed().as_secs_f64());
        }

        egui::Panel::left("navigation")
            .exact_size(SIDEBAR_WIDTH)
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(12, 16)),
            )
            .show(ui, |ui| self.sidebar(ui, &p));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::symmetric(20, 16)),
            )
            .show(ui, |ui| match self.page {
                Page::Trace => self.trace_page(ui, &p, snapshot.as_ref(), active),
                Page::History => self.history_page(ui, &p),
                Page::Settings => self.settings_page(ui, &p, active),
                Page::About => self.about_page(ui, &p),
            });

        self.hop_window(ui.ctx(), &p, snapshot.as_ref());
    }
}

/// A rounded box on the panel colour.
fn card<R>(
    ui: &mut egui::Ui,
    p: &Palette,
    horizontal: i8,
    vertical: i8,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(horizontal, vertical))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A small caption above a control.
fn field(ui: &mut egui::Ui, p: &Palette, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(12.0).color(p.text_weak));
        add(ui);
    });
}

/// One status card: caption and a large monospace value.
fn kpi(ui: &mut egui::Ui, p: &Palette, caption: &str, value: &str, color: Color32) {
    card(ui, p, 14, 10, |ui| {
        ui.label(RichText::new(caption).size(12.0).color(p.text_weak));
        // Truncate instead of wrapping, so a long address (IPv6) keeps the cards one line high;
        // the full text shows on hover.
        ui.add(
            egui::Label::new(
                RichText::new(value)
                    .size(18.0)
                    .monospace()
                    .strong()
                    .color(color),
            )
            .truncate(),
        );
    });
}

/// The key/value rows of the hop details card; `cells` is the table row of that hop.
fn details(
    ui: &mut egui::Ui,
    p: &Palette,
    cells: &[String; 11],
    addresses: &[IpAddr],
    names: &[Option<String>],
) {
    /// Addresses listed in the card; the details window shows all of them.
    const SHOWN: usize = 3;
    let mut listed: Vec<String> = addresses
        .iter()
        .zip(names)
        .take(SHOWN)
        .map(|(address, name)| match name {
            Some(name) => format!("{name} ({address})"),
            None => address.to_string(),
        })
        .collect();
    if addresses.len() > SHOWN {
        listed.push(format!(
            "+{} more (double-click the row)",
            addresses.len() - SHOWN
        ));
    }
    let rows = [
        ("Host", cells[1].clone()),
        (
            "Addresses",
            if listed.is_empty() {
                "-".to_string()
            } else {
                listed.join("\n")
            },
        ),
        ("Loss", cells[3].clone()),
        ("Avg / StDev", format!("{} / {}", cells[7], cells[10])),
        ("Best / Worst", format!("{} / {}", cells[8], cells[9])),
    ];
    egui::Grid::new("details")
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for (key, value) in rows {
                ui.label(RichText::new(key).color(p.text_weak));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(value).monospace());
                });
                ui.end_row();
            }
        });
}

/// A sidebar entry: full-width, highlighted when it is the current page, keyboard-focusable.
fn nav_item(ui: &mut egui::Ui, p: &Palette, label: &str, current: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (fill, text) = if current {
        (Some(p.selected), p.text)
    } else if response.hovered() {
        (Some(p.muted), p.text)
    } else {
        (None, p.text_weak)
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 8, fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8,
            Stroke::new(2.0, p.primary),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.left_center() + Vec2::new(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        text,
    );
    response
}

fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// `hh:mm:ss`.
fn clock(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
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
}
