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
pub(crate) fn spawn(command: &mut Command) -> io::Result<Child> {
    command.spawn()
}

#[cfg(windows)]
pub(crate) fn spawn(command: &mut Command) -> io::Result<Child> {
    use std::os::windows::io::AsRawHandle;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{
        GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
        SetHandleInformation,
    };

    static SPAWN: Mutex<()> = Mutex::new(());
    struct Restore(Vec<HANDLE>);
    impl Drop for Restore {
        fn drop(&mut self) {
            for &handle in &self.0 {
                unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
            }
        }
    }

    let _lock = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let mut restore = Restore(Vec::new());
    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            continue;
        }
        let mut flags = 0;
        if unsafe { GetHandleInformation(handle, &mut flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if flags & HANDLE_FLAG_INHERIT != 0 {
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            restore.0.push(handle);
        }
    }
    command.spawn()
}

#[cfg(target_os = "linux")]
pub(crate) fn identity(pid: u32) -> Result<Option<String>> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    let stat = match fs::read(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let fields = stat
        .rsplit(|&b| b == b')')
        .next()
        .context("Missing process details")?;
    let mut fields = std::str::from_utf8(fields)?.split_ascii_whitespace();
    if matches!(fields.next(), Some("Z" | "X")) {
        return Ok(None);
    }
    let start: u64 = fields
        .nth(18)
        .context("Missing process start time")?
        .parse()?;
    Ok(Some(format!("{}:{start}", boot.trim())))
}

#[cfg(target_os = "macos")]
pub(crate) fn identity(pid: u32) -> Result<Option<String>> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    let count = unsafe {
        libc::proc_pidinfo(
            pid.try_into()?,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if count != size {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(None);
        }
        return Err(error.into());
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_status == libc::SZOMB {
        return Ok(None);
    }
    Ok(Some(format!(
        "{}:{}",
        info.pbi_start_tvsec, info.pbi_start_tvusec
    )))
}

#[cfg(windows)]
pub(crate) fn identity(pid: u32) -> Result<Option<String>> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    };
    let handle = unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        )
    };
    if handle.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(None);
        }
        return Err(error.into());
    }
    let _owner = unsafe { OwnedHandle::from_raw_handle(handle) };
    match unsafe { WaitForSingleObject(handle, 0) } {
        WAIT_OBJECT_0 => return Ok(None),
        WAIT_TIMEOUT => (),
        _ => bail!("Cannot check the QEMU process"),
    }
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    if unsafe { GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(Some(format!(
        "{}:{}",
        start.dwHighDateTime, start.dwLowDateTime
    )))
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
