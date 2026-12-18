//! The torrent id of a `.torrent` file, without decoding the whole file:
//! the hash of the raw bytes of its `info` dictionary.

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
    use super::{BencodeError, info_hash_of_file};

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
}
