//! RAILGUN proving files and the prover, behind Vaughan's download consent.
//!
//! Proofs need circuit files (wasm + zkey per input/output size). railgun-rust
//! fetches them lazily from public IPFS gateways and checks each against hashes
//! compiled into the pinned rev. The gateways can't tamper with the files, but
//! they see your IP, when you fetch, and which circuit size (roughly how many
//! notes you spend). So Vaughan:
//!
//! - downloads nothing without consent. [`ProofFiles::offline`] gives the prover
//!   an artifact source with **no gateways**, so a missing file fails instead
//!   of reaching the network; only [`ProofFiles::with_download_consent`] adds them;
//! - offers [`ProofFiles::prefetch`] for [`PREFETCH_SIZES`], so most unshields
//!   don't tie a download to the moment of spending;
//! - keeps files and the prover's database under [`prover_cache_dir`]
//!   (owner-only). Upstream's defaults (`ProverService::new`,
//!   `ArtifactSource::default()`) would write `db/…` into the working directory.
//!
//! No compiled-module cache key is passed, so the `unsafe` native-module cache
//! is never used; each proof compiles its circuit in memory (seconds at most).
//! Decision record: `docs/decisions/railgun-go-no-go.md` → "Proving files".

use std::path::Path;

use railgun_wallet::artifacts::{variant_name, ArtifactSource};
use railgun_wallet::ProverService;
use vaughan_core::error::WalletError;

use crate::transact::prover_cache_dir;

/// Circuit sizes `(inputs, outputs)` prefetched ahead of spending: unshields
/// of 1–3 notes, with change (2 outputs) or without (1). About 30 MB.
pub const PREFETCH_SIZES: [(usize, usize); 6] = [(1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (3, 2)];

/// Where proving files come from, and whether Vaughan may download them.
#[derive(Clone)]
pub struct ProofFiles {
    source: ArtifactSource,
    db_dir: std::path::PathBuf,
}

impl ProofFiles {
    /// Files already on disk under `profile_dir`; no network access at all.
    ///
    /// # Errors
    /// When the private cache directory can't be created.
    pub fn offline(profile_dir: &Path) -> Result<Self, WalletError> {
        let dir = prover_cache_dir(profile_dir)?;
        let source = ArtifactSource::default()
            .with_cache_dir(dir.join("artifacts"))
            .with_gateways(Vec::new());
        Ok(Self {
            source,
            db_dir: dir.join("db"),
        })
    }

    /// Same files, now allowed to download missing ones from the public
    /// gateways ([`gateway_hosts`]). Call only after the user confirmed.
    #[must_use]
    pub fn with_download_consent(mut self) -> Self {
        self.source.gateways = ArtifactSource::default().gateways;
        self
    }

    /// True when downloads are allowed (consent given).
    #[must_use]
    pub fn can_download(&self) -> bool {
        !self.source.gateways.is_empty()
    }

    /// True when the circuit for `inputs` × `outputs` is on disk.
    #[must_use]
    pub fn has(&self, inputs: usize, outputs: usize) -> bool {
        let paths = self.source.artifact_paths(&variant_name(inputs, outputs));
        paths.zkey.is_file() && paths.wasm.is_file()
    }

    /// Prefetch sizes not yet on disk.
    #[must_use]
    pub fn missing_prefetch(&self) -> Vec<(usize, usize)> {
        PREFETCH_SIZES
            .into_iter()
            .filter(|&(i, o)| !self.has(i, o))
            .collect()
    }

    /// Download the missing [`PREFETCH_SIZES`], calling `on_file(done, total)`
    /// after each.
    ///
    /// # Errors
    /// Without consent (nothing is fetched), or when a download or hash check fails.
    pub async fn prefetch(&self, mut on_file: impl FnMut(usize, usize)) -> Result<(), WalletError> {
        if !self.can_download() {
            return Err(no_consent());
        }
        let missing = self.missing_prefetch();
        let total = missing.len();
        for (done, (inputs, outputs)) in missing.into_iter().enumerate() {
            self.source
                .download_variant(&variant_name(inputs, outputs), false)
                .await
                .map_err(|e| {
                    WalletError::NetworkError(format!(
                        "RAILGUN proving file {inputs}x{outputs}: {e}"
                    ))
                })?;
            on_file(done + 1, total);
        }
        Ok(())
    }

    /// A prover over these files. It can download only if consent was given;
    /// otherwise a missing circuit is an error.
    #[must_use]
    pub fn prover(&self) -> ProverService {
        ProverService::new_with_db_dir(&self.source, self.db_dir.clone())
    }
}

/// Host names of the public IPFS gateways, for the consent screen.
#[must_use]
pub fn gateway_hosts() -> Vec<String> {
    ArtifactSource::default()
        .gateways
        .iter()
        .filter_map(|u| u.host_str().map(str::to_owned))
        .collect()
}

fn no_consent() -> WalletError {
    WalletError::Other("RAILGUN proving files need a download you haven't confirmed yet".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_has_no_gateways_and_private_paths() {
        let dir = tempfile::tempdir().unwrap();
        let files = ProofFiles::offline(dir.path()).unwrap();
        assert!(!files.can_download());
        let cache = prover_cache_dir(dir.path()).unwrap();
        let paths = files.source.artifact_paths(&variant_name(1, 2));
        assert!(paths.wasm.starts_with(&cache), "{:?}", paths.wasm);
        assert!(files.db_dir.starts_with(&cache));
        assert_eq!(files.missing_prefetch(), PREFETCH_SIZES.to_vec());
    }

    #[test]
    fn consent_adds_the_public_gateways() {
        let dir = tempfile::tempdir().unwrap();
        let files = ProofFiles::offline(dir.path())
            .unwrap()
            .with_download_consent();
        assert!(files.can_download());
        let hosts = gateway_hosts();
        assert!(hosts.contains(&"ipfs.io".to_string()), "{hosts:?}");
    }

    #[tokio::test]
    async fn prefetch_without_consent_fetches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let files = ProofFiles::offline(dir.path()).unwrap();
        let err = files.prefetch(|_, _| {}).await.unwrap_err();
        assert!(err.to_string().contains("haven't confirmed"), "{err}");
        assert_eq!(files.missing_prefetch().len(), PREFETCH_SIZES.len());
    }

    #[test]
    fn prefetch_sizes_are_real_circuits() {
        let source = ArtifactSource::default();
        let variants = source.list_variants().unwrap();
        for (i, o) in PREFETCH_SIZES {
            assert!(variants.contains(&variant_name(i, o)), "{i}x{o}");
        }
    }

    /// Live: consented prefetch downloads, hash-checks and stores the files.
    #[tokio::test]
    #[ignore = "network: IPFS gateways, ~30 MB"]
    async fn live_prefetch_downloads_verified_files() {
        let dir = tempfile::tempdir().unwrap();
        let files = ProofFiles::offline(dir.path())
            .unwrap()
            .with_download_consent();
        let mut seen = Vec::new();
        files.prefetch(|d, t| seen.push((d, t))).await.unwrap();
        assert!(files.missing_prefetch().is_empty());
        assert_eq!(
            seen.last(),
            Some(&(PREFETCH_SIZES.len(), PREFETCH_SIZES.len()))
        );
        // Offline again: everything is found on disk.
        let offline = ProofFiles::offline(dir.path()).unwrap();
        assert!(offline.missing_prefetch().is_empty());
    }
}
