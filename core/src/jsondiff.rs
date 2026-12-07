//! Human-readable differences between two JSON documents, for the update / compare reports:
//!   instance.data_slots[0].filename: '1942b.rom' -> '1942.rom'
//!   instance.memory_writes[2]: added {"address":"0xf9000000","data":"0x1"}

use serde_json::Value;

/// At most this many lines per file; the rest is summarised as "... and N more changes".
pub const MAX_LINES: usize = 12;
const MAX_VALUE: usize = 70;

fn show(v: &Value) -> String {
    let s = match v {
        Value::String(s) => format!("'{s}'"),
        other => other.to_string(),
    };
    if s.chars().count() > MAX_VALUE {
        let cut: String = s.chars().take(MAX_VALUE - 3).collect();
        format!("{cut}...")
    } else {
        s
    }
}

fn key_path(base: &str, k: &str) -> String {
    if base.is_empty() { k.to_string() } else { format!("{base}.{k}") }
}

fn walk(path: &str, old: &Value, new: &Value, out: &mut Vec<String>) {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, va) in a {
                match b.get(k) {
                    Some(vb) => walk(&key_path(path, k), va, vb, out),
                    None => out.push(format!("{}: removed (was {})", key_path(path, k), show(va))),
                }
            }
            for (k, vb) in b {
                if !a.contains_key(k) {
                    out.push(format!("{}: added {}", key_path(path, k), show(vb)));
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for i in 0..a.len().max(b.len()) {
                let p = format!("{path}[{i}]");
                match (a.get(i), b.get(i)) {
                    (Some(x), Some(y)) => walk(&p, x, y, out),
                    (Some(x), None) => out.push(format!("{p}: removed (was {})", show(x))),
                    (None, Some(y)) => out.push(format!("{p}: added {}", show(y))),
                    (None, None) => {}
                }
            }
        }
        (a, b) => {
            if a != b {
                let p = if path.is_empty() { "(whole file)" } else { path };
                out.push(format!("{p}: {} -> {}", show(a), show(b)));
            }
        }
    }
}

/// Every difference, as lines (empty if the documents are equal).
pub fn diff(old: &Value, new: &Value) -> Vec<String> {
    let mut out = Vec::new();
    walk("", old, new, &mut out);
    out
}

/// Like `diff`, capped at MAX_LINES with a "... and N more" line.
pub fn diff_capped(old: &Value, new: &Value) -> Vec<String> {
    let mut d = diff(old, new);
    if d.len() > MAX_LINES {
        let more = d.len() - (MAX_LINES - 1);
        d.truncate(MAX_LINES - 1);
        d.push(format!("... and {more} more changes"));
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(s: &str) -> Value {
        serde_json::from_slice(s.as_bytes()).unwrap()
    }

    #[test]
    fn finds_changes() {
        let a = j(r#"{"instance":{"magic":"APF_VER_1","data_slots":[{"id":1,"filename":"a.rom"}],"x":1}}"#);
        let b = j(r#"{"instance":{"magic":"APF_VER_1","data_slots":[{"id":1,"filename":"b.rom"},{"id":2,"filename":"c.rom"}],"y":2}}"#);
        let d = diff(&a, &b);
        assert!(d.contains(&"instance.data_slots[0].filename: 'a.rom' -> 'b.rom'".to_string()));
        assert!(d.iter().any(|l| l.starts_with("instance.data_slots[1]: added")));
        assert!(d.contains(&"instance.x: removed (was 1)".to_string()));
        assert!(d.contains(&"instance.y: added 2".to_string()));
        assert!(diff(&a, &a).is_empty());
    }
}
