use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint, ServerTlsConfig};
use tonic::{Request, Status};
use yeti_protocol::valid_name;

use crate::wire::{BlobRef, Scope};

fn setting(name: &str) -> Result<Vec<u8>> {
    let path = std::env::var_os(name).with_context(|| format!("set {name} to a file path"))?;
    std::fs::read(path).with_context(|| format!("cannot read {name}"))
}

pub fn validate_uri(uri: &str) -> Result<()> {
    let address: tonic::codegen::http::Uri = uri.parse()?;
    ensure!(
        uri.starts_with("https://")
            && address.host().is_some_and(|host| !host.is_empty())
            && address.port_u16().is_some_and(|port| port != 0)
            && address.path() == "/"
            && address.query().is_none()
            && !uri.contains(['@', '#']),
        "expected https://HOST:PORT"
    );
    Ok(())
}

#[derive(Clone)]
pub struct Tls {
    ca: Certificate,
    identity: tonic::transport::Identity,
}

impl Tls {
    pub fn new(ca: Vec<u8>, cert: Vec<u8>, key: Vec<u8>) -> Self {
        Self {
            ca: Certificate::from_pem(ca),
            identity: tonic::transport::Identity::from_pem(cert, key),
        }
    }

    pub fn from_env() -> Result<Self> {
        Ok(Self::new(
            setting("YETI_CI_CA")?,
            setting("YETI_CI_CERT")?,
            setting("YETI_CI_KEY")?,
        ))
    }

    pub fn server(&self) -> ServerTlsConfig {
        ServerTlsConfig::new()
            .identity(self.identity.clone())
            .client_ca_root(self.ca.clone())
    }

    pub async fn connect(&self, uri: &str) -> Result<Channel> {
        validate_uri(uri)?;
        let endpoint = Endpoint::from_shared(uri.to_owned())?;
        let tls = ClientTlsConfig::new()
            .ca_certificate(self.ca.clone())
            .identity(self.identity.clone());
        Ok(endpoint
            .tls_config(tls)?
            .connect_timeout(Duration::from_secs(10))
            .http2_keep_alive_interval(Duration::from_secs(10))
            .keep_alive_timeout(Duration::from_secs(10))
            .keep_alive_while_idle(true)
            .connect()
            .await?)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Worker,
    Orchestrator,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    repo: String,
    project: String,
    role: Role,
    worker_id: Option<String>,
    sha256: String,
}

type Grants = BTreeMap<Scope, Option<String>>;

#[derive(Clone)]
pub struct Allowlist(BTreeMap<String, Arc<Grants>>);

pub struct Identity(Arc<Grants>);

impl Allowlist {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let entries: Vec<Entry> =
            serde_json::from_slice(bytes).context("invalid YETI_CI_ALLOWLIST")?;
        let mut identities = BTreeMap::new();
        let mut workers = BTreeSet::new();
        for entry in entries {
            let scope = Scope {
                repo: entry.repo,
                project: entry.project,
            };
            scope.validate()?;
            BlobRef {
                sha256: entry.sha256.clone(),
                size: 0,
            }
            .validate()?;
            match entry.role {
                Role::Worker => {
                    let id = entry.worker_id.as_deref().context("missing workerId")?;
                    ensure!(
                        id != "local" && valid_name(id),
                        "expected non-local workerId"
                    );
                    ensure!(
                        workers.insert((scope.clone(), id.to_owned())),
                        "duplicate workerId for CI scope"
                    );
                }
                Role::Orchestrator => ensure!(
                    entry.worker_id.is_none(),
                    "unexpected workerId for orchestrator"
                ),
            }
            let grants = identities.entry(entry.sha256).or_insert_with(Grants::new);
            ensure!(
                grants.insert(scope, entry.worker_id).is_none(),
                "duplicate certificate grant for CI scope"
            );
        }
        Ok(Self(
            identities
                .into_iter()
                .map(|(k, v)| (k, Arc::new(v)))
                .collect(),
        ))
    }

    pub fn from_env() -> Result<Self> {
        Self::parse(&setting("YETI_CI_ALLOWLIST")?)
    }

    pub fn identity<T>(&self, request: &Request<T>) -> Result<Identity, Status> {
        let chain = request
            .peer_certs()
            .ok_or_else(|| Status::unauthenticated("client certificate required"))?;
        let cert = chain
            .first()
            .ok_or_else(|| Status::unauthenticated("missing leaf certificate"))?;
        let fingerprint = BlobRef::new(cert.as_ref()).sha256;
        self.0
            .get(&fingerprint)
            .cloned()
            .map(Identity)
            .ok_or_else(|| Status::permission_denied("unapproved client certificate"))
    }

    pub fn authorize<T>(
        &self,
        request: &Request<T>,
        scope: &Scope,
        worker_id: Option<&str>,
    ) -> Result<(), Status> {
        self.identity(request)?.authorize(scope, worker_id)
    }
}

impl Identity {
    pub fn authorize(&self, scope: &Scope, worker_id: Option<&str>) -> Result<(), Status> {
        match self.0.get(scope) {
            Some(grant) if grant.as_deref() == worker_id => Ok(()),
            _ => Err(Status::permission_denied("CI scope or role not authorized")),
        }
    }
}
