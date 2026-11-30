//! `resources.arsc`, for the two things the rewrite needs from it:
//!
//! - the package name, a fixed 128-unit UTF-16 field patched in place, so
//!   the entry keeps its size;
//! - the launcher icon files. Release builds shorten resource paths
//!   (`res/9w.png`), so the files are found by resource name.

use crate::axml::{decode_pool, u16_at, u32_at};

const RES_TABLE: u16 = 0x0002;
const RES_STRING_POOL: u16 = 0x0001;
const RES_TABLE_PACKAGE: u16 = 0x0200;
const RES_TABLE_TYPE: u16 = 0x0201;
const NAME_AT: usize = 12;
const NAME_UNITS: usize = 128;
const ENTRY_COMPLEX: u16 = 0x0001;
const ENTRY_COMPACT: u16 = 0x0008;
const TYPE_STRING: u8 = 0x03;

/// Each top-level chunk: (kind, offset, size).
fn chunks(arsc: &[u8]) -> Result<Vec<(u16, usize, usize)>, String> {
    if u16_at(arsc, 0)? != RES_TABLE {
        return Err("resources.arsc is not a resource table".into());
    }
    let mut at = usize::from(u16_at(arsc, 2)?);
    let mut out = Vec::new();
    while at + 8 <= arsc.len() {
        let size = u32_at(arsc, at + 4)? as usize;
        if size < 8 || at + size > arsc.len() {
            return Err(format!("resources.arsc: bad chunk size at {at}"));
        }
        out.push((u16_at(arsc, at)?, at, size));
        at += size;
    }
    Ok(out)
}

fn package(arsc: &[u8]) -> Result<(usize, usize), String> {
    let packages: Vec<_> = chunks(arsc)?
        .into_iter()
        .filter(|c| c.0 == RES_TABLE_PACKAGE)
        .collect();
    match packages[..] {
        [(_, at, size)] => Ok((at, size)),
        _ => Err(format!(
            "resources.arsc has {} packages, not one",
            packages.len()
        )),
    }
}

pub fn package_name(arsc: &[u8]) -> Result<String, String> {
    let (at, _) = package(arsc)?;
    let units = (0..NAME_UNITS)
        .map(|i| u16_at(arsc, at + NAME_AT + 2 * i))
        .take_while(|u| *u != Ok(0))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(String::from_utf16_lossy(&units))
}

pub fn set_package_name(arsc: &mut [u8], name: &str) -> Result<(), String> {
    let (at, _) = package(arsc)?;
    let units: Vec<u16> = name.encode_utf16().collect();
    if units.len() >= NAME_UNITS {
        return Err(format!(
            "package name {name} is too long for resources.arsc"
        ));
    }
    let field = &mut arsc[at + NAME_AT..at + NAME_AT + 2 * NAME_UNITS];
    field.fill(0);
    for (i, u) in units.iter().enumerate() {
        field[2 * i..2 * i + 2].copy_from_slice(&u.to_le_bytes());
    }
    Ok(())
}

/// Every `mipmap/ic_launcher*` PNG, in every configuration: (file, resource
/// name), such as `("res/9w.png", "ic_launcher")`.
pub fn launcher_icons(arsc: &[u8]) -> Result<Vec<(String, String)>, String> {
    let all = chunks(arsc)?;
    let (_, pool_at, pool_size) = *all
        .iter()
        .find(|c| c.0 == RES_STRING_POOL)
        .ok_or("resources.arsc has no strings")?;
    let values = decode_pool(&arsc[pool_at..pool_at + pool_size])?;
    let (at, size) = package(arsc)?;
    let pkg = &arsc[at..at + size];
    let types = decode_pool(
        pkg.get(u32_at(pkg, 268)? as usize..)
            .ok_or("bad type strings")?,
    )?;
    let keys = decode_pool(
        pkg.get(u32_at(pkg, 276)? as usize..)
            .ok_or("bad key strings")?,
    )?;
    let mut files = Vec::new();
    let mut p = usize::from(u16_at(pkg, 2)?);
    while p + 8 <= pkg.len() {
        let size = u32_at(pkg, p + 4)? as usize;
        if size < 8 || p + size > pkg.len() {
            return Err(format!("resources.arsc: bad package chunk at {p}"));
        }
        let chunk = &pkg[p..p + size];
        p += size;
        if u16_at(chunk, 0)? != RES_TABLE_TYPE {
            continue;
        }
        let (id, flags) = match chunk.get(8..10) {
            Some(&[id, flags]) => (usize::from(id), flags),
            _ => return Err("resources.arsc: type chunk cut short".into()),
        };
        if types.get(id.wrapping_sub(1)).map(String::as_str) != Some("mipmap") {
            continue;
        }
        if flags != 0 {
            // Sparse or 16-bit offsets: template drift; fail loudly in CI.
            return Err(format!(
                "resources.arsc: unsupported type flags {:#x}",
                flags
            ));
        }
        let header = usize::from(u16_at(chunk, 2)?);
        let entries = u32_at(chunk, 16)? as usize;
        for i in 0..u32_at(chunk, 12)? as usize {
            let offset = u32_at(chunk, header + 4 * i)?;
            if offset == u32::MAX {
                continue;
            }
            let e = entries + offset as usize;
            let flags = u16_at(chunk, e + 2)?;
            if flags & ENTRY_COMPACT != 0 {
                return Err("resources.arsc: unsupported compact entries".into());
            }
            let key = keys
                .get(u32_at(chunk, e + 4)? as usize)
                .ok_or("bad resource key")?;
            let value = e + usize::from(u16_at(chunk, e)?);
            if flags & ENTRY_COMPLEX != 0
                || !key.starts_with("ic_launcher")
                || chunk.get(value + 3) != Some(&TYPE_STRING)
            {
                continue;
            }
            let file = values
                .get(u32_at(chunk, value + 4)? as usize)
                .ok_or("bad resource value")?;
            if file.ends_with(".png") {
                files.push((file.clone(), key.clone()));
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}
