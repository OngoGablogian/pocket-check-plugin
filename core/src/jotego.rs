//! Jotego core updater: compares the Jotego cores already on the card with the latest jtbin
//! files and updates only what's there.
//!
//! - Only cores in /Cores whose folder starts with "jotego." are looked at.
//! - Game JSONs (Assets instance JSONs and Input / Interact presets) are matched by kind,
//!   platform and FILE NAME, so a JSON moved out of `_alternatives` (or anywhere else inside
//!   the core's folder) is still found, and is updated where it is on the card.
//! - JSONs in jtbin that aren't on the card are ignored. JSONs on the card that jtbin no longer
//!   has are only reported. Nothing is ever deleted.
//! - "Updated" means the JSON content differs (whitespace / formatting changes don't count).
//! - Core files (/Cores/jotego.xxx/...) are compared byte for byte and only written when asked.
//! - /Platforms is never touched.
//! - Every replaced file is backed up first.
//!
//! No networking here: the front-ends download `<core>.zip` (or read a local jtbin folder)
//! and pass the files in as a `Bundle`.

use crate::fsx::{self, Fs, basename, dirname, glob};
use crate::jsondiff;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Where the per-core zips are published (jotego.jt1942.zip, ...).
pub const DEFAULT_SOURCE: &str = "https://raw.githubusercontent.com/jotego/jtbin/master/pocket/zips";
pub const REPORT_NAME: &str = "Pocket-Check-Jotego-Report.txt";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Assets,
    Input,
    Interact,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Assets => "Assets",
            Kind::Input => "Input",
            Kind::Interact => "Interact",
        }
    }
}

/// The latest files for one core, with card-relative paths ("Cores/jotego.jt1942/core.json").
pub struct Bundle {
    pub files: Vec<(String, Vec<u8>)>,
}

enum Entry {
    /// a game JSON: kind, platform folder, path under the core's folder ("_alternatives/x.json")
    Json(Kind, String, String),
    /// a file in Cores/<core>/: path under the core's folder
    CoreFile(String),
}

fn junk(name: &str) -> bool {
    name.starts_with("._") || name.eq_ignore_ascii_case(".DS_Store")
}

/// What a card-relative path is, for the core `core_lc` (lower case).
fn classify(path: &str, core_lc: &str) -> Option<Entry> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let last = *parts.last()?;
    if junk(last) {
        return None;
    }
    let is_json = last.to_lowercase().ends_with(".json");
    let first = parts[0].to_lowercase();
    if first == "assets" && parts.len() >= 4 && parts[2].to_lowercase() == core_lc && is_json {
        return Some(Entry::Json(Kind::Assets, parts[1].to_string(), parts[3..].join("/")));
    }
    if first == "presets" && parts.len() >= 6 && parts[1].to_lowercase() == core_lc && parts[4].to_lowercase() == core_lc && is_json {
        let kind = match parts[2].to_lowercase().as_str() {
            "input" => Kind::Input,
            "interact" => Kind::Interact,
            _ => return None,
        };
        return Some(Entry::Json(kind, parts[3].to_string(), parts[5..].join("/")));
    }
    if first == "cores" && parts.len() >= 3 && parts[1].to_lowercase() == core_lc {
        return Some(Entry::CoreFile(parts[2..].join("/")));
    }
    None
}

// ------------------------------------------------------------------ sources
/// Files from a downloaded jtbin core zip. A single top folder inside the zip is tolerated.
pub fn bundle_from_zip(data: &[u8]) -> Result<Bundle, String> {
    let mut files = crate::zip::read_all(data)?;
    let roots = ["assets/", "cores/", "presets/", "platforms/"];
    let at_root = files.iter().any(|(p, _)| roots.iter().any(|r| p.to_lowercase().starts_with(r)));
    if !at_root {
        if let Some(prefix) = files.first().and_then(|(p, _)| p.split_once('/')).map(|(a, _)| format!("{a}/")) {
            if files.iter().all(|(p, _)| p.starts_with(&prefix)) {
                for (p, _) in files.iter_mut() {
                    *p = p[prefix.len()..].to_string();
                }
            }
        }
    }
    Ok(Bundle { files })
}

/// The folder holding Assets / Cores / Presets inside a jtbin checkout, accepting the jtbin
/// folder itself, its `pocket` folder or `pocket/raw`.
pub fn find_raw_root(dir: &Path) -> Option<PathBuf> {
    for sub in ["", "raw", "pocket/raw"] {
        let cand = if sub.is_empty() { dir.to_path_buf() } else { dir.join(sub) };
        if Fs::new(&cand).is_dir("Assets") {
            return Some(cand);
        }
    }
    None
}

/// Files for one core from an unzipped jtbin layout (raw folder).
pub fn bundle_from_raw(raw: &Path, core: &str) -> Bundle {
    let mut fs = Fs::new(raw);
    let lc = core.to_lowercase();
    let mut tops: Vec<String> = Vec::new();
    for c in fs.listdir("Cores") {
        if c.to_lowercase() == lc {
            tops.push(format!("Cores/{c}"));
        }
    }
    for p in fs.listdir("Presets") {
        if p.to_lowercase() == lc {
            tops.push(format!("Presets/{p}"));
        }
    }
    for plat in fs.listdir("Assets") {
        for c in fs.listdir(&format!("Assets/{plat}")) {
            if c.to_lowercase() == lc {
                tops.push(format!("Assets/{plat}/{c}"));
            }
        }
    }
    let mut files = Vec::new();
    for top in tops {
        for (dir, names) in fs.walk(&top, &|_| false) {
            for n in names {
                let rel = fsx::join(&dir, &n);
                if let Ok(b) = fsx::read_path(fs.abs(&rel)) {
                    files.push((rel, b));
                }
            }
        }
    }
    Bundle { files }
}

/// A local source folder: a folder of jtbin zips, a jtbin checkout (uses pocket/zips, or
/// pocket/raw if there are no zips), or an unzipped raw folder. Err if the core isn't there.
pub fn bundle_from_dir(dir: &Path, core: &str) -> Result<Bundle, String> {
    for sub in ["", "zips", "pocket/zips"] {
        let z = if sub.is_empty() { dir.join(format!("{core}.zip")) } else { dir.join(sub).join(format!("{core}.zip")) };
        if let Ok(bytes) = fsx::read_path(&z) {
            return bundle_from_zip(&bytes).map_err(|e| format!("{}: {e}", z.display()));
        }
    }
    match find_raw_root(dir) {
        Some(raw) => {
            let b = bundle_from_raw(&raw, core);
            if b.files.is_empty() {
                Err(format!("{core} isn't in {}", dir.display()))
            } else {
                Ok(b)
            }
        }
        None => Err(format!("no {core}.zip or jtbin Assets/Cores folders in {}", dir.display())),
    }
}

/// URL of a core's zip under a web source.
pub fn zip_url(source: &str, core: &str) -> String {
    format!("{}/{core}.zip", source.trim_end_matches('/'))
}

// ------------------------------------------------------------------ the card
/// Jotego core folders on the card (folder names as they are on the card), optionally
/// filtered by globs matched against "jotego.jt1942" or "jt1942" (case-insensitive).
pub fn installed_cores(card: &mut Fs, filters: &[String]) -> Vec<String> {
    card.listdir("Cores")
        .into_iter()
        .filter(|c| c.to_lowercase().starts_with("jotego.") && card.is_dir(&format!("Cores/{c}")))
        .filter(|c| {
            let full = c.to_lowercase();
            let short = full.trim_start_matches("jotego.").to_string();
            filters.is_empty()
                || filters.iter().any(|f| {
                    let f = f.to_lowercase();
                    glob(&f, &full) || glob(&f, &short)
                })
        })
        .collect()
}

fn find_ci(card: &mut Fs, dir: &str, name_lc: &str) -> Option<String> {
    card.listdir(dir).into_iter().find(|n| n.to_lowercase() == name_lc)
}

/// Files that say nothing about which game a JSON is (beta / key files, saves).
const NOT_ROMS: [&str; 5] = ["beta.bin", "jtbeta.zip", "jtpatreon.bin", "coinopkey.bin", "crtcfg.bin"];

/// The ROM files an instance JSON loads (lower-case file names, sorted): what identifies the game
/// when its JSON was renamed. Empty if it lists none.
pub fn rom_signature(v: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> = v
        .get("instance")
        .and_then(|i| i.get("data_slots"))
        .and_then(|d| d.as_array())
        .map(|slots| {
            slots
                .iter()
                .filter_map(|s| s.get("filename").and_then(|f| f.as_str()))
                .map(|f| basename(&f.replace('\\', "/")).to_lowercase())
                .filter(|f| !f.is_empty() && !f.ends_with(".sav") && !NOT_ROMS.contains(&f.as_str()))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out.dedup();
    out
}

fn version_of(core_json: &[u8]) -> Option<String> {
    let v = fsx::parse_json(core_json).ok()?;
    let meta = v.get("core")?.get("metadata")?;
    let ver = meta.get("version").and_then(|x| x.as_str());
    let date = meta.get("date_release").and_then(|x| x.as_str());
    match (ver, date) {
        (Some(v), Some(d)) => Some(format!("{v} ({d})")),
        (Some(v), None) => Some(v.to_string()),
        (None, Some(d)) => Some(format!("({d})")),
        _ => None,
    }
}

fn platform_ids(core_json: &[u8]) -> Vec<String> {
    fsx::parse_json(core_json)
        .ok()
        .and_then(|v| {
            v.get("core")?.get("metadata")?.get("platform_ids")?.as_array().map(|a| {
                a.iter().filter_map(|x| x.as_str().map(String::from)).collect()
            })
        })
        .unwrap_or_default()
}

// ------------------------------------------------------------------ plan
pub struct JsonUpdate {
    pub kind: Kind,
    /// where it is on the card (it is written back there)
    pub card_path: String,
    /// jtbin's folder for it under the core folder, when that differs from the card ("_alternatives")
    pub moved_from: Option<String>,
    /// jtbin's file name, when the file was renamed on the card (matched by ROM)
    pub renamed_from: Option<String>,
    pub details: Vec<String>,
    pub bytes: Vec<u8>,
}

pub struct CoreFileUpdate {
    pub card_path: String,
    pub is_new: bool,
    pub bytes: Vec<u8>,
    /// video.json: display modes from the card that jtbin's file doesn't have, kept in the update
    pub kept_display_modes: usize,
}

/// Add the card's video.display_modes entries that `new` lacks (matched by "id") to `new`.
/// Returns how many were added. The Pocket's screen filters are turned on by these entries,
/// so an update must not drop the ones added by hand or by Pupdate.
pub fn keep_display_modes(card: &serde_json::Value, new: &mut serde_json::Value) -> usize {
    let key = |m: &serde_json::Value| match m.get("id") {
        Some(serde_json::Value::String(s)) => s.to_lowercase(),
        Some(other) => other.to_string(),
        None => m.to_string(),
    };
    let Some(card_modes) = card.get("video").and_then(|v| v.get("display_modes")).and_then(|d| d.as_array()) else {
        return 0;
    };
    let Some(video) = new.get_mut("video").and_then(|v| v.as_object_mut()) else {
        return 0;
    };
    let list = video
        .entry("display_modes".to_string())
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    let Some(list) = list.as_array_mut() else {
        return 0;
    };
    let mut have: Vec<String> = list.iter().map(key).collect();
    let mut added = 0;
    for m in card_modes {
        let k = key(m);
        if !have.contains(&k) {
            list.push(m.clone());
            have.push(k);
            added += 1;
        }
    }
    added
}

#[derive(Default)]
pub struct CorePlan {
    /// core folder name as on the card
    pub core: String,
    /// download / read problem: nothing else is filled in
    pub error: Option<String>,
    /// game JSONs on the card that were compared, per kind (Assets, Input, Interact)
    pub checked: [usize; 3],
    pub json: Vec<JsonUpdate>,
    /// card JSONs that couldn't be matched to jtbin's, with the reason (left alone)
    pub gone: Vec<String>,
    /// card JSONs renamed on the card and matched to jtbin's by ROM ("path   = jtbin: name")
    pub renamed: Vec<String>,
    /// files in the card's core folder that jtbin's core no longer has (left alone; the user
    /// can delete them by hand), e.g. updaters.json left over from a beta build
    pub stale: Vec<String>,
    /// jtbin JSONs that don't parse (not used)
    pub bad_upstream: Vec<String>,
    pub core_files: Vec<CoreFileUpdate>,
    pub version_card: Option<String>,
    pub version_new: Option<String>,
}

impl CorePlan {
    pub fn failed(core: &str, error: String) -> Self {
        CorePlan { core: core.to_string(), error: Some(error), ..Default::default() }
    }
    pub fn has_updates(&self) -> bool {
        !self.json.is_empty() || !self.core_files.is_empty()
    }
}

fn kind_index(k: Kind) -> usize {
    match k {
        Kind::Assets => 0,
        Kind::Input => 1,
        Kind::Interact => 2,
    }
}

/// Compare one core on the card (`core` = its folder name in /Cores) with the latest files.
/// `keep_modes`: keep display modes in the card's video.json that jtbin's doesn't have (and don't
/// count extra display modes alone as an update); false = jtbin's video.json is used as it is.
pub fn plan_core(card: &mut Fs, core: &str, bundle: &Bundle, keep_modes: bool) -> CorePlan {
    let lc = core.to_lowercase();
    let mut plan = CorePlan { core: core.to_string(), ..Default::default() };

    // latest files, by kind / platform / file name
    type Key = (Kind, String, String);
    let mut upstream: HashMap<Key, Vec<(String, &Vec<u8>)>> = HashMap::new();
    let mut up_plats: Vec<String> = Vec::new();
    let mut up_core: Vec<(String, &Vec<u8>)> = Vec::new();
    for (path, bytes) in &bundle.files {
        match classify(path, &lc) {
            Some(Entry::Json(kind, plat, sub)) => {
                if kind == Kind::Assets && !up_plats.iter().any(|p| p.eq_ignore_ascii_case(&plat)) {
                    up_plats.push(plat.clone());
                }
                let key = (kind, plat.to_lowercase(), basename(&sub).to_lowercase());
                upstream.entry(key).or_default().push((sub, bytes));
            }
            Some(Entry::CoreFile(sub)) => up_core.push((sub, bytes)),
            None => {}
        }
    }
    if upstream.is_empty() && up_core.is_empty() {
        plan.error = Some("the jtbin files for this core are empty or in an unexpected layout".to_string());
        return plan;
    }

    // core files + versions
    let card_core_json = fsx::read_path(card.abs(&format!("Cores/{core}/core.json"))).ok();
    plan.version_card = card_core_json.as_deref().and_then(version_of);
    plan.version_new = up_core
        .iter()
        .find(|(s, _)| s.eq_ignore_ascii_case("core.json"))
        .and_then(|(_, b)| version_of(b));
    for (sub, bytes) in &up_core {
        let (found, _) = card.find_exact("", &format!("Cores/{core}/{sub}"));
        match found {
            None => plan.core_files.push(CoreFileUpdate {
                card_path: format!("Cores/{core}/{sub}"),
                is_new: true,
                bytes: (*bytes).clone(),
                kept_display_modes: 0,
            }),
            Some(p) => {
                let card_bytes = fsx::read_path(card.abs(&p)).unwrap_or_default();
                if &card_bytes == *bytes {
                    continue;
                }
                if !sub.to_lowercase().ends_with(".json") {
                    plan.core_files.push(CoreFileUpdate { card_path: p, is_new: false, bytes: (*bytes).clone(), kept_display_modes: 0 });
                    continue;
                }
                // .json files only count as changed when the content differs (other updaters
                // re-save video.json etc. with different formatting)
                let (Ok(card_v), Ok(mut new_v)) = (fsx::parse_json(&card_bytes), fsx::parse_json(bytes)) else {
                    plan.core_files.push(CoreFileUpdate { card_path: p, is_new: false, bytes: (*bytes).clone(), kept_display_modes: 0 });
                    continue;
                };
                // video.json: keep display modes added to the card (by hand or by Pupdate)
                let kept = if keep_modes && sub.eq_ignore_ascii_case("video.json") { keep_display_modes(&card_v, &mut new_v) } else { 0 };
                if card_v == new_v {
                    continue;
                }
                let out = if kept > 0 { serde_json::to_vec_pretty(&new_v).unwrap_or_else(|_| (*bytes).clone()) } else { (*bytes).clone() };
                plan.core_files.push(CoreFileUpdate { card_path: p, is_new: false, bytes: out, kept_display_modes: kept });
            }
        }
    }

    // files in the card's core folder that jtbin's core no longer has (only reported)
    if !up_core.is_empty() {
        let known: HashSet<String> = up_core.iter().map(|(s, _)| s.to_lowercase()).collect();
        if let Some(cdir) = find_ci(card, "Cores", &lc) {
            let top = format!("Cores/{cdir}");
            for (dir, names) in card.walk(&top, &|_| false) {
                for n in names.iter().filter(|n| !junk(n)) {
                    let path = fsx::join(&dir, n);
                    if !known.contains(&path[top.len() + 1..].to_lowercase()) {
                        plan.stale.push(path);
                    }
                }
            }
        }
        plan.stale.sort_by_key(|s| s.to_lowercase());
    }

    // game JSONs on the card
    let mut card_jsons: Vec<String> = Vec::new();
    let mut plats = up_plats.clone();
    for p in card_core_json.as_deref().map(platform_ids).unwrap_or_default() {
        if !plats.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            plats.push(p);
        }
    }
    for plat in &plats {
        let Some(pdir) = find_ci(card, "Assets", &plat.to_lowercase()) else { continue };
        let Some(cdir) = find_ci(card, &format!("Assets/{pdir}"), &lc) else { continue };
        for (dir, names) in card.walk(&format!("Assets/{pdir}/{cdir}"), &|_| false) {
            card_jsons.extend(names.iter().map(|n| fsx::join(&dir, n)));
        }
    }
    if let Some(pc) = find_ci(card, "Presets", &lc) {
        for kind in card.listdir(&format!("Presets/{pc}")) {
            for (dir, names) in card.walk(&format!("Presets/{pc}/{kind}"), &|_| false) {
                card_jsons.extend(names.iter().map(|n| fsx::join(&dir, n)));
            }
        }
    }

    // ---- 1) match each card JSON to jtbin's by kind / platform / file name
    struct CardJson {
        path: String,
        kind: Kind,
        plat_lc: String,
        sub: String,
    }
    let name_lc = |c: &CardJson| basename(&c.sub).to_lowercase();
    // (card JSON, jtbin sub-path, jtbin bytes, jtbin's file name if renamed on the card)
    let mut matched: Vec<(CardJson, String, &Vec<u8>, Option<String>)> = Vec::new();
    let mut unmatched: Vec<CardJson> = Vec::new();
    let mut used_assets: HashSet<(String, String)> = HashSet::new();
    let mut card_assets: HashMap<(String, String), bool> = HashMap::new(); // (plat, name) -> matched by name
    for path in card_jsons {
        let Some(Entry::Json(kind, plat, sub)) = classify(&path, &lc) else { continue };
        plan.checked[kind_index(kind)] += 1;
        let cj = CardJson { path, kind, plat_lc: plat.to_lowercase(), sub };
        let n = name_lc(&cj);
        match upstream.get(&(kind, cj.plat_lc.clone(), n.clone())) {
            Some(cands) => {
                // same folder as on the card if jtbin has it there, else wherever jtbin has it
                let (up_sub, up_bytes) = cands.iter().find(|(s, _)| s.eq_ignore_ascii_case(&cj.sub)).unwrap_or(&cands[0]);
                if kind == Kind::Assets {
                    used_assets.insert((cj.plat_lc.clone(), n.clone()));
                    card_assets.insert((cj.plat_lc.clone(), n), true);
                }
                matched.push((cj, up_sub.clone(), *up_bytes, None));
            }
            None => {
                if kind == Kind::Assets {
                    card_assets.insert((cj.plat_lc.clone(), n), false);
                }
                unmatched.push(cj);
            }
        }
    }

    // ---- 2) renamed Assets JSONs: the one jtbin game (not matched by name) that loads the same ROM file(s)
    let mut spare: Vec<(String, String, &Vec<u8>, Vec<String>)> = Vec::new(); // (plat, jtbin sub, bytes, roms)
    for ((k, p, n), v) in &upstream {
        if *k != Kind::Assets || used_assets.contains(&(p.clone(), n.clone())) {
            continue;
        }
        for (s, b) in v {
            let roms = fsx::parse_json(b).map(|j| rom_signature(&j)).unwrap_or_default();
            if !roms.is_empty() {
                spare.push((p.clone(), s.clone(), *b, roms));
            }
        }
    }
    spare.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    let mut reasons: HashMap<usize, String> = HashMap::new(); // unmatched index -> why it stays unmatched
    let mut wanted: Vec<(usize, Vec<usize>)> = Vec::new();
    for (ui, cj) in unmatched.iter().enumerate().filter(|(_, c)| c.kind == Kind::Assets) {
        let roms = fsx::read_path(card.abs(&cj.path))
            .ok()
            .and_then(|b| fsx::parse_json(&b).ok())
            .map(|j| rom_signature(&j))
            .unwrap_or_default();
        if roms.is_empty() {
            reasons.insert(ui, "no jtbin JSON with this name, and no ROM file listed to match it by".to_string());
            continue;
        }
        let c: Vec<usize> = (0..spare.len()).filter(|&i| spare[i].0 == cj.plat_lc && spare[i].3 == roms).collect();
        if c.is_empty() {
            reasons.insert(ui, format!("no jtbin game with this name or loading the same ROM ({})", roms.join(", ")));
        } else if c.len() > 1 {
            let names: Vec<&str> = c.iter().map(|&i| basename(&spare[i].1)).collect();
            reasons.insert(ui, format!("renamed? {} jtbin games load the same ROM: {}", c.len(), names.join(" / ")));
        } else {
            wanted.push((ui, c));
        }
    }
    let mut claims: HashMap<usize, usize> = HashMap::new();
    for (_, c) in &wanted {
        *claims.entry(c[0]).or_default() += 1;
    }
    // card (plat, name) -> jtbin file name, for the presets
    let mut renames: HashMap<(String, String), String> = HashMap::new();
    let mut taken: HashSet<usize> = HashSet::new();
    for (ui, c) in wanted {
        let si = c[0];
        if claims[&si] > 1 {
            reasons.insert(ui, format!("renamed? more than one file on the card loads the same ROM as {}", basename(&spare[si].1)));
            continue;
        }
        let cj = &unmatched[ui];
        renames.insert((cj.plat_lc.clone(), name_lc(cj)), basename(&spare[si].1).to_string());
        taken.insert(ui);
    }

    // ---- 3) presets follow their Assets JSON: same file name, same platform
    for (ui, cj) in unmatched.iter().enumerate() {
        if cj.kind == Kind::Assets || reasons.contains_key(&ui) {
            continue;
        }
        let key = (cj.plat_lc.clone(), name_lc(cj));
        match (renames.get(&key), card_assets.get(&key)) {
            (Some(up_name), _) => {
                if upstream.contains_key(&(cj.kind, cj.plat_lc.clone(), up_name.to_lowercase())) {
                    taken.insert(ui);
                } else {
                    reasons.insert(ui, format!("its game was renamed from {up_name}, but jtbin has no {} preset for it", cj.kind.label()));
                }
            }
            (None, Some(true)) => {
                reasons.insert(ui, format!("jtbin has no {} preset for this game", cj.kind.label()));
            }
            (None, Some(false)) => {
                reasons.insert(ui, "its Assets JSON couldn't be matched to a jtbin game".to_string());
            }
            (None, None) => {
                reasons.insert(ui, "no jtbin preset with this name, and no Assets JSON with this name on the card".to_string());
            }
        }
    }
    for (ui, cj) in unmatched.into_iter().enumerate() {
        if !taken.contains(&ui) {
            let why = reasons.remove(&ui).unwrap_or_else(|| "jtbin has no JSON with this name".to_string());
            plan.gone.push(format!("{}   ({why})", cj.path));
            continue;
        }
        let key = (cj.plat_lc.clone(), name_lc(&cj));
        let up_name = renames[&key].clone();
        let (up_sub, up_bytes) = if cj.kind == Kind::Assets {
            let s = spare.iter().find(|s| s.0 == cj.plat_lc && basename(&s.1) == up_name).expect("rename target");
            (s.1.clone(), s.2)
        } else {
            let cands = &upstream[&(cj.kind, cj.plat_lc.clone(), up_name.to_lowercase())];
            let want = fsx::join(&dirname(&cj.sub), &up_name).to_lowercase();
            let (s, b) = cands.iter().find(|(s, _)| s.to_lowercase() == want).unwrap_or(&cands[0]);
            (s.clone(), *b)
        };
        plan.renamed.push(format!("{}   = jtbin: {up_name}", cj.path));
        matched.push((cj, up_sub, up_bytes, Some(up_name)));
    }

    // ---- 4) compare the matched pairs
    for (cj, up_sub, up_bytes, renamed_from) in matched {
        let CardJson { path, kind, sub, .. } = cj;
        let new = match fsx::parse_json(up_bytes) {
            Ok(v) => v,
            Err(_) => {
                plan.bad_upstream.push(format!("{} ({})", up_sub, kind.label()));
                continue;
            }
        };
        let card_bytes = fsx::read_path(card.abs(&path)).unwrap_or_default();
        let details = match fsx::parse_json(&card_bytes) {
            Ok(old) => jsondiff::diff_capped(&old, &new),
            Err(e) => vec![format!("the file on the card isn't valid JSON ({e})")],
        };
        if details.is_empty() {
            continue;
        }
        let moved_from = if dirname(&up_sub).to_lowercase() != dirname(&sub).to_lowercase() {
            Some(dirname(&up_sub))
        } else {
            None
        };
        plan.json.push(JsonUpdate { kind, card_path: path, moved_from, renamed_from, details, bytes: up_bytes.clone() });
    }
    plan.renamed.sort_by_key(|s| s.to_lowercase());
    plan.json.sort_by(|a, b| a.card_path.to_lowercase().cmp(&b.card_path.to_lowercase()));
    plan.core_files.sort_by(|a, b| a.card_path.to_lowercase().cmp(&b.card_path.to_lowercase()));
    plan.gone.sort_by_key(|s| s.to_lowercase());
    plan
}

// ------------------------------------------------------------------ apply
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// game JSONs only
    Json,
    /// game JSONs and core files
    JsonAndCores,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Json => "JSON files only",
            Mode::JsonAndCores => "JSON files and cores",
        }
    }
}

#[derive(Default)]
pub struct Applied {
    pub written: Vec<String>,
    pub failed: Vec<String>,
    pub backup_dir: Option<String>,
    pub backups: usize,
}

/// Create every missing folder of `dir`. Uses create_dir on each level (ignoring "already
/// exists") instead of create_dir_all, which asks for file metadata - that crashes the plugin
/// host on cards with pre-1970 timestamps.
pub fn make_dirs(dir: &Path) {
    let mut acc = PathBuf::new();
    for c in dir.components() {
        acc.push(c);
        let _ = std::fs::create_dir(&acc);
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        make_dirs(parent);
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".pc-tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Write the updates. Each existing file is first copied to `backup_dir/<path on card>`;
/// if that copy fails the file is left alone.
pub fn apply(card_root: &Path, plans: &[CorePlan], mode: Mode, backup_dir: &Path) -> Applied {
    let card = Fs::new(card_root);
    let mut res = Applied::default();
    let mut todo: Vec<(&str, &[u8], bool)> = Vec::new();
    for p in plans {
        for j in &p.json {
            todo.push((&j.card_path, &j.bytes, false));
        }
        if mode == Mode::JsonAndCores {
            for c in &p.core_files {
                todo.push((&c.card_path, &c.bytes, c.is_new));
            }
        }
    }
    for (rel, bytes, is_new) in todo {
        let target = card.abs(rel);
        if !is_new {
            let mut b = backup_dir.to_path_buf();
            for part in rel.split('/') {
                b.push(part);
            }
            let backed = fsx::read_path(&target).and_then(|old| write_atomic(&b, &old));
            if let Err(e) = backed {
                res.failed.push(format!("{rel}: not changed, couldn't back it up first ({e})"));
                continue;
            }
            res.backups += 1;
            res.backup_dir = Some(backup_dir.display().to_string());
        }
        match write_atomic(&target, bytes) {
            Ok(()) => res.written.push(rel.to_string()),
            Err(e) => res.failed.push(format!("{rel}: {e}")),
        }
    }
    res
}

/// Where the copy of the report for a backup folder goes: next to it, as "<folder>-report.txt".
/// Not inside it, so copying the backup's contents onto the card restores only card files.
pub fn backup_report_path(backup_dir: &str) -> PathBuf {
    let mut p = backup_dir.trim_end_matches(['/', '\\']).to_string();
    p.push_str("-report.txt");
    PathBuf::from(p)
}

/// Save a copy of the full report next to the backup folder, so every backup says what it
/// holds. None when nothing was backed up.
pub fn save_report_in_backup(applied: &Applied, full_report: &str) -> Option<std::io::Result<()>> {
    let dir = applied.backup_dir.as_ref()?;
    Some(write_atomic(&backup_report_path(dir), full_report.as_bytes()))
}

/// "2026-12-07_201930" (UTC) for backup folder names.
pub fn stamp() -> String {
    crate::utc_timestamp().replace(" UTC", "").replace(':', "").replace(' ', "_")
}

// ------------------------------------------------------------------ report
fn section(lines: &mut Vec<String>, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    lines.push(format!("== {title} ({}) ==", items.len()));
    lines.extend(items.iter().map(|i| format!("  {i}")));
    lines.push(String::new());
}

pub struct Summary {
    pub json_updates: usize,
    pub core_updates: usize,
    pub errors: usize,
}

pub fn summarize(plans: &[CorePlan]) -> Summary {
    Summary {
        json_updates: plans.iter().map(|p| p.json.len()).sum(),
        core_updates: plans.iter().filter(|p| !p.core_files.is_empty()).count(),
        errors: plans.iter().filter(|p| p.error.is_some()).count(),
    }
}

/// Report text. `applied` adds what was written.
pub fn report(plans: &[CorePlan], source: &str, card_label: &str, applied: Option<(Mode, &Applied)>) -> String {
    let checked = plans.iter().fold([0usize; 3], |mut a, p| {
        for i in 0..3 {
            a[i] += p.checked[i];
        }
        a
    });
    let mut lines = vec![
        "Jotego core update check".to_string(),
        format!("  Card:   {card_label}"),
        format!("  Source: {source}"),
        format!(
            "  {} Jotego core(s) on the card{}",
            plans.len(),
            if plans.is_empty() { String::new() } else { format!(": {}", plans.iter().map(|p| p.core.as_str()).collect::<Vec<_>>().join(", ")) }
        ),
        format!(
            "  {} game JSON(s) checked ({} Assets, {} Input, {} Interact)",
            checked.iter().sum::<usize>(),
            checked[0],
            checked[1],
            checked[2]
        ),
        String::new(),
    ];

    let mut cores = Vec::new();
    for p in plans.iter().filter(|p| !p.core_files.is_empty()) {
        let ver = match (&p.version_card, &p.version_new) {
            (Some(a), Some(b)) if a != b => format!("{a} -> {b}"),
            (Some(a), Some(_)) => format!("{a} (same version, files differ)"),
            (None, Some(b)) => format!("-> {b}"),
            _ => "files differ".to_string(),
        };
        let names: Vec<String> = p
            .core_files
            .iter()
            .map(|c| {
                let mut n = basename(&c.card_path).to_string();
                if c.is_new {
                    n += " (new)";
                }
                if c.kept_display_modes > 0 {
                    n += &format!(" (keeps your {} extra display mode(s))", c.kept_display_modes);
                }
                n
            })
            .collect();
        cores.push(format!("{}: {ver}   [{} file(s): {}]", p.core, names.len(), names.join(", ")));
    }
    section(&mut lines, "Core updates", &cores);

    let mut jsons = Vec::new();
    for p in plans {
        for j in &p.json {
            let mut l = j.card_path.clone();
            let mut notes: Vec<String> = Vec::new();
            if let Some(name) = &j.renamed_from {
                notes.push(format!("renamed on your card; jtbin: {name}"));
            }
            if let Some(from) = &j.moved_from {
                let where_ = if from.is_empty() { "the main folder".to_string() } else { format!("{from}/") };
                notes.push(format!("jtbin keeps it in {where_}"));
            }
            if !notes.is_empty() {
                l += &format!("   ({}; it keeps its name and place on your card)", notes.join("; "));
            }
            jsons.push(l);
            jsons.extend(j.details.iter().map(|d| format!("    {d}")));
        }
    }
    if !jsons.is_empty() {
        lines.push(format!("== JSON updates ({}) ==", plans.iter().map(|p| p.json.len()).sum::<usize>()));
        lines.extend(jsons.iter().map(|i| format!("  {i}")));
        lines.push(String::new());
    }

    // renamed files: their own section when some of them have updates, otherwise just a note
    const RENAMED: &str = "Renamed on your card, matched to jtbin by ROM (kept under your name)";
    let renamed: Vec<String> = plans.iter().flat_map(|p| p.renamed.iter().cloned()).collect();
    let renamed_updates = plans.iter().flat_map(|p| p.json.iter()).any(|j| j.renamed_from.is_some());
    if renamed_updates {
        section(&mut lines, RENAMED, &renamed);
    }

    let errors: Vec<String> = plans.iter().filter_map(|p| p.error.as_ref().map(|e| format!("{}: {e}", p.core))).collect();
    section(&mut lines, "Couldn't check", &errors);

    let up_to_date: Vec<String> = plans
        .iter()
        .filter(|p| p.error.is_none() && !p.has_updates())
        .map(|p| format!("{}{}", p.core, p.version_card.as_ref().map(|v| format!("  {v}")).unwrap_or_default()))
        .collect();
    let gone: Vec<String> = plans.iter().flat_map(|p| p.gone.iter().cloned()).collect();
    let bad: Vec<String> = plans
        .iter()
        .flat_map(|p| p.bad_upstream.iter().map(move |b| format!("{}: {b}", p.core)))
        .collect();
    let stale: Vec<String> = plans.iter().flat_map(|p| p.stale.iter().cloned()).collect();
    let renamed_note: &[String] = if renamed_updates { &[] } else { &renamed };
    if !up_to_date.is_empty() || !gone.is_empty() || !bad.is_empty() || !renamed_note.is_empty() || !stale.is_empty() {
        lines.push("---- Notes (nothing to do) ----".to_string());
        section(&mut lines, RENAMED, renamed_note);
        section(&mut lines, "Up to date", &up_to_date);
        section(&mut lines, "JSON files on the card that couldn't be matched to jtbin (left alone)", &gone);
        section(&mut lines, "jtbin JSON files that aren't valid JSON (skipped)", &bad);
        section(
            &mut lines,
            "Files in core folders that jtbin's cores no longer have (left alone - delete them by hand if you don't need them)",
            &stale,
        );
    }

    let s = summarize(plans);
    if let Some((mode, a)) = applied {
        lines.push(format!("---- Applied: {} ----", mode.label()));
        // label renamed files, so every file changed through a rename match is easy to spot
        let renamed_from: HashMap<&str, &str> = plans
            .iter()
            .flat_map(|p| p.json.iter())
            .filter_map(|j| j.renamed_from.as_deref().map(|n| (j.card_path.as_str(), n)))
            .collect();
        let written: Vec<String> = a
            .written
            .iter()
            .map(|w| match renamed_from.get(w.as_str()) {
                Some(n) => format!("{w}   (renamed on your card; jtbin: {n})"),
                None => w.clone(),
            })
            .collect();
        section(&mut lines, "Written", &written);
        section(&mut lines, "Not written", &a.failed);
        match &a.backup_dir {
            Some(d) => lines.push(format!(
                "{} replaced file(s) backed up to {d} (a copy of this report is next to it: {})",
                a.backups,
                backup_report_path(d).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            )),
            None => lines.push("No existing files were replaced, so nothing was backed up.".to_string()),
        }
        lines.push(format!("{} file(s) written, {} failed.", a.written.len(), a.failed.len()));
    } else if s.json_updates == 0 && s.core_updates == 0 {
        lines.push(if s.errors == 0 {
            "Everything is up to date.".to_string()
        } else {
            format!("Nothing to update in the cores that could be checked ({} couldn't be checked).", s.errors)
        });
    } else {
        lines.push(format!("{} JSON file(s) and {} core(s) can be updated.", s.json_updates, s.core_updates));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_paths() {
        let c = "jotego.jt1942";
        assert!(matches!(classify("Assets/jt1942/jotego.jt1942/1942 (Revision B).json", c),
            Some(Entry::Json(Kind::Assets, p, s)) if p == "jt1942" && s == "1942 (Revision B).json"));
        assert!(matches!(classify("Assets/jt1942/jotego.jt1942/_alternatives/x.json", c),
            Some(Entry::Json(Kind::Assets, _, s)) if s == "_alternatives/x.json"));
        assert!(matches!(classify("Presets/jotego.jt1942/Input/jt1942/jotego.jt1942/x.json", c),
            Some(Entry::Json(Kind::Input, _, _))));
        assert!(matches!(classify("Presets/jotego.jt1942/Interact/jt1942/jotego.jt1942/_alternatives/x.json", c),
            Some(Entry::Json(Kind::Interact, _, s)) if s == "_alternatives/x.json"));
        assert!(matches!(classify("Cores/jotego.jt1942/core.json", c), Some(Entry::CoreFile(s)) if s == "core.json"));
        assert!(classify("Assets/jt1942/common/1942.rom", c).is_none());
        assert!(classify("Platforms/jt1942.json", c).is_none());
        assert!(classify("Assets/jt1942/jotego.jt1942/._x.json", c).is_none());
    }

    #[test]
    fn rom_signature_ignores_saves_and_keys() {
        let v = fsx::parse_json(br#"{"instance":{"data_slots":[{"id":2,"filename":"tmnt2po.sav"},{"id":1,"filename":"TMNT2PO.rom"},{"id":17,"filename":"beta.bin"}]}}"#).unwrap();
        assert_eq!(rom_signature(&v), vec!["tmnt2po.rom".to_string()]);
        let none = fsx::parse_json(br#"{"instance":{"data_slots":[]}}"#).unwrap();
        assert!(rom_signature(&none).is_empty());
    }

    #[test]
    fn keeps_display_modes() {
        let p = |s: &str| fsx::parse_json(s.as_bytes()).unwrap();
        let card = p(r#"{"video":{"magic":"APF_VER_1","display_modes":[{"id":"0x10"},{"id":"0x21"},{"id":"0xE0"}]}}"#);
        let mut new = p(r#"{"video":{"magic":"APF_VER_1","scaler_modes":[],"display_modes":[{"id":"0x10"},{"id":"0xe0"}]}}"#);
        assert_eq!(keep_display_modes(&card, &mut new), 1);
        let ids: Vec<&str> = new["video"]["display_modes"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["0x10", "0xe0", "0x21"]);
        // jtbin file without display_modes gets the card's
        let mut bare = p(r#"{"video":{"magic":"APF_VER_1"}}"#);
        assert_eq!(keep_display_modes(&card, &mut bare), 3);
    }
}
