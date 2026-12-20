//! Signs Pillbox's installer, so the updater in Pillbox can tell it from anyone else's.
//!
//! ```text
//! release-sign keygen <key file>                        make a key (once, ever)
//! release-sign sign <key file> <installer> <version>    writes <installer>.sig
//! release-sign verify <installer> <version>             checks <installer>.sig
//! ```
//!
//! The key file is secret: whoever has it can make updates every Pillbox installs. It belongs
//! outside the repository, with a backup. Its public half is `pillbox_core::update::PUBLIC_KEY`.

use std::{fs, io::Write, process::ExitCode};

use pillbox_core::{phone::hex, update};
use ring::{
    rand::SystemRandom,
    signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey},
};

fn message(installer: &str, version: &str) -> Result<String, String> {
    let bytes = fs::read(installer).map_err(|e| format!("{installer}: {e}"))?;
    Ok(update::signed_message(version, &update::sha256_hex(&bytes)))
}

fn keygen(path: &str) -> Result<(), String> {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| "no random numbers from Windows")?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| e.to_string())?;
    // `create_new`: never write over a key. Losing it means no more updates for anyone.
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(pkcs8.as_ref()))
        .map_err(|e| format!("{path}: {e}"))?;
    println!("{}", hex(pair.public_key().as_ref()));
    Ok(())
}

fn sign(key: &str, installer: &str, version: &str) -> Result<(), String> {
    let pkcs8 = fs::read(key).map_err(|e| format!("{key}: {e}"))?;
    let pair = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|e| format!("{key}: {e}"))?;
    if hex(pair.public_key().as_ref()) != update::PUBLIC_KEY {
        return Err("this is not the key Pillbox checks updates with".into());
    }
    let signature = hex(pair.sign(message(installer, version)?.as_bytes()).as_ref());
    let out = format!("{installer}{}", update::SIGNATURE_SUFFIX);
    fs::write(&out, signature + "\n").map_err(|e| format!("{out}: {e}"))?;
    verify(installer, version)
}

fn verify(installer: &str, version: &str) -> Result<(), String> {
    let path = format!("{installer}{}", update::SIGNATURE_SUFFIX);
    let text = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let signature = update::unhex::<64>(&text).ok_or("not a signature file")?;
    let key = update::unhex::<32>(update::PUBLIC_KEY).ok_or("bad public key")?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message(installer, version)?.as_bytes(), &signature)
        .map_err(|_| "the signature is wrong")?;
    println!("signature good: {path} (version {version})");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["keygen", key] => keygen(key),
        ["sign", key, installer, version] => sign(key, installer, version),
        ["verify", installer, version] => verify(installer, version),
        _ => Err("usage: release-sign keygen|sign|verify (see the top of main.rs)".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("release-sign: {e}");
            ExitCode::FAILURE
        }
    }
}
