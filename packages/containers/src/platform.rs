use anyhow::{Context, Result, bail, ensure};
use std::borrow::Cow;
use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

pub(crate) fn default_home() -> Option<PathBuf> {
    #[cfg(windows)]
    let home = PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Yeti");
    #[cfg(target_os = "macos")]
    let home = PathBuf::from(env::var_os("HOME")?).join("Library/Application Support/Yeti");
    #[cfg(all(unix, not(target_os = "macos")))]
    let home = PathBuf::from(env::var_os("HOME")?).join(".local/share/yeti");
    Some(home)
}

#[cfg(unix)]
pub(crate) fn private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)?;
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_dir()
            && metadata.mode() & 0o077 == 0
            && metadata.uid() == unsafe { libc::geteuid() },
        "Use a private Yeti directory owned by the current user with mode 0700"
    );
    Ok(())
}

#[cfg(windows)]
pub(crate) fn private_dir(path: &Path) -> Result<()> {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};
    use windows_sys::core::w;

    fs::create_dir_all(path.parent().context("Invalid Yeti directory")?)?;
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 0,
    };
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;FA;;;OW)(A;OICIIO;FA;;;CO)"),
            SDDL_REVISION_1,
            &mut attributes.lpSecurityDescriptor,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let created = unsafe { CreateDirectoryW(name.as_ptr(), &attributes) };
    let error = io::Error::last_os_error();
    unsafe { LocalFree(attributes.lpSecurityDescriptor) };
    if created == 0 && error.kind() != io::ErrorKind::AlreadyExists {
        return Err(error.into());
    }
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Use a private Yeti directory without links"
    );
    Ok(())
}

pub(crate) fn command_path(path: &Path) -> Cow<'_, Path> {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut components = path.components();
        if let Some(Component::Prefix(prefix)) = components.next() {
            let mut native = match prefix.kind() {
                Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", char::from(drive))),
                Prefix::VerbatimUNC(server, share) => {
                    let mut unc = std::ffi::OsString::from(r"\\");
                    unc.push(server);
                    unc.push(r"\");
                    unc.push(share);
                    PathBuf::from(unc)
                }
                _ => return Cow::Borrowed(path),
            };
            for component in components {
                if let Component::Normal(name) = component {
                    native.push(name);
                }
            }
            return Cow::Owned(native);
        }
    }
    Cow::Borrowed(path)
}

pub(crate) fn tool(repo: &Path, name: &str) -> Result<Command> {
    let binary = format!("{}{}", name, env::consts::EXE_SUFFIX);
    let path = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .filter_map(|dir| dir.join(&binary).canonicalize().ok())
        .find(|path| path.is_file() && !path.starts_with(repo))
        .with_context(|| format!("Install {binary} on PATH outside the checkout"))?;
    let mut command = Command::new(command_path(&path).as_os_str());
    command.env_clear();
    for var in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SystemRoot",
        "ProgramData",
        "WINDIR",
        "LOCALAPPDATA",
        "TMP",
        "TEMP",
        "TMPDIR",
    ] {
        if let Some(value) = env::var_os(var) {
            command.env(var, value);
        }
    }
    Ok(command)
}

pub(crate) fn wait(child: &mut Child, timeout: Duration) -> Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            bail!("OpenSSH timed out. Check the local SSH installation and VM status")
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(unix)]
pub(crate) fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(windows)]
pub(crate) fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

#[cfg(unix)]
pub(crate) fn alive(pid: u32) -> Result<bool> {
    if unsafe { libc::getpgid(pid.try_into()?) } >= 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        return Ok(false);
    }
    Err(error.into())
}

#[cfg(windows)]
pub(crate) fn alive(pid: u32) -> Result<bool> {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(false);
        }
        return Err(error.into());
    }
    let result = unsafe { WaitForSingleObject(handle, 0) };
    unsafe { CloseHandle(handle) };
    match result {
        WAIT_OBJECT_0 => Ok(false),
        WAIT_TIMEOUT => Ok(true),
        _ => bail!("Cannot check the QEMU process"),
    }
}

#[cfg(unix)]
pub(crate) fn sparse(_: &File) -> Result<()> {
    Ok(())
}

#[cfg(windows)]
pub(crate) fn sparse(file: &File) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;
    use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE};
    let mut returned = 0;
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            null_mut(),
            0,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error())
            .context("Use a volume with sparse file support for YETI_HOME");
    }
    Ok(())
}
