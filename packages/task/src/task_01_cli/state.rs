use std::env;
use std::fs::{self, DirBuilder, File};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use fs2::FileExt;
use rustix::process::geteuid;

use super::{Failure, Result};

pub fn root() -> Result<PathBuf> {
    let cwd = env::current_dir().map_err(|_| Failure::invalid("Use an accessible checkout."))?;
    for dir in cwd.ancestors() {
        let settings = dir.join(".yeti");
        match settings.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(Failure::invalid("Use a real .yeti directory, not a link.")),
        }
        match settings.join("task.json").symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() => return Ok(dir.to_owned()),
            _ => {
                return Err(Failure::invalid(
                    "Use a regular .yeti/task.json file, not a link.",
                ));
            }
        }
    }
    Err(Failure::invalid(
        "Run inside a checkout with .yeti/task.json. See yeti task schema.",
    ))
}

fn home() -> Result<PathBuf> {
    if let Some(path) = env::var_os("YETI_TASK_HOME") {
        return Ok(path.into());
    }
    #[cfg(target_os = "linux")]
    {
        let guest = Path::new("/var/lib/yeti/tasks/1001");
        if geteuid().as_raw() == 1001 && guest.exists() {
            return Ok(guest.to_owned());
        }
    }
    let xdg = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|path| PathBuf::from(path).join(".local/state")))
        .ok_or_else(|| Failure::invalid("Set HOME or an absolute YETI_TASK_HOME."))?;
    Ok(xdg.join("yeti/tasks"))
}

fn private(path: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.uid() != geteuid().as_raw() || meta.mode() & 0o077 != 0 {
        return Err(Failure::invalid(
            "Use a private YETI_TASK_HOME owned by you with mode 0700.",
        ));
    }
    Ok(())
}

pub fn project(root: &Path, project: &str) -> Result<PathBuf> {
    let base = home()?;
    let state = base.join(project);
    if !base.is_absolute()
        || base.components().any(|part| part == Component::ParentDir)
        || base.starts_with(root)
        || root.starts_with(&state)
    {
        return Err(Failure::invalid(
            "Use an absolute YETI_TASK_HOME outside the checkout without '..'.",
        ));
    }
    for path in state.ancestors() {
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_dir() => {
                return Err(Failure::invalid(
                    "Use a YETI_TASK_HOME without symbolic links or files in the path.",
                ));
            }
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    private(&base)?;
    private(&state)?;
    Ok(state)
}

pub fn lock(state: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join("run.lock"))?;
    file.try_lock_exclusive()?;
    Ok(file)
}
