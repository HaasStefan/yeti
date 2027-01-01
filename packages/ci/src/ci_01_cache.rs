mod client;
mod server;
mod store;

use std::collections::BTreeMap;

pub use client::RemoteCache;
pub use server::{serve, serve_from_env};

use anyhow::{Result, ensure};
use yeti_task::task_05_cache::Manifest;

use crate::ci_01_transport::{MAX_BLOB_SIZE, MAX_BLOBS, MAX_TOTAL_SIZE};
use crate::wire::{BlobRef, CacheRef};

fn bounded_outputs(sizes: BTreeMap<String, u64>) -> Result<Vec<BlobRef>> {
    ensure!(sizes.len() <= MAX_BLOBS, "too many cache blobs");
    let mut remaining = MAX_TOTAL_SIZE;
    sizes
        .into_iter()
        .map(|(sha256, size)| {
            ensure!(
                size <= MAX_BLOB_SIZE && size <= remaining,
                "cache transfer too large"
            );
            remaining -= size;
            Ok(BlobRef { sha256, size })
        })
        .collect()
}

fn decode_record(reference: &CacheRef, bytes: &[u8]) -> Result<Manifest> {
    reference.validate()?;
    reference.record.verify(bytes)?;
    let manifest: Manifest = serde_json::from_slice(bytes)?;
    ensure!(
        manifest.project == reference.scope.project
            && manifest.weak == reference.weak
            && manifest.strong == reference.strong,
        "cache record identity mismatch"
    );
    ensure!(
        serde_json::to_vec(&manifest)? == bytes,
        "noncanonical cache record"
    );
    Ok(manifest)
}
