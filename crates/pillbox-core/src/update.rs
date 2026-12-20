//! Updates: reading GitHub's answer about the newest release, comparing versions, and what an
//! installer's signature covers. No network here. Also SHA-256 and HMAC, which the local
//! script API uses too.

use serde_json::Value;

/// The repository Pillbox is published from.
pub const REPO: &str = "DAVe4954/Pillbox";
/// GitHub's API for the newest (non-draft, non-pre-release) release.
pub const LATEST_URL: &str = "https://api.github.com/repos/DAVe4954/Pillbox/releases/latest";
/// Installers are only ever downloaded from under this address.
pub const DOWNLOAD_PREFIX: &str = "https://github.com/DAVe4954/Pillbox/releases/download/";

/// The public half of the key every installer is signed with (Ed25519). The private half is
/// only on the release PC, never on GitHub, so whoever takes over the GitHub page still cannot
/// make Pillbox run an installer. Changing it cuts off every Pillbox installed before.
pub const PUBLIC_KEY: &str = "9d73b40eea40451f3877c5768c0546e19f706a9148b699ec441c10312cab53b5";
/// The signature lies next to the installer, under the same name with this added.
pub const SIGNATURE_SUFFIX: &str = ".sig";

/// What is signed: the version as well as the file, so an old installer (with a true signature)
/// cannot be offered as a new version.
pub fn signed_message(version: &str, installer_sha256: &str) -> String {
    format!("pillbox-update-v1\n{version}\n{installer_sha256}\n")
}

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
    /// Where its signature is; without one it is not installed.
    pub signature_url: Option<String>,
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
    // The version names the file that is saved and started: digits and dots only.
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let file_name = format!("Pillbox-Setup-{version}.exe");
    let signature_name = format!("{file_name}{SIGNATURE_SUFFIX}");
    let assets = v.get("assets")?.as_array()?;
    let named = |name: &str| {
        assets
            .iter()
            .find(|a| a.get("name").and_then(Value::as_str) == Some(name))
    };
    let url_of = |a: &Value| {
        a.get("browser_download_url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with(DOWNLOAD_PREFIX))
            .map(str::to_string)
    };
    let asset = named(&file_name)?;
    let installer_url = url_of(asset)?;
    let signature_url = named(&signature_name).and_then(url_of);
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
        signature_url,
        page,
    })
}

/// SHA-256 of `data` as 64 lower-case hex digits.
pub fn sha256_hex(data: &[u8]) -> String {
    crate::phone::hex(&sha256(data))
}

/// HMAC-SHA-256 of `message` under `key` (RFC 2104), as 64 lower-case hex digits.
pub fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let mut block = [0u8; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let keyed = |pad: u8, data: &[u8]| {
        let mut m: Vec<u8> = block.iter().map(|b| b ^ pad).collect();
        m.extend_from_slice(data);
        sha256(&m)
    };
    crate::phone::hex(&keyed(0x5c, &keyed(0x36, message)))
}

/// `2 * N` hex digits as bytes; `None` for anything else.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let t = text.trim().as_bytes();
    if t.len() != N * 2 {
        return None;
    }
    let digit = |b: u8| char::from(b).to_digit(16);
    let mut out = [0u8; N];
    for (o, pair) in out.iter_mut().zip(t.as_chunks::<2>().0) {
        *o = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
    }
    Some(out)
}

/// SHA-256 of `data` (FIPS 180-4).
fn sha256(data: &[u8]) -> [u8; 32] {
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
    let mut out = [0u8; 32];
    for (bytes, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *bytes = word.to_be_bytes();
    }
    out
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
        // No signature in the release: offered, but the updater will refuse to install it.
        assert_eq!(r.signature_url, None);
        // No digest is fine (older GitHub answers have none).
        let r = newer_release(&answer("v0.1.5", &url, ""), "0.1.4");
        assert!(r.is_some_and(|r| r.sha256.is_none()));
    }

    #[test]
    fn the_signature_belongs_to_the_installer_of_that_version() {
        let url = format!("{DOWNLOAD_PREFIX}v0.1.5/Pillbox-Setup-0.1.5.exe");
        let with = |name: &str, sig_url: &str| {
            let sig = format!(
                r#""assets": [ {{ "name": "{name}", "browser_download_url": "{sig_url}" }},"#
            );
            let json = answer("v0.1.5", &url, "").replace(r#""assets": ["#, &sig);
            newer_release(&json, "0.1.4").and_then(|r| r.signature_url)
        };
        let good = format!("{url}.sig");
        assert_eq!(
            with("Pillbox-Setup-0.1.5.exe.sig", &good),
            Some(good.clone())
        );
        assert_eq!(with("Pillbox-Setup-0.1.4.exe.sig", &good), None);
        assert_eq!(
            with("Pillbox-Setup-0.1.5.exe.sig", "https://example.com/x.sig"),
            None
        );
        // The installer must carry the release's own version.
        assert!(newer_release(&answer("v0.1.6", &url, ""), "0.1.4").is_none());
        assert!(newer_release(&answer("v0.1.5-x", &url, ""), "0.1.4").is_none());
        // Version and file are both part of what is signed.
        assert_ne!(signed_message("0.1.5", "aa"), signed_message("0.1.6", "aa"));
        assert_ne!(signed_message("0.1.5", "aa"), signed_message("0.1.5", "ab"));
        assert!(unhex::<32>(PUBLIC_KEY).is_some());
    }

    #[test]
    fn hex_and_hmac() {
        assert_eq!(unhex::<3>(" 00fF1a\n"), Some([0, 255, 26]));
        assert_eq!(unhex::<3>("00ff1"), None);
        assert_eq!(unhex::<3>("00ff1g"), None);
        // RFC 4231, test cases 2 and 6 (a key longer than a block).
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hmac_sha256_hex(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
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
