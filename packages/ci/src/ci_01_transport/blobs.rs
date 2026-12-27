use std::pin::Pin;
use std::time::Duration;

use anyhow::{Result, ensure};
use tokio::time::timeout;
use tokio_stream::Stream;
use tonic::transport::Channel;
use tonic::{Status, Streaming};

use crate::ci_01_contract::CHUNK_SIZE;
use crate::wire::blobs_client::BlobsClient;
use crate::wire::{BlobChunk, BlobRequest};

pub type BlobStream = Pin<Box<dyn Stream<Item = Result<BlobChunk, Status>> + Send>>;
pub(super) const TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_BLOB_SIZE: u64 = 128 * 1024 * 1024;
pub const MAX_TOTAL_SIZE: u64 = 256 * 1024 * 1024;
pub const MAX_BLOBS: usize = 4096;

fn invalid(error: anyhow::Error) -> Status {
    Status::invalid_argument(error.to_string())
}

fn check_size(size: u64) -> Result<(), Status> {
    if size > MAX_BLOB_SIZE {
        return Err(Status::resource_exhausted("blob exceeds 128 MiB"));
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Budget {
    count: usize,
    bytes: u64,
}

impl Budget {
    pub fn add(&mut self, size: u64) -> Result<(), Status> {
        check_size(size)?;
        if self.count >= MAX_BLOBS || self.bytes + size > MAX_TOTAL_SIZE {
            return Err(Status::resource_exhausted("attempt blob limit reached"));
        }
        self.count += 1;
        self.bytes += size;
        Ok(())
    }
}

fn chunks(
    request: BlobRequest,
    bytes: Vec<u8>,
) -> Result<impl Stream<Item = BlobChunk> + Send + 'static, Status> {
    request.validate().map_err(invalid)?;
    check_size(request.blob.size)?;
    request
        .blob
        .verify(&bytes)
        .map_err(|err| Status::data_loss(err.to_string()))?;
    let count = bytes.len().div_ceil(CHUNK_SIZE).max(1);
    Ok(tokio_stream::iter((0..count).map(move |i| {
        let start = i * CHUNK_SIZE;
        let end = (start + CHUNK_SIZE).min(bytes.len());
        BlobChunk {
            request: request.clone(),
            offset: start as u64,
            data: bytes[start..end].to_vec(),
        }
    })))
}

pub fn blob_stream(request: BlobRequest, bytes: Vec<u8>) -> Result<BlobStream, Status> {
    use tokio_stream::StreamExt;
    Ok(Box::pin(chunks(request, bytes)?.map(Ok)))
}

pub async fn receive_blob(
    first: BlobChunk,
    rest: &mut Streaming<BlobChunk>,
) -> Result<Vec<u8>, Status> {
    let request = first.request.clone();
    request.validate().map_err(invalid)?;
    check_size(request.blob.size)?;
    let mut bytes = Vec::new();
    let mut chunk = first;
    loop {
        chunk
            .validate(&request, bytes.len() as u64)
            .map_err(invalid)?;
        bytes.extend_from_slice(&chunk.data);
        let Some(next) = rest.message().await? else {
            break;
        };
        if bytes.len() as u64 == request.blob.size {
            return Err(Status::invalid_argument("unexpected trailing chunk"));
        }
        chunk = next;
    }
    request
        .blob
        .verify(&bytes)
        .map_err(|err| Status::data_loss(err.to_string()))?;
    Ok(bytes)
}

pub async fn read_blob(channel: Channel, request: BlobRequest) -> Result<Vec<u8>> {
    request.validate()?;
    check_size(request.blob.size)?;
    timeout(TIMEOUT, async {
        let mut stream = BlobsClient::new(channel)
            .read_blob(request.clone())
            .await?
            .into_inner();
        let first = stream
            .message()
            .await?
            .ok_or_else(|| Status::data_loss("missing blob"))?;
        if first.request != request {
            return Err(Status::data_loss("unexpected blob request"));
        }
        receive_blob(first, &mut stream).await
    })
    .await?
    .map_err(Into::into)
}

pub async fn write_blob(channel: Channel, request: BlobRequest, bytes: Vec<u8>) -> Result<()> {
    let expected = request.blob.clone();
    let stream = chunks(request, bytes)?;
    let reply = timeout(TIMEOUT, BlobsClient::new(channel).write_blob(stream)).await??;
    ensure!(reply.into_inner() == expected, "unexpected blob receipt");
    Ok(())
}
