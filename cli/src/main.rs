//! Pocket-Check command-line tool.
//!
//!   Pocket-Check E:\                                   check the card (same as Pocket-Check.py)
//!   Pocket-Check E:\ --jotego                          check the card's Jotego cores against jtbin
//!   Pocket-Check E:\ --jotego-update json              ...and update the game JSONs
//!   Pocket-Check E:\ --jotego-update cores             ...and update the JSONs and the cores
//!   Pocket-Check --compare-jtbin OLD_JTBIN NEW_JTBIN   what changed between two jtbin copies
//!
//! Double-clicked (no arguments) it shows a menu and waits for Enter at the end, so the
//! window doesn't vanish. Card check: exit code 1 if any problems are found (notes don't count).

use pocket_check_core::check::{self, Inputs, Opts};
use pocket_check_core::fsx::{self, Fs};
use pocket_check_core::ignore::{self, DEFAULT_IGNORE_TEXT, IGNORE_NAME, LEGACY_IGNORE_NAMES};
use pocket_check_core::{REPORT_NAME, VERSION, compare, jotego, manifest, utc_timestamp};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const HELP: &str = "\
usage: Pocket-Check [options] SD_ROOT
       Pocket-Check SD_ROOT -j [-u json|cores] [Jotego options]
       Pocket-Check -d OLD_JTBIN NEW_JTBIN [-o PATH]

Check an Analogue Pocket SD card (Assets, Cores, Platforms, Presets), update the Jotego
cores on it from jtbin, or compare two jtbin folders.

positional arguments:
  SD_ROOT               SD card root (folder containing Assets, Cores, ...)

options:
  -h, --help            show this help and exit
  -V, --version         show the version and exit
  -o, --out PATH        where to write the .txt report (default: Pocket-Check-Report.txt,
                        Pocket-Check-Jotego-Report.txt or Pocket-Check-jtbin-Compare.txt
                        in the current folder)
  -n, --no-report       don't write a report file, only print

card check options:
  -p, --platform ID     only check these platform ids / /Assets folders (glob ok,
                        repeatable). Default: all
  --rom-ext EXTS        comma list of extensions treated as ROMs for the orphan
                        check (default .rom)
  -m, --manifest PATH   JSON of expected size/crc32 per ROM filename
  --crc                 compute CRC32 for manifest entries that have one (slower)
  -i, --ignore-file PATH
                        text file listing cores / paths / file names to ignore
                        (default: Pocket-Check-Ignore.txt next to this program,
                        created if missing)
  --no-ignore           don't use an ignore list
  --include-analogizer  also check Analogizer/CRT config items (crtcfg.bin,
                        analogizer.bin/.json, /Assets/analogizer); ignored by default
  --include-sav         also check .sav (save) files; ignored by default
  --no-orphans          skip the orphan ROM check
  --no-cores            skip the Cores / Platforms / Presets checks

Jotego core updates (only the jotego.* cores and game JSONs already on the card;
/Platforms is never changed and nothing is deleted):
  -j, --jotego          check what jtbin has updated; changes nothing
  -u, --jotego-update WHAT
                        check and update: 'json' = game JSONs (Assets, Input,
                        Interact) only, 'cores' = game JSONs and /Cores files.
                        Replaced files are backed up first
  -c, --core NAME       only these cores, e.g. jt1942 or jotego.jtcps* (repeatable)
  -s, --jotego-source SRC
                        where the latest files come from: a URL (default
                        https://raw.githubusercontent.com/jotego/jtbin/master/pocket/zips,
                        downloaded with curl) or a local folder (jtbin checkout,
                        its pocket/zips or pocket/raw folder, or a folder of
                        jotego.*.zip files)
  -b, --backup-dir PATH folder for backups of replaced files; each run gets its own
                        <date_time> folder inside it (default: Pocket-Check-Backups
                        next to this program)
  -r, --replace-display-modes
                        use jtbin's video.json as it is when updating cores. By
                        default, display modes (screen filters) on the card that
                        jtbin's video.json doesn't have are kept

jtbin compare:
  -d, --compare-jtbin OLD NEW
                        compare two jtbin folders (jtbin itself, pocket or pocket/raw)
                        and report added / removed / moved / updated games and cores
";

#[derive(Default, Clone)]
struct Args {
    sd_root: Option<String>,
    platforms: Vec<String>,
    rom_ext: Option<String>,
    manifest: Option<String>,
    crc: bool,
    ignore_file: Option<String>,
    no_ignore: bool,
    include_analogizer: bool,
    include_sav: bool,
    no_orphans: bool,
    no_cores: bool,
    out: Option<String>,
    no_report: bool,
    jotego: bool,
    jotego_update: Option<jotego::Mode>,
    cores: Vec<String>,
    jotego_source: Option<String>,
    backup_dir: Option<String>,
    replace_display_modes: bool,
    compare: Option<(String, String)>,
}

enum Parsed {
    Run(Args),
    Exit(ExitCode),
}

fn usage_error(msg: &str) -> Parsed {
    eprintln!("usage: Pocket-Check [options] SD_ROOT  (Pocket-Check --help for all options)");
    eprintln!("Pocket-Check: error: {msg}");
    Parsed::Exit(ExitCode::from(2))
}

/// Short options -> their long names.
fn long_name(name: &str) -> &str {
    match name {
        "-o" => "--out",
        "-n" => "--no-report",
        "-p" => "--platform",
        "-i" => "--ignore-file",
        "-m" => "--manifest",
        "-j" => "--jotego",
        "-u" => "--jotego-update",
        "-c" => "--core",
        "-s" => "--jotego-source",
        "-b" => "--backup-dir",
        "-r" => "--replace-display-modes",
        "-d" => "--compare-jtbin",
        other => other,
    }
}

fn parse_args(raw: &[String]) -> Parsed {
    let mut a = Args::default();
    let mut i = 0;
    while i < raw.len() {
        let arg = raw[i].as_str();
        // --opt=value
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
            _ => (arg, None),
        };
        let name = long_name(name);
        let n_values = match name {
            "--platform" | "--rom-ext" | "--manifest" | "--ignore-file" | "--out" | "--jotego-update"
            | "--core" | "--jotego-source" | "--backup-dir" => 1,
            "--compare-jtbin" => 2,
            _ => 0,
        };
        let mut values: Vec<String> = Vec::new();
        if n_values > 0 {
            if let Some(v) = inline {
                values.push(v);
            }
            while values.len() < n_values {
                i += 1;
                match raw.get(i) {
                    Some(v) => values.push(v.clone()),
                    None => {
                        let what = if n_values == 1 { "one argument".to_string() } else { format!("{n_values} arguments") };
                        return usage_error(&format!("argument {name}: expected {what}"));
                    }
                }
            }
        } else if inline.is_some() {
            return usage_error(&format!("argument {name}: ignored explicit argument"));
        }
        let mut v = values.into_iter();
        match name {
            "-h" | "--help" => {
                print!("{HELP}");
                return Parsed::Exit(ExitCode::SUCCESS);
            }
            "-V" | "--version" => {
                println!("Pocket-Check v{VERSION}");
                return Parsed::Exit(ExitCode::SUCCESS);
            }
            "--platform" => a.platforms.extend(v),
            "--rom-ext" => a.rom_ext = v.next(),
            "--manifest" => a.manifest = v.next(),
            "--ignore-file" => a.ignore_file = v.next(),
            "--out" => a.out = v.next(),
            "--core" => a.cores.extend(v),
            "--jotego-source" => a.jotego_source = v.next(),
            "--backup-dir" => a.backup_dir = v.next(),
            "--jotego-update" => {
                a.jotego_update = match v.next().unwrap_or_default().to_lowercase().as_str() {
                    "json" => Some(jotego::Mode::Json),
                    "cores" | "all" => Some(jotego::Mode::JsonAndCores),
                    other => return usage_error(&format!("argument --jotego-update: '{other}' (choose json or cores)")),
                }
            }
            "--compare-jtbin" => {
                let old = v.next().unwrap_or_default();
                a.compare = Some((old, v.next().unwrap_or_default()));
            }
            "--jotego" => a.jotego = true,
            "--replace-display-modes" => a.replace_display_modes = true,
            "--crc" => a.crc = true,
            "--no-ignore" => a.no_ignore = true,
            "--include-analogizer" => a.include_analogizer = true,
            "--include-sav" => a.include_sav = true,
            "--no-orphans" => a.no_orphans = true,
            "--no-cores" => a.no_cores = true,
            "--no-report" => a.no_report = true,
            _ if name.starts_with('-') && name.len() > 1 => {
                return usage_error(&format!("unrecognized arguments: {arg}"));
            }
            _ => {
                if a.sd_root.is_some() {
                    return usage_error(&format!("unrecognized arguments: {arg}"));
                }
                a.sd_root = Some(arg.to_string());
            }
        }
        i += 1;
    }
    if a.sd_root.is_none() && a.compare.is_none() {
        return usage_error("the following arguments are required: SD_ROOT");
    }
    if a.compare.is_some() && (a.jotego || a.jotego_update.is_some()) {
        return usage_error("--compare-jtbin can't be combined with --jotego / --jotego-update");
    }
    Parsed::Run(a)
}

/// `"E:\"` typed in cmd.exe arrives as `E:"` - drop stray quotes.
/// Tidy a path the user typed or dragged in: trim spaces and surrounding quotes. On macOS and
/// Linux, dragging a folder into Terminal escapes spaces and symbols with backslashes
/// ("JOTEGO\ Cores\ \[9ad4f4e\]"); if the path doesn't exist as given, those are removed.
fn clean_path(p: &str) -> String {
    let p = p.trim().trim_matches('"').trim_matches('\'').to_string();
    if cfg!(windows) || !p.contains('\\') || Path::new(&p).exists() {
        return p;
    }
    unescape_shell(&p)
}

/// "a\ b\[c\]" -> "a b[c]" (a backslash keeps the next character as it is).
fn unescape_shell(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    let mut chars = p.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Folder the program itself is in (where the ignore list and backups live).
fn program_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn read_ignore(path: &Path) -> std::io::Result<Vec<String>> {
    let bytes = fsx::read_path(path)?;
    let text = String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(ignore::parse_ignore_list(&text))
}

/// Print the text and write the report file (with the version / date / command header).
fn finish_report(text: &str, a: &Args, default_name: &str) {
    finish_report_opt(text, a, default_name, true);
}

/// The report text with the version / time / command header.
fn full_report(text: &str) -> String {
    let command: Vec<String> = std::env::args().collect();
    format!("Pocket-Check v{VERSION} - {}\nCommand: {}\n{}\n", utc_timestamp(), command.join(" "), text)
}

fn finish_report_opt(text: &str, a: &Args, default_name: &str, print_text: bool) {
    if print_text {
        println!("{text}");
    }
    if a.no_report {
        return;
    }
    let out_path = PathBuf::from(a.out.as_deref().unwrap_or(default_name));
    let full = full_report(text);
    match std::fs::write(&out_path, full) {
        Ok(()) => println!("\nReport written to {}", absolute(&out_path).display()),
        Err(e) => eprintln!("\nCould not write report file: {e}"),
    }
}

fn card_root(a: &Args) -> Result<(PathBuf, String), ExitCode> {
    let root = absolute(Path::new(&clean_path(a.sd_root.as_deref().unwrap_or(""))));
    let label = root.display().to_string();
    if !Fs::new(&root).is_dir("Assets") {
        eprintln!("No 'Assets' folder in {label} - is this the Pocket SD root?");
        return Err(ExitCode::from(1));
    }
    Ok((root, label))
}

// ------------------------------------------------------------------ card check
fn run_check(a: &Args) -> ExitCode {
    let (root, root_label) = match card_root(a) {
        Ok(r) => r,
        Err(c) => return c,
    };
    let opts = Opts {
        root_label,
        include_sav: a.include_sav,
        include_analogizer: a.include_analogizer,
        platforms: a.platforms.clone(),
        rom_exts: a.rom_ext.as_deref().unwrap_or(".rom").split(',').map(|e| e.trim().to_lowercase()).collect(),
        no_orphans: a.no_orphans,
        no_cores: a.no_cores,
        crc: a.crc,
    };

    // manifest
    let mut man = manifest::Manifest::new();
    if let Some(mp) = &a.manifest {
        let parsed = fsx::read_path(mp)
            .map_err(|e| e.to_string())
            .and_then(|b| fsx::parse_json(&b))
            .and_then(|v| manifest::from_value(&v));
        match parsed {
            Ok(m) => man = m,
            Err(e) => {
                eprintln!("Can't read manifest: {e}");
                return ExitCode::from(1);
            }
        }
    }

    // ignore list - next to the program, created with instructions on the first run
    let mut entries = Vec::new();
    let mut ignore_src: Option<String> = None;
    let mut created_note: Option<String> = None;
    if !a.no_ignore {
        let dir = program_dir();
        let cand = match &a.ignore_file {
            Some(f) => PathBuf::from(f),
            None => dir.join(IGNORE_NAME),
        };
        if !cand.is_file() && a.ignore_file.is_none() {
            let legacy = LEGACY_IGNORE_NAMES.iter().map(|n| dir.join(n)).find(|p| p.is_file());
            let mut text = DEFAULT_IGNORE_TEXT.to_string();
            let note = match &legacy {
                Some(l) => {
                    let lname = l.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if let Ok(old) = read_ignore(l) {
                        if !old.is_empty() {
                            text += &format!("\n# Entries carried over from {lname}:\n{}\n", old.join("\n"));
                        }
                    }
                    format!("Created {} with the entries from your existing {lname} (old file left in place)", cand.display())
                }
                None => format!("Created default ignore list {} - see the instructions inside it", cand.display()),
            };
            match std::fs::write(&cand, text) {
                Ok(()) => {
                    println!("{note}\n");
                    created_note = Some(note);
                }
                Err(e) => eprintln!("Could not create {}: {e}", cand.display()),
            }
        }
        if cand.is_file() {
            match read_ignore(&cand) {
                Ok(e) => {
                    entries = e;
                    ignore_src = Some(absolute(&cand).display().to_string());
                }
                Err(e) => {
                    eprintln!("Can't read ignore list {}: {e}", cand.display());
                    return ExitCode::from(1);
                }
            }
        } else if let Some(f) = &a.ignore_file {
            eprintln!("Ignore list not found: {f}");
            return ExitCode::from(1);
        }
    }

    let inputs = Inputs { ignore_entries: entries, ignore_src, created_note, manifest: man };
    let out = match check::run(&root, &opts, inputs, &|_| {}) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    finish_report(&out.text, a, REPORT_NAME);
    if out.problems > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

// ------------------------------------------------------------------ Jotego updates
fn is_url(s: &str) -> bool {
    let l = s.to_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("file://")
}

/// Download with curl (built into Windows 10/11, macOS and Linux), so no TLS code is needed here.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--retry", "2", "--connect-timeout", "20", url])
        .output()
        .map_err(|e| format!("couldn't run curl ({e}) - curl is needed to download from jtbin"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if msg.is_empty() { format!("download failed: {url}") } else { msg });
    }
    Ok(out.stdout)
}

fn fetch_bundle(source: &str, core: &str) -> Result<jotego::Bundle, String> {
    if is_url(source) {
        let bytes = download(&jotego::zip_url(source, core))?;
        jotego::bundle_from_zip(&bytes)
    } else {
        jotego::bundle_from_dir(Path::new(source), core)
    }
}

fn plan_all(root: &Path, a: &Args, source: &str) -> Vec<jotego::CorePlan> {
    let mut card = Fs::new(root);
    let cores = jotego::installed_cores(&mut card, &a.cores);
    let mut plans = Vec::new();
    for core in cores {
        println!("Checking {core} ...");
        let plan = match fetch_bundle(source, &core) {
            Ok(b) => jotego::plan_core(&mut card, &core, &b, !a.replace_display_modes),
            Err(e) => jotego::CorePlan::failed(&core, e),
        };
        plans.push(plan);
    }
    println!();
    plans
}

fn backup_dir(a: &Args) -> PathBuf {
    match &a.backup_dir {
        // each run gets its own <date_time> folder so a later run never overwrites an earlier backup
        Some(d) => PathBuf::from(d).join(jotego::stamp()),
        None => program_dir().join("Pocket-Check-Backups").join(jotego::stamp()),
    }
}

/// `ask` is used when double-clicked: after the check, offers to apply the updates.
fn run_jotego(a: &Args, ask: bool) -> ExitCode {
    let (root, label) = match card_root(a) {
        Ok(r) => r,
        Err(c) => return c,
    };
    let source = a.jotego_source.clone().unwrap_or_else(|| jotego::DEFAULT_SOURCE.to_string());
    let source = if is_url(&source) { source } else { absolute(Path::new(&clean_path(&source))).display().to_string() };
    let plans = plan_all(&root, a, &source);
    let s = jotego::summarize(&plans);

    let mut mode = a.jotego_update;
    let mut shown = false;
    if mode.is_none() && ask && (s.json_updates > 0 || s.core_updates > 0) {
        println!("{}\n", jotego::report(&plans, &source, &label, None));
        shown = true;
        println!("Update now?");
        println!("  1) JSON files only");
        println!("  2) JSON files and cores (keeps your extra display modes)");
        println!("  3) JSON files and cores, using jtbin's display modes");
        println!("  Enter) Don't change anything");
        let choice = prompt("Choose: ");
        mode = match choice.as_str() {
            "1" => Some(jotego::Mode::Json),
            "2" | "3" => Some(jotego::Mode::JsonAndCores),
            _ => None,
        };
        if choice == "3" && !a.replace_display_modes {
            // check again without keeping display modes, so video.json files that only differ
            // in display modes are included too
            let mut a2 = a.clone();
            a2.replace_display_modes = true;
            println!();
            return run_jotego_apply(&a2, &root, &label, &source, plan_all(&root, &a2, &source), mode.unwrap());
        }
        println!();
    }

    match mode {
        Some(m) if s.json_updates > 0 || (m == jotego::Mode::JsonAndCores && s.core_updates > 0) => {
            run_jotego_apply(a, &root, &label, &source, plans, m)
        }
        _ => {
            let t = jotego::report(&plans, &source, &label, None);
            finish_report_opt(&t, a, jotego::REPORT_NAME, !shown);
            if shown {
                println!("Nothing was changed.");
            }
            if s.errors > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }
        }
    }
}

/// Write the planned updates (with backups) and report.
fn run_jotego_apply(a: &Args, root: &Path, label: &str, source: &str, plans: Vec<jotego::CorePlan>, m: jotego::Mode) -> ExitCode {
    let s = jotego::summarize(&plans);
    let applied = jotego::apply(root, &plans, m, &backup_dir(a));
    let t = jotego::report(&plans, source, label, Some((m, &applied)));
    // a copy goes next to the backup folder too (even with --no-report: it belongs to the backup)
    if let Some(Err(e)) = jotego::save_report_in_backup(&applied, &full_report(&t)) {
        eprintln!("Could not save a copy of the report next to the backup folder: {e}");
    }
    finish_report(&t, a, jotego::REPORT_NAME);
    if !applied.failed.is_empty() || s.errors > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

// ------------------------------------------------------------------ jtbin compare
fn run_compare(a: &Args) -> ExitCode {
    let (old, new) = a.compare.clone().unwrap_or_default();
    let (old, new) = (absolute(Path::new(&clean_path(&old))), absolute(Path::new(&clean_path(&new))));
    match compare::compare(&old, &new) {
        Ok((text, _)) => {
            finish_report(&text, a, compare::REPORT_NAME);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

// ------------------------------------------------------------------ main
fn prompt(q: &str) -> String {
    print!("{q}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().to_string()
}

fn interactive() -> ExitCode {
    println!("Pocket-Check v{VERSION}");
    println!("  1) Check an SD card");
    println!("  2) Check / update the Jotego cores on an SD card");
    println!("  3) Compare two jtbin folders");
    let choice = prompt("Choose 1-3: ");
    let mut a = Args::default();
    let code = match choice.as_str() {
        "1" | "2" => {
            let path = clean_path(&prompt("SD card path (e.g. E:\\ or /Volumes/POCKET): "));
            if path.is_empty() {
                eprintln!("No path given.");
                ExitCode::from(2)
            } else {
                println!();
                a.sd_root = Some(path);
                if choice == "1" { run_check(&a) } else { run_jotego(&a, true) }
            }
        }
        "3" => {
            let old = clean_path(&prompt("Older jtbin folder: "));
            let new = clean_path(&prompt("Newer jtbin folder: "));
            println!();
            a.compare = Some((old, new));
            run_compare(&a)
        }
        _ => {
            eprintln!("Nothing chosen.");
            ExitCode::from(2)
        }
    };
    prompt("\nPress Enter to close...");
    code
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() && std::io::stdin().is_terminal() {
        return interactive();
    }
    match parse_args(&raw) {
        Parsed::Exit(c) => c,
        Parsed::Run(a) if a.compare.is_some() => run_compare(&a),
        Parsed::Run(a) if a.jotego || a.jotego_update.is_some() => run_jotego(&a, false),
        Parsed::Run(a) => run_check(&a),
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn unescapes_dragged_paths() {
        assert_eq!(
            unescape_shell(r"/Users/me/JOTEGO\ Analogue\ Pocket\ Cores\ \[9ad4f4e\]\ \(26-12-18\)/raw"),
            "/Users/me/JOTEGO Analogue Pocket Cores [9ad4f4e] (26-12-18)/raw"
        );
        assert_eq!(unescape_shell(r"a\\b"), r"a\b");
    }

    #[cfg(not(windows))]
    #[test]
    fn clean_path_keeps_real_paths() {
        let dir = std::env::temp_dir().join("pc test [x] (y)");
        std::fs::create_dir_all(&dir).unwrap();
        let shown = dir.display().to_string();
        assert_eq!(clean_path(&format!("'{shown}' ")), shown);
        let escaped = shown.replace(' ', "\\ ").replace('[', "\\[").replace(']', "\\]").replace('(', "\\(").replace(')', "\\)");
        assert_eq!(clean_path(&format!("{escaped} ")), shown);
        let _ = std::fs::remove_dir(&dir);
    }
}
