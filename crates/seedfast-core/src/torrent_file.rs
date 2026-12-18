//! The torrent id of a `.torrent` file, without decoding the whole file:
//! the hash of the raw bytes of its `info` dictionary.

use std::collections::BTreeMap;

use sha1::{Digest, Sha1};
use sha2::Sha256;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BencodeError {
    #[error("The torrent file ends too soon.")]
    Truncated,
    #[error("The torrent file is damaged near byte {0}.")]
    Invalid(usize),
    #[error("The torrent file has no info section.")]
    NoInfo,
}

/// Lowercase 40-hex id: SHA-1 of `info` for v1 and hybrid files, the first
/// 20 bytes of its SHA-256 for v2-only files (no `pieces` key).
///
/// # Errors
/// When the file is not bencode or has no `info` dictionary.
pub fn info_hash_of_file(bytes: &[u8]) -> Result<String, BencodeError> {
    let mut info = None;
    for_each_entry(bytes, 0, |key, start, end| {
        if key == b"info" {
            info = Some((start, end));
        }
    })?;
    let (start, end) = info.ok_or(BencodeError::NoInfo)?;
    let info = &bytes[start..end];
    let mut v1 = false;
    for_each_entry(info, 0, |key, _, _| v1 |= key == b"pieces")?;
    if v1 {
        Ok(hex::encode(Sha1::digest(info)))
    } else {
        Ok(hex::encode(&Sha256::digest(info)[..20]))
    }
}

/// How deep lists and dictionaries may nest before a file is refused.
const MAX_DEPTH: usize = 64;

/// A decoded bencode value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Dict(BTreeMap<Vec<u8>, Value>),
}

impl Value {
    /// The value under `key` when this is a dictionary.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Dict(entries) => entries.get(key.as_bytes()),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    /// The string when it is valid UTF-8.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        self.as_bytes()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
    }

    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }
}

/// Decodes the value at the start of `bytes`; anything after it is ignored.
///
/// # Errors
/// When the bytes are not bencode, end too soon or nest too deep.
pub fn decode(bytes: &[u8]) -> Result<Value, BencodeError> {
    decode_at(bytes, 0, 0).map(|(value, _)| value)
}

fn decode_at(bytes: &[u8], at: usize, depth: usize) -> Result<(Value, usize), BencodeError> {
    if depth > MAX_DEPTH {
        return Err(BencodeError::Invalid(at));
    }
    match bytes.get(at) {
        None => Err(BencodeError::Truncated),
        Some(b'i') => {
            let end = find(bytes, at + 1, b'e')?;
            let number = std::str::from_utf8(&bytes[at + 1..end])
                .ok()
                .and_then(|digits| digits.parse().ok())
                .ok_or(BencodeError::Invalid(at))?;
            Ok((Value::Int(number), end + 1))
        }
        Some(b'l') => {
            let mut items = Vec::new();
            let mut pos = at + 1;
            loop {
                match bytes.get(pos) {
                    None => return Err(BencodeError::Truncated),
                    Some(b'e') => return Ok((Value::List(items), pos + 1)),
                    Some(_) => {
                        let (item, end) = decode_at(bytes, pos, depth + 1)?;
                        items.push(item);
                        pos = end;
                    }
                }
            }
        }
        Some(b'd') => {
            let mut entries = BTreeMap::new();
            let mut pos = at + 1;
            loop {
                match bytes.get(pos) {
                    None => return Err(BencodeError::Truncated),
                    Some(b'e') => return Ok((Value::Dict(entries), pos + 1)),
                    Some(_) => {
                        let (key, start) = string(bytes, pos)?;
                        let (value, end) = decode_at(bytes, start + key.len(), depth + 1)?;
                        entries.insert(key.to_vec(), value);
                        pos = end;
                    }
                }
            }
        }
        Some(b'0'..=b'9') => {
            let (text, start) = string(bytes, at)?;
            Ok((Value::Bytes(text.to_vec()), start + text.len()))
        }
        Some(_) => Err(BencodeError::Invalid(at)),
    }
}

/// Calls `visit(key, value_start, value_end)` for each entry of the
/// dictionary at `at`.
fn for_each_entry(
    bytes: &[u8],
    at: usize,
    mut visit: impl FnMut(&[u8], usize, usize),
) -> Result<usize, BencodeError> {
    if bytes.get(at) != Some(&b'd') {
        return Err(BencodeError::Invalid(at));
    }
    let mut pos = at + 1;
    loop {
        match bytes.get(pos) {
            None => return Err(BencodeError::Truncated),
            Some(b'e') => return Ok(pos + 1),
            Some(_) => {
                let (key, key_start) = string(bytes, pos)?;
                let value_start = key_start + key.len();
                let value_end = skip(bytes, value_start)?;
                visit(key, value_start, value_end);
                pos = value_end;
            }
        }
    }
}

/// The end of the value at `at`.
fn skip(bytes: &[u8], at: usize) -> Result<usize, BencodeError> {
    match bytes.get(at) {
        None => Err(BencodeError::Truncated),
        Some(b'i') => {
            let end = find(bytes, at + 1, b'e')?;
            Ok(end + 1)
        }
        Some(b'l') => {
            let mut pos = at + 1;
            loop {
                match bytes.get(pos) {
                    None => return Err(BencodeError::Truncated),
                    Some(b'e') => return Ok(pos + 1),
                    Some(_) => pos = skip(bytes, pos)?,
                }
            }
        }
        Some(b'd') => for_each_entry(bytes, at, |_, _, _| {}),
        Some(b'0'..=b'9') => string(bytes, at).map(|(text, start)| start + text.len()),
        Some(_) => Err(BencodeError::Invalid(at)),
    }
}

/// The string at `at` and where it starts.
fn string(bytes: &[u8], at: usize) -> Result<(&[u8], usize), BencodeError> {
    let colon = find(bytes, at, b':')?;
    let len: usize = std::str::from_utf8(&bytes[at..colon])
        .ok()
        .and_then(|digits| digits.parse().ok())
        .ok_or(BencodeError::Invalid(at))?;
    let start = colon + 1;
    let end = start.checked_add(len).ok_or(BencodeError::Invalid(at))?;
    let text = bytes.get(start..end).ok_or(BencodeError::Truncated)?;
    Ok((text, start))
}

fn find(bytes: &[u8], from: usize, byte: u8) -> Result<usize, BencodeError> {
    bytes
        .get(from..)
        .and_then(|rest| rest.iter().position(|b| *b == byte))
        .map(|offset| from + offset)
        .ok_or(BencodeError::Truncated)
}

#[cfg(test)]
mod tests {
    use super::{BencodeError, Value, decode, info_hash_of_file};

    #[test]
    fn v2_only_files_use_truncated_sha256() {
        let file = b"d4:infod9:file treede12:meta versioni2e4:name1:aee";
        let info = b"d9:file treede12:meta versioni2e4:name1:ae";
        let expected = {
            use sha2::{Digest, Sha256};
            hex::encode(&Sha256::digest(info)[..20])
        };

        assert_eq!(info_hash_of_file(file).unwrap(), expected);
    }

    #[test]
    fn damaged_files_are_errors() {
        assert_eq!(
            info_hash_of_file(b"d4:infod6:pieces"),
            Err(BencodeError::Truncated)
        );
        assert_eq!(
            info_hash_of_file(b"d8:announce3:urle"),
            Err(BencodeError::NoInfo)
        );
        assert_eq!(info_hash_of_file(b"<html>"), Err(BencodeError::Invalid(0)));
        assert_eq!(
            info_hash_of_file(b"d4:info99999999999999999999999:xe"),
            Err(BencodeError::Invalid(7))
        );
    }

    #[test]
    fn decodes_nested_values() {
        let value = decode(b"d1:ai-3e1:bl3:one3:twoe1:cd1:xi0eee").unwrap();

        assert_eq!(value.get("a").and_then(Value::as_int), Some(-3));
        let items = value.get("b").and_then(Value::as_list).unwrap();
        assert_eq!(items[1].as_str(), Some("two"));
        assert_eq!(
            value
                .get("c")
                .and_then(|c| c.get("x"))
                .and_then(Value::as_int),
            Some(0)
        );
        assert_eq!(value.get("missing"), None);
    }

    #[test]
    fn damaged_or_too_deep_values_are_errors() {
        assert_eq!(decode(b"d1:ai3e"), Err(BencodeError::Truncated));
        assert_eq!(decode(b"ixe"), Err(BencodeError::Invalid(0)));
        assert_eq!(decode(b"x"), Err(BencodeError::Invalid(0)));
        let deep = [vec![b'l'; 1000], vec![b'e'; 1000]].concat();
        assert!(matches!(decode(&deep), Err(BencodeError::Invalid(_))));
    }
}
