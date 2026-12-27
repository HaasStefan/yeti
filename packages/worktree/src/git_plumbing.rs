use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .arg("--git-dir")
        .arg(dir)
        .stdin(Stdio::null());
    command
}

pub(crate) fn output(command: &mut Command, input: Option<&str>) -> Result<Vec<u8>> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let write_result = input.map(|line| writeln!(child.stdin.take().unwrap(), "{line}"));
    let result = child.wait_with_output()?;
    ensure!(
        result.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&result.stderr).trim_end()
    );
    write_result.transpose()?;
    Ok(result.stdout)
}

pub(crate) fn format(oid: &str) -> Result<&'static str> {
    ensure!(
        oid.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid object ID"
    );
    match oid.len() {
        40 => Ok("sha1"),
        64 => Ok("sha256"),
        _ => bail!("expected a full object ID"),
    }
}

pub(crate) fn init(dir: &Path, commit: &str) -> Result<()> {
    let format = format(commit)?;
    fs::create_dir(dir).context("expected a new Git directory")?;
    output(
        git(dir).args([
            "init",
            "--bare",
            "--template=",
            "--initial-branch=work",
            &format!("--object-format={format}"),
        ]),
        None,
    )?;
    Ok(())
}

pub(crate) fn directory(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "expected a directory: {}",
        path.display()
    );
    Ok(())
}

pub(crate) fn regular(path: &Path) -> Result<File> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "expected a regular file"
    );
    Ok(OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?)
}
