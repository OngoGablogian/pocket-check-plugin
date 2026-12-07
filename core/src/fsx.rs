//! File-system and small string/JSON helpers.
//!
//! All card paths are handled as "relative to the SD root" posix strings
//! ("Assets/jtbubl/common/x.rom"). `Fs::abs()` maps them onto the real card root: a drive
//! or folder for the command-line tool, the sandbox's `pocket/` folder for the plugin.

use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if b.is_empty() {
        a.to_string()
    } else {
        format!("{a}/{b}")
    }
}

pub fn dirname(p: &str) -> String {
    match p.rfind('/') {
        Some(i) => p[..i].to_string(),
        None => String::new(),
    }
}

pub fn basename(p: &str) -> &str {
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// Like Python's posixpath.normpath for relative paths ("a/./b/../c" -> "a/c").
pub fn normpath(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if matches!(out.last(), Some(l) if *l != "..") {
                    out.pop();
                } else {
                    out.push("..");
                }
            }
            _ => out.push(part),
        }
    }
    out.join("/")
}

/// Read a whole file without asking for its metadata (see the note on `Fs`).
pub fn read_path(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// JSON with an optional UTF-8 BOM (like Python's utf-8-sig).
pub fn parse_json(bytes: &[u8]) -> Result<Value, String> {
    let bom = [0xEFu8, 0xBB, 0xBF];
    let body = bytes.strip_prefix(&bom[..]).unwrap_or(bytes);
    serde_json::from_slice(body).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------- glob
enum Tok {
    Star,
    Any,
    Ch(char),
    /// [abc], [a-z], [!abc]
    Set { neg: bool, ranges: Vec<(char, char)> },
}

fn tokenize(pat: &str) -> Vec<Tok> {
    let p: Vec<char> = pat.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            '*' => {
                // collapse runs of *
                if !matches!(out.last(), Some(Tok::Star)) {
                    out.push(Tok::Star);
                }
                i += 1;
            }
            '?' => {
                out.push(Tok::Any);
                i += 1;
            }
            '[' => {
                // find the closing ] (a ] right after [ or [! is a literal, as in fnmatch)
                let mut j = i + 1;
                let neg = j < p.len() && p[j] == '!';
                if neg {
                    j += 1;
                }
                let start = j;
                if j < p.len() && p[j] == ']' {
                    j += 1;
                }
                while j < p.len() && p[j] != ']' {
                    j += 1;
                }
                if j >= p.len() {
                    // no closing ] - the [ is just a character
                    out.push(Tok::Ch('['));
                    i += 1;
                    continue;
                }
                let body = &p[start..j];
                let mut ranges = Vec::new();
                let mut k = 0;
                while k < body.len() {
                    if k + 2 < body.len() && body[k + 1] == '-' {
                        ranges.push((body[k], body[k + 2]));
                        k += 3;
                    } else {
                        ranges.push((body[k], body[k]));
                        k += 1;
                    }
                }
                out.push(Tok::Set { neg, ranges });
                i = j + 1;
            }
            c => {
                out.push(Tok::Ch(c));
                i += 1;
            }
        }
    }
    out
}

fn tok_matches(t: &Tok, c: char) -> bool {
    match t {
        Tok::Star => true,
        Tok::Any => true,
        Tok::Ch(x) => *x == c,
        Tok::Set { neg, ranges } => ranges.iter().any(|(a, b)| *a <= c && c <= *b) != *neg,
    }
}

/// Shell-style match like Python's fnmatch: `*`, `?`, `[abc]`, `[a-z]`, `[!abc]`.
/// Case-sensitive - callers lower-case both sides.
pub fn glob(pat: &str, text: &str) -> bool {
    let p = tokenize(pat);
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && matches!(p[pi], Tok::Star) {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && tok_matches(&p[pi], t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && matches!(p[pi], Tok::Star) {
        pi += 1;
    }
    pi == p.len()
}

// --------------------------------------------------------------------- Fs
// NOTE: nothing here may call fs::metadata, File::metadata or fs::read (which stats the file
// for its size). In the plugin, the host (wasi-common) panics - killing the whole plugin - when
// a file's timestamp is before 1970, e.g. 1601-01-01 on SD cards written by devices without a
// clock. Sizes come from seeking to the end and folder/file type from the directory listing.

/// The card: its root folder plus a directory-listing cache.
pub struct Fs {
    root: PathBuf,
    ls: HashMap<String, Vec<(String, bool)>>,
}

impl Fs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), ls: HashMap::new() }
    }

    /// Real path of a card-relative path.
    pub fn abs(&self, rel: &str) -> PathBuf {
        let mut p = self.root.clone();
        for part in rel.split('/').filter(|s| !s.is_empty()) {
            p.push(part);
        }
        p
    }

    pub fn is_dir(&self, rel: &str) -> bool {
        fs::read_dir(self.abs(rel)).is_ok()
    }

    pub fn is_file(&self, rel: &str) -> bool {
        !self.is_dir(rel) && File::open(self.abs(rel)).is_ok()
    }

    pub fn file_size(&self, rel: &str) -> u64 {
        File::open(self.abs(rel)).and_then(|mut f| f.seek(SeekFrom::End(0))).unwrap_or(0)
    }

    pub fn read_json(&self, rel: &str) -> Result<Value, String> {
        let bytes = read_path(self.abs(rel)).map_err(|e| e.to_string())?;
        parse_json(&bytes)
    }

    /// CRC32 of a file, read in 1 MB chunks.
    pub fn crc32(&self, rel: &str) -> std::io::Result<u32> {
        let mut f = File::open(self.abs(rel))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut crc = 0u32;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            crc = crate::crc32::update(crc, &buf[..n]);
        }
        Ok(crc)
    }

    /// Sorted (name, is_folder) pairs, without macOS "._*" AppleDouble entries. The folder
    /// flag comes from the directory listing itself, so no per-file stat is needed.
    fn typed(&mut self, rel: &str) -> Vec<(String, bool)> {
        if let Some(v) = self.ls.get(rel) {
            return v.clone();
        }
        let mut ents: Vec<(String, bool)> = match fs::read_dir(self.abs(rel)) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    if name.starts_with("._") {
                        return None;
                    }
                    let is_folder = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    Some((name, is_folder))
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        ents.sort_by(|a, b| a.0.cmp(&b.0));
        self.ls.insert(rel.to_string(), ents.clone());
        ents
    }

    /// Sorted names in a folder.
    pub fn listdir(&mut self, rel: &str) -> Vec<String> {
        self.typed(rel).into_iter().map(|(n, _)| n).collect()
    }

    /// Resolve `rel` under `root`. Returns (path as it is on the card, letter case differs).
    pub fn find_exact(&mut self, root: &str, rel: &str) -> (Option<String>, bool) {
        let mut cur = root.to_string();
        let mut case = false;
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            let names = self.listdir(&cur);
            if names.iter().any(|n| n == part) {
                cur = join(&cur, part);
                continue;
            }
            let lower = part.to_lowercase();
            match names.iter().find(|n| n.to_lowercase() == lower) {
                None => return (None, false),
                Some(alt) => {
                    cur = join(&cur, alt);
                    case = true;
                }
            }
        }
        if self.is_file(&cur) { (Some(cur), case) } else { (None, case) }
    }

    /// Top-down walk like os.walk. Returns (folder, files in it). Skips "._*" entries and,
    /// directly under `top`, sub-folders for which `skip_top(name)` is true.
    pub fn walk(&mut self, top: &str, skip_top: &dyn Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        let mut stack = vec![top.to_string()];
        while let Some(dir) = stack.pop() {
            let mut files = Vec::new();
            let mut dirs = Vec::new();
            for (n, is_folder) in self.typed(&dir) {
                let p = join(&dir, &n);
                if is_folder {
                    if dir == top && skip_top(&n) {
                        continue;
                    }
                    dirs.push(p);
                } else {
                    files.push(n);
                }
            }
            out.push((dir, files));
            for d in dirs.into_iter().rev() {
                stack.push(d);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("jt*", "jtbubl"));
        assert!(glob("*.rom", "a.rom"));
        assert!(!glob("*.rom", "a.bin"));
        assert!(glob("a?c", "abc"));
        assert!(glob("assets/*/common/*.rom", "assets/ng/common/x.rom"));
        assert!(glob("[abc]x", "bx"));
        assert!(!glob("[abc]x", "dx"));
        assert!(glob("[a-c]x", "cx"));
        assert!(glob("[!a-c]x", "dx"));
        assert!(!glob("[!a-c]x", "ax"));
        assert!(glob("[]]", "]"));
        assert!(glob("a[b", "a[b")); // unclosed [ is literal
    }

    #[test]
    fn paths() {
        assert_eq!(normpath("a/./b/../c"), "a/c");
        assert_eq!(dirname("a/b/c"), "a/b");
        assert_eq!(basename("a/b/c"), "c");
        assert_eq!(join("", "x"), "x");
    }
}
