# Pocket-Check

Scans your Analogue Pocket SD card for missing, empty, orphaned or mismatched ROMs and instance `.json` files,
and writes a report. It comes in two builds made from one codebase, always released together with the same
version:

- **Pocket-Check** command-line tool for Windows, macOS and Linux (replaces the old `Pocket-Check.py`;
  no Python needed)
- **Pocket-Check plugin** (`plugin.wasm`) for [openFPGA Pocket updater](https://github.com/openfpga-library/pocket-plugin)
  apps such as pupdate and Pocket Sync

It can also:

- **Update the Jotego cores you already have** from [jtbin](https://github.com/jotego/jtbin), including only the game
  JSONs that are on your card (see [Jotego core updates](#jotego-core-updates))
- **Compare two jtbin folders** and report which cores and games were added, removed, moved or updated
  (see [Comparing two jtbin folders](#comparing-two-jtbin-folders); command-line tool only)

The card check never changes your games, cores or settings. The only files it writes are its own report and
ignore list. Only the Jotego updater changes files, only when you choose to, and it backs up every file it
replaces first.

## What is checked

**Cores** (`/Cores/<Author.Core>/`)
- Folder name is `AuthorName.CoreName` and matches the author and shortname in `core.json`
- `core.json`, `data.json`, `video.json`, `input.json`, `interact.json`, `audio.json` and `variants.json`
  are present and valid JSON
- Bitstream files named in `core.json` exist (with exact letter case)
- Fixed-filename data slots in `data.json` (BIOS files etc.) exist in `/Assets/<platform>/common` or
  `/Assets/<platform>/<Author.Core>`, are not empty, and have no more than 32 slots / 31 character names

**Assets** (`/Assets/<platform>/...`)
- Every instance `.json` is valid: correct magic, no more than 32 slots, unique and valid slot ids,
  forward slashes in `data_path`
- Missing ROMs: files an instance `.json` lists that can't be found
- Case mismatches: reported one line per folder, showing the path the JSON asks for versus the path on the card
- Empty (0-byte) ROMs
- Orphan ROMs: `.rom` files that no instance `.json` uses
- Size and CRC32 mismatches, when a manifest is provided

**Platforms** (`/Platforms/<platform_id>.json`, `/Platforms/_images/<id>.bin`)
- Every platform used by an installed core has a valid JSON (name, category and manufacturer of 31
  characters or fewer, integer year) and an image
- Platform ids follow the naming rules (`a-z`, `0-9`, `_`, 15 characters or fewer)
- Platform JSONs that no installed core uses

**Presets** (`/Presets/<Author.Core>/{Interact,Input}/<platform>/<Author.Core>/<game>.json`)
- Every preset parses and has the right top-level key and magic
- Orphan presets with no matching instance `.json`
- Instance `.json` files that are missing a preset (for cores that use presets)

## Skipped by default

- `.sav` files (created by the Pocket at runtime)
- Analogizer / CRT config items: `crtcfg.bin`, `analogizer.bin`, `analogizer.json`, `/Assets/analogizer`
  and the `analogizer` platform
- Beta items: `jtpatreon.bin`, `jtpatreon.json`, `coinopkey.bin`, `coinopkey.json` and the `jtpatreon` and
  `coinopkey` platforms
- macOS AppleDouble files and folders (names starting with `._`)

`.sav` and Analogizer items can be included with `--include-sav` / `--include-analogizer` (tool) or from the menu
(plugin). The beta items are always skipped.

## Using the command-line tool

Download the zip for your system from the latest release (`Pocket-Check-vX.Y.Z-windows-x64.zip`,
`-macos-universal.zip` or `-linux-x64.zip`), unzip it anywhere, and run it with the SD card's path:

```text
Pocket-Check E:\
Pocket-Check /Volumes/POCKET -p "jt*" -p arcade
Pocket-Check E:\ --manifest expected.json --crc --out report.txt
```

On Windows you can also just double-click `Pocket-Check.exe`: it shows a menu (check a card, check / update the
Jotego cores, compare two jtbin folders), asks for the paths it needs and keeps the window open at the end. On macOS, the first time you open it you may need to right-click it and choose **Open**,
because it isn't signed; Windows may show a SmartScreen "unknown publisher" warning for the same reason.

| Option | What it does |
| --- | --- |
| `-p`, `--platform ID` | Only check these platform ids / `/Assets` folders (globs ok, repeatable). Default: all |
| `--rom-ext EXTS` | Comma list of extensions treated as ROMs for the orphan check (default `.rom`) |
| `--manifest PATH` | JSON of expected size / crc32 per ROM file name (see below) |
| `--crc` | Compute CRC32s for manifest entries that have one (slower) |
| `--ignore-file PATH` | Use another ignore list (default: `Pocket-Check-Ignore.txt` next to the program, created if missing) |
| `--no-ignore` | Don't use an ignore list |
| `--include-analogizer` | Also check Analogizer/CRT config items |
| `--include-sav` | Also check `.sav` files |
| `--no-orphans` | Skip the orphan ROM check |
| `--no-cores` | Skip the Cores / Platforms / Presets checks |
| `--out PATH` | Where to write the report (default `Pocket-Check-Report.txt` in the current folder) |
| `--no-report` | Only print, don't write a report file |
| `-V`, `--version` | Show the version |

The exit code is 1 if any problems are found (notes don't count), so it can be used in scripts.

Coming from `Pocket-Check.py`: put the program in the same folder as the script was and it keeps using your
`Pocket-Check-Ignore.txt`. The options and the report are the same.

## Using the plugin

1. Add the plugin to your updater app with this repo's link, then run it.
2. Choose **Scan the whole card**, **Scan one platform...** or **Check / update Jotego cores** (see
   [Jotego core updates](#jotego-core-updates)). For a scan, choose **Scan the whole card** or **Scan one platform...** (enter a platform id or a glob such as
   `jtbubl` or `jt*`; several can be separated with commas).
3. Choose what to check: **Default**, **Also check .sav files**, **Also check Analogizer/CRT files**
   or **Check .sav and Analogizer files**.
4. Read the summary in the log, or open `Pocket-Check-Report.txt` from the plugin's folder on the SD card for the
   full report.

The plugin's version is shown in the title of each menu, so you can tell which build is running.

The plugin keeps its files on the SD card, in its own folder, where pupdate installs it:
`\plugins\OngoGablogian.pocket-check-plugin\` (next to `plugin.wasm` and `plugin.json`). If that folder can't be
written to, it uses the root of the SD card instead. Nothing is written to the computer.

| File | Purpose |
| --- | --- |
| `Pocket-Check-Ignore.txt` | Your ignore list. Created with instructions the first time the plugin runs. |
| `Pocket-Check-Report.txt` | The full report. Rewritten on every run. |
| `Pocket-Check-Manifest.json` | Optional manifest (see below). If it has `crc32` entries, CRC32s are checked too. |
| `Pocket-Check-Jotego-Report.txt` | The Jotego update report. Rewritten on every check. |
| `Backups\<date_time>\` | Files replaced by a Jotego update, in the same folder layout as on the card. |

The folder name comes from the GitHub owner and repository name (`<owner>.<repo>`). If you rename the repo or
publish it under a different owner, change `PLUGIN_DIR` in `plugin/src/lib.rs` to match.

## Jotego core updates

Updates the Jotego cores that are already on your card from jtbin (`pocket/zips/jotego.<core>.zip`), without
adding everything else. Only `Cores/jotego.*` cores are looked at, and only one small zip per core is downloaded.

- **Game JSONs**: the Assets instance JSONs and the Input / Interact presets on your card are compared with jtbin's:
  `Assets/<platform>/jotego.<core>/...`, `Presets/jotego.<core>/Input/...` and `Presets/jotego.<core>/Interact/...`.
  Only the JSONs you have are checked. Games in jtbin that aren't on your card are ignored.
- **Moved games**: JSONs are matched by file name inside the core's folder, so a game you moved out of
  `_alternatives` (or into any other subfolder) is still found, and its update is written **where it is on your
  card**. It is never put back into `_alternatives`.
- **Renamed games**: a game JSON you renamed (e.g. to match the MAME name) has no name match, so it's matched to the
  one jtbin game that loads the same ROM file(s) in its `data_slots` (save files and beta / key files like `beta.bin`
  don't count). Its Input and Interact presets follow it, because the Pocket links presets to their game by the same
  file name. Updates keep your file name, and the report lists every rename match (in its own section, and labelled
  in **JSON updates** and **Written**). If it isn't clear-cut (two jtbin games load the same ROM, or two files on your
  card match the same jtbin game), nothing is guessed: the file is left alone and the report says why.
- **What counts as updated**: the JSON content differs. Formatting / whitespace-only changes don't count. The report
  shows what changed, e.g. `instance.data_slots[0].filename: '1942b.rom' -> '1942.rom'`.
- **Cores**: the files in `Cores/jotego.<core>/` are compared with jtbin's; the report shows the version change from
  `core.json`. `.json` files there only count as changed when their content differs (not their formatting).
- **Leftover core files**: files in your `Cores/jotego.<core>/` folder that jtbin's core no longer has (for example
  `updaters.json` left over from a beta build) are listed in the report notes so you can delete them by hand. The
  updater never deletes them itself.
- **Display modes kept**: display modes (the Pocket's screen filters) in your `video.json` that jtbin's doesn't have,
  added by hand or by Pupdate, are kept when the core is updated, and extra display modes alone don't count as an
  update.
- **Two ways to update**: *JSON files only*, or *JSON files and cores*. Checking alone never changes anything.
- **Safe**: every file that gets replaced is backed up first, keeping its path. `/Platforms` (names and images) is
  never touched, nothing is ever deleted, and JSONs on your card that jtbin doesn't have are only listed in the report.

Command-line tool:

```text
Pocket-Check E:\ --jotego                         check only
Pocket-Check E:\ --jotego-update json             update the game JSONs
Pocket-Check E:\ --jotego-update cores            update the game JSONs and the cores
Pocket-Check E:\ --jotego --core jt1942 --core "jtcps*"   only some cores
Pocket-Check E:\ --jotego --jotego-source D:\jtbin   use a local jtbin copy instead of downloading
```

| Option | What it does |
| --- | --- |
| `--jotego` | Check what jtbin has updated; changes nothing |
| `--jotego-update json\|cores` | Check and update: `json` = game JSONs only, `cores` = game JSONs and core files |
| `--core NAME` | Only these cores (`jt1942`, `jotego.jt1942`, globs ok; repeatable) |
| `--jotego-source SRC` | A URL (default: jtbin's `pocket/zips` on GitHub, downloaded with `curl`, which comes with Windows 10/11, macOS and Linux) or a local folder: a jtbin checkout, its `pocket/zips` or `pocket/raw` folder, or a folder of `jotego.*.zip` files |
| `--backup-dir PATH` | Where replaced files are backed up (default `Pocket-Check-Backups\<date_time>` next to the program) |

The report is written to `Pocket-Check-Jotego-Report.txt` (or `--out`).

Plugin: choose **Check / update Jotego cores**. It downloads and checks, shows the report, and if there are updates
asks **Update JSON files only**, **Update JSON files and cores** or **Don't change anything**. Backups go in the
plugin's folder on the SD card, under `Backups\`.

### Undoing an update

Each update makes its own backup folder, named after the date and time (UTC). The report says which one. It holds
**only the files that update replaced**, in the same folder layout as on the card, for example
`Backups\2026-12-07_221151\Assets\jtcps1\jotego.jtcps1\Final Fight (World, set 1).json`.

To undo, copy the contents of that folder (`Assets`, `Presets` and/or `Cores`) onto the SD card root and let the
folders **merge**, choosing to replace the files that already exist. Don't replace whole folders: the backup only
has the files that were changed, so replacing a folder would delete every other game, preset and ROM in it.

- **Windows (File Explorer)**: copy the backup's folders onto the card root and choose **Replace the files in the
  destination** when asked. Don't choose **Skip**.
- **macOS**: Finder's **Merge** (hold Option while dragging) keeps whichever copy of a file is *newer*. The update
  always writes its files just after the backup, so Finder keeps the updated files and nothing is restored. Use
  `ditto` in Terminal instead, which merges the folders and always replaces the files with the backup's copies:

  ```sh
  ditto "/Volumes/POCKET/plugins/OngoGablogian.pocket-check-plugin/Backups/2026-12-07_221151" /Volumes/POCKET
  ```

  Change `POCKET` to your SD card's name and the date to the backup you want. For a backup made by the command-line
  tool, use its `Pocket-Check-Backups/<date_time>` folder instead.
- **Linux**: `cp -a "<backup folder>/." /path/to/card/` does the same.

To check it worked, open one of the restored files, or run the check again: the same updates should be listed again.

## Comparing two jtbin folders

Command-line tool only (the plugin can only see the SD card). Point it at an older and a newer copy of jtbin (the
jtbin folder itself, its `pocket` folder or `pocket/raw`):

```text
Pocket-Check --compare-jtbin D:\jtbin-old D:\jtbin-new
```

It compares the Pocket Assets instance JSONs and writes `Pocket-Check-jtbin-Compare.txt` (or `--out`) with:

- **Cores added / removed** (with how many games they have)
- **Games added / removed**, including the games of added / removed cores
- **Games moved**, e.g. from `_alternatives/` to the main folder
- **Games renamed**: a game whose JSON file name changed, matched by the ROM file(s) it loads
- **Games updated**, with what changed in each JSON
- **Core versions changed**, from each core's `core.json`

## Manifest

Optional. Expected sizes and/or CRC32s, keyed by ROM file name (matched case-insensitively):

```json
{ "sf2.rom": { "size": 4194304, "crc32": "1A2B3C4D" } }
```

## Ignore list

One entry per line. Lines starting with `#` (and anything after ` #`) are comments. Matching is
case-insensitive and `*`, `?` and `[abc]` / `[a-z]` / `[!abc]` wildcards are allowed.

```text
# a core folder name - the core is skipped everywhere (for console cores that don't use instance .json files)
Mazamars312.PC Engine CD

# a path from the SD root, as shown in the report - a folder covers everything inside it
Assets/ng/common/uni-bios_4_0.rom
Assets/*/common/*.rom

# a bare file name - hides problems about that file anywhere on the card
uni-bios_4_0.rom
```

Everything that was ignored is listed in the report under **Ignored cores**, **Ignored folders** and
**Ignored files**, and entries that matched nothing are listed as a note.

## Report

The report has a header with the date and what was skipped, then one `== Category (N) ==` section per kind of
problem, followed by notes, the ignored items and a final line such as `12 problem(s) found.` or
`No problems found.`

## For developers

### How the repo is laid out

| Folder | What's in it |
| --- | --- |
| `core/` | Shared by both builds: **the card check and its report** (`check.rs`), the ignore list (`ignore.rs`), the **Jotego updater** (`jotego.rs`), the **jtbin compare** (`compare.rs`), JSON change details (`jsondiff.rs`), a zip reader (`zip.rs`), file helpers and wildcards (`fsx.rs`), manifest and CRC32. |
| `cli/` | The command-line tool: option parsing, the double-click menu, downloads (via `curl`), ignore list and backups next to the program, report files. |
| `plugin/` | The plugin: menus, downloads (the host's HTTP; `plugin.json` allows `raw.githubusercontent.com`), and where its files go on the SD card. |
| `demo_host/` | The pocket-plugin template's test app, for trying the plugin on your computer. |

The version number lives in one place: `version` under `[workspace.package]` in the root `Cargo.toml`.
The tool, the plugin and the report header all use it.

### Adding a feature or fixing a check

1. Make the change in `core/src/check.rs`. If it needs a new setting, add it to `Opts` there (with its default in
   `impl Default for Opts`).
2. If it's a new setting, give the tool a flag in `cli/src/main.rs` (`parse_args`, `HELP` and where `Opts` is
   filled in). If it makes sense in the plugin, add it to the menu in `plugin/src/lib.rs`; otherwise the plugin
   just uses the default.
3. Bump the version in the root `Cargo.toml` and add an entry to `CHANGELOG.txt`.
4. Build both with `build.ps1` / `build.sh`, or push and let GitHub build them; push a version tag to release
   (below).

### Building

Install Rust from <https://rustup.rs>, then from the repo folder:

```sh
./build.sh        # macOS / Linux
.\build.ps1       # Windows PowerShell
```

This runs the tests and builds both: `dist/Pocket-Check(.exe)` and `dist/plugin/plugin.wasm` + `plugin.json`.
(Run `cargo clean` afterwards if you want the disk space back.)

To try the plugin in the demo host app against a copy of a Pocket SD card (or a folder with the same layout):

```sh
cargo run -p demo_host -- --folder-plugin ./target/wasm32-wasip1/release --pocket-path /path/to/pocket-sd --host-folder ./host_folder
```

### GitHub builds and releases

`.github/workflows/build.yml` runs on every push to any branch: it runs the tests and builds the tool for Windows,
macOS and Linux plus the plugin. The files can be downloaded from the run's page in the **Actions** tab (under
**Artifacts**), so you can try a build before releasing it. Plain pushes never make a release.

A release is only made when you push a version tag:

1. Bump `version` in the root `Cargo.toml` and add the entry to `CHANGELOG.txt` (`v0.3.1 - <date>` followed by
   indented lines), and commit.
2. Tag that commit and push the tag:

   ```sh
   git tag v0.3.1
   git push origin v0.3.1
   ```

The workflow builds everything again, then creates the `v0.3.1` release with `plugin.wasm`, `plugin.json`, a
`Pocket-Check-v0.3.1-<system>.zip` for each system and `SHA256SUMS.txt`. The notes are that version's
`CHANGELOG.txt` entry plus the checksums.

- Tags look like `v1.2.3` or `1.2.3`. `-beta` / `-rc` tags (`v0.3.1-beta1`) make a **pre-release**, which updater apps
  don't treat as the latest release, so it's safe for testing. Other tags build but make no release.
- The tag has to match the version in `Cargo.toml` (`v0.3.1` / `v0.3.1-beta1` for `0.3.1`), or the release step stops
  with an error, so a release can't go out with the wrong version inside.
- If any build fails, no release is made. Re-running the failed jobs finishes the release.

Updater apps find the plugin's `plugin.wasm` / `plugin.json` in the latest release and use the release title (the tag)
as its version.

Built on the [pocket-plugin](https://github.com/openfpga-library/pocket-plugin) template; see its README for how
plugins and host apps talk to each other.

See [CHANGELOG.txt](CHANGELOG.txt) for the version history.
