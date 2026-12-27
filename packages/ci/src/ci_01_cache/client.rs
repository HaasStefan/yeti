use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use tokio::sync::OnceCell;
use tokio::time::timeout;
use tonic::transport::Channel;
use tonic::{Code, Status};
use yeti_task::model::Task;
use yeti_task::task_05_cache::{Blobs, Cache, Hit, Manifest};

use super::{bounded_outputs, decode_record};
use crate::ci_01_contract::{CacheMode, CiConfig};
use crate::ci_01_transport::{MAX_BLOB_SIZE, Tls, read_blob, write_blob};
use crate::wire::blobs_client::BlobsClient;
use crate::wire::cache_client::CacheClient;
use crate::wire::{BlobRef, BlobRequest, CacheRef, FindRequest, Scope, Verdict};

const RPC_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct RemoteCache {
    scope: Scope,
    mode: CacheMode,
    shareable: Arc<BTreeSet<String>>,
    endpoint: Option<Arc<(String, Tls)>>,
    channel: Arc<OnceCell<Channel>>,
}

impl RemoteCache {
    pub fn from_env(scope: Scope, config: &CiConfig, warnings: bool) -> Self {
        Self {
            scope,
            mode: if warnings {
                CacheMode::Off
            } else {
                config.cache
            },
            shareable: Arc::new(config.shareable.iter().cloned().collect()),
            endpoint: None,
            channel: Arc::default(),
        }
    }

    pub fn with_endpoint(mut self, uri: String, tls: Tls) -> Self {
        self.endpoint = Some(Arc::new((uri, tls)));
        self.channel = Arc::default();
        self
    }

    pub fn can_pull(&self, id: &str) -> bool {
        matches!(self.mode, CacheMode::Pull | CacheMode::Sync) && self.shareable.contains(id)
    }

    pub fn can_push(&self, id: &str) -> bool {
        matches!(self.mode, CacheMode::Push | CacheMode::Sync) && self.shareable.contains(id)
    }

    async fn connect(&self) -> Result<Channel> {
        self.scope.validate()?;
        let channel = self.channel.get_or_try_init(|| async {
            if let Some(endpoint) = &self.endpoint {
                endpoint.1.connect(&endpoint.0).await
            } else {
                let uri = std::env::var("YETI_CI_CACHE").context("set YETI_CI_CACHE")?;
                Tls::from_env()?.connect(&uri).await
            }
        });
        Ok(timeout(Duration::from_secs(5), channel).await??.clone())
    }

    fn request(&self, blob: &BlobRef) -> BlobRequest {
        BlobRequest {
            scope: self.scope.clone(),
            key: None,
            blob: blob.clone(),
        }
    }

    async fn fetch(&self, channel: &Channel, blob: &BlobRef) -> Result<Option<Vec<u8>>> {
        match read_blob(channel.clone(), self.request(blob)).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error)
                if error.downcast_ref::<Status>().is_some_and(|status| {
                    matches!(status.code(), Code::NotFound | Code::DataLoss)
                }) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub async fn pull(
        &self,
        local: &Cache,
        root: &Path,
        weak: &str,
        task: &Task,
    ) -> Result<Option<Hit>> {
        if !self.can_pull(&task.id) {
            return Ok(None);
        }
        let query = FindRequest {
            scope: self.scope.clone(),
            weak: weak.into(),
        };
        query.validate()?;
        let channel = self.connect().await?;
        let mut stream = timeout(RPC_TIMEOUT, CacheClient::new(channel.clone()).find(query))
            .await??
            .into_inner();
        'candidate: while let Some(reference) = timeout(RPC_TIMEOUT, stream.message()).await?? {
            if reference.scope != self.scope
                || reference.weak != weak
                || reference.validate().is_err()
                || reference.record.size > MAX_BLOB_SIZE
            {
                continue;
            }
            let Some(bytes) = self.fetch(&channel, &reference.record).await? else {
                continue;
            };
            let Ok(manifest) = decode_record(&reference, &bytes) else {
                continue;
            };
            let Ok(required) = local
                .preflight(root, weak, task, &manifest)
                .and_then(bounded_outputs)
            else {
                continue;
            };
            let mut blobs = Blobs::new();
            for blob in required {
                let Some(bytes) = self.fetch(&channel, &blob).await? else {
                    continue 'candidate;
                };
                blobs.insert(blob.sha256, bytes);
            }
            if let Ok(hit) = local.import(root, weak, task, manifest, blobs) {
                return Ok(Some(hit));
            }
        }
        Ok(None)
    }

    async fn upload_missing(&self, channel: &Channel, blob: &BlobRef, bytes: &[u8]) -> Result<()> {
        let request = self.request(blob);
        let mut client = BlobsClient::new(channel.clone());
        match timeout(RPC_TIMEOUT, client.read_blob(request.clone())).await? {
            Ok(_) => Ok(()),
            Err(status) if matches!(status.code(), Code::NotFound | Code::DataLoss) => {
                write_blob(channel.clone(), request, bytes.to_vec()).await
            }
            Err(status) => Err(status.into()),
        }
    }

    pub async fn push(&self, manifest: &Manifest, blobs: &Blobs) -> Result<Option<Verdict>> {
        if !self.can_push(&manifest.task_id) {
            return Ok(None);
        }
        ensure!(
            manifest.project == self.scope.project,
            "wrong cache project"
        );
        let required = bounded_outputs(manifest.blob_sizes()?)?;
        ensure!(required.len() == blobs.len(), "unexpected cache outputs");
        for blob in &required {
            blob.verify(blobs.get(&blob.sha256).context("missing cache output")?)?;
        }
        let bytes = serde_json::to_vec(manifest)?;
        let reference = CacheRef {
            scope: self.scope.clone(),
            weak: manifest.weak.clone(),
            strong: manifest.strong.clone(),
            record: BlobRef::new(&bytes),
        };
        reference.validate()?;
        ensure!(
            reference.record.size <= MAX_BLOB_SIZE,
            "cache record too large"
        );
        let channel = self.connect().await?;
        for blob in required {
            self.upload_missing(&channel, &blob, &blobs[&blob.sha256])
                .await?;
        }
        self.upload_missing(&channel, &reference.record, &bytes)
            .await?;
        let decision = timeout(RPC_TIMEOUT, CacheClient::new(channel).commit(reference))
            .await??
            .into_inner();
        let verdict = decision.verdict();
        ensure!(
            matches!(verdict, Verdict::Accepted | Verdict::Duplicate) && decision.error.is_none(),
            "cache commit rejected; check for conflicting results"
        );
        Ok(Some(verdict))
    }
}
