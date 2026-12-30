//! Key generation + signing for the Phase 7 test flow, mirroring
//! `cargo tauri signer` line for line on the SAME library the CLI
//! itself is built on (tauri-cli 2.13.1's signer uses the
//! `minisign` crate v0.10; see tauri-cli's helpers/updater_signature.rs).
//! Key and signature files are byte-format identical to the CLI's:
//!   - private key file: base64(secret key box), mode 0600
//!   - public key file (`<key>.pub`): base64(public key box) —
//!     this string is what goes into tauri.conf.json `pubkey`
//!   - signature file (`<file>.sig`): base64(signature box) with
//!     trusted comment `timestamp:<unix>\tfile:<name>`
//! Exists because the full tauri-cli is a heavy build for this
//! box; the BrunoPC build signs inside `cargo tauri build` and
//! never uses this tool. Test tooling only; never shipped.
//!
//! Usage:
//!   updater-keytool keygen <key-path>            (refuses to overwrite)
//!   updater-keytool sign <key-path> <file>
//! The keypair is generated with an empty password (the CLI's
//! --ci behaviour): the key FILE is the secret.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use minisign::{KeyPair as KP, SecretKeyBox};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

fn keygen(sk_path: &Path) -> Result<(), String> {
    // The CLI appends ".pub" to the full file name
    // (with_added_extension): updater.key -> updater.key.pub.
    let pk_path = {
        let mut s = sk_path.as_os_str().to_owned();
        s.push(".pub");
        PathBuf::from(s)
    };
    for p in [sk_path, pk_path.as_path()] {
        if p.exists() {
            return Err(format!(
                "key generation aborted: {} already exists (not overwriting)",
                p.display()
            ));
        }
    }
    let KP { pk, sk } = KP::generate_encrypted_keypair(Some(String::new()))
        .map_err(|e| format!("generate keypair: {e}"))?;
    let pk_box = pk.to_box().map_err(|e| format!("encode pubkey: {e}"))?.to_string();
    let sk_box = sk.to_box(None).map_err(|e| format!("encode secret key: {e}"))?.to_string();
    let encoded_pk = B64.encode(pk_box);
    let encoded_sk = B64.encode(sk_box);

    if let Some(parent) = sk_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create key dir: {e}"))?;
    }
    // Secret key: owner-only permissions, like the CLI.
    {
        use std::fs::OpenOptions;
        use std::io::Write;
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(sk_path).map_err(|e| format!("write secret key: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|e| format!("chmod secret key: {e}"))?;
        }
        file.write_all(encoded_sk.as_bytes()).map_err(|e| format!("write secret key: {e}"))?;
    }
    std::fs::write(&pk_path, &encoded_pk).map_err(|e| format!("write pubkey: {e}"))?;
    println!("wrote {} and {}", sk_path.display(), pk_path.display());
    Ok(())
}

fn sign(sk_path: &Path, bin_path: &Path) -> Result<(), String> {
    let encoded = std::fs::read_to_string(sk_path).map_err(|e| format!("read key: {e}"))?;
    let decoded = B64.decode(encoded.trim()).map_err(|e| format!("key base64: {e}"))?;
    let decoded = String::from_utf8(decoded).map_err(|e| format!("key utf8: {e}"))?;
    let sk_box = SecretKeyBox::from_string(&decoded).map_err(|e| format!("load key: {e}"))?;
    let sk = sk_box
        .into_secret_key(Some(String::new()))
        .map_err(|e| format!("decrypt key: {e}"))?;

    let file_name = bin_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("file path has no name")?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let trusted_comment = format!("timestamp:{timestamp}\tfile:{file_name}");
    let data = std::fs::read(bin_path).map_err(|e| format!("read file: {e}"))?;
    let signature_box = minisign::sign(
        None,
        &sk,
        Cursor::new(data),
        Some(trusted_comment.as_str()),
        Some("signature from tauri secret key"),
    )
    .map_err(|e| format!("sign: {e}"))?;
    let sig_path = PathBuf::from(format!("{}.sig", bin_path.display()));
    std::fs::write(&sig_path, B64.encode(signature_box.to_string()))
        .map_err(|e| format!("write sig: {e}"))?;
    println!("wrote {}", sig_path.display());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match (args.get(1).map(String::as_str), args.get(2), args.get(3)) {
        (Some("keygen"), Some(path), _) => keygen(Path::new(path)),
        (Some("sign"), Some(key), Some(file)) => sign(Path::new(key), Path::new(file)),
        _ => Err("usage: updater-keytool keygen <key-path> | sign <key-path> <file>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("keytool: {e}");
            ExitCode::FAILURE
        }
    }
}
