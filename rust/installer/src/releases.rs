//! Finds and downloads the published versions.
//!
//! Their names say what they are for: `multipotato-v0.8.0-mc26.3.bin`. One release can have files
//! for several Minecraft versions.

use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use ureq::Agent;
use wifi_bench::Result;

use crate::image::{FLASH_BYTES, Image};

const RELEASES: &str = "https://api.github.com/repos/EizFuchz/McMultiPotato/releases?per_page=100";

#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    updated_at: String,
    /// `sha256:` and the checksum.
    digest: Option<String>,
}

/// A version that can be installed.
#[derive(Debug, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub minecraft: String,
    /// Built from a branch that is still being worked on.
    pub is_development: bool,
    /// The day it was published.
    pub date: String,
    url: String,
    digest: Option<String>,
}

fn agent() -> Agent {
    Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent("multipotato-setup")
        .build()
        .into()
}

/// All versions, the newest first.
pub fn list() -> Result<Vec<Version>> {
    let releases: Vec<Release> = agent()
        .get(RELEASES)
        .call()
        .map_err(|e| format!("could not get the list of versions from GitHub: {e}"))?
        .body_mut()
        .read_json()?;
    Ok(versions(releases))
}

fn versions(releases: Vec<Release>) -> Vec<Version> {
    let mut versions: Vec<Version> = releases
        .into_iter()
        .filter(|release| !release.draft)
        .flat_map(|release| {
            let is_development = release.prerelease;
            (release.assets.into_iter()).filter_map(move |asset| version(asset, is_development))
        })
        .collect();
    // Finished versions first. The sort keeps the order otherwise, which has the newest first.
    versions.sort_by_key(|version| version.is_development);
    versions
}

fn version(asset: Asset, is_development: bool) -> Option<Version> {
    let (name, minecraft) = asset
        .name
        .strip_prefix("multipotato-")?
        .strip_suffix(".bin")?
        .rsplit_once("-mc")?;
    Some(Version {
        name: name.to_owned(),
        minecraft: minecraft.to_owned(),
        is_development,
        date: asset.updated_at.chars().take(10).collect(),
        url: asset.browser_download_url,
        digest: asset.digest,
    })
}

/// The Minecraft versions, in the order they first appear.
pub fn minecraft_versions(versions: &[Version]) -> Vec<&str> {
    let mut names = Vec::new();
    for version in versions {
        if !names.contains(&version.minecraft.as_str()) {
            names.push(&version.minecraft);
        }
    }
    names
}

pub fn download(version: &Version) -> Result<Image> {
    let bytes = agent()
        .get(&version.url)
        .call()
        .map_err(|e| format!("the download failed: {e}"))?
        .body_mut()
        .with_config()
        .limit(FLASH_BYTES as u64)
        .read_to_vec()?;
    check(&bytes, version.digest.as_deref())?;
    Image::new(bytes)
}

fn check(bytes: &[u8], digest: Option<&str>) -> Result<()> {
    let Some(expected) = digest.and_then(|digest| digest.strip_prefix("sha256:")) else {
        return Ok(());
    };
    let actual: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual != expected {
        return Err("the downloaded file is damaged".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
        {"draft": false, "prerelease": true, "assets": [
            {"name": "multipotato-dev-mc26.4.1.bin", "browser_download_url": "a",
             "updated_at": "2027-01-05T10:00:00Z", "digest": null}]},
        {"draft": true, "prerelease": false, "assets": [
            {"name": "multipotato-v0.9.0-mc26.3.bin", "browser_download_url": "b",
             "updated_at": "2027-01-04T10:00:00Z", "digest": null}]},
        {"draft": false, "prerelease": false, "assets": [
            {"name": "multipotato-setup-windows.exe", "browser_download_url": "c",
             "updated_at": "2027-01-03T10:00:00Z", "digest": null},
            {"name": "multipotato-v0.8.0-mc26.4.1.bin", "browser_download_url": "d",
             "updated_at": "2027-01-03T10:00:00Z", "digest": "sha256:00"},
            {"name": "multipotato-v0.8.0-mc26.3.bin", "browser_download_url": "e",
             "updated_at": "2027-01-03T10:00:00Z", "digest": "sha256:00"}]},
        {"draft": false, "prerelease": false, "assets": []}
    ]"#;

    #[test]
    fn versions_come_from_the_file_names() {
        let versions = versions(serde_json::from_str(LIST).unwrap());
        let names: Vec<_> = versions
            .iter()
            .map(|v| (v.name.as_str(), v.minecraft.as_str(), v.is_development))
            .collect();
        assert_eq!(
            names,
            [
                ("v0.8.0", "26.4.1", false),
                ("v0.8.0", "26.3", false),
                ("dev", "26.4.1", true),
            ]
        );
        assert_eq!(versions[0].date, "2027-01-03");
        assert_eq!(minecraft_versions(&versions), ["26.4.1", "26.3"]);
    }

    #[test]
    fn damaged_downloads_are_refused() {
        let empty = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(check(b"", Some(empty)).is_ok());
        assert!(check(b"x", Some(empty)).is_err());
        assert!(check(b"x", None).is_ok());
    }
}
