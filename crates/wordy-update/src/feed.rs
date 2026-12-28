//! What the newest release is, and fetching it.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context, Result};
use ring::signature::{UnparsedPublicKey, ED25519};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The release asset that describes the release. Written by
/// `packaging/update-manifest.mjs`.
pub const MANIFEST_NAME: &str = "wordy-update.json";

// Fixed when the binary is built, so nothing on the author's machine can point
// an installed Wordy at another feed or key. The rehearsal builds set them.
const RELEASES: &str = match option_env!("WORDY_UPDATE_RELEASES") {
    Some(url) => url,
    None => "https://github.com/samjohnduke/wordy/releases",
};
const PUBLIC_KEY: &str = match option_env!("WORDY_UPDATE_PUBLIC_KEY") {
    Some(key) => key,
    None => include_str!("../update-key.pub"),
};

const MANIFEST_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const MANIFEST_LIMIT: u64 = 64 * 1024;
const ASSET_LIMIT: u64 = 1024 * 1024 * 1024;

/// The file as published. The manifest is a string so the signature covers
/// exact bytes, and both travel together so a release published between two
/// requests cannot mismatch them.
#[derive(Deserialize)]
struct Envelope {
    manifest: String,
    signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: Version,
    /// Keyed by [`platform`].
    pub assets: BTreeMap<String, Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// This machine's key in [`Manifest::assets`], like `macos-aarch64`.
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Manifest {
    /// The build for this machine, when this release is newer than `current`.
    pub fn newer_than(&self, current: &Version) -> Option<&Asset> {
        (self.version > *current && self.version.pre.is_empty())
            .then(|| self.assets.get(&platform()))
            .flatten()
    }
}

/// Where releases are published and the key they are signed with.
#[derive(Clone)]
pub struct Feed {
    releases: String,
    public_key: Vec<u8>,
}

impl Feed {
    pub fn official() -> Result<Self> {
        Self::new(RELEASES, PUBLIC_KEY)
    }

    pub fn new(releases: &str, public_key: &str) -> Result<Self> {
        let public_key = unhex(public_key.trim()).context("update public key")?;
        ensure!(public_key.len() == 32, "the update public key is not 32 bytes");
        Ok(Self {
            releases: releases.trim_end_matches('/').to_string(),
            public_key,
        })
    }

    /// The latest release, once its signature checks out.
    pub fn latest(&self) -> Result<Manifest> {
        let url = format!("{}/latest/download/{MANIFEST_NAME}", self.releases);
        let mut body = Vec::new();
        self.get(&url, MANIFEST_TIMEOUT)?
            .take(MANIFEST_LIMIT)
            .read_to_end(&mut body)
            .with_context(|| format!("reading {url}"))?;
        self.open(&body)
    }

    fn open(&self, body: &[u8]) -> Result<Manifest> {
        let envelope: Envelope = serde_json::from_slice(body).context("the update description is not readable")?;
        let signature = unhex(&envelope.signature).context("update signature")?;
        UnparsedPublicKey::new(&ED25519, &self.public_key)
            .verify(envelope.manifest.as_bytes(), &signature)
            .map_err(|_| anyhow!("the update description is not signed by Wordy"))?;
        serde_json::from_str(&envelope.manifest).context("the update description is not readable")
    }

    /// Download `asset` of release `version` to `to`. Fails unless the bytes
    /// are the ones the manifest named.
    pub fn download(&self, version: &Version, asset: &Asset, to: &Path) -> Result<()> {
        ensure!(asset.size <= ASSET_LIMIT, "the update is implausibly large");
        ensure!(!asset.name.contains(['/', '\\']), "bad asset name {:?}", asset.name);
        let url = format!("{}/download/v{version}/{}", self.releases, asset.name);
        let mut from = self.get(&url, DOWNLOAD_TIMEOUT)?.take(asset.size + 1);
        let mut file = std::fs::File::create(to).with_context(|| format!("creating {}", to.display()))?;
        let mut hash = Sha256::new();
        let mut size = 0u64;
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let n = from.read(&mut chunk).with_context(|| format!("reading {url}"))?;
            if n == 0 {
                break;
            }
            hash.update(&chunk[..n]);
            file.write_all(&chunk[..n])?;
            size += n as u64;
        }
        file.sync_all()?;
        if size != asset.size || unhex(&asset.sha256)? != hash.finalize()[..] {
            bail!("{} did not arrive intact", asset.name);
        }
        Ok(())
    }

    fn get(&self, url: &str, timeout: Duration) -> Result<impl Read> {
        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .https_only(self.releases.starts_with("https://"))
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_global(Some(timeout))
                .user_agent("wordy")
                .build(),
        );
        let response = agent.get(url).call().with_context(|| format!("GET {url}"))?;
        Ok(response.into_body().into_reader())
    }
}

fn unhex(s: &str) -> Result<Vec<u8>> {
    ensure!(s.len().is_multiple_of(2) && s.is_ascii(), "not hexadecimal");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).context("not hexadecimal"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn key() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
    }

    fn feed(releases: &str) -> Feed {
        Feed::new(releases, &hex(key().public_key().as_ref())).unwrap()
    }

    fn manifest(version: &str, build: &[u8]) -> Manifest {
        let asset = Asset {
            name: "wordy.bin".into(),
            sha256: hex(&Sha256::digest(build)),
            size: build.len() as u64,
        };
        Manifest {
            version: Version::parse(version).unwrap(),
            assets: BTreeMap::from([(platform(), asset)]),
        }
    }

    fn sign(m: &Manifest) -> Vec<u8> {
        let text = serde_json::to_string(m).unwrap();
        let signature = hex(key().sign(text.as_bytes()).as_ref());
        serde_json::to_vec(&serde_json::json!({ "manifest": text, "signature": signature })).unwrap()
    }

    /// Serve `files` by path, one connection each, until the test ends.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let path = lines.next().unwrap().unwrap().split(' ').nth(1).unwrap().to_string();
                while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
                let (status, body) = match files.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => ("200 OK", body.clone()),
                    None => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        url
    }

    #[test]
    fn the_shipped_key_is_usable() {
        Feed::official().unwrap();
    }

    #[test]
    fn finds_and_downloads_a_signed_release() {
        let m = manifest("0.2.0", b"new build");
        let url = serve(vec![
            ("/latest/download/wordy-update.json", sign(&m)),
            ("/download/v0.2.0/wordy.bin", b"new build".to_vec()),
        ]);
        let feed = feed(&url);
        let latest = feed.latest().unwrap();
        assert_eq!(latest, m);
        let asset = latest.newer_than(&Version::new(0, 1, 0)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("download");
        feed.download(&latest.version, asset, &to).unwrap();
        assert_eq!(std::fs::read(to).unwrap(), b"new build");
    }

    #[test]
    fn refuses_a_manifest_changed_after_signing() {
        let body = String::from_utf8(sign(&manifest("0.2.0", b"x"))).unwrap();
        let err = feed("http://x").open(body.replace("0.2.0", "0.3.0").as_bytes());
        assert!(err.unwrap_err().to_string().contains("not signed"));
    }

    #[test]
    fn refuses_another_key() {
        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        let feed = Feed::new("http://x", &hex(other.public_key().as_ref())).unwrap();
        assert!(feed.open(&sign(&manifest("0.2.0", b"x"))).is_err());
    }

    #[test]
    fn refuses_a_build_the_manifest_did_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let m = manifest("0.2.0", b"new build");
        let asset = &m.assets[&platform()];
        for wrong in [&b"bad build"[..], b"new build plus", b"new"] {
            let url = serve(vec![("/download/v0.2.0/wordy.bin", wrong.to_vec())]);
            let got = feed(&url).download(&m.version, asset, &dir.path().join("d"));
            assert!(got.is_err(), "{wrong:?} was accepted");
        }
    }

    #[test]
    fn only_offers_newer_full_releases_for_this_machine() {
        let current = Version::new(0, 2, 0);
        assert!(manifest("0.2.1", b"").newer_than(&current).is_some());
        assert!(manifest("0.10.0", b"").newer_than(&current).is_some());
        assert!(manifest("0.2.0", b"").newer_than(&current).is_none());
        assert!(manifest("0.1.9", b"").newer_than(&current).is_none());
        assert!(manifest("0.3.0-beta.1", b"").newer_than(&current).is_none());
        let mut other = manifest("0.3.0", b"");
        other.assets = BTreeMap::from([("plan9-mips".into(), other.assets[&platform()].clone())]);
        assert!(other.newer_than(&current).is_none());
    }

    #[test]
    fn a_missing_manifest_is_an_error() {
        assert!(feed(&serve(vec![])).latest().is_err());
    }
}
