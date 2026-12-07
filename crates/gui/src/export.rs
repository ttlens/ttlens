//! Saving the table to a file: text, CSV, JSON or HTML, in the user's Downloads folder.
//!
//! There is no file dialog: it would add a native-dialog dependency (GTK on Linux) for little
//! gain. The file name carries the host and the time, and the window shows where it went.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ttlens_core::report::{self, Names, Target};
use ttlens_core::Snapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Csv,
    Json,
    Html,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Text, Format::Csv, Format::Json, Format::Html];

    pub fn label(self) -> &'static str {
        match self {
            Format::Text => "Text",
            Format::Csv => "CSV",
            Format::Json => "JSON",
            Format::Html => "HTML",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Text => "txt",
            Format::Csv => "csv",
            Format::Json => "json",
            Format::Html => "html",
        }
    }

    /// The same text the CLI prints (and the HTML page), from the shared renderers in core.
    pub fn render(self, snapshot: &Snapshot, target: &Target, names: Names) -> String {
        match self {
            Format::Text => report::render_table(snapshot, names),
            Format::Csv => report::render_csv(snapshot, names),
            Format::Json => report::render_json(snapshot, target, names),
            Format::Html => report::render_html(snapshot, target, names),
        }
    }
}

/// `(year, month, day, hour, minute, second)` in UTC for seconds since the Unix epoch.
pub fn utc_parts(seconds: u64) -> (u64, u64, u64, u64, u64, u64) {
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm), shifted to start on 1 March.
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// `ttlens-<host>-<yyyymmdd>-<hhmmss>.<ext>`, with the time in UTC and only safe characters.
pub fn file_name(host: &str, format: Format, seconds: u64) -> String {
    let host: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let (y, mo, d, h, mi, s) = utc_parts(seconds);
    format!(
        "ttlens-{host}-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}.{}",
        format.extension()
    )
}

/// The folder files are saved to: Downloads when it exists, else the home folder.
pub fn target_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let home = PathBuf::from(home);
    let downloads = home.join("Downloads");
    Some(if downloads.is_dir() { downloads } else { home })
}

/// Write `content` to `dir/name`, never replacing a file that is already there (a number is
/// added to the name instead). Returns the path written.
pub fn save(dir: &Path, name: &str, content: &str) -> io::Result<PathBuf> {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    for attempt in 0..100 {
        let candidate = if attempt == 0 {
            dir.join(name)
        } else {
            dir.join(format!("{stem}-{attempt}.{ext}"))
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(content.as_bytes())?;
                return Ok(candidate);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many files with this name",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_parts_match_known_dates() {
        assert_eq!(utc_parts(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc_parts(951_782_400), (2000, 2, 29, 0, 0, 0), "leap day");
        assert_eq!(utc_parts(1_709_251_199), (2024, 2, 29, 23, 59, 59));
        assert_eq!(utc_parts(1_796_634_930), (2026, 12, 7, 9, 15, 30));
    }

    #[test]
    fn file_names_are_safe_and_stamped() {
        assert_eq!(
            file_name("github.com", Format::Csv, 1_796_634_930),
            "ttlens-github.com-20261207-091530.csv"
        );
        assert_eq!(
            file_name("a/b\\c:d e", Format::Html, 0),
            "ttlens-a_b_c_d_e-19700101-000000.html"
        );
        assert!(file_name(&"x".repeat(500), Format::Text, 0).len() < 100);
    }

    #[test]
    fn extensions_and_labels() {
        let extensions: Vec<_> = Format::ALL.iter().map(|f| f.extension()).collect();
        assert_eq!(extensions, ["txt", "csv", "json", "html"]);
        assert_eq!(Format::Json.label(), "JSON");
    }

    #[test]
    fn save_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("ttlens-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = save(&dir, "trace.csv", "one").unwrap();
        let second = save(&dir, "trace.csv", "two").unwrap();
        assert_eq!(first.file_name().unwrap(), "trace.csv");
        assert_eq!(second.file_name().unwrap(), "trace-1.csv");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "two");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
