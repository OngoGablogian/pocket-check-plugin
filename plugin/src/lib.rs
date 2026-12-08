//! Pocket-Check - openFPGA Pocket updater plugin.
//!
//! Scans the Pocket SD card (exposed to plugins as the `pocket/` folder) for missing /
//! empty / orphaned / mismatched ROMs and instance .json files, and writes a report. It
//! never changes anything on the card. The checks themselves live in the shared
//! `pocket-check-core` crate (../core), which the command-line tool uses too; this file
//! is only the menu and where files go.
//!
//! Files the user can read and edit live on the SD card, in the plugin's own folder
//! (`/plugins/OngoGablogian.pocket-check-plugin/` - the folder pupdate puts the plugin in),
//! falling back to the root of the SD card. Nothing is written to the computer.
//!   Pocket-Check-Ignore.txt     ignore list (created on first run)
//!   Pocket-Check-Manifest.json  optional: { "sf2.rom": { "size": 4194304, "crc32": "1A2B3C4D" } }
//!   Pocket-Check-Report.txt     the report (rewritten every run)
//!   Pocket-Check-Jotego-Report.txt  the Jotego update report
//!   Backups/<date_time>/        files replaced by a Jotego update
//!
//! Jotego core updates download jotego.<core>.zip from jtbin (raw.githubusercontent.com,
//! listed in plugin.json's allowed_hosts) for each Jotego core on the card.

use extism_pdk::*;
use pocket_check_core::{MANIFEST_NAME, REPORT_NAME, VERSION, check, fsx, ignore, jotego, manifest, utc_timestamp};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
/// Reports longer than this many lines are summarised in the log (full text is in the file)
const MAX_LOG_LINES: usize = 120;

const M_WHOLE: &str = "Scan the whole card";
const M_ONE: &str = "Scan one platform...";
const M_JOTEGO: &str = "Check / update Jotego cores";
const J_JSON: &str = "Update JSON files only";
const J_ALL: &str = "Update JSON files and cores (keep my extra display modes)";
const J_ALL_JT: &str = "Update JSON files and cores (use jtbin's display modes)";
const J_NONE: &str = "Don't change anything";
const M_EXIT: &str = "Exit";
const O_DEFAULT: &str = "Default (skip .sav and Analogizer files)";
const O_SAV: &str = "Also check .sav files";
const O_ANALOGIZER: &str = "Also check Analogizer/CRT files";
const O_BOTH: &str = "Check .sav and Analogizer files";

#[derive(Clone, Serialize, ToBytes)]
#[encoding(Json)]
enum PluginMessage {
    Choice {
        name: String,
        query: String,
        choices: Vec<String>,
    },
    Text {
        name: String,
        query: String,
    },
    Exit,
}

#[derive(Clone, Deserialize, FromBytes)]
#[encoding(Json)]
enum HostMessage {
    Answer { name: String, value: String },
    Kill,
}

#[host_fn]
unsafe extern "ExtismHost" {
    fn print_msg(message: &str) -> ();
}

fn print(msg: &str) {
    unsafe {
        let _ = print_msg(msg);
    };
}

/// Print a line to the host's log.
pub fn say(msg: &str) {
    print(&format!("{msg}\n"));
}

#[plugin_fn]
pub fn start() -> FnResult<PluginMessage> {
    say(&format!("Pocket-Check v{VERSION}"));
    if !fsx::Fs::new(SD_ROOT).is_dir("Assets") {
        say("Can't see an Assets folder on the Pocket SD card - nothing to check.");
        return Ok(PluginMessage::Exit);
    }
    Ok(PluginMessage::Choice {
        name: "main".to_string(),
        query: format!("Pocket-Check v{VERSION} - what do you want to do?"),
        choices: vec![M_WHOLE.to_string(), M_ONE.to_string(), M_JOTEGO.to_string(), M_EXIT.to_string()],
    })
}

fn options_menu(filter: &str) -> PluginMessage {
    PluginMessage::Choice {
        // the platform filter travels in the question name, so no state is kept between calls
        name: format!("opts:{filter}"),
        query: format!("Pocket-Check v{VERSION} - which files should be checked?"),
        choices: vec![
            O_DEFAULT.to_string(),
            O_SAV.to_string(),
            O_ANALOGIZER.to_string(),
            O_BOTH.to_string(),
        ],
    }
}

#[plugin_fn]
pub fn handle_response(input: HostMessage) -> FnResult<PluginMessage> {
    match input {
        HostMessage::Kill => Ok(PluginMessage::Exit),
        HostMessage::Answer { name, value } => {
            if name == "main" {
                return Ok(match value.as_str() {
                    M_WHOLE => options_menu(""),
                    M_ONE => PluginMessage::Text {
                        name: "platform".to_string(),
                        query: "Platform id (globs ok, comma separated - e.g. jtbubl or jt*, arcade)?".to_string(),
                    },
                    M_JOTEGO => jotego_check(),
                    _ => {
                        say("Exiting...");
                        PluginMessage::Exit
                    }
                });
            }
            if name == "platform" {
                let filter = value.trim();
                if filter.is_empty() {
                    say("No platform given, scanning the whole card.");
                }
                return Ok(options_menu(filter));
            }
            if name == "jotego" {
                let (mode, keep_modes) = match value.as_str() {
                    J_JSON => (Some(jotego::Mode::Json), true),
                    J_ALL => (Some(jotego::Mode::JsonAndCores), true),
                    J_ALL_JT => (Some(jotego::Mode::JsonAndCores), false),
                    _ => (None, true),
                };
                match mode {
                    Some(m) => jotego_apply(m, keep_modes),
                    None => say("Nothing was changed."),
                }
                return Ok(PluginMessage::Exit);
            }
            if let Some(filter) = name.strip_prefix("opts:") {
                let (sav, analogizer) = match value.as_str() {
                    O_SAV => (true, false),
                    O_ANALOGIZER => (false, true),
                    O_BOTH => (true, true),
                    _ => (false, false),
                };
                let platforms: Vec<String> = filter
                    .split(',')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect();
                run_scan(check::Opts {
                    include_sav: sav,
                    include_analogizer: analogizer,
                    platforms,
                    ..check::Opts::default()
                });
            }
            Ok(PluginMessage::Exit)
        }
    }
}

/// The files you read and edit live on the SD card, in the plugin's own folder - the folder
/// pupdate installs the plugin into (named <github owner>.<repo>). If you publish the plugin
/// under a different GitHub owner or repo name, change this to match.
const PLUGIN_DIR: &str = "pocket/plugins/OngoGablogian.pocket-check-plugin";
/// Fallback if the plugin's folder can't be written to.
const SD_ROOT: &str = "pocket";
/// The host app's private folder on the computer. Only READ, to pick up files that older
/// versions (v0.1.0, v0.1.1, v0.2.0) left there; nothing is ever written to it.
const HOST_DIR: &str = "host";

/// Human-readable location for the log.
fn show(path: &str) -> String {
    if let Some(name) = path.strip_prefix(&format!("{PLUGIN_DIR}/")) {
        format!("the plugin's folder on the SD card ({name})")
    } else if let Some(name) = path.strip_prefix("host/") {
        format!("the updater's private plugin folder on the computer ({name})")
    } else if let Some(name) = path.strip_prefix("pocket/") {
        format!("the SD card root ({name})")
    } else {
        path.to_string()
    }
}

fn exists(path: &str) -> bool {
    fs::File::open(path).is_ok()
}

/// Make sure /plugins/<this plugin>/ exists on the card (it normally does). Uses create_dir,
/// which only fails harmlessly if the folder is already there.
fn ensure_plugin_dir() {
    let _ = fs::create_dir("pocket/plugins");
    let _ = fs::create_dir(PLUGIN_DIR);
}

/// Write a file to the plugin's folder on the SD card, or to the SD card root if that fails.
/// `atomic` writes to a .tmp file first and renames it, so a stopped run never leaves half a file.
fn save(name: &str, data: &[u8], atomic: bool) -> Result<String, String> {
    let mut errors: Vec<String> = Vec::new();
    ensure_plugin_dir();
    for dir in [PLUGIN_DIR, SD_ROOT] {
        let path = format!("{dir}/{name}");
        let res = if atomic {
            let tmp = format!("{path}.tmp");
            fs::write(&tmp, data).and_then(|_| fs::rename(&tmp, &path))
        } else {
            fs::write(&path, data)
        };
        match res {
            Ok(()) => return Ok(path),
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    Err(errors.join("; "))
}

fn run_scan(mut opts: check::Opts) {
    // ignore list - created with instructions on the first run
    let plugin_ignore = format!("{PLUGIN_DIR}/{}", ignore::IGNORE_NAME);
    let older_ignore = [SD_ROOT, HOST_DIR]
        .iter()
        .map(|d| format!("{d}/{}", ignore::IGNORE_NAME))
        .find(|p| exists(p));
    let mut created_note: Option<String> = None;
    let ignore_path: Option<String> = if exists(&plugin_ignore) {
        Some(plugin_ignore)
    } else if let Some(old) = older_ignore {
        // left by an older version in the SD card root or the host folder: copy it into the
        // plugin's folder on the SD card
        ensure_plugin_dir();
        match fsx::read_path(&old).and_then(|b| fs::write(&plugin_ignore, &b)) {
            Ok(()) => {
                let n = format!(
                    "Copied your ignore list from {} to the plugin's folder on the SD card; the old copy is no longer used and can be deleted",
                    show(&old)
                );
                say(&n);
                created_note = Some(n);
                Some(plugin_ignore)
            }
            Err(_) => Some(old),
        }
    } else {
        match save(ignore::IGNORE_NAME, ignore::DEFAULT_IGNORE_TEXT.as_bytes(), false) {
            Ok(p) => {
                let n = format!("Created default ignore list in {} - see the instructions inside it", show(&p));
                say(&n);
                created_note = Some(n);
                Some(p)
            }
            Err(e) => {
                say(&format!("Could not create {}: {e}", ignore::IGNORE_NAME));
                None
            }
        }
    };
    let (ignore_entries, ignore_src) = match ignore_path.and_then(|p| fsx::read_path(&p).ok().map(|b| (b, p))) {
        Some((bytes, p)) => (ignore::parse_ignore_list(&String::from_utf8_lossy(&bytes)), Some(p)),
        None => (Vec::new(), None),
    };

    // optional manifest: expected size / CRC32 per ROM filename
    let mut man = manifest::Manifest::new();
    let manifest_path = [PLUGIN_DIR, SD_ROOT, HOST_DIR]
        .iter()
        .map(|d| format!("{d}/{MANIFEST_NAME}"))
        .find(|p| exists(p));
    if let Some(manifest_path) = manifest_path {
        let parsed = fsx::read_path(&manifest_path)
            .map_err(|e| e.to_string())
            .and_then(|b| fsx::parse_json(&b))
            .and_then(|v| manifest::from_value(&v));
        match parsed {
            Ok(m) => {
                // a manifest with crc32 entries turns CRC checking on (it reads every listed ROM)
                opts.crc = manifest::has_crc(&m);
                say(&format!(
                    "Loaded {} ({} entries{})",
                    show(&manifest_path),
                    m.len(),
                    if opts.crc { ", checking CRC32s" } else { "" }
                ));
                man = m;
            }
            Err(e) => say(&format!("Can't read {}: {e}", show(&manifest_path))),
        }
    }

    let inputs = check::Inputs { ignore_entries, ignore_src, created_note, manifest: man };
    let out = match check::run(Path::new(SD_ROOT), &opts, inputs, &|m: &str| say(m)) {
        Ok(o) => o,
        Err(e) => {
            say(&e);
            return;
        }
    };

    let header = format!("Pocket-Check v{VERSION} (plugin) - {}\n\n", utc_timestamp());
    let full = format!("{header}{}\n", out.text);
    let saved = save(REPORT_NAME, full.as_bytes(), true);

    say("");
    if out.text.lines().count() <= MAX_LOG_LINES || saved.is_err() {
        say(&out.text);
    } else {
        say("Scan finished.");
        for (cat, n) in &out.categories {
            say(&format!("  {cat}: {n}"));
        }
        say(&if out.problems == 0 {
            "No problems found.".to_string()
        } else {
            format!("{} problem(s) found.", out.problems)
        });
    }
    match &saved {
        Ok(p) => say(&format!("\nReport written to {}", show(p))),
        Err(e) => say(&format!("\nCould not write the report file ({REPORT_NAME}): {e}")),
    }
}

// ------------------------------------------------------------------ Jotego core updates
fn download(url: &str) -> Result<Vec<u8>, String> {
    let req = HttpRequest::new(url);
    let res = http::request::<Vec<u8>>(&req, None).map_err(|e| format!("download failed: {e}"))?;
    let code = res.status_code();
    if code != 200 {
        return Err(format!("download failed (HTTP {code}): {url}"));
    }
    Ok(res.body())
}

/// Download each Jotego core on the card from jtbin and compare.
fn jotego_plans(keep_modes: bool) -> Vec<jotego::CorePlan> {
    let mut card = fsx::Fs::new(SD_ROOT);
    let cores = jotego::installed_cores(&mut card, &[]);
    if cores.is_empty() {
        say("No Jotego cores (Cores/jotego.*) on the card.");
    }
    let mut plans = Vec::new();
    for core in cores {
        say(&format!("Checking {core} ..."));
        let plan = match download(&jotego::zip_url(jotego::DEFAULT_SOURCE, &core)).and_then(|b| jotego::bundle_from_zip(&b)) {
            Ok(b) => jotego::plan_core(&mut card, &core, &b, keep_modes),
            Err(e) => jotego::CorePlan::failed(&core, e),
        };
        plans.push(plan);
    }
    plans
}

/// Show the report in the log (summarised if long) and save it next to the plugin.
fn jotego_full_report(text: &str) -> String {
    format!("Pocket-Check v{VERSION} (plugin) - {}\n\n{text}\n", utc_timestamp())
}

fn show_jotego_report(text: &str) {
    let full = jotego_full_report(text);
    let saved = save(jotego::REPORT_NAME, full.as_bytes(), true);
    say("");
    if text.lines().count() <= MAX_LOG_LINES || saved.is_err() {
        say(text);
    } else {
        // keep the top and the last line (the summary); the rest is in the file
        for l in text.lines().take(MAX_LOG_LINES - 10) {
            say(l);
        }
        say("  ... (the rest is in the report file)");
        say(text.lines().last().unwrap_or(""));
    }
    match &saved {
        Ok(p) => say(&format!("\nReport written to {}", show(p))),
        Err(e) => say(&format!("\nCould not write the report file ({}): {e}", jotego::REPORT_NAME)),
    }
}

fn jotego_check() -> PluginMessage {
    let plans = jotego_plans(true);
    show_jotego_report(&jotego::report(&plans, jotego::DEFAULT_SOURCE, "Pocket SD card", None));
    let s = jotego::summarize(&plans);
    if s.json_updates == 0 && s.core_updates == 0 {
        return PluginMessage::Exit;
    }
    let mut choices = Vec::new();
    if s.json_updates > 0 {
        choices.push(J_JSON.to_string());
    }
    choices.push(J_ALL.to_string());
    choices.push(J_ALL_JT.to_string());
    choices.push(J_NONE.to_string());
    PluginMessage::Choice {
        name: "jotego".to_string(),
        query: format!(
            "Pocket-Check v{VERSION} - {} JSON file(s) and {} core(s) can be updated. Replaced files are backed up first.",
            s.json_updates, s.core_updates
        ),
        choices,
    }
}

/// Re-checks (so nothing is kept between calls) and writes the updates.
/// `keep_modes` false = use jtbin's video.json as it is (extra display modes on the card are dropped).
fn jotego_apply(mode: jotego::Mode, keep_modes: bool) {
    say(&format!(
        "Updating ({}{}) ...",
        mode.label(),
        if keep_modes { "" } else { ", using jtbin's display modes" }
    ));
    let plans = jotego_plans(keep_modes);
    ensure_plugin_dir();
    let backup = Path::new(PLUGIN_DIR).join("Backups").join(jotego::stamp());
    let applied = jotego::apply(Path::new(SD_ROOT), &plans, mode, &backup);
    let mut text = jotego::report(&plans, jotego::DEFAULT_SOURCE, "Pocket SD card", Some((mode, &applied)));
    // the backup path is the sandbox path; say where that is on the card
    if let Some(d) = &applied.backup_dir {
        text = text.replace(d.as_str(), &show(d));
    }
    if let Some(Err(e)) = jotego::save_report_in_backup(&applied, &jotego_full_report(&text)) {
        say(&format!("Could not save a copy of the report next to the backup folder: {e}"));
    }
    show_jotego_report(&text);
}
