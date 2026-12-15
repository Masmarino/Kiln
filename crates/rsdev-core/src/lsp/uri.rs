//! Conversion entre chemins et URI `file://`.

use std::path::{Path, PathBuf};

pub fn from_path(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

pub fn to_path(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut i = 0;
    while i < encoded.len() {
        let escaped = (encoded[i] == b'%')
            .then(|| std::str::from_utf8(encoded.get(i + 1..i + 3)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(escaped.unwrap_or(encoded[i]));
        i += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_with_spaces_and_accents_round_trip() {
        let path = Path::new("/a b/été#.rs");
        assert_eq!(from_path(path), "file:///a%20b/%C3%A9t%C3%A9%23.rs");
        assert_eq!(to_path(&from_path(path)).unwrap(), path);
        assert_eq!(to_path("https://x"), None);
    }
}
