//! The torrent id a magnet link names, as qBittorrent keys it: the v1 info
//! hash, or the first 20 bytes of the v2 hash for a v2-only torrent.

/// Lowercase 40-hex id, or `None` when the link names no torrent.
#[must_use]
pub fn info_hash_of_magnet(uri: &str) -> Option<String> {
    let query = uri.strip_prefix("magnet:?")?;
    let topics: Vec<String> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| *key == "xt" || key.starts_with("xt."))
        .map(|(_, value)| percent_decode(value).to_ascii_lowercase())
        .collect();
    let v1 = topics.iter().find_map(|topic| {
        let hash = topic.strip_prefix("urn:btih:")?;
        match hash.len() {
            40 if hash.bytes().all(|b| b.is_ascii_hexdigit()) => Some(hash.to_owned()),
            32 => base32(hash).map(hex::encode),
            _ => None,
        }
    });
    v1.or_else(|| {
        topics.iter().find_map(|topic| {
            let multihash = topic.strip_prefix("urn:btmh:1220")?;
            (multihash.len() == 64 && multihash.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| multihash[..40].to_owned())
        })
    })
}

/// The link's `dn`, the name to show before the metadata arrives.
#[must_use]
pub fn display_name_of_magnet(uri: &str) -> Option<String> {
    let query = uri.strip_prefix("magnet:?")?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == "dn")
        .map(|(_, value)| percent_decode(&value.replace('+', " ")))
        .filter(|name| !name.is_empty())
}

/// RFC 4648 base32 of exactly 20 bytes, case-insensitive.
fn base32(text: &str) -> Option<Vec<u8>> {
    let mut bits: u64 = 0;
    let mut width = 0;
    let mut out = Vec::with_capacity(20);
    for c in text.bytes() {
        let value = match c.to_ascii_uppercase() {
            letter @ b'A'..=b'Z' => letter - b'A',
            digit @ b'2'..=b'7' => digit - b'2' + 26,
            _ => return None,
        };
        bits = (bits << 5) | u64::from(value);
        width += 5;
        if width >= 8 {
            width -= 8;
            out.push(u8::try_from((bits >> width) & 0xff).ok()?);
        }
    }
    (out.len() == 20).then_some(out)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = value.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{display_name_of_magnet, info_hash_of_magnet};

    const BUNNY: &str = "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";

    #[test]
    fn magnet_hex_and_base32_give_the_same_hash() {
        let hex = format!(
            "magnet:?xt=urn:btih:{}&dn=Big+Buck+Bunny",
            BUNNY.to_uppercase()
        );
        let base32 = "magnet:?dn=Big+Buck+Bunny&xt=urn%3Abtih%3A3WBFL3G4PSSV7MF37AJSHWDQMLNR63I4";

        assert_eq!(info_hash_of_magnet(&hex).as_deref(), Some(BUNNY));
        assert_eq!(info_hash_of_magnet(base32).as_deref(), Some(BUNNY));
    }

    #[test]
    fn magnet_v2_only_uses_the_first_20_bytes() {
        let v2 = "caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e";

        let only = info_hash_of_magnet(&format!("magnet:?xt=urn:btmh:1220{v2}"));
        let hybrid =
            info_hash_of_magnet(&format!("magnet:?xt=urn:btmh:1220{v2}&xt=urn:btih:{BUNNY}"));

        assert_eq!(only.as_deref(), Some(&v2[..40]));
        assert_eq!(
            hybrid.as_deref(),
            Some(BUNNY),
            "a hybrid link is keyed by its v1 hash"
        );
    }

    #[test]
    fn magnet_without_xt_is_none() {
        assert_eq!(info_hash_of_magnet("magnet:?dn=nothing"), None);
    }

    #[test]
    fn display_name_decodes_plus_and_percent() {
        let uri = "magnet:?xt=urn:btih:00&dn=Big+Buck%20Bunny%2B";
        assert_eq!(
            display_name_of_magnet(uri).as_deref(),
            Some("Big Buck Bunny+")
        );
        assert_eq!(display_name_of_magnet("magnet:?xt=urn:btih:00"), None);
        assert_eq!(info_hash_of_magnet("magnet:?xt=urn:btih:nothex"), None);
        assert_eq!(info_hash_of_magnet("https://example.com/a.torrent"), None);
    }
}
