//! Minimal ZIP reader (stored + deflate), no extra dependencies, so it builds the same for
//! the command-line tool and the plugin. Enough for jtbin's per-core zips.

/// Every file in the zip: (path with / separators, contents). Folders are skipped.
pub fn read_all(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let eocd = find_eocd(data).ok_or("not a zip file (no end-of-central-directory record)")?;
    let count = u16_at(data, eocd + 10)? as usize;
    let cd_off = u32_at(data, eocd + 16)? as usize;
    let mut out = Vec::with_capacity(count);
    let mut p = cd_off;
    for _ in 0..count {
        if u32_at(data, p)? != 0x0201_4b50 {
            return Err("bad zip central directory".to_string());
        }
        let flags = u16_at(data, p + 8)?;
        let method = u16_at(data, p + 10)?;
        let csize = u32_at(data, p + 20)? as usize;
        let usize_ = u32_at(data, p + 24)? as usize;
        let nlen = u16_at(data, p + 28)? as usize;
        let xlen = u16_at(data, p + 30)? as usize;
        let clen = u16_at(data, p + 32)? as usize;
        let local = u32_at(data, p + 42)? as usize;
        let name_bytes = slice(data, p + 46, nlen)?;
        let name = if flags & 0x800 != 0 {
            String::from_utf8_lossy(name_bytes).into_owned()
        } else {
            name_bytes.iter().map(|&b| cp437(b)).collect()
        };
        p += 46 + nlen + xlen + clen;
        let name = name.replace('\\', "/");
        if name.ends_with('/') {
            continue;
        }
        if flags & 0x1 != 0 {
            return Err(format!("{name}: encrypted zip entries are not supported"));
        }
        if u32_at(data, local)? != 0x0403_4b50 {
            return Err(format!("{name}: bad local header"));
        }
        let lnlen = u16_at(data, local + 26)? as usize;
        let lxlen = u16_at(data, local + 28)? as usize;
        let body = slice(data, local + 30 + lnlen + lxlen, csize)?;
        let bytes = match method {
            0 => body.to_vec(),
            8 => inflate(body, usize_).map_err(|e| format!("{name}: {e}"))?,
            m => return Err(format!("{name}: unsupported compression method {m}")),
        };
        out.push((name, bytes));
    }
    Ok(out)
}

fn find_eocd(d: &[u8]) -> Option<usize> {
    if d.len() < 22 {
        return None;
    }
    let lowest = d.len().saturating_sub(22 + 65_535);
    (lowest..=d.len() - 22).rev().find(|&i| d[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
}

fn slice(d: &[u8], at: usize, len: usize) -> Result<&[u8], String> {
    d.get(at..at.checked_add(len).ok_or("zip offset overflow")?).ok_or_else(|| "zip is truncated".to_string())
}
fn u16_at(d: &[u8], at: usize) -> Result<u16, String> {
    let s = slice(d, at, 2)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(d: &[u8], at: usize) -> Result<u32, String> {
    let s = slice(d, at, 4)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// File names without the UTF-8 flag are CP437; jtbin's are plain ASCII, so only map
/// the ASCII range exactly and keep anything else readable.
fn cp437(b: u8) -> char {
    if b < 0x80 { b as char } else { char::from_u32(0x2591 + (b as u32 & 0x0F)).unwrap_or('?') }
}

// ---------------------------------------------------------------- inflate (RFC 1951)
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

impl Bits<'_> {
    fn need(&mut self, n: u32) -> Result<u32, String> {
        while self.nbits < n {
            let b = *self.d.get(self.pos).ok_or("deflate data ends early")?;
            self.pos += 1;
            self.bit |= (b as u32) << self.nbits;
            self.nbits += 8;
        }
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.nbits -= n;
        Ok(v)
    }
}

struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Huff {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Huff { counts, symbols }
    }

    fn decode(&self, b: &mut Bits) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.need(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("bad deflate code".to_string())
    }
}

const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Raw deflate stream -> bytes. `size_hint` is the expected output size.
pub fn inflate(data: &[u8], size_hint: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(size_hint);
    let mut b = Bits { d: data, pos: 0, bit: 0, nbits: 0 };
    loop {
        let last = b.need(1)?;
        match b.need(2)? {
            0 => {
                b.bit = 0;
                b.nbits = 0; // skip to byte boundary
                let s = slice(data, b.pos, 4)?;
                let len = u16::from_le_bytes([s[0], s[1]]) as usize;
                let nlen = u16::from_le_bytes([s[2], s[3]]) as usize;
                if len != (!nlen & 0xFFFF) {
                    return Err("bad stored block length".to_string());
                }
                out.extend_from_slice(slice(data, b.pos + 4, len)?);
                b.pos += 4 + len;
            }
            1 => {
                let mut l = [0u8; 288];
                l[..144].fill(8);
                l[144..256].fill(9);
                l[256..280].fill(7);
                l[280..].fill(8);
                codes(&mut b, &mut out, &Huff::new(&l), &Huff::new(&[5u8; 30]))?;
            }
            2 => {
                let hlit = b.need(5)? as usize + 257;
                let hdist = b.need(5)? as usize + 1;
                let hclen = b.need(4)? as usize + 4;
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(hclen) {
                    cl[o] = b.need(3)? as u8;
                }
                let ch = Huff::new(&cl);
                let mut lens = vec![0u8; hlit + hdist];
                let mut i = 0;
                while i < hlit + hdist {
                    let sym = ch.decode(&mut b)?;
                    let (val, rep) = match sym {
                        0..=15 => (sym as u8, 1),
                        16 => {
                            if i == 0 {
                                return Err("bad code length repeat".to_string());
                            }
                            (lens[i - 1], 3 + b.need(2)? as usize)
                        }
                        17 => (0, 3 + b.need(3)? as usize),
                        _ => (0, 11 + b.need(7)? as usize),
                    };
                    if i + rep > lens.len() {
                        return Err("too many code lengths".to_string());
                    }
                    lens[i..i + rep].fill(val);
                    i += rep;
                }
                codes(&mut b, &mut out, &Huff::new(&lens[..hlit]), &Huff::new(&lens[hlit..]))?;
            }
            _ => return Err("bad deflate block type".to_string()),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

fn codes(b: &mut Bits, out: &mut Vec<u8>, lit: &Huff, dist: &Huff) -> Result<(), String> {
    loop {
        let sym = lit.decode(b)? as usize;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let s = sym - 257;
            if s >= 29 {
                return Err("bad length code".to_string());
            }
            let len = LBASE[s] as usize + b.need(LEXT[s] as u32)? as usize;
            let ds = dist.decode(b)? as usize;
            if ds >= 30 {
                return Err("bad distance code".to_string());
            }
            let d = DBASE[ds] as usize + b.need(DEXT[ds] as u32)? as usize;
            if d > out.len() {
                return Err("distance too far back".to_string());
            }
            let start = out.len() - d;
            for k in 0..len {
                let c = out[start + k];
                out.push(c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // zip made with Python's zipfile: a.txt stored ("hi\n"), dir/b.txt deflated ("hello hello hello hello\n")
    const ZIP: &[u8] = include_bytes!("../tests/sample.zip");

    #[test]
    fn reads_stored_and_deflated() {
        let files = super::read_all(ZIP).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], ("a.txt".to_string(), b"hi\n".to_vec()));
        assert_eq!(files[1], ("dir/b.txt".to_string(), b"hello hello hello hello\n".to_vec()));
    }

    #[test]
    fn rejects_junk() {
        assert!(super::read_all(b"not a zip").is_err());
    }
}
