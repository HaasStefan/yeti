use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::model::{Graph, Task};
use crate::task_03_graph::validate;
use crate::task_05_cache::weak;

#[derive(Debug)]
pub struct Identities {
    pub weak: BTreeMap<String, String>,
    pub conditional: BTreeSet<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GuestIdentity {
    pub image: String,
    pub kernel: String,
    pub arch: String,
    pub tools: String,
    pub workspace: String,
    pub fspy: String,
}

pub(super) fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn provisioned(path: &str) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).with_context(|| format!("provision guest file {path}"))?;
    ensure!(
        meta.is_file() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
        "expected a root-owned guest file at {path}"
    );
    let bytes = fs::read(path)?;
    ensure!(!bytes.is_empty(), "empty guest file at {path}");
    Ok(bytes)
}

fn immutable(path: &str) -> Result<String> {
    let resolved = guest_path(path)?.with_context(|| format!("missing guest path {path}"))?;
    ensure!(
        resolved.starts_with("/nix/store/"),
        "expected a pinned Nix path for {path}"
    );
    Ok(resolved)
}

impl GuestIdentity {
    pub fn detect() -> Result<Self> {
        ensure!(
            cfg!(target_os = "linux") && provisioned("/etc/yeti/task-guest-v1")? == b"1\n",
            "use a provisioned Yeti Linux guest"
        );
        let image = String::from_utf8(provisioned("/etc/yeti/ci-guest-v1")?)?;
        let tools = serde_json::to_vec(&(
            immutable("/run/current-system/sw")?,
            immutable("/bin/sh")?,
            immutable("/run/current-system/kernel")?,
        ))?;
        let probe = provisioned("/etc/yeti/task_04_probe.o")?;
        let guest = Self {
            image: image.strip_suffix('\n').unwrap_or(&image).to_owned(),
            kernel: fs::read_to_string("/proc/sys/kernel/osrelease")?
                .trim_end()
                .into(),
            arch: std::env::consts::ARCH.into(),
            tools: format!("{:x}", Sha256::digest(tools)),
            workspace: "/workspace".into(),
            fspy: format!("{:x}", Sha256::digest(probe)),
        };
        guest.validate()?;
        Ok(guest)
    }

    pub fn validate(&self) -> Result<()> {
        for (name, digest) in [
            ("image", &self.image),
            ("tools", &self.tools),
            ("fspy", &self.fspy),
        ] {
            ensure!(
                is_digest(digest),
                "guest {name} must be a lowercase SHA-256 digest"
            );
        }
        ensure!(
            matches!(self.arch.as_str(), "x86_64" | "aarch64"),
            "unsupported guest architecture"
        );
        ensure!(
            self.workspace == "/workspace",
            "guest workspace must be /workspace"
        );
        ensure!(
            (1..=64).contains(&self.kernel.len())
                && self
                    .kernel
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b)),
            "expected a Linux kernel release"
        );
        Ok(())
    }

    pub fn verify(&self, peer: &Self) -> Result<()> {
        self.validate()?;
        peer.validate()?;
        ensure!(
            self == peer,
            "guest mismatch; use the same image, kernel, architecture, tools, workspace and fspy"
        );
        Ok(())
    }
}

fn guest_path(path: &str) -> Result<Option<String>> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(Some(path.to_str().context("non-UTF-8 guest path")?.into())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("resolve guest path {path}")),
    }
}

fn guest() -> Result<String> {
    let release = Path::new("/proc/sys/kernel/osrelease");
    Ok(serde_json::to_string(&json!({
        "version": 1,
        "platform": [std::env::consts::OS, std::env::consts::ARCH],
        "kernel": release.try_exists()?.then(|| fs::read_to_string(release)).transpose()?,
        "system": guest_path("/run/current-system")?,
        "tools": guest_path("/run/current-system/sw")?,
        "shell": guest_path("/bin/sh")?,
        "root": "/workspace",
        "path": "/run/current-system/sw/bin",
        "home": "/tmp",
        "tmpdir": "/tmp",
        "locale": "C",
    }))?)
}

impl Identities {
    pub fn build(graph: &Graph) -> Result<Self> {
        Self::with_context(graph, &guest()?)
    }

    pub fn for_guest(graph: &Graph, guest: &GuestIdentity) -> Result<Self> {
        guest.validate()?;
        let mut resolved = graph.clone();
        validate(&mut resolved)?;
        let context = serde_json::to_string(&("yeti-task-peer-v1", guest))?;
        Self::with_context(&resolved, &context)
    }

    fn with_context(graph: &Graph, guest: &str) -> Result<Self> {
        ensure!(graph.version == 1, "graph version must be 1");
        let mut remaining = BTreeMap::new();
        let mut dependents: BTreeMap<&str, Vec<&Task>> = BTreeMap::new();
        let mut ready = Vec::new();
        for task in &graph.tasks {
            ensure!(
                remaining
                    .insert(task.id.as_str(), task.deps.len())
                    .is_none(),
                "duplicate task ID: {}",
                task.id
            );
            if task.deps.is_empty() {
                ready.push(task);
            }
            for dep in &task.deps {
                dependents.entry(dep).or_default().push(task);
            }
        }
        let mut keys = BTreeMap::new();
        let mut conditional = BTreeSet::new();
        while let Some(task) = ready.pop() {
            let upstream = task
                .deps
                .iter()
                .map(|id| (id, &keys[id]))
                .collect::<BTreeMap<_, _>>();
            let context = serde_json::to_string(&(guest, upstream))?;
            keys.insert(task.id.clone(), weak(task, &context)?);
            if !task.ignore_env.is_empty()
                || !task.ignore_paths.is_empty()
                || task.deps.iter().any(|id| conditional.contains(id))
            {
                conditional.insert(task.id.clone());
            }
            for next in dependents.remove(task.id.as_str()).unwrap_or_default() {
                let count = remaining
                    .get_mut(next.id.as_str())
                    .context("unknown task")?;
                *count -= 1;
                if *count == 0 {
                    ready.push(next);
                }
            }
        }
        ensure!(
            keys.len() == graph.tasks.len(),
            "check graph prerequisites and cycles"
        );
        Ok(Self {
            weak: keys,
            conditional,
        })
    }
}
