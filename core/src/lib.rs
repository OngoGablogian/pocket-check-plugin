//! Pocket-Check core - everything the command-line tool and the plugin share.
//!
//! Scans an Analogue Pocket SD card (openFPGA layout: Assets, Cores, Platforms, Presets)
//! for missing / empty / orphaned / mismatched ROMs and instance .json files and builds
//! the report text. It never changes anything on the card.
//!
//! Besides the card check (`check`), it has the Jotego core updater (`jotego`) and the
//! jtbin folder comparison (`compare`).
//!
//! The two front-ends only differ in how options come in and where files go:
//!   cli/     `Pocket-Check` command-line tool (same options as the old Pocket-Check.py)
//!   plugin/  openFPGA pocket-plugin (`plugin.wasm`) for pupdate / Pocket Sync
//!
//! A new check or option goes in here (usually `check.rs`), then gets wired up in
//! `cli/src/main.rs` (a flag) and, if it makes sense there, `plugin/src/lib.rs` (a menu).

pub mod check;
pub mod compare;
pub mod crc32;
pub mod fsx;
pub mod ignore;
pub mod jotego;
pub mod jsondiff;
pub mod manifest;
pub mod zip;

/// Version shared by the tool, the plugin and the report header (set in the root Cargo.toml).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPORT_NAME: &str = "Pocket-Check-Report.txt";
pub const MANIFEST_NAME: &str = "Pocket-Check-Manifest.json";

/// "YYYY-MM-DD HH:MM:SS UTC" for the report header (no time zone data needed, so it
/// works the same in the plugin sandbox and on every computer).
pub fn utc_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if secs == 0 {
        return "unknown date".to_string();
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rem / 3600, (rem % 3600) / 60, rem % 60)
}
