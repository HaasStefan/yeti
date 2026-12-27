use crate::Config;
use crate::con_03_host::failure;
use crate::{platform, ssh};
use anyhow::{Context, Result, bail, ensure};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::{Builder, NamedTempFile};
use yeti_protocol::{ErrorCode, valid_name};

pub(crate) struct Home {
    root: PathBuf,
    pub instances: PathBuf,
}

impl Home {
    pub fn open(repo: Option<&Path>) -> Result<Self> {
        let root = env::var_os("YETI_HOME")
            .map(PathBuf::from)
            .or_else(platform::default_home)
            .context("Set YETI_HOME to a private host directory")?;
        ensure!(
            root.is_absolute() && !root.components().any(|c| c == Component::ParentDir),
            "Set YETI_HOME to an absolute host directory without .."
        );
        let mut existing = root.as_path();
        while !existing.try_exists()? {
            existing = existing.parent().context("Cannot resolve YETI_HOME")?;
        }
        if let Some(repo) = repo {
            ensure!(
                !existing.canonicalize()?.starts_with(repo),
                failure(ErrorCode::Invalid, "Move YETI_HOME outside the checkout")
            );
        }
        let instances = root.join("instances");
        if repo.is_some() {
            for path in [&instances, &root.join("locks"), &root.join("archive")] {
                platform::private_dir(path)?;
            }
        }
        Ok(Self { root, instances })
    }

    pub fn ids(&self) -> Result<Vec<String>> {
        if !self.instances.try_exists()? {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.instances)? {
            let entry = entry?;
            let id = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Invalid VM ID"))?;
            ensure!(
                entry.file_type()?.is_dir()
                    && id.len() == 64
                    && id.bytes().all(|b| b.is_ascii_hexdigit()),
                "Unexpected file in the Yeti instance directory"
            );
            ids.push(id);
        }
        ids.sort_unstable();
        Ok(ids)
    }

    pub fn lock(&self, repo: &Path, name: &str) -> Result<(String, File)> {
        ensure!(
            valid_name(name),
            failure(ErrorCode::Invalid, "Use a valid environment name")
        );
        let id = format!(
            "{:x}",
            Sha256::new()
                .chain_update(repo.as_os_str().as_encoded_bytes())
                .chain_update([0])
                .chain_update(name)
                .finalize()
        );
        let file = self.acquire(&id)?;
        Ok((id, file))
    }

    pub fn acquire(&self, name: &str) -> Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("locks").join(name))?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match FileExt::try_lock_exclusive(&file) {
                Ok(()) => return Ok(file),
                Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                    ensure!(
                        Instant::now() < deadline,
                        failure(
                            ErrorCode::Busy,
                            "Another VM transition is in progress. Retry later"
                        )
                    );
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub fn create(&self, repo: &Path, vm: &Instance) -> Result<()> {
        let stage = Builder::new()
            .prefix("new-")
            .tempdir_in(self.root.join("locks"))?;
        ssh::keygen(repo, stage.path())?;
        let disk = File::create_new(stage.path().join("data.img"))?;
        platform::sparse(&disk)?;
        disk.set_len(vm.disk_size())?;
        disk.sync_all()?;
        drop(disk);
        vm.save(stage.path())?;
        let _index = self.acquire("index")?;
        ensure!(
            self.ids()?.len() < 1024,
            failure(ErrorCode::Busy, "Archive an unused VM first")
        );
        fs::rename(stage.path(), self.instances.join(&vm.id))?;
        let _ = stage.keep();
        Ok(())
    }

    pub fn archive(&self, vm: &Instance) -> Result<String> {
        let dir = Builder::new()
            .prefix(&vm.id)
            .tempdir_in(self.root.join("archive"))?;
        let _index = self.acquire("index")?;
        let path = dir.keep();
        fs::rename(self.instances.join(&vm.id), path.join("instance"))?;
        Ok(path.file_name().unwrap().to_string_lossy().into_owned())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Instance {
    pub version: u8,
    pub id: String,
    pub name: String,
    pub arch: String,
    pub image: PathBuf,
    pub accel: String,
    pub config: Config,
    #[serde(default = "protect_existing_disk")]
    pub initialized: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    pub run: Option<Run>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub host_key: Option<String>,
}

fn protect_existing_disk() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Run {
    pub port: u16,
    pub pid: u32,
    pub identity: Option<String>,
    pub ready: bool,
}

impl Instance {
    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut file = NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(dir.join("state.json"))?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(())
    }

    pub fn load(dir: &Path) -> Result<Self> {
        if !dir.try_exists()? {
            bail!(failure(
                ErrorCode::NotFound,
                "Use up to create this environment first"
            ))
        }
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Invalid instance directory"
        );
        let mut vm: Self = serde_json::from_reader(File::open(dir.join("state.json"))?)
            .context("Invalid VM state. Retain the data disk and check private Yeti storage")?;
        ensure!(
            vm.version == 1
                && dir.file_name() == Some(vm.id.as_ref())
                && valid_name(&vm.name)
                && vm.image.is_absolute()
                && vm.run.as_ref().is_none_or(
                    |r| r.port != 0 && (!r.ready || (vm.initialized && vm.host_key.is_some()))
                )
                && matches!(vm.arch.as_str(), "aarch64" | "x86_64")
                && matches!(vm.accel.as_str(), "kvm" | "hvf" | "whpx" | "tcg"),
            "Invalid VM state. Retain the data disk and check private Yeti storage"
        );
        vm.config.validate()?;
        Ok(vm)
    }

    pub fn disk_size(&self) -> u64 {
        u64::from(self.config.disk_gib) << 30
    }

    pub fn verify_disk(&self, dir: &Path) -> Result<()> {
        let disk = dir
            .join("data.img")
            .symlink_metadata()
            .context("Recover the original data disk before continuing")?;
        ensure!(
            disk.is_file() && disk.len() == self.disk_size(),
            failure(
                ErrorCode::Conflict,
                "Recover the original data disk before continuing"
            )
        );
        Ok(())
    }

    pub fn active(&self) -> Result<bool> {
        let Some(run) = &self.run else {
            return Ok(false);
        };
        ensure!(
            run.pid != 0,
            failure(
                ErrorCode::Busy,
                "Launch was interrupted. Check QEMU before recovering this instance"
            )
        );
        let Some(current) = platform::identity(run.pid)
            .context("Cannot confirm QEMU status. Check the guest before retrying")?
        else {
            return Ok(false);
        };
        let expected = run
            .identity
            .as_ref()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                failure(
                    ErrorCode::Busy,
                    "Cannot verify this launch. Check QEMU before recovering the instance",
                )
            })?;
        Ok(*expected == current)
    }

    pub fn status(&self) -> Result<&'static str> {
        Ok(if !self.active()? {
            "stopped"
        } else if self.run.as_ref().is_some_and(|r| r.ready) && self.host_key.is_some() {
            "running"
        } else {
            "unknown"
        })
    }

    pub fn summary(&self, status: &str) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "arch": self.arch,
            "state": status,
            "accel": self.accel,
            "software": self.accel == "tcg",
        })
    }
}
