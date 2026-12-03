//! Verification shared by the native release installers.
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use std::{
    fs::File,
    io::{Read as _, Seek as _, Write as _},
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SignedUpdate {
    name: String,
    url: String,
    signature: String,
}

impl SignedUpdate {
    pub(crate) fn from_manifest(
        manifest: &serde_json::Value,
        version: &Version,
        target: &str,
        name: String,
    ) -> Option<Self> {
        let entry = &manifest["platforms"][target];
        let url = format!(
            "{}/download/v{version}/{name}",
            crate::update_check::RELEASES
        );
        let signature = entry["signature"].as_str()?;
        if entry["url"].as_str()? != url || signature.is_empty() || signature.len() > 8192 {
            return None;
        }
        Some(Self {
            name,
            url,
            signature: signature.to_owned(),
        })
    }

    pub(crate) fn public_key() -> Result<&'static str> {
        crate::about::release_config()["updater"]["pubkey"]
            .as_str()
            .context("Missing GitWave release verification key")
    }

    pub(crate) fn client() -> Result<reqwest::Client> {
        let builder = reqwest::Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(180));
        Ok(gitwave_core::infrastructure::proxy::snapshot()
            .configure_http(builder)
            .build()?)
    }

    pub(crate) async fn download(
        &self,
        client: &reqwest::Client,
        staged: &mut File,
        max_bytes: u64,
    ) -> Result<()> {
        let mut response = client
            .get(&self.url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest::Error::without_url)?;
        let mut size = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            size += chunk.len() as u64;
            ensure!(size <= max_bytes, "Release update is too large");
            staged.write_all(&chunk)?;
        }
        Ok(())
    }

    pub(crate) fn verify(&self, file: &mut File, key: &str, version: &Version) -> Result<()> {
        let key = PublicKey::decode(&decode(key)?)?;
        let signature = Signature::decode(&decode(&self.signature)?)?;
        verify_release(file, &key, &signature, &self.name, version)
    }
}

pub(crate) fn verify_release(
    image: &mut File,
    public_key: &PublicKey,
    signature: &Signature,
    name: &str,
    version: &Version,
) -> Result<()> {
    let mut verifier = public_key.verify_stream(signature)?;
    let mut buffer = [0; 32 * 1024];
    image.rewind()?;
    loop {
        let count = image.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        verifier.update(&buffer[..count]);
    }
    verifier
        .finalize()
        .context("Invalid GitWave release signature")?;
    let comment = signature.trusted_comment();
    ensure!(
        comment_field(comment, "file:") == Some(name),
        "Signed file name does not match the update"
    );
    ensure!(
        comment_field(comment, "version:")
            .and_then(|value| Version::parse(value).ok())
            .as_ref()
            == Some(version),
        "Signed version does not match the update"
    );
    Ok(())
}

pub(crate) fn decode(value: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(value.trim())?)?)
}

fn comment_field<'a>(comment: &'a str, prefix: &str) -> Option<&'a str> {
    let mut fields = comment
        .split('\t')
        .filter_map(|field| field.strip_prefix(prefix));
    let value = fields.next()?;
    fields.next().is_none().then_some(value)
}
