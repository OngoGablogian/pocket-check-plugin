//! CRC-32 (IEEE, the same as zlib.crc32 / ZIP / MAME), no extra dependencies.

const fn table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static TABLE: [u32; 256] = table();

/// Running CRC: start with 0, feed chunks, read the result.
pub fn update(crc: u32, data: &[u8]) -> u32 {
    let mut c = !crc;
    for &b in data {
        c = TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// Upper-case 8-digit hex, as in the report ("1A2B3C4D").
pub fn hex(crc: u32) -> String {
    format!("{crc:08X}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_value() {
        assert_eq!(super::hex(super::update(0, b"123456789")), "CBF43926");
        let half = super::update(0, b"12345");
        assert_eq!(super::update(half, b"6789"), super::update(0, b"123456789"));
    }
}
