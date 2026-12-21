//! Numbers as the window shows them.

use std::path::Path;

use seedfast_core::import::Source;

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// The value and the index of its unit, in decimal units.
#[allow(clippy::cast_precision_loss)] // sizes shown with one decimal
fn scaled(count: u64) -> (f64, usize) {
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    (value, unit)
}

/// A size in decimal units: `512 B`, `1.8 GB`.
#[must_use]
pub fn bytes(count: u64) -> String {
    let (value, unit) = scaled(count);
    if unit == 0 {
        format!("{count} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The room left on a disk, rounded down so it never promises more than
/// there is: `412 GB free`, `18.4 GB free`.
#[must_use]
pub fn free(count: u64) -> String {
    let (value, unit) = scaled(count);
    let unit_name = UNITS[unit];
    if unit == 0 {
        format!("{count} B free")
    } else if value >= 100.0 {
        format!("{:.0} {unit_name} free", value.floor())
    } else {
        format!("{:.1} {unit_name} free", (value * 10.0).floor() / 10.0)
    }
}

/// A folder with the home folder written as `~`: `~/Downloads/Shows`.
#[must_use]
pub fn folder(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(_) if home.as_os_str().is_empty() => path.display().to_string(),
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A transfer rate: `0 B/s`, `12.0 MB/s`.
#[must_use]
pub fn speed(bytes_per_second: u64) -> String {
    format!("{}/s", bytes(bytes_per_second))
}

/// A count with its noun: `1 torrent`, `6 torrents`.
#[must_use]
pub fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What an import would bring: `6 torrents and 10 categories`, or only the
/// torrents when the profile has no categories.
#[must_use]
pub fn import_summary(source: &Source) -> String {
    let torrents = counted(source.torrents, "torrent", "torrents");
    if source.categories == 0 {
        return torrents;
    }
    let categories = counted(source.categories, "category", "categories");
    format!("{torrents} and {categories}")
}

/// A span of seconds, truncated: `4 s`, `3 min`, `1 h 5 min`, `2 d 3 h`.
#[must_use]
pub fn duration(seconds: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    if seconds < MINUTE {
        format!("{seconds} s")
    } else if seconds < HOUR {
        format!("{} min", seconds / MINUTE)
    } else if seconds < DAY {
        let minutes = (seconds % HOUR) / MINUTE;
        if minutes == 0 {
            format!("{} h", seconds / HOUR)
        } else {
            format!("{} h {minutes} min", seconds / HOUR)
        }
    } else {
        let hours = (seconds % DAY) / HOUR;
        if hours == 0 {
            format!("{} d", seconds / DAY)
        } else {
            format!("{} d {hours} h", seconds / DAY)
        }
    }
}

/// Time left, rounded up to the minute so a wait never reads shorter than it is.
#[must_use]
pub fn eta(seconds: u64) -> String {
    const MINUTE: u64 = 60;
    if seconds < MINUTE {
        duration(seconds)
    } else {
        duration(seconds.div_ceil(MINUTE) * MINUTE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_decimal_units_with_one_decimal_above_a_byte() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1_000), "1.0 KB");
        assert_eq!(bytes(12_400_000), "12.4 MB");
        assert_eq!(bytes(4_300_000_000), "4.3 GB");
        assert_eq!(speed(12_000_000), "12.0 MB/s");
    }

    #[test]
    fn free_space_is_rounded_down_to_three_digits() {
        assert_eq!(free(412_960_000_000), "412 GB free");
        assert_eq!(free(18_460_000_000), "18.4 GB free");
        assert_eq!(free(1_990_000_000_000), "1.9 TB free");
        assert_eq!(free(512), "512 B free");
    }

    #[test]
    fn a_folder_under_home_starts_with_a_tilde() {
        let home = Path::new("/home/ada");

        assert_eq!(
            folder(Path::new("/home/ada/Videos/Shows"), home),
            "~/Videos/Shows"
        );
        assert_eq!(folder(home, home), "~");
        assert_eq!(
            folder(Path::new("/home/adam/Videos"), home),
            "/home/adam/Videos"
        );
        assert_eq!(folder(Path::new("/mnt/media"), Path::new("")), "/mnt/media");
    }

    #[test]
    fn durations_are_truncated_and_only_the_eta_rounds_up() {
        assert_eq!(duration(4), "4 s");
        assert_eq!(duration(119), "1 min");
        assert_eq!(duration(3_900), "1 h 5 min");
        assert_eq!(duration(90_000), "1 d 1 h");
        assert_eq!(duration(172_800), "2 d");
        assert_eq!(eta(4), "4 s");
        assert_eq!(eta(61), "2 min");
    }
}
