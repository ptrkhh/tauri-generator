//! Android binary XML (the compiled `AndroidManifest.xml`): decode it into
//! string-valued events, and encode events back with a fresh string pool.
//!
//! Encoding never reuses the template's string indices, so edits can add or
//! change strings freely. The rules Android's parser relies on are kept:
//! attribute names that have resource IDs come first in the pool, in the
//! order of the resource map, and each element's attributes are sorted by
//! resource ID.

use std::collections::HashMap;

const RES_STRING_POOL: u16 = 0x0001;
const RES_XML: u16 = 0x0003;
const RES_XML_START_NAMESPACE: u16 = 0x0100;
const RES_XML_END_NAMESPACE: u16 = 0x0101;
const RES_XML_START_ELEMENT: u16 = 0x0102;
const RES_XML_END_ELEMENT: u16 = 0x0103;
const RES_XML_CDATA: u16 = 0x0104;
const RES_XML_RESOURCE_MAP: u16 = 0x0180;

const UTF8_FLAG: u32 = 1 << 8;
const NONE: u32 = u32::MAX;

/// `Res_value::TYPE_STRING`: the value's data is a string-pool index.
pub const TYPE_STRING: u8 = 0x03;
/// `Res_value::TYPE_INT_DEC`.
pub const TYPE_INT_DEC: u8 = 0x10;

/// A typed attribute value. Strings are kept as text; everything else
/// (references, integers, booleans, flags) as its raw type and data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Typed { data_type: u8, data: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attr {
    pub ns: Option<String>,
    pub name: String,
    /// The attribute's resource ID (`android:*` attributes have one).
    pub res_id: Option<u32>,
    /// The raw text aapt2 kept, if any.
    pub raw: Option<String>,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    StartNs {
        line: u32,
        prefix: Option<String>,
        uri: String,
    },
    EndNs {
        line: u32,
        prefix: Option<String>,
        uri: String,
    },
    Start {
        line: u32,
        ns: Option<String>,
        name: String,
        attrs: Vec<Attr>,
    },
    End {
        line: u32,
        ns: Option<String>,
        name: String,
    },
    Cdata {
        line: u32,
        text: String,
        value: Value,
    },
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| format!("binary XML is cut short at {at}"))
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| format!("binary XML is cut short at {at}"))
}

pub(crate) fn decode_pool(chunk: &[u8]) -> Result<Vec<String>, String> {
    let header = u16_at(chunk, 2)? as usize;
    let count = u32_at(chunk, 8)? as usize;
    let flags = u32_at(chunk, 16)?;
    let start = u32_at(chunk, 20)? as usize;
    let utf8 = flags & UTF8_FLAG != 0;
    // The count is untrusted: each string needs at least a 4-byte offset.
    let mut out = Vec::with_capacity(count.min(chunk.len() / 4));
    for i in 0..count {
        let mut at = start + u32_at(chunk, header + 4 * i)? as usize;
        if utf8 {
            // UTF-16 length, then UTF-8 length; each 1 or 2 bytes.
            // The UTF-16 length (skipped), then the UTF-8 length; each is
            // one byte, or two when the first has its high bit set.
            let mut length = || -> Result<usize, String> {
                let byte = |at: usize| chunk.get(at).copied().ok_or("string pool is cut short");
                let first = byte(at)? as usize;
                at += 1;
                if first & 0x80 == 0 {
                    return Ok(first);
                }
                let second = byte(at)? as usize;
                at += 1;
                Ok(((first & 0x7f) << 8) | second)
            };
            length()?;
            let len = length()?;
            let bytes = chunk.get(at..at + len).ok_or("string pool is cut short")?;
            out.push(String::from_utf8_lossy(bytes).into_owned());
        } else {
            let mut len = u16_at(chunk, at)? as usize;
            at += 2;
            if len & 0x8000 != 0 {
                len = ((len & 0x7fff) << 16) | u16_at(chunk, at)? as usize;
                at += 2;
            }
            let units = (0..len)
                .map(|k| u16_at(chunk, at + 2 * k))
                .collect::<Result<Vec<_>, _>>()?;
            out.push(String::from_utf16_lossy(&units));
        }
    }
    Ok(out)
}

/// Decode a compiled XML file into events.
pub fn decode(bytes: &[u8]) -> Result<Vec<Event>, String> {
    if u16_at(bytes, 0)? != RES_XML {
        return Err("not Android binary XML".into());
    }
    let total = (u32_at(bytes, 4)? as usize).min(bytes.len());
    let mut at = u16_at(bytes, 2)? as usize;
    let mut pool = Vec::new();
    let mut ids: Vec<u32> = Vec::new();
    let mut events = Vec::new();
    let s = |pool: &Vec<String>, index: u32| -> Result<Option<String>, String> {
        if index == NONE {
            return Ok(None);
        }
        pool.get(index as usize)
            .cloned()
            .map(Some)
            .ok_or_else(|| format!("string index {index} is outside the pool"))
    };
    while at + 8 <= total {
        let kind = u16_at(bytes, at)?;
        let size = u32_at(bytes, at + 4)? as usize;
        if size < 8 || at + size > total {
            return Err(format!("bad chunk size {size} at {at}"));
        }
        let chunk = &bytes[at..at + size];
        let header = u16_at(chunk, 2)? as usize;
        let line = if (RES_XML_START_NAMESPACE..=RES_XML_CDATA).contains(&kind) {
            u32_at(chunk, 8)?
        } else {
            0
        };
        let ext = header;
        match kind {
            RES_STRING_POOL => pool = decode_pool(chunk)?,
            RES_XML_RESOURCE_MAP => {
                ids = (header..size)
                    .step_by(4)
                    .map(|o| u32_at(chunk, o))
                    .collect::<Result<_, _>>()?;
            }
            RES_XML_START_NAMESPACE | RES_XML_END_NAMESPACE => {
                let prefix = s(&pool, u32_at(chunk, ext)?)?;
                let uri = s(&pool, u32_at(chunk, ext + 4)?)?.unwrap_or_default();
                events.push(if kind == RES_XML_START_NAMESPACE {
                    Event::StartNs { line, prefix, uri }
                } else {
                    Event::EndNs { line, prefix, uri }
                });
            }
            RES_XML_START_ELEMENT => {
                let ns = s(&pool, u32_at(chunk, ext)?)?;
                let name = s(&pool, u32_at(chunk, ext + 4)?)?.ok_or("element without a name")?;
                let attr_start = u16_at(chunk, ext + 8)? as usize;
                let attr_size = u16_at(chunk, ext + 10)? as usize;
                let count = u16_at(chunk, ext + 12)? as usize;
                let mut attrs = Vec::with_capacity(count.min(chunk.len() / 20));
                for k in 0..count {
                    let a = ext + attr_start + k * attr_size;
                    let name_index = u32_at(chunk, a + 4)?;
                    let data_type = chunk.get(a + 15).copied().ok_or("attribute is cut short")?;
                    let data = u32_at(chunk, a + 16)?;
                    attrs.push(Attr {
                        ns: s(&pool, u32_at(chunk, a)?)?,
                        name: s(&pool, name_index)?.ok_or("attribute without a name")?,
                        res_id: ids.get(name_index as usize).copied(),
                        raw: s(&pool, u32_at(chunk, a + 8)?)?,
                        value: if data_type == TYPE_STRING {
                            Value::Str(s(&pool, data)?.unwrap_or_default())
                        } else {
                            Value::Typed { data_type, data }
                        },
                    });
                }
                events.push(Event::Start {
                    line,
                    ns,
                    name,
                    attrs,
                });
            }
            RES_XML_END_ELEMENT => events.push(Event::End {
                line,
                ns: s(&pool, u32_at(chunk, ext)?)?,
                name: s(&pool, u32_at(chunk, ext + 4)?)?.ok_or("element without a name")?,
            }),
            RES_XML_CDATA => {
                let text = s(&pool, u32_at(chunk, ext)?)?.unwrap_or_default();
                let data_type = chunk.get(ext + 7).copied().ok_or("CDATA is cut short")?;
                let data = u32_at(chunk, ext + 8)?;
                let value = if data_type == TYPE_STRING {
                    Value::Str(s(&pool, data)?.unwrap_or_default())
                } else {
                    Value::Typed { data_type, data }
                };
                events.push(Event::Cdata { line, text, value });
            }
            other => return Err(format!("unknown binary XML chunk 0x{other:04x}")),
        }
        at += size;
    }
    Ok(events)
}

/// The string pool being built: resource-ID names first, then the rest.
#[derive(Default)]
struct Pool {
    strings: Vec<String>,
    ids: Vec<u32>,
    with_id: HashMap<(String, u32), u32>,
    plain: HashMap<String, u32>,
}

impl Pool {
    fn plain(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.plain.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_owned());
        self.plain.insert(s.to_owned(), i);
        i
    }
    fn opt(&mut self, s: &Option<String>) -> u32 {
        s.as_deref().map_or(NONE, |s| self.plain(s))
    }
    fn encode(&self) -> Vec<u8> {
        let header = 28usize;
        let mut offsets = Vec::new();
        let mut data = Vec::new();
        for s in &self.strings {
            offsets.push(data.len() as u32);
            let units: Vec<u16> = s.encode_utf16().collect();
            if units.len() > 0x7fff {
                data.extend_from_slice(&((0x8000 | (units.len() >> 16)) as u16).to_le_bytes());
            }
            data.extend_from_slice(
                &(units.len() as u16 & if units.len() > 0x7fff { 0xffff } else { 0x7fff })
                    .to_le_bytes(),
            );
            for u in units {
                data.extend_from_slice(&u.to_le_bytes());
            }
            data.extend_from_slice(&[0, 0]);
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let start = header + 4 * offsets.len();
        let size = start + data.len();
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&RES_STRING_POOL.to_le_bytes());
        out.extend_from_slice(&(header as u16).to_le_bytes());
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&(self.strings.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // styles
        out.extend_from_slice(&0u32.to_le_bytes()); // flags: UTF-16, unsorted
        out.extend_from_slice(&(start as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // styles start
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        out.extend_from_slice(&data);
        out
    }
}

fn node(out: &mut Vec<u8>, kind: u16, line: u32, ext: &[u8]) {
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&((16 + ext.len()) as u32).to_le_bytes());
    out.extend_from_slice(&line.to_le_bytes());
    out.extend_from_slice(&NONE.to_le_bytes()); // comment
    out.extend_from_slice(ext);
}

fn value_bytes(pool: &mut Pool, value: &Value) -> [u8; 8] {
    let (data_type, data) = match value {
        Value::Str(s) => (TYPE_STRING, pool.plain(s)),
        Value::Typed { data_type, data } => (*data_type, *data),
    };
    let mut b = [0u8; 8];
    b[0..2].copy_from_slice(&8u16.to_le_bytes());
    b[3] = data_type;
    b[4..8].copy_from_slice(&data.to_le_bytes());
    b
}

/// Encode events as a compiled XML file.
pub fn encode(events: &[Event]) -> Vec<u8> {
    let mut pool = Pool::default();
    // Resource-ID attribute names first, so their indices match the map.
    for event in events {
        if let Event::Start { attrs, .. } = event {
            for a in attrs {
                if let Some(id) = a.res_id {
                    let key = (a.name.clone(), id);
                    if !pool.with_id.contains_key(&key) {
                        let i = pool.strings.len() as u32;
                        pool.strings.push(a.name.clone());
                        pool.ids.push(id);
                        pool.with_id.insert(key, i);
                    }
                }
            }
        }
    }
    let mut body = Vec::new();
    for event in events {
        match event {
            Event::StartNs { line, prefix, uri } | Event::EndNs { line, prefix, uri } => {
                let kind = if matches!(event, Event::StartNs { .. }) {
                    RES_XML_START_NAMESPACE
                } else {
                    RES_XML_END_NAMESPACE
                };
                let mut ext = Vec::new();
                ext.extend_from_slice(&pool.opt(prefix).to_le_bytes());
                ext.extend_from_slice(&pool.plain(uri).to_le_bytes());
                node(&mut body, kind, *line, &ext);
            }
            Event::Start {
                line,
                ns,
                name,
                attrs,
            } => {
                let mut sorted: Vec<&Attr> = attrs.iter().collect();
                sorted.sort_by_key(|a| (a.res_id.is_none(), a.res_id.unwrap_or(0)));
                let index_of = |want: &str| {
                    sorted
                        .iter()
                        .position(|a| a.ns.is_none() && a.name == want)
                        .map_or(0u16, |i| i as u16 + 1)
                };
                let (id, class, style) = (index_of("id"), index_of("class"), index_of("style"));
                let mut ext = Vec::new();
                ext.extend_from_slice(&pool.opt(ns).to_le_bytes());
                ext.extend_from_slice(&pool.plain(name).to_le_bytes());
                for v in [20u16, 20, sorted.len() as u16, id, class, style] {
                    ext.extend_from_slice(&v.to_le_bytes());
                }
                for a in sorted {
                    let name_index = match a.res_id {
                        Some(id) => pool.with_id[&(a.name.clone(), id)],
                        None => pool.plain(&a.name),
                    };
                    ext.extend_from_slice(&pool.opt(&a.ns).to_le_bytes());
                    ext.extend_from_slice(&name_index.to_le_bytes());
                    // A string value keeps its text as the raw value too, as aapt2 does.
                    let raw = match (&a.raw, &a.value) {
                        (Some(raw), _) => pool.plain(raw),
                        (None, Value::Str(s)) => pool.plain(s),
                        _ => NONE,
                    };
                    ext.extend_from_slice(&raw.to_le_bytes());
                    ext.extend_from_slice(&value_bytes(&mut pool, &a.value));
                }
                node(&mut body, RES_XML_START_ELEMENT, *line, &ext);
            }
            Event::End { line, ns, name } => {
                let mut ext = Vec::new();
                ext.extend_from_slice(&pool.opt(ns).to_le_bytes());
                ext.extend_from_slice(&pool.plain(name).to_le_bytes());
                node(&mut body, RES_XML_END_ELEMENT, *line, &ext);
            }
            Event::Cdata { line, text, value } => {
                let mut ext = Vec::new();
                ext.extend_from_slice(&pool.plain(text).to_le_bytes());
                ext.extend_from_slice(&value_bytes(&mut pool, value));
                node(&mut body, RES_XML_CDATA, *line, &ext);
            }
        }
    }
    let strings = pool.encode();
    let mut map = Vec::new();
    map.extend_from_slice(&RES_XML_RESOURCE_MAP.to_le_bytes());
    map.extend_from_slice(&8u16.to_le_bytes());
    map.extend_from_slice(&((8 + 4 * pool.ids.len()) as u32).to_le_bytes());
    for id in &pool.ids {
        map.extend_from_slice(&id.to_le_bytes());
    }
    let size = 8 + strings.len() + map.len() + body.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&RES_XML.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&strings);
    out.extend_from_slice(&map);
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &[u8] = include_bytes!("../tests/fixtures/manifest.axml");

    #[test]
    fn decodes_a_real_manifest() {
        let events = decode(MANIFEST).unwrap();
        let Event::Start { name, attrs, .. } = events
            .iter()
            .find(|e| matches!(e, Event::Start { .. }))
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(name, "manifest");
        assert!(attrs
            .iter()
            .any(|a| a.name == "package" && matches!(a.value, Value::Str(_))));
        assert!(attrs
            .iter()
            .any(|a| a.name == "versionCode" && a.res_id == Some(0x0101021b)));
    }

    #[test]
    fn re_encoding_keeps_every_event() {
        let events = decode(MANIFEST).unwrap();
        let again = decode(&encode(&events)).unwrap();
        // Attribute order may change (sorted by resource ID); compare sorted.
        let norm = |events: Vec<Event>| -> Vec<Event> {
            events
                .into_iter()
                .map(|e| match e {
                    Event::Start {
                        line,
                        ns,
                        name,
                        mut attrs,
                    } => {
                        attrs.sort_by_key(|a| {
                            (a.res_id.is_none(), a.res_id.unwrap_or(0), a.name.clone())
                        });
                        // Encoding fills in the raw text of string values.
                        for a in &mut attrs {
                            if let (None, Value::Str(s)) = (&a.raw, &a.value) {
                                a.raw = Some(s.clone());
                            }
                        }
                        Event::Start {
                            line,
                            ns,
                            name,
                            attrs,
                        }
                    }
                    other => other,
                })
                .collect()
        };
        assert_eq!(norm(again), norm(events));
    }

    #[test]
    fn resource_id_names_lead_the_pool_in_map_order() {
        let events = vec![
            Event::StartNs {
                line: 1,
                prefix: Some("android".into()),
                uri: "http://schemas.android.com/apk/res/android".into(),
            },
            Event::Start {
                line: 1,
                ns: None,
                name: "x".into(),
                attrs: vec![
                    Attr {
                        ns: None,
                        name: "plain".into(),
                        res_id: None,
                        raw: None,
                        value: Value::Str("v".into()),
                    },
                    Attr {
                        ns: Some("http://schemas.android.com/apk/res/android".into()),
                        name: "label".into(),
                        res_id: Some(0x01010001),
                        raw: None,
                        value: Value::Str("L".into()),
                    },
                ],
            },
            Event::End {
                line: 1,
                ns: None,
                name: "x".into(),
            },
            Event::EndNs {
                line: 1,
                prefix: Some("android".into()),
                uri: "http://schemas.android.com/apk/res/android".into(),
            },
        ];
        let bytes = encode(&events);
        let decoded = decode(&bytes).unwrap();
        let Event::Start { attrs, .. } = &decoded[1] else {
            unreachable!()
        };
        assert_eq!(attrs[0].name, "label", "resource-ID attributes sort first");
        assert_eq!(attrs[0].res_id, Some(0x01010001));
        assert_eq!(attrs[1].res_id, None);
    }
}
