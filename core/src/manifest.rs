//! Optional manifest of expected ROM sizes / CRC32s:
//!   { "sf2.rom": { "size": 4194304, "crc32": "1A2B3C4D" } }
//! Keys are ROM file names, matched case-insensitively. Both fields are optional.

use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub size: Option<u64>,
    /// as written in the manifest (compared upper-cased and zero-padded to 8 digits)
    pub crc32: Option<String>,
}

impl Entry {
    pub fn is_empty(&self) -> bool {
        self.size.is_none() && self.crc32.is_none()
    }
}

pub type Manifest = HashMap<String, Entry>;

/// Parse a manifest. Errors if the top level isn't an object.
pub fn from_value(v: &Value) -> Result<Manifest, String> {
    let obj = v.as_object().ok_or("the manifest must be a JSON object keyed by ROM file name")?;
    let mut out = Manifest::new();
    for (k, e) in obj {
        let size = e.get("size").and_then(|s| s.as_u64());
        let crc32 = match e.get("crc32") {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        };
        out.insert(k.to_lowercase(), Entry { size, crc32 });
    }
    Ok(out)
}

/// True if any entry has a CRC32 (the plugin turns CRC checking on for those).
pub fn has_crc(m: &Manifest) -> bool {
    m.values().any(|e| e.crc32.is_some())
}
