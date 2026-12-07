//! Compare two local jtbin folders (an older and a newer copy) and report what changed in the
//! Pocket Assets instance JSONs: cores added / removed, games added / removed / moved (e.g. in
//! or out of `_alternatives`) / updated (with details), plus core.json version changes.
//!
//! Either folder can be the jtbin folder itself, its `pocket` folder or `pocket/raw`.

use crate::fsx::{self, Fs, basename, dirname};
use crate::jotego::find_raw_root;
use crate::jsondiff;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

pub const REPORT_NAME: &str = "Pocket-Check-jtbin-Compare.txt";

struct Game {
    /// core folder name, e.g. jotego.jt1942
    core: String,
    plat: String,
    /// path under the core folder, e.g. "_alternatives/1942 (Revision B).json"
    sub: String,
    json: Result<Value, String>,
}

struct Tree {
    label: String,
    /// lower-case core name -> (name, version)
    cores: BTreeMap<String, (String, Option<String>)>,
    games: Vec<Game>,
}

fn version(fs: &Fs, core: &str) -> Option<String> {
    let b = fsx::read_path(fs.abs(&format!("Cores/{core}/core.json"))).ok()?;
    let v = fsx::parse_json(&b).ok()?;
    let m = v.get("core")?.get("metadata")?;
    let ver = m.get("version").and_then(|x| x.as_str()).unwrap_or("?");
    match m.get("date_release").and_then(|x| x.as_str()) {
        Some(d) => Some(format!("{ver} ({d})")),
        None => Some(ver.to_string()),
    }
}

fn load(dir: &Path) -> Result<Tree, String> {
    let raw = find_raw_root(dir).ok_or_else(|| format!("no jtbin Pocket files (an Assets folder) in {}", dir.display()))?;
    let mut fs = Fs::new(&raw);
    let mut cores = BTreeMap::new();
    for c in fs.listdir("Cores") {
        if fs.is_dir(&format!("Cores/{c}")) {
            let v = version(&fs, &c);
            cores.insert(c.to_lowercase(), (c, v));
        }
    }
    let mut games = Vec::new();
    for plat in fs.listdir("Assets") {
        for core in fs.listdir(&format!("Assets/{plat}")) {
            let top = format!("Assets/{plat}/{core}");
            if core.eq_ignore_ascii_case("common") || !fs.is_dir(&top) {
                continue;
            }
            // cores only seen in Assets still count as cores
            cores.entry(core.to_lowercase()).or_insert_with(|| (core.clone(), None));
            for (d, names) in fs.walk(&top, &|_| false) {
                for n in names.iter().filter(|n| n.to_lowercase().ends_with(".json")) {
                    let rel = fsx::join(&d, n);
                    let json = fsx::read_path(fs.abs(&rel)).map_err(|e| e.to_string()).and_then(|b| fsx::parse_json(&b));
                    // only instance JSONs are games
                    if matches!(&json, Ok(v) if v.get("instance").is_none()) {
                        continue;
                    }
                    games.push(Game { core: core.clone(), plat: plat.clone(), sub: rel[top.len() + 1..].to_string(), json });
                }
            }
        }
    }
    Ok(Tree { label: dir.display().to_string(), cores, games })
}

fn place(sub: &str) -> String {
    let d = dirname(sub);
    if d.is_empty() { "main folder".to_string() } else { format!("{d}/") }
}

/// Build the comparison report. Err only if a folder isn't a jtbin folder.
pub fn compare(old_dir: &Path, new_dir: &Path) -> Result<(String, usize), String> {
    let old = load(old_dir)?;
    let new = load(new_dir)?;

    let added_cores: BTreeSet<&String> = new.cores.keys().filter(|k| !old.cores.contains_key(*k)).collect();
    let removed_cores: BTreeSet<&String> = old.cores.keys().filter(|k| !new.cores.contains_key(*k)).collect();
    let count_games = |t: &Tree, core_lc: &str| t.games.iter().filter(|g| g.core.to_lowercase() == core_lc).count();

    // 1) same path  2) same core / platform / file name somewhere else = moved  3) the rest
    let exact = |g: &Game| (g.core.to_lowercase(), g.plat.to_lowercase(), g.sub.to_lowercase());
    let loose = |g: &Game| (g.core.to_lowercase(), g.plat.to_lowercase(), basename(&g.sub).to_lowercase());
    let mut old_used: HashSet<usize> = HashSet::new();
    let mut new_used: HashSet<usize> = HashSet::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut by_exact: HashMap<_, Vec<usize>> = HashMap::new();
    let mut by_loose: HashMap<_, Vec<usize>> = HashMap::new();
    for (oi, o) in old.games.iter().enumerate() {
        by_exact.entry(exact(o)).or_default().push(oi);
        by_loose.entry(loose(o)).or_default().push(oi);
    }
    for (ni, g) in new.games.iter().enumerate() {
        if let Some(&oi) = by_exact.get(&exact(g)).and_then(|v| v.iter().find(|oi| !old_used.contains(*oi))) {
            pairs.push((oi, ni));
            old_used.insert(oi);
            new_used.insert(ni);
        }
    }
    for (ni, g) in new.games.iter().enumerate() {
        if new_used.contains(&ni) {
            continue;
        }
        if let Some(&oi) = by_loose.get(&loose(g)).and_then(|v| v.iter().find(|oi| !old_used.contains(*oi))) {
            pairs.push((oi, ni));
            old_used.insert(oi);
            new_used.insert(ni);
        }
    }

    // 3) renamed: the one unmatched game in the same core / platform that loads the same ROM file(s)
    let sig = |g: &Game| match &g.json {
        Ok(v) => crate::jotego::rom_signature(v),
        Err(_) => Vec::new(),
    };
    let rkey = |g: &Game| (g.core.to_lowercase(), g.plat.to_lowercase(), sig(g));
    let mut old_by_rom: HashMap<_, Vec<usize>> = HashMap::new();
    for (oi, o) in old.games.iter().enumerate() {
        if !old_used.contains(&oi) && !sig(o).is_empty() {
            old_by_rom.entry(rkey(o)).or_default().push(oi);
        }
    }
    let mut new_by_rom: HashMap<_, Vec<usize>> = HashMap::new();
    for (ni, g) in new.games.iter().enumerate() {
        if !new_used.contains(&ni) && !sig(g).is_empty() {
            new_by_rom.entry(rkey(g)).or_default().push(ni);
        }
    }
    let mut renamed_pairs: HashSet<(usize, usize)> = HashSet::new();
    for (k, news) in &new_by_rom {
        if let (Some(olds), 1) = (old_by_rom.get(k), news.len()) {
            if olds.len() == 1 {
                pairs.push((olds[0], news[0]));
                renamed_pairs.insert((olds[0], news[0]));
                old_used.insert(olds[0]);
                new_used.insert(news[0]);
            }
        }
    }

    let name = |g: &Game| format!("{}: {}", g.core, g.sub);
    let mut moved = Vec::new();
    let mut renamed = Vec::new();
    let mut updated: Vec<(String, Vec<String>)> = Vec::new();
    for (oi, ni) in &pairs {
        let (o, n) = (&old.games[*oi], &new.games[*ni]);
        let was_renamed = renamed_pairs.contains(&(*oi, *ni));
        let was_moved = !was_renamed && !o.sub.eq_ignore_ascii_case(&n.sub);
        if was_renamed {
            renamed.push(format!("{}: {}  ->  {}   (same ROM: {})", n.core, o.sub, n.sub, sig(n).join(", ")));
        }
        if was_moved {
            moved.push(format!("{}: {}   {} -> {}", n.core, basename(&n.sub), place(&o.sub), place(&n.sub)));
        }
        let details = match (&o.json, &n.json) {
            (Ok(a), Ok(b)) => jsondiff::diff_capped(a, b),
            (Err(_), Ok(_)) => vec!["was not valid JSON before, is now".to_string()],
            (Ok(_), Err(e)) => vec![format!("is no longer valid JSON ({e})")],
            (Err(_), Err(_)) => Vec::new(),
        };
        if !details.is_empty() {
            let mut title = name(n);
            if was_moved {
                title += "   (also moved)";
            }
            if was_renamed {
                title += &format!("   (renamed from {})", basename(&o.sub));
            }
            updated.push((title, details));
        }
    }
    let in_core = |set: &BTreeSet<&String>, g: &Game| set.contains(&g.core.to_lowercase());
    let added: Vec<String> = new
        .games
        .iter()
        .enumerate()
        .filter(|(i, g)| !new_used.contains(i) && !in_core(&added_cores, g))
        .map(|(_, g)| name(g))
        .collect();
    let removed: Vec<String> = old
        .games
        .iter()
        .enumerate()
        .filter(|(i, g)| !old_used.contains(i) && !in_core(&removed_cores, g))
        .map(|(_, g)| name(g))
        .collect();
    let versions: Vec<String> = new
        .cores
        .iter()
        .filter_map(|(k, (n, nv))| {
            let (_, ov) = old.cores.get(k)?;
            match (ov, nv) {
                (Some(a), Some(b)) if a != b => Some(format!("{n}: {a} -> {b}")),
                (None, Some(b)) => Some(format!("{n}: -> {b}")),
                _ => None,
            }
        })
        .collect();

    let mut lines = vec![
        "jtbin compare (Pocket Assets instance JSONs)".to_string(),
        format!("  Old: {}   ({} cores, {} games)", old.label, old.cores.len(), old.games.len()),
        format!("  New: {}   ({} cores, {} games)", new.label, new.cores.len(), new.games.len()),
        String::new(),
    ];
    let mut sec = |title: &str, mut items: Vec<String>| {
        if items.is_empty() {
            return;
        }
        items.sort_by_key(|s| s.to_lowercase());
        lines.push(format!("== {title} ({}) ==", items.len()));
        lines.extend(items.into_iter().map(|i| format!("  {i}")));
        lines.push(String::new());
    };
    sec(
        "Cores added",
        added_cores
            .iter()
            .map(|k| {
                let (n, v) = &new.cores[*k];
                format!("{n}   ({} game(s)){}", count_games(&new, k), v.as_ref().map(|v| format!("   {v}")).unwrap_or_default())
            })
            .collect(),
    );
    sec(
        "Cores removed",
        removed_cores.iter().map(|k| format!("{}   ({} game(s))", old.cores[*k].0, count_games(&old, k))).collect(),
    );
    sec("Games added", added.clone());
    sec("Games removed", removed.clone());
    sec("Games moved", moved.clone());
    sec("Games renamed (matched by ROM)", renamed.clone());
    updated.sort_by_key(|(t, _)| t.to_lowercase());
    let n_updated = updated.len();
    sec(
        "Games updated",
        updated
            .into_iter()
            .map(|(t, d)| {
                let mut s = t;
                for l in d {
                    s += &format!("\n      {l}");
                }
                s
            })
            .collect(),
    );
    sec("Core versions changed (core.json)", versions);

    let changes = added_cores.len() + removed_cores.len() + added.len() + removed.len() + moved.len() + renamed.len() + n_updated;
    lines.push(if changes == 0 {
        "No differences in the Assets instance JSONs.".to_string()
    } else {
        format!(
            "{} core(s) added, {} removed; {} game(s) added, {} removed, {} moved, {} renamed, {} updated.",
            added_cores.len(),
            removed_cores.len(),
            added.len(),
            removed.len(),
            moved.len(),
            renamed.len(),
            n_updated
        )
    });
    if !added_cores.is_empty() || !removed_cores.is_empty() {
        lines.push("(Games of added / removed cores are counted with the core, not listed one by one.)".to_string());
    }
    Ok((lines.join("\n"), changes))
}
