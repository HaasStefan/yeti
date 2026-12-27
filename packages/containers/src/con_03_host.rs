use crate::state::{Home, Instance};
use crate::{boot, ssh};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use yeti_protocol::ErrorCode;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub cpus: u32,
    pub memory_mib: u32,
    pub disk_gib: u32,
    pub packages: Vec<String>,
}

impl Config {
    pub(crate) fn validate(&mut self) -> Result<()> {
        ensure!(
            (1..=16).contains(&self.cpus)
                && (512..=32768).contains(&self.memory_mib)
                && (2..=256).contains(&self.disk_gib),
            failure(
                ErrorCode::Invalid,
                "VM resources exceed the supported limits"
            )
        );
        validate_packages(&mut self.packages)
    }
}

pub fn validate_packages(packages: &mut [String]) -> Result<()> {
    packages.sort_unstable();
    ensure!(
        packages.len() <= 64
            && packages.windows(2).all(|pair| pair[0] != pair[1])
            && packages.iter().all(|p| {
                (1..=64).contains(&p.len())
                    && p.as_bytes()[0].is_ascii_alphanumeric()
                    && p.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_+-".contains(&b))
            }),
        failure(
            ErrorCode::Invalid,
            "Check the guest package names and remove duplicates"
        )
    );
    Ok(())
}

pub enum Action {
    Up {
        image: Option<PathBuf>,
        accel: String,
        config: Config,
    },
    Start,
    Stop,
    Rebuild {
        image: Option<PathBuf>,
        config: Config,
    },
    Destroy,
}

#[derive(Debug)]
struct Failure(ErrorCode, &'static str);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.1)
    }
}

impl std::error::Error for Failure {}

pub(crate) fn failure(code: ErrorCode, message: &'static str) -> anyhow::Error {
    Failure(code, message).into()
}

pub fn error_code(error: &anyhow::Error) -> ErrorCode {
    error
        .downcast_ref::<Failure>()
        .map_or(ErrorCode::Unavailable, |e| e.0)
}

pub fn manage(repo: &Path, name: &str, action: Action) -> Result<Value> {
    let home = Home::open(Some(repo))?;
    let (id, _lock) = home.lock(repo, name)?;
    let dir = home.instances.join(&id);
    let vm = if let Action::Up {
        image,
        accel,
        mut config,
    } = action
    {
        config.validate()?;
        let accel = boot::accelerator(&accel)?;
        if dir.try_exists()? {
            let mut vm = Instance::load(&dir)?;
            let active = vm.active()?;
            ensure!(
                vm.config == config,
                failure(
                    ErrorCode::Conflict,
                    "Use rebuild to change guest settings or choose another environment name"
                )
            );
            ensure!(
                vm.accel == accel || (!active && !vm.initialized),
                failure(
                    ErrorCode::Conflict,
                    "Use the original accelerator or choose another environment name"
                )
            );
            let image = boot::Image::read(repo, image, Some(&vm.image), &config, &accel)?;
            ensure!(
                image.dir == vm.image && image.arch == vm.arch,
                failure(ErrorCode::Conflict, "Use rebuild to change the guest image")
            );
            if active {
                ssh::ready(repo, &dir, &mut vm)?;
            } else {
                let qemu = image.launcher(repo, &accel)?;
                vm.accel = accel;
                boot::launch(repo, &dir, &mut vm, image, qemu)?;
            }
            vm
        } else {
            let image = boot::Image::read(repo, image, None, &config, &accel)?;
            let mut vm = Instance {
                version: 1,
                id,
                name: name.into(),
                arch: image.arch.clone(),
                image: image.dir.clone(),
                accel,
                config,
                initialized: false,
                run: None,
                host_key: None,
            };
            let qemu = image.launcher(repo, &vm.accel)?;
            home.create(repo, &vm)?;
            boot::launch(repo, &dir, &mut vm, image, qemu)?;
            vm
        }
    } else {
        let mut vm = Instance::load(&dir)?;
        match action {
            Action::Start if vm.active()? => ssh::ready(repo, &dir, &mut vm)?,
            Action::Start | Action::Rebuild { .. } => {
                let start = matches!(action, Action::Start);
                let (selected, config) = match action {
                    Action::Rebuild { image, mut config } => {
                        config.validate()?;
                        ensure!(
                            config.disk_gib == vm.config.disk_gib,
                            failure(
                                ErrorCode::Conflict,
                                "Keep the existing disk size when rebuilding"
                            )
                        );
                        (image, config)
                    }
                    _ => (Some(vm.image.clone()), vm.config.clone()),
                };
                let image = boot::Image::read(repo, selected, Some(&vm.image), &config, &vm.accel)?;
                ensure!(
                    !start || image.dir == vm.image,
                    failure(ErrorCode::Conflict, "Use rebuild to change the guest image")
                );
                ensure!(
                    vm.arch == image.arch,
                    failure(
                        ErrorCode::Conflict,
                        "Use an image for the existing guest architecture"
                    )
                );
                let qemu = image.launcher(repo, &vm.accel)?;
                if vm.active()? {
                    vm.verify_disk(&dir)?;
                    ssh::stop(repo, &dir, &mut vm)?;
                }
                boot::launch(repo, &dir, &mut vm, image, qemu)?;
            }
            Action::Stop => ssh::stop(repo, &dir, &mut vm)?,
            Action::Destroy => {
                ensure!(
                    !vm.active()?,
                    failure(ErrorCode::Conflict, "Stop the guest before archiving it")
                );
                vm.verify_disk(&dir)?;
                let mut data = vm.summary("archived");
                data["archive"] = json!(home.archive(&vm)?);
                return Ok(data);
            }
            Action::Up { .. } => unreachable!(),
        }
        vm
    };
    let status = vm.status()?;
    ensure!(
        vm.run.is_none() || status == "running",
        "Guest exited. Check the private QEMU log before restarting"
    );
    Ok(vm.summary(status))
}

pub fn list() -> Result<Value> {
    let home = Home::open(None)?;
    let mut result = Vec::new();
    if !home.instances.try_exists()? {
        return Ok(Value::Array(result));
    }
    let _index = home.acquire("index")?;
    for id in home.ids()? {
        let dir = home.instances.join(&id);
        let vm =
            Instance::load(&dir).context("Cannot read VM state. Check private Yeti storage")?;
        result.push(vm.summary(vm.status().unwrap_or("unknown")));
    }
    Ok(Value::Array(result))
}

pub fn connect(repo: &Path, name: &str) -> Result<Command> {
    let home = Home::open(Some(repo))?;
    let (id, _lock) = home.lock(repo, name)?;
    let dir = home.instances.join(id);
    let vm = Instance::load(&dir)?;
    ensure!(
        vm.status()? == "running",
        failure(
            ErrorCode::Conflict,
            "Start the environment before connecting"
        )
    );
    ssh::command(repo, &dir, &vm)
}
