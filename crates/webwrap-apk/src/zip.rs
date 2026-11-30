//! Just enough zip for APKs: read the central directory, and write entries
//! back with stored data aligned the way `zipalign -c -P 16 4` checks:
//! `.so` files to 16 KB pages, every other stored entry to 4 bytes.

use std::io::{Read, Write};

use crate::axml::{u16_at, u32_at};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
/// The extra field zipflinger and apksig pad with: alignment, then zeros.
const ALIGNMENT_EXTRA: u16 = 0xd935;
pub const STORED: u16 = 0;
pub const DEFLATED: u16 = 8;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub time: u16,
    pub date: u16,
    pub crc: u32,
    /// Uncompressed size.
    pub size: u32,
    /// The data as stored: compressed when `method` is `DEFLATED`.
    pub data: Vec<u8>,
}

impl Entry {
    /// The uncompressed content.
    pub fn content(&self) -> Result<Vec<u8>, String> {
        self.content_up_to(usize::MAX)
    }

    /// The uncompressed content, refused past `max` bytes, so a file from
    /// an output folder cannot inflate without bound.
    pub fn content_up_to(&self, max: usize) -> Result<Vec<u8>, String> {
        let too_big = || format!("{} is over {max} bytes", self.name);
        if self.size as usize > max {
            return Err(too_big());
        }
        let out = match self.method {
            STORED => self.data.clone(),
            DEFLATED => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(&self.data[..])
                    .take((max as u64).saturating_add(1))
                    .read_to_end(&mut out)
                    .map_err(|e| format!("{}: {e}", self.name))?;
                out
            }
            other => return Err(format!("{}: unsupported zip method {other}", self.name)),
        };
        if out.len() > max {
            return Err(too_big());
        }
        Ok(out)
    }

    /// Replace the content, keeping the entry's compression.
    pub fn put(&mut self, content: &[u8]) {
        let mut crc = flate2::Crc::new();
        crc.update(content);
        self.crc = crc.sum();
        self.size = content.len() as u32;
        self.data = if self.method == DEFLATED {
            let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
            z.write_all(content).expect("writing to a Vec cannot fail");
            z.finish().expect("writing to a Vec cannot fail")
        } else {
            self.method = STORED;
            content.to_vec()
        };
    }
}

/// The offset of the end-of-central-directory record.
pub fn end_record(zip: &[u8]) -> Result<usize, String> {
    let last = zip.len().checked_sub(22).ok_or("not a zip file")?;
    (last.saturating_sub(0xffff)..=last)
        .rev()
        .find(|&at| u32_at(zip, at) == Ok(END))
        .ok_or_else(|| "not a zip file".into())
}

/// Every entry, in central-directory order.
pub fn read(zip: &[u8]) -> Result<Vec<Entry>, String> {
    let end = end_record(zip)?;
    let count = u16_at(zip, end + 10)?;
    let mut at = u32_at(zip, end + 16)? as usize;
    if count == 0xffff || at == 0xffff_ffff {
        return Err("zip64 is not supported".into());
    }
    let mut entries = Vec::with_capacity(count.into());
    // Entries may not share data: a valid zip's data fits in the file once,
    // and copying overlapping entries could take count times its size.
    let mut copied = 0usize;
    for _ in 0..count {
        if u32_at(zip, at)? != CENTRAL {
            return Err(format!("bad central directory entry at {at}"));
        }
        let size = |o| u16_at(zip, at + o).map(usize::from);
        let (name_len, extra_len, comment_len) = (size(28)?, size(30)?, size(32)?);
        let name = zip
            .get(at + 46..at + 46 + name_len)
            .ok_or("zip is cut short")?;
        let name = String::from_utf8(name.to_vec()).map_err(|_| "zip entry name is not UTF-8")?;
        let local = u32_at(zip, at + 42)? as usize;
        if u32_at(zip, local)? != LOCAL {
            return Err(format!("{name}: bad local header"));
        }
        let start = local
            + 30
            + usize::from(u16_at(zip, local + 26)?)
            + usize::from(u16_at(zip, local + 28)?);
        let stored_len = u32_at(zip, at + 20)? as usize;
        copied = copied.saturating_add(stored_len);
        if copied > zip.len() {
            return Err("zip entries overlap".into());
        }
        entries.push(Entry {
            method: u16_at(zip, at + 10)?,
            flags: u16_at(zip, at + 8)?,
            time: u16_at(zip, at + 12)?,
            date: u16_at(zip, at + 14)?,
            crc: u32_at(zip, at + 16)?,
            size: u32_at(zip, at + 24)?,
            data: zip
                .get(start..start + stored_len)
                .ok_or_else(|| format!("{name}: cut short"))?
                .to_vec(),
            name,
        });
        at += 46 + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

/// The alignment `zipalign -P 16 4` wants for an entry's data.
pub fn alignment(entry: &Entry) -> usize {
    match entry.method {
        STORED if entry.name.ends_with(".so") => 16384,
        STORED => 4,
        _ => 1,
    }
}

/// Write the entries as a zip, with fresh headers and no data descriptors.
pub fn write(entries: &[Entry]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let u32_of = |n: usize| u32::try_from(n).map_err(|_| "the APK would be over 4 GB".to_string());
    for e in entries {
        let offset = u32_of(out.len())?;
        let align = alignment(e);
        let extra = if align == 1 {
            Vec::new()
        } else {
            let base = out.len() + 30 + e.name.len() + 6;
            let pad = (align - base % align) % align;
            let mut x = Vec::with_capacity(6 + pad);
            x.extend_from_slice(&ALIGNMENT_EXTRA.to_le_bytes());
            x.extend_from_slice(&((2 + pad) as u16).to_le_bytes());
            x.extend_from_slice(&(align as u16).to_le_bytes());
            x.resize(6 + pad, 0);
            x
        };
        let flags = e.flags & !0x0008; // the sizes are in the header
        let common = |to: &mut Vec<u8>, extra_len: usize| {
            to.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
            to.extend_from_slice(&flags.to_le_bytes());
            to.extend_from_slice(&e.method.to_le_bytes());
            to.extend_from_slice(&e.time.to_le_bytes());
            to.extend_from_slice(&e.date.to_le_bytes());
            to.extend_from_slice(&e.crc.to_le_bytes());
            to.extend_from_slice(&(e.data.len() as u32).to_le_bytes());
            to.extend_from_slice(&e.size.to_le_bytes());
            to.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            to.extend_from_slice(&(extra_len as u16).to_le_bytes());
        };
        out.extend_from_slice(&LOCAL.to_le_bytes());
        common(&mut out, extra.len());
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&extra);
        out.extend_from_slice(&e.data);

        central.extend_from_slice(&CENTRAL.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // made by: 2.0, MS-DOS
        common(&mut central, 0);
        central.extend_from_slice(&[0; 10]); // comment length, disk, internal and external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(e.name.as_bytes());
    }
    let count = u16::try_from(entries.len()).map_err(|_| "too many zip entries")?;
    let central_at = u32_of(out.len())?;
    out.extend_from_slice(&central);
    out.extend_from_slice(&END.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // disk numbers
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&u32_of(central.len())?.to_le_bytes());
    out.extend_from_slice(&central_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    Ok(out)
}

/// Each entry's name and data offset, walking the local headers in order.
#[cfg(test)]
pub(crate) fn data_offsets(zip: &[u8]) -> Vec<(String, usize)> {
    let mut at = 0;
    let mut out = Vec::new();
    while u32_at(zip, at) == Ok(LOCAL) {
        let n = usize::from(u16_at(zip, at + 26).unwrap());
        let start = at + 30 + n + usize::from(u16_at(zip, at + 28).unwrap());
        out.push((
            String::from_utf8(zip[at + 30..at + 30 + n].to_vec()).unwrap(),
            start,
        ));
        at = start + u32_at(zip, at + 18).unwrap() as usize;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, method: u16, content: &[u8]) -> Entry {
        let mut e = Entry {
            name: name.into(),
            method,
            flags: 0,
            time: 0,
            date: 0x21,
            crc: 0,
            size: 0,
            data: Vec::new(),
        };
        e.put(content);
        e
    }

    #[test]
    fn round_trips_and_aligns_stored_entries() {
        let entries = vec![
            entry(
                "AndroidManifest.xml",
                DEFLATED,
                b"manifest manifest manifest",
            ),
            entry("odd", STORED, b"x"),
            entry("lib/x86_64/libapp.so", STORED, &[7; 100]),
            entry("resources.arsc", STORED, b"arsc"),
        ];
        let zip = write(&entries).unwrap();
        let back = read(&zip).unwrap();
        assert_eq!(back.len(), entries.len());
        let offsets = data_offsets(&zip);
        assert_eq!(offsets.len(), entries.len());
        for ((a, b), (name, at)) in entries.iter().zip(&back).zip(offsets) {
            assert_eq!(
                (&a.name, a.method, a.crc, a.size),
                (&b.name, b.method, b.crc, b.size)
            );
            assert_eq!(a.content().unwrap(), b.content().unwrap());
            assert_eq!(name, a.name);
            assert_eq!(at % alignment(a), 0, "{name}");
        }
        assert_eq!(alignment(&entries[2]), 16384);
    }
}
