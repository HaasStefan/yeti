use std::env;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use tokio::net::TcpListener;
use tokio::task::{JoinError, spawn_blocking};
use tokio_stream::Stream;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::transport::Server;
use tonic::{Request, Response, Status, Streaming};

use super::store::Store;
use crate::ci_01_transport::{Allowlist, BlobStream, Tls, blob_stream, receive_blob};
use crate::wire::blobs_server::{Blobs, BlobsServer};
use crate::wire::cache_server::{Cache, CacheServer};
use crate::wire::{
    BlobChunk, BlobRef, BlobRequest, CacheRef, Decision, Diagnostic, FindRequest, Verdict,
};

#[derive(Clone)]
struct Service {
    store: Store,
    allowlist: Allowlist,
}

pub async fn serve_from_env() -> Result<()> {
    let address: SocketAddr = env::var("YETI_CI_LISTEN")?
        .parse()
        .context("YETI_CI_LISTEN must be a socket address")?;
    let root = PathBuf::from(env::var_os("YETI_CI_CACHE_DIR").context("set YETI_CI_CACHE_DIR")?);
    ensure!(
        root.is_absolute()
            && root.parent().is_some()
            && !root.components().any(|part| part == Component::ParentDir)
            && !root.starts_with("/workspace")
            && !root.ancestors().any(|dir| dir.join(".git").exists()),
        "YETI_CI_CACHE_DIR must be an absolute path outside the checkout"
    );
    let ancestor = root
        .ancestors()
        .find(|dir| dir.exists())
        .context("no accessible cache parent")?
        .canonicalize()?;
    ensure!(
        !ancestor.starts_with("/workspace")
            && !ancestor.ancestors().any(|dir| dir.join(".git").exists()),
        "YETI_CI_CACHE_DIR resolves inside a checkout"
    );
    let tls = Tls::from_env()?;
    let allowlist = Allowlist::from_env()?;
    serve(TcpListener::bind(address).await?, &root, tls, allowlist).await
}

pub async fn serve(
    listener: TcpListener,
    root: &Path,
    tls: Tls,
    allowlist: Allowlist,
) -> Result<()> {
    let service = Service {
        store: Store::open(root)?,
        allowlist,
    };
    let router = Server::builder()
        .tls_config(tls.server())?
        .timeout(Duration::from_secs(30))
        .add_service(CacheServer::new(service.clone()))
        .add_service(BlobsServer::new(service));
    println!(
        "{}",
        serde_json::json!({"version":1,"ok":true,"data":{"role":"cache","listen":listener.local_addr()?.to_string()}})
    );
    router
        .serve_with_incoming(TcpListenerStream::new(listener))
        .await?;
    Ok(())
}

fn internal(_: JoinError) -> Status {
    Status::internal("cache operation interrupted")
}

fn invalid(error: anyhow::Error) -> Status {
    Status::invalid_argument(error.to_string())
}

#[tonic::async_trait]
impl Cache for Service {
    type FindStream = Pin<Box<dyn Stream<Item = Result<CacheRef, Status>> + Send>>;

    async fn find(
        &self,
        request: Request<FindRequest>,
    ) -> Result<Response<Self::FindStream>, Status> {
        self.allowlist
            .authorize(&request, &request.get_ref().scope, None)?;
        let query = request.into_inner();
        query.validate().map_err(invalid)?;
        let store = self.store.clone();
        let matches = spawn_blocking(move || store.find(query))
            .await
            .map_err(internal)?
            .map_err(|_| Status::unavailable("cache index unavailable"))?;
        let records = tokio_stream::iter(matches.into_iter().map(Ok));
        Ok(Response::new(Box::pin(records)))
    }

    async fn commit(&self, request: Request<CacheRef>) -> Result<Response<Decision>, Status> {
        self.allowlist
            .authorize(&request, &request.get_ref().scope, None)?;
        let reference = request.into_inner();
        reference.validate().map_err(invalid)?;
        let store = self.store.clone();
        let result = spawn_blocking(move || store.commit(reference))
            .await
            .map_err(internal)?;
        let decision = match result {
            Ok(verdict) => Decision {
                verdict: verdict.into(),
                error: None,
            },
            Err(_) => Decision {
                verdict: Verdict::Rejected.into(),
                error: Some(Diagnostic {
                    code: "ci_cache_rejected".into(),
                    message: "Cache record is incomplete, invalid or conflicts with a winner"
                        .into(),
                    action: "Check storage, rebuild and compare outputs before retrying".into(),
                }),
            },
        };
        Ok(Response::new(decision))
    }
}

#[tonic::async_trait]
impl Blobs for Service {
    type ReadBlobStream = BlobStream;

    async fn read_blob(
        &self,
        request: Request<BlobRequest>,
    ) -> Result<Response<BlobStream>, Status> {
        self.allowlist
            .authorize(&request, &request.get_ref().scope, None)?;
        let query = request.into_inner();
        if query.key.is_some() {
            return Err(Status::permission_denied("cache rejects worker attempts"));
        }
        query.validate().map_err(invalid)?;
        let store = self.store.clone();
        let (query, bytes) = spawn_blocking(move || {
            let bytes = store.get(&query.scope, &query.blob);
            (query, bytes)
        })
        .await
        .map_err(internal)?;
        let bytes = bytes.map_err(|_| Status::not_found("no verified cache blob"))?;
        Ok(Response::new(blob_stream(query, bytes)?))
    }

    async fn write_blob(
        &self,
        request: Request<Streaming<BlobChunk>>,
    ) -> Result<Response<BlobRef>, Status> {
        let identity = self.allowlist.identity(&request)?;
        let mut chunks = request.into_inner();
        let first = chunks
            .message()
            .await?
            .ok_or_else(|| Status::invalid_argument("missing blob"))?;
        let query = first.request.clone();
        identity.authorize(&query.scope, None)?;
        if query.key.is_some() {
            return Err(Status::permission_denied("cache rejects worker attempts"));
        }
        let bytes = receive_blob(first, &mut chunks).await?;
        let store = self.store.clone();
        let blob = query.blob.clone();
        spawn_blocking(move || store.put(&query.scope, &query.blob, &bytes))
            .await
            .map_err(internal)?
            .map_err(|_| Status::unavailable("cache storage unavailable"))?;
        Ok(Response::new(blob))
    }
}
