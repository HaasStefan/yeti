use std::fs;

use anyhow::{Context, Result};
use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
use serde_json::json;
use tempfile::{TempDir, tempdir_in};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tonic::Code;
use tonic::transport::Channel;
use yeti_ci::ci_01_cache::{RemoteCache, serve};
use yeti_ci::ci_01_contract::{CHUNK_SIZE, CacheMode, CiConfig};
use yeti_ci::ci_01_transport::{Allowlist, Tls, write_blob};
use yeti_ci::wire::blobs_client::BlobsClient;
use yeti_ci::wire::cache_client::CacheClient;
use yeti_ci::wire::{BlobChunk, BlobRef, BlobRequest, CacheRef, FindRequest, Scope, Verdict};
use yeti_task::model::{Access, Task};
use yeti_task::task_05_cache::{Blobs, Cache, Manifest, observe, weak};

fn scope() -> Scope {
    Scope {
        repo: "demo".into(),
        project: "web".into(),
    }
}

fn task() -> Task {
    serde_json::from_value(json!({
        "id":"compile", "name":"Private compiler", "command":["/bin/compiler"],
        "env":{"TOKEN":"private-env"}
    }))
    .unwrap()
}

fn workspace(source: &str) -> Result<TempDir> {
    let root = tempdir_in(".")?;
    fs::write(root.path().join("source"), source)?;
    Ok(root)
}

fn build(source: &str, value: u8) -> Result<(Manifest, Blobs)> {
    let state = tempdir_in(".")?;
    let root = workspace(source)?;
    let path = root.path();
    let task = task();
    fs::write(path.join("a"), vec![value; CHUNK_SIZE + 1])?;
    fs::write(path.join("empty"), b"")?;
    let observed = [
        observe(path, "source", Access::Read)?,
        observe(path, "a", Access::Write)?,
        observe(path, "empty", Access::Write)?,
    ];
    Cache::open(state.path(), "web")?
        .stage_task(path, &weak(&task, "guest")?, &task, &observed)?
        .export()
}

struct Service {
    root: TempDir,
    uri: String,
    client: Tls,
    worker: Tls,
    server: JoinHandle<Result<()>>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Service {
    async fn start() -> Result<Self> {
        let ca_key = KeyPair::generate()?;
        let mut issuer = CertificateParams::default();
        issuer.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = issuer.self_signed(&ca_key)?;
        let leaf = || -> Result<_> {
            let key = KeyPair::generate()?;
            let cert =
                CertificateParams::new(vec!["127.0.0.1".into()])?.signed_by(&key, &ca, &ca_key)?;
            let tls = Tls::new(
                ca.pem().into_bytes(),
                cert.pem().into_bytes(),
                key.serialize_pem().into_bytes(),
            );
            Ok((tls, BlobRef::new(cert.der()).sha256))
        };
        let (server_tls, _) = leaf()?;
        let (client, client_id) = leaf()?;
        let (worker, worker_id) = leaf()?;
        let allow = Allowlist::parse(&serde_json::to_vec(&json!([
            {"repo":"demo","project":"web","role":"orchestrator","sha256":client_id},
            {"repo":"demo","project":"web","role":"worker","workerId":"one","sha256":worker_id}
        ]))?)?;
        let root = tempdir_in(".")?;
        let dir = root.path().to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let uri = format!("https://{}", listener.local_addr()?);
        let server = tokio::spawn(async move { serve(listener, &dir, server_tls, allow).await });
        Ok(Self {
            root,
            uri,
            client,
            worker,
            server,
        })
    }

    fn remote(&self, cache: CacheMode, warnings: bool) -> RemoteCache {
        let config = CiConfig {
            version: 1,
            reserve_cpu: 1,
            reserve_memory_mib: 1,
            repeatable: vec![],
            shareable: vec!["compile".into()],
            cache,
        };
        RemoteCache::from_env(scope(), &config, warnings)
            .with_endpoint(self.uri.clone(), self.client.clone())
    }

    async fn channel(&self) -> Result<Channel> {
        self.client.connect(&self.uri).await
    }
}

fn request(bytes: &[u8]) -> BlobRequest {
    BlobRequest {
        scope: scope(),
        blob: BlobRef::new(bytes),
        key: None,
    }
}

async fn find(channel: Channel, weak: &str) -> Result<Vec<CacheRef>> {
    let mut stream = CacheClient::new(channel)
        .find(FindRequest {
            scope: scope(),
            weak: weak.into(),
        })
        .await?
        .into_inner();
    let mut results = vec![];
    while let Some(reference) = stream.message().await? {
        results.push(reference);
    }
    Ok(results)
}

#[tokio::test]
async fn ci_01_cache_sync_verified_replay_and_offline_local_hit() -> Result<()> {
    let mut service = Service::start().await?;
    let (manifest, blobs) = build("private-source", 7)?;
    let push = service.remote(CacheMode::Push, false);
    let pull = service.remote(CacheMode::Pull, false);
    let sync = service.remote(CacheMode::Sync, false);
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "web")?;
    let target = workspace("private-source")?;
    let root = target.path();
    let key = &manifest.weak;
    assert_eq!(pull.push(&manifest, &blobs).await?, None);
    assert_eq!(push.push(&manifest, &blobs).await?, Some(Verdict::Accepted));
    assert_eq!(
        sync.push(&manifest, &blobs).await?,
        Some(Verdict::Duplicate)
    );
    assert!(push.pull(&cache, root, key, &task()).await?.is_none());
    let dir = service.root.path().join("v1/demo/web/blobs");
    for file in fs::read_dir(&dir)? {
        let bytes = fs::read(file?.path())?;
        let text = String::from_utf8_lossy(&bytes);
        for secret in [
            "private-source",
            "private-env",
            "Private compiler",
            "/bin/compiler",
        ] {
            assert!(!text.contains(secret));
        }
    }
    fs::write(root.join("source"), "changed")?;
    assert!(sync.pull(&cache, root, key, &task()).await?.is_none());
    fs::write(root.join("source"), "private-source")?;
    let sha = &manifest.changes[0].blob.as_ref().unwrap().sha256;
    fs::write(dir.join(sha), vec![8; CHUNK_SIZE + 1])?;
    assert!(sync.pull(&cache, root, key, &task()).await?.is_none());
    assert!(!root.join("a").exists());
    assert_eq!(
        sync.push(&manifest, &blobs).await?,
        Some(Verdict::Duplicate)
    );
    let hit = pull
        .pull(&cache, root, key, &task())
        .await?
        .context("no remote hit")?;
    assert!(cache.lookup(root, key)?.is_none());
    cache.replay(root, &hit)?;
    assert_eq!(fs::read(root.join("a"))?, vec![7; CHUNK_SIZE + 1]);
    assert!(fs::read(root.join("empty"))?.is_empty());
    cache.publish(vec![hit.into_pending()])?;
    service.server.abort();
    assert!((&mut service.server).await.unwrap_err().is_cancelled());
    let offline = service.remote(CacheMode::Sync, false);
    let fresh = workspace("private-source")?;
    let local = cache
        .lookup(fresh.path(), key)?
        .context("no offline local hit")?;
    cache.replay(fresh.path(), &local)?;
    assert_eq!(fs::read(fresh.path().join("a"))?, vec![7; CHUNK_SIZE + 1]);
    assert!(offline.push(&manifest, &blobs).await.is_err());
    Ok(())
}

#[tokio::test]
async fn ci_01_cache_atomic_winner_and_sorted_candidates() -> Result<()> {
    let service = Service::start().await?;
    let remote = service.remote(CacheMode::Sync, false);
    let (a, a_blobs) = build("first", 1)?;
    let (b, b_blobs) = build("first", 2)?;
    let (left, right) = tokio::join!(remote.push(&a, &a_blobs), remote.push(&b, &b_blobs));
    let winner = match (left, right) {
        (Ok(Some(Verdict::Accepted)), Err(_)) => a,
        (Err(_), Ok(Some(Verdict::Accepted))) => b,
        other => panic!("expected exactly one accepted result: {other:?}"),
    };
    let (other, blobs) = build("second", 3)?;
    assert_eq!(remote.push(&other, &blobs).await?, Some(Verdict::Accepted));
    let references = find(service.channel().await?, &winner.weak).await?;
    assert_eq!(references.len(), 2);
    assert!(references[0].strong < references[1].strong);
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "web")?;
    for (source, expected) in [("first", winner), ("second", other)] {
        let target = workspace(source)?;
        let hit = remote
            .pull(&cache, target.path(), &expected.weak, &task())
            .await?
            .context("no matching cache record")?;
        cache.replay(target.path(), &hit)?;
        assert_eq!(hit.export()?.0, expected);
    }
    Ok(())
}

#[tokio::test]
async fn ci_01_cache_rejects_partial_and_mismatched_records() -> Result<()> {
    let service = Service::start().await?;
    let channel = service.channel().await?;
    let (manifest, blobs) = build("source", 9)?;
    let bytes = serde_json::to_vec(&manifest)?;
    let mut client = CacheClient::new(channel.clone());
    let mut reference = CacheRef {
        scope: scope(),
        weak: manifest.weak.clone(),
        strong: manifest.strong.clone(),
        record: BlobRef::new(&bytes),
    };
    let chunk = BlobChunk {
        request: request(&bytes),
        offset: 0,
        data: bytes[..10].to_vec(),
    };
    let mut storage = BlobsClient::new(channel.clone());
    assert!(
        storage
            .write_blob(tokio_stream::iter([chunk]))
            .await
            .is_err()
    );
    assert_eq!(
        storage.read_blob(request(&bytes)).await.unwrap_err().code(),
        Code::NotFound
    );
    write_blob(channel.clone(), request(&bytes), bytes).await?;
    assert_eq!(
        client
            .commit(reference.clone())
            .await?
            .into_inner()
            .verdict(),
        Verdict::Rejected
    );
    for bytes in blobs.into_values() {
        write_blob(channel.clone(), request(&bytes), bytes).await?;
    }
    let mut damaged = manifest.clone();
    damaged.changes[0].mode ^= 1;
    let bytes = serde_json::to_vec(&damaged)?;
    let invalid = CacheRef {
        record: BlobRef::new(&bytes),
        ..reference.clone()
    };
    write_blob(channel.clone(), request(&bytes), bytes).await?;
    assert_eq!(
        client.commit(invalid).await?.into_inner().verdict(),
        Verdict::Rejected
    );
    reference.strong = "f".repeat(64);
    assert_eq!(
        client.commit(reference).await?.into_inner().verdict(),
        Verdict::Rejected
    );
    assert!(find(channel, &manifest.weak).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn ci_01_cache_requires_orchestrator_scope_and_shareable_policy() -> Result<()> {
    let service = Service::start().await?;
    let (manifest, blobs) = build("input", 5)?;
    let remote = service.remote(CacheMode::Sync, false);
    remote.push(&manifest, &blobs).await?;
    let reference = find(service.channel().await?, &manifest.weak)
        .await?
        .remove(0);
    let other = Scope {
        project: "other".into(),
        ..scope()
    };
    let other_repo = Scope {
        repo: "foreign".into(),
        ..scope()
    };
    for (channel, forbidden) in [
        (service.worker.connect(&service.uri).await?, scope()),
        (service.channel().await?, other),
        (service.channel().await?, other_repo),
    ] {
        let mut cache = CacheClient::new(channel.clone());
        let mut storage = BlobsClient::new(channel);
        let query = FindRequest {
            scope: forbidden.clone(),
            weak: manifest.weak.clone(),
        };
        assert_eq!(
            cache.find(query).await.unwrap_err().code(),
            Code::PermissionDenied
        );
        let record = CacheRef {
            scope: forbidden.clone(),
            ..reference.clone()
        };
        assert_eq!(
            cache.commit(record).await.unwrap_err().code(),
            Code::PermissionDenied
        );
        let blob = BlobRequest {
            scope: forbidden,
            ..request(b"")
        };
        assert_eq!(
            storage.read_blob(blob.clone()).await.unwrap_err().code(),
            Code::PermissionDenied
        );
        let chunk = BlobChunk {
            request: blob,
            offset: 0,
            data: vec![],
        };
        assert_eq!(
            storage
                .write_blob(tokio_stream::iter([chunk]))
                .await
                .unwrap_err()
                .code(),
            Code::PermissionDenied
        );
    }
    let state = tempdir_in(".")?;
    let cache = Cache::open(state.path(), "web")?;
    let root = workspace("input")?;
    let mut private = manifest.clone();
    private.task_id = "private".into();
    assert!(remote.push(&private, &blobs).await?.is_none());
    for client in [
        service.remote(CacheMode::Sync, true),
        service.remote(CacheMode::Off, false),
    ] {
        let client = client.with_endpoint("invalid://disabled".into(), service.client.clone());
        assert!(
            client
                .pull(&cache, root.path(), &manifest.weak, &task())
                .await?
                .is_none()
        );
        assert!(client.push(&manifest, &blobs).await?.is_none());
    }
    Ok(())
}
