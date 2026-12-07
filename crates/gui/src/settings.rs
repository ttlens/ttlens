//! Defaults chosen on the Settings page, saved between runs by eframe's storage.

use serde::{Deserialize, Serialize};
use ttlens_core::Backend;

use crate::trace::Options;

/// Storage key for [`Settings`].
pub const KEY: &str = "settings";

/// Probe method, as stored. Mirrors [`Backend`], which has no serde support in the core crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BackendChoice {
    #[default]
    Auto,
    Icmp,
    Raw,
}

impl BackendChoice {
    pub const ALL: [BackendChoice; 3] = [Self::Auto, Self::Icmp, Self::Raw];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Icmp => "ICMP API (Windows)",
            Self::Raw => "Raw socket",
        }
    }

    pub fn backend(self) -> Backend {
        match self {
            Self::Auto => Backend::Auto,
            Self::Icmp => Backend::Icmp,
            Self::Raw => Backend::Raw,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeChoice {
    System,
    Light,
    #[default]
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Auto (follow system)",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn preference(self) -> eframe::egui::ThemePreference {
        use eframe::egui::ThemePreference;
        match self {
            Self::System => ThemePreference::System,
            Self::Light => ThemePreference::Light,
            Self::Dark => ThemePreference::Dark,
        }
    }
}

/// The defaults a new trace starts with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub interval_secs: f64,
    pub packet_size: u16,
    pub max_hops: u8,
    pub backend: BackendChoice,
    pub resolve_dns: bool,
    pub theme: ThemeChoice,
    /// Look for a newer release when the program starts. Off unless the user turns it on,
    /// because the request tells GitHub the user's IP address.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let options = Options::default();
        Self {
            interval_secs: options.interval_secs,
            packet_size: options.packet_size,
            max_hops: options.max_hops,
            backend: BackendChoice::Auto,
            resolve_dns: options.resolve_dns,
            theme: ThemeChoice::Dark,
            check_updates: false,
        }
    }
}

impl Settings {
    /// Keep values inside the ranges the controls allow; the saved file can be edited by hand.
    pub fn sanitized(mut self) -> Self {
        let default = Self::default();
        self.interval_secs = if self.interval_secs.is_finite() {
            self.interval_secs.clamp(0.2, 60.0)
        } else {
            default.interval_secs
        };
        self.packet_size = self.packet_size.min(1400);
        self.max_hops = self.max_hops.max(1);
        self
    }

    /// Copy these defaults into the trace options, keeping the host and the IPv6 choice.
    pub fn apply_to(&self, options: &mut Options) {
        options.interval_secs = self.interval_secs;
        options.packet_size = self.packet_size;
        options.max_hops = self.max_hops;
        options.backend = self.backend.backend();
        options.resolve_dns = self.resolve_dns;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_trace_options() {
        let mut options = Options::default();
        let before = options.clone();
        Settings::default().apply_to(&mut options);
        assert_eq!(options, before);
    }

    #[test]
    fn update_check_is_off_by_default() {
        assert!(!Settings::default().check_updates);
    }

    #[test]
    fn apply_keeps_host_and_ipv6() {
        let mut options = Options {
            host: "example.com".into(),
            ipv6_only: true,
            ..Options::default()
        };
        let settings = Settings {
            interval_secs: 2.5,
            packet_size: 128,
            max_hops: 12,
            backend: BackendChoice::Raw,
            resolve_dns: false,
            theme: ThemeChoice::Light,
            check_updates: true,
        };
        settings.apply_to(&mut options);
        assert_eq!(options.host, "example.com");
        assert!(options.ipv6_only);
        assert_eq!(options.interval_secs, 2.5);
        assert_eq!(options.packet_size, 128);
        assert_eq!(options.max_hops, 12);
        assert_eq!(options.backend, Backend::Raw);
        assert!(!options.resolve_dns);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let settings = Settings {
            interval_secs: f64::NAN,
            packet_size: 9000,
            max_hops: 0,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(settings.interval_secs, Settings::default().interval_secs);
        assert_eq!(settings.packet_size, 1400);
        assert_eq!(settings.max_hops, 1);
        assert_eq!(
            Settings {
                interval_secs: 0.01,
                ..Settings::default()
            }
            .sanitized()
            .interval_secs,
            0.2
        );
    }

    #[test]
    fn choices_map_to_core_and_egui_values() {
        assert_eq!(BackendChoice::Icmp.backend(), Backend::Icmp);
        assert_eq!(BackendChoice::Auto.backend(), Backend::Auto);
        assert_eq!(
            ThemeChoice::System.preference(),
            eframe::egui::ThemePreference::System
        );
    }
}
