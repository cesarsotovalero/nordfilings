//! Raw filings, kept exactly as downloaded and named by their SHA-256 hash.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

pub struct Lake {
    root: PathBuf,
}

impl Lake {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, hash: &str) -> PathBuf {
        self.root.join(&hash[..2]).join(format!("{hash}.zst"))
    }

    /// Stores the bytes once and returns their hash.
    pub fn put(&self, bytes: &[u8]) -> Result<String> {
        let hash = hex(&Sha256::digest(bytes));
        let path = self.path(&hash);
        if !path.exists() {
            fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
            // Write and rename, so an interrupted run never leaves half a file behind.
            let partial = path.with_extension("partial");
            fs::write(&partial, zstd::encode_all(bytes, 9)?)?;
            fs::rename(&partial, &path)?;
        }
        Ok(hash)
    }

    pub fn get(&self, hash: &str) -> Result<Vec<u8>> {
        let path = self.path(hash);
        let packed = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let bytes = zstd::decode_all(packed.as_slice())?;
        ensure!(
            hex(&Sha256::digest(&bytes)) == hash,
            "{} is damaged",
            path.display()
        );
        Ok(bytes)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_detects_damage() {
        let dir = tempfile::tempdir().unwrap();
        let lake = Lake::new(dir.path());
        let hash = lake.put(b"filed").unwrap();
        assert_eq!(lake.put(b"filed").unwrap(), hash);
        assert_eq!(lake.get(&hash).unwrap(), b"filed");
        fs::write(lake.path(&hash), zstd::encode_all(&b"changed"[..], 1).unwrap()).unwrap();
        assert!(lake.get(&hash).unwrap_err().to_string().contains("damaged"));
    }
}
