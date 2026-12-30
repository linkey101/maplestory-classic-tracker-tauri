//! Signature verification harness for the Phase 7 negative test.
//!
//! Replicates tauri-plugin-updater 2.x's `verify_signature` step
//! for step, with the same minisign-verify version the plugin
//! depends on:
//!   1. base64-decode the config pubkey to the minisign public
//!      key text, `PublicKey::decode` it;
//!   2. base64-decode the release signature (the `.sig` file
//!      contents) to the minisign signature text,
//!      `Signature::decode` it;
//!   3. `public_key.verify(data, &signature, true)`.
//! (The plugin additionally compares the signature's trusted
//! comment version against the announced version; that check runs
//! only after this verification succeeds, so a failure here is a
//! failure of the whole update — which is what the negative test
//! needs to prove.)
//!
//! Usage: updater-verify <pubkey-base64> <sig-file> <artifact-file>
//! Exit 0 and prints VERIFY OK on success; exit 1 with the reason.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use minisign_verify::{PublicKey, Signature};
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        return Err(format!(
            "usage: {} <pubkey-base64> <sig-file> <artifact-file>",
            args.first().map(String::as_str).unwrap_or("updater-verify")
        ));
    }
    let pub_key = &args[1];
    let sig_text = std::fs::read_to_string(&args[2]).map_err(|e| format!("read sig: {e}"))?;
    let data = std::fs::read(&args[3]).map_err(|e| format!("read artifact: {e}"))?;

    let pub_key_decoded = B64
        .decode(pub_key.trim())
        .map_err(|e| format!("pubkey base64: {e}"))?;
    let pub_key_text = String::from_utf8(pub_key_decoded)
        .map_err(|e| format!("pubkey utf8: {e}"))?;
    let public_key = PublicKey::decode(&pub_key_text).map_err(|e| format!("pubkey decode: {e}"))?;

    let sig_decoded = B64
        .decode(sig_text.trim())
        .map_err(|e| format!("signature base64: {e}"))?;
    let sig_str = String::from_utf8(sig_decoded)
        .map_err(|e| format!("signature utf8: {e}"))?;
    let signature = Signature::decode(&sig_str).map_err(|e| format!("signature decode: {e}"))?;

    public_key
        .verify(&data, &signature, true)
        .map_err(|e| format!("verify: {e}"))?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("VERIFY OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("VERIFY FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}
