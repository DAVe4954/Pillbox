//! Updates: reading GitHub's answer about the newest release, comparing versions, and checking
//! a downloaded installer against the SHA-256 GitHub publishes for it. No network here.

use serde_json::Value;

/// The repository Pillbox is published from.
pub const REPO: &str = "DAVe4954/Pillbox";
/// GitHub's API for the newest (non-draft, non-pre-release) release.
pub const LATEST_URL: &str = "https://api.github.com/repos/DAVe4954/Pillbox/releases/latest";
/// Installers are only ever downloaded from under this address.
pub const DOWNLOAD_PREFIX: &str = "https://github.com/DAVe4954/Pillbox/releases/download/";

/// A newer release and its installer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// "0.1.5" (without the "v").
    pub version: String,
    /// The installer's download address (under `DOWNLOAD_PREFIX`).
    pub installer_url: String,
    /// The installer's file name, "Pillbox-Setup-0.1.5.exe".
    pub file_name: String,
    /// Its SHA-256 as 64 lower-case hex digits, when GitHub gives one.
    pub sha256: Option<String>,
    /// The release page, for people who want to read what changed.
    pub page: String,
}

/// "v0.1.5" or "0.1.5" as numbers; `None` for anything else.
pub fn parse_version(text: &str) -> Option<Vec<u64>> {
    let t = text.trim().trim_start_matches(['v', 'V']);
    // "0.1.5-beta" counts as 0.1.5 for ordering; pre-releases are not offered anyway.
    let core = t.split(['-', '+']).next()?;
    let parts: Option<Vec<u64>> = core.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty() && p.len() <= 4)
}

/// `candidate` is a later version than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

/// The release in GitHub's answer if it is newer than `current` and has a Windows installer
/// under the expected address. Drafts and pre-releases are ignored.
pub fn newer_release(json: &str, current: &str) -> Option<Release> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("draft").and_then(Value::as_bool) == Some(true)
        || v.get("prerelease").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let tag = v.get("tag_name")?.as_str()?;
    if !is_newer(tag, current) {
        return None;
    }
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let asset = v.get("assets")?.as_array()?.iter().find(|a| {
        a.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.starts_with("Pillbox-Setup") && n.ends_with(".exe"))
    })?;
    let file_name = asset.get("name")?.as_str()?.to_string();
    let installer_url = asset.get("browser_download_url")?.as_str()?.to_string();
    if !installer_url.starts_with(DOWNLOAD_PREFIX)
        || file_name.contains(['/', '\\'])
        || file_name.contains("..")
    {
        return None;
    }
    let sha256 = asset
        .get("digest")
        .and_then(Value::as_str)
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_ascii_lowercase)
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()));
    let page = v
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("https://github.com/"))
        .map_or_else(
            || format!("https://github.com/{REPO}/releases"),
            str::to_string,
        );
    Some(Release {
        version,
        installer_url,
        file_name,
        sha256,
        page,
    })
}

/// SHA-256 of `data` as 64 lower-case hex digits (FIPS 180-4).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("v0.1.5", "0.1.4"));
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("0.1.10", "0.1.9"), "not compared as text");
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("v0.1.4", "0.1.4"));
        assert!(!is_newer("0.1.3", "0.1.4"));
        assert!(!is_newer("0.1.4.0", "0.1.4"));
        assert!(!is_newer("latest", "0.1.4"));
        assert_eq!(parse_version("v1.2.3-beta"), Some(vec![1, 2, 3]));
    }

    fn answer(tag: &str, url: &str, digest: &str) -> String {
        format!(
            r#"{{ "tag_name": "{tag}", "draft": false, "prerelease": false,
                 "html_url": "https://github.com/DAVe4954/Pillbox/releases/tag/{tag}",
                 "assets": [
                   {{ "name": "notes.txt", "browser_download_url": "{DOWNLOAD_PREFIX}{tag}/notes.txt" }},
                   {{ "name": "Pillbox-Setup-0.1.5.exe", "browser_download_url": "{url}",
                      "digest": "{digest}" }} ] }}"#
        )
    }

    #[test]
    fn a_newer_release_with_an_installer_is_offered() {
        let hash = "C723C0C915AEA6721128A4C403751E48DD47181ECA3411328F3AA8C03A5B86E3";
        let url = format!("{DOWNLOAD_PREFIX}v0.1.5/Pillbox-Setup-0.1.5.exe");
        let r = newer_release(&answer("v0.1.5", &url, &format!("sha256:{hash}")), "0.1.4");
        let Some(r) = r else {
            panic!("offered");
        };
        assert_eq!(r.version, "0.1.5");
        assert_eq!(r.file_name, "Pillbox-Setup-0.1.5.exe");
        assert_eq!(r.installer_url, url);
        assert_eq!(
            r.sha256.as_deref(),
            Some(hash.to_ascii_lowercase().as_str())
        );
        assert!(r.page.ends_with("/tag/v0.1.5"));
        // The same version, an older one, or a draft: nothing to offer.
        assert!(newer_release(&answer("v0.1.4", &url, ""), "0.1.4").is_none());
        assert!(newer_release(&answer("v0.1.3", &url, ""), "0.1.4").is_none());
        let draft = answer("v0.1.5", &url, "").replace(r#""draft": false"#, r#""draft": true"#);
        assert!(newer_release(&draft, "0.1.4").is_none());
        // No digest is fine (older GitHub answers have none).
        let r = newer_release(&answer("v0.1.5", &url, ""), "0.1.4");
        assert!(r.is_some_and(|r| r.sha256.is_none()));
    }

    #[test]
    fn an_installer_from_anywhere_else_is_refused() {
        for url in [
            "https://example.com/Pillbox-Setup-0.1.5.exe",
            "http://github.com/DAVe4954/Pillbox/releases/download/v0.1.5/x.exe",
            "https://github.com/someone/Pillbox/releases/download/v0.1.5/x.exe",
        ] {
            assert!(
                newer_release(&answer("v0.1.5", url, ""), "0.1.4").is_none(),
                "{url}"
            );
        }
        assert!(newer_release("not json", "0.1.4").is_none());
    }

    #[test]
    fn sha256_matches_the_standard_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // A million 'a's crosses many blocks.
        assert_eq!(
            sha256_hex(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }
}
