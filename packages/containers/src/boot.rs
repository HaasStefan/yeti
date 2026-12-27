use crate::Config;
use crate::con_03_host::{failure, validate_packages};
use crate::state::{Instance, Run};
use crate::{platform, ssh};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::env;
use std::fs::File;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use yeti_protocol::ErrorCode;

pub(crate) fn accelerator(value: &str) -> Result<String> {
    let native = match env::consts::OS {
        "linux" => "kvm",
        "macos" => "hvf",
        "windows" => "whpx",
        _ => bail!("Use a Linux, macOS or Windows host"),
    };
    match value {
        "auto" => Ok(native.into()),
        "tcg" => Ok("tcg".into()),
        name if name == native => Ok(native.into()),
        _ => bail!(failure(
            ErrorCode::Invalid,
            "Use the native accelerator or request --accel tcg explicitly"
        )),
    }
}

fn remedy(accel: &str) -> &'static str {
    match accel {
        "kvm" => "Enable KVM and grant access to /dev/kvm or explicitly select --accel tcg",
        "hvf" => "Install QEMU with Hypervisor.framework support or explicitly select --accel tcg",
        "whpx" => {
            "Enable Windows Hypervisor Platform and install QEMU with WHPX or explicitly select --accel tcg"
        }
        _ => "Install QEMU with TCG support and check the guest image",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    arch: String,
    init: String,
    packages: Vec<String>,
}

pub(crate) struct Image {
    pub dir: PathBuf,
    pub arch: String,
    init: String,
    kernel: PathBuf,
    initrd: PathBuf,
    store: PathBuf,
}

impl Image {
    pub fn read(
        repo: &Path,
        selected: Option<PathBuf>,
        recorded: Option<&Path>,
        config: &Config,
        accel: &str,
    ) -> Result<Self> {
        let dir = selected
            .or_else(|| env::var_os("YETI_IMAGE_DIR").map(PathBuf::from))
            .or_else(|| recorded.map(Path::to_owned))
            .context("Select a trusted VM image with --image DIR or YETI_IMAGE_DIR")?
            .canonicalize()
            .context("Cannot find the selected VM image directory")?;
        ensure!(
            !dir.starts_with(repo),
            failure(
                ErrorCode::Invalid,
                "Select a trusted image outside the checkout"
            )
        );
        let artifact = |name: &str| -> Result<PathBuf> {
            let path = dir
                .join(name)
                .canonicalize()
                .with_context(|| format!("Install the VM image file {name}"))?;
            ensure!(
                !path.starts_with(repo) && path.is_file(),
                failure(
                    ErrorCode::Invalid,
                    "Use regular VM image files outside the checkout"
                )
            );
            Ok(path)
        };
        let mut manifest: Manifest = serde_json::from_reader(File::open(artifact("image.json")?)?)
            .map_err(|_| failure(ErrorCode::Invalid, "Use a valid version 1 image.json"))?;
        let init = manifest
            .init
            .strip_prefix("/nix/store/")
            .and_then(|s| s.strip_suffix("/init"));
        ensure!(
            manifest.version == 1
                && matches!(manifest.arch.as_str(), "aarch64" | "x86_64")
                && init.is_some_and(|s| {
                    !matches!(s, "" | "." | "..")
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b))
                }),
            failure(
                ErrorCode::Invalid,
                "Use a version 1 image with a supported architecture and Nix init path"
            )
        );
        validate_packages(&mut manifest.packages)?;
        ensure!(
            manifest.packages == config.packages,
            failure(
                ErrorCode::Conflict,
                "Build an image with the configured guest packages"
            )
        );
        accelerator(accel)?;
        ensure!(
            accel == "tcg" || manifest.arch == env::consts::ARCH,
            "Install an image for {} or explicitly select --accel tcg",
            env::consts::ARCH
        );
        let kernel = artifact("kernel")?;
        let initrd = artifact("initrd")?;
        let store = artifact("store.img")?;
        Ok(Self {
            dir,
            arch: manifest.arch,
            init: manifest.init,
            kernel,
            initrd,
            store,
        })
    }

    pub fn launcher(&self, repo: &Path, accel: &str) -> Result<Command> {
        if accel == "kvm" {
            File::options()
                .read(true)
                .write(true)
                .open("/dev/kvm")
                .context(remedy(accel))?;
        }
        platform::tool(repo, &format!("qemu-system-{}", self.arch))
    }

    fn configure(
        self,
        qemu: &mut Command,
        dir: &Path,
        vm: &Instance,
        port: u16,
        new: bool,
    ) -> Result<()> {
        let (machine, console) = if self.arch == "aarch64" {
            ("virt", "ttyAMA0")
        } else {
            ("q35", "ttyS0")
        };
        let cpu = match vm.accel.as_str() {
            "tcg" => "max",
            "whpx" if self.arch == "x86_64" => "qemu64",
            _ => "host",
        };
        let mut args = format!("init={} console={console} root=fstab", self.init);
        if new {
            args.push_str(" yeti.initialize=1");
        }
        let store = platform::command_path(&self.store)
            .to_str()
            .context("Use a UTF-8 image directory")?
            .replace(',', ",,");
        let forward = format!("user,id=lan,restrict=on,hostfwd=tcp:127.0.0.1:{port}-:22");
        let store = format!("file={store},format=raw,if=none,id=store,readonly=on");
        qemu.current_dir(platform::command_path(dir))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(dir.join("qemu.log"))?)
            .args([
                "-no-user-config",
                "-nodefaults",
                "-no-reboot",
                "-display",
                "none",
                "-monitor",
                "none",
            ])
            .args(["-machine", machine, "-accel", &vm.accel, "-cpu", cpu])
            .args([
                "-smp",
                &vm.config.cpus.to_string(),
                "-m",
                &vm.config.memory_mib.to_string(),
            ])
            .arg("-kernel")
            .arg(platform::command_path(&self.kernel).as_os_str())
            .arg("-initrd")
            .arg(platform::command_path(&self.initrd).as_os_str())
            .args(["-append", &args, "-serial", "file:serial.log"])
            .args(["-fw_cfg", "name=opt/yeti/key,file=id_ed25519.pub"])
            .args([
                "-drive",
                &store,
                "-device",
                "virtio-blk-pci,drive=store,serial=yeti-store",
            ])
            .args([
                "-drive",
                "file=data.img,format=raw,if=none,id=data",
                "-device",
                "virtio-blk-pci,drive=data,serial=yeti-data",
            ])
            .args([
                "-netdev",
                &forward,
                "-device",
                "virtio-net-pci,netdev=lan",
                "-device",
                "virtio-rng-pci",
            ]);
        platform::detach(qemu);
        Ok(())
    }
}

pub(crate) fn launch(
    repo: &Path,
    dir: &Path,
    vm: &mut Instance,
    image: Image,
    mut qemu: Command,
    new: bool,
) -> Result<()> {
    vm.verify_disk(dir)?;
    platform::tool(repo, "ssh")?;
    for key in ["id_ed25519", "id_ed25519.pub"] {
        ensure!(
            dir.join(key).symlink_metadata().is_ok_and(|m| m.is_file()),
            "Restore the original guest SSH identity before starting"
        );
    }
    File::create(dir.join("serial.log"))?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    vm.image = image.dir.clone();
    image.configure(&mut qemu, dir, vm, port, new)?;
    vm.run = Some(Run {
        port,
        pid: 0,
        ready: false,
    });
    vm.save(dir)?;
    drop(listener);
    let mut child = match qemu.spawn() {
        Ok(child) => child,
        Err(error) => {
            vm.run = None;
            vm.save(dir)?;
            return Err(error).context(remedy(&vm.accel));
        }
    };
    vm.run.as_mut().unwrap().pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    vm.save(dir)?;
    if let Err(error) = ssh::ready(repo, dir, vm) {
        if !vm.active()? {
            vm.run = None;
            vm.save(dir)?;
            return Err(error).context(remedy(&vm.accel));
        }
        return Err(error);
    }
    Ok(())
}
