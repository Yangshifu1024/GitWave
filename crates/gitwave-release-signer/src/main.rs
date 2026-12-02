use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign::{PublicKey, PublicKeyBox, SecretKey, SecretKeyBox};
use std::{
    env,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn main() -> Result<()> {
    let assets: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    ensure!(!assets.is_empty(), "Usage: gitwave-release-signer ASSET...");
    let config: serde_json::Value = serde_json::from_str(include_str!("../../../release.json"))?;
    let version: semver::Version = config["version"]
        .as_str()
        .context("Missing version")?
        .parse()?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Expected a stable release version"
    );
    let public = config["updater"]["pubkey"]
        .as_str()
        .context("Missing updater public key")?;
    let public = PublicKey::from_box(PublicKeyBox::from_string(&decode(public)?)?)?;

    let private = env::var("GITWAVE_SIGNING_PRIVATE_KEY").context("Missing release signing key")?;
    let password = env::var("GITWAVE_SIGNING_PRIVATE_KEY_PASSWORD").unwrap_or_default();
    let secret = load_secret(&decode(&private)?, password)?;
    ensure!(
        secret.keynum() == public.keynum(),
        "Signing key ID does not match the release public key"
    );

    for asset in assets {
        let name = asset
            .file_name()
            .and_then(|name| name.to_str())
            .context("Expected a UTF-8 asset filename")?;
        ensure!(
            !name.chars().any(char::is_control),
            "Invalid asset filename"
        );
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let comment = format!("timestamp:{timestamp}\tfile:{name}\tversion:{version}");
        let signature = minisign::sign(
            Some(&public),
            &secret,
            File::open(&asset)?,
            Some(&comment),
            None,
        )?;
        let parent = asset
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut output = tempfile::NamedTempFile::new_in(parent)?;
        output.write_all(STANDARD.encode(signature.into_string()).as_bytes())?;
        output.persist(asset.with_file_name(format!("{name}.sig")))?;
    }
    Ok(())
}

fn decode(value: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(value.trim())?)?)
}

fn load_secret(key: &str, password: String) -> Result<SecretKey> {
    let payload = key.lines().nth(1).context("Missing Minisign key data")?;
    let bytes = STANDARD.decode(payload)?;
    let key_box = SecretKeyBox::from_string(key)?;
    match bytes.get(2..4) {
        Some([0, 0]) => {
            // The Minisign CLI leaves the checksum blank on passwordless keys.
            // Signing still verifies the resulting signature with the pinned public key.
            if bytes.len() == 158 && bytes.starts_with(b"Ed\0\0B2") && bytes.ends_with(&[0; 32]) {
                return Ok(SecretKey::from_bytes(&bytes)?);
            }
            Ok(SecretKey::from_unencrypted_box(key_box)?)
        }
        _ => Ok(SecretKey::from_box(key_box, Some(password))?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minisign::KeyPair;

    #[test]
    fn loads_existing_encrypted_keys_and_rejects_an_incorrect_password() -> Result<()> {
        let password = "disposable test password";
        let key = KeyPair::generate_encrypted_keypair(Some(password.into()))?;
        let boxed = key.sk.to_box(None)?.into_string();
        assert!(load_secret(&boxed, "incorrect password".into()).is_err());
        let secret = load_secret(&boxed, password.into())?;
        let signature =
            minisign::sign(Some(&key.pk), &secret, &b"release fixture"[..], None, None)?;
        minisign::verify(
            &key.pk,
            &signature,
            std::io::Cursor::new(b"release fixture"),
            true,
            false,
            false,
        )?;
        Ok(())
    }
}
