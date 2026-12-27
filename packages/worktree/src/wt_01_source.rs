use crate::git_plumbing::{directory, format, git, init, output, regular};
use anyhow::{Context, Result, bail, ensure};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, lchown, symlink};
use std::path::{Component, Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Stdio};

fn repository(repo: &Path) -> Result<PathBuf> {
    directory(repo)?;
    let admin = repo.join(".git");
    if admin.try_exists()? {
        Ok(admin)
    } else {
        Ok(repo.to_owned())
    }
}

fn text(dir: &Path, args: &[&str]) -> Result<String> {
    let bytes = output(git(dir).args(args), None)?;
    Ok(String::from_utf8(bytes)?.trim_end().to_owned())
}

fn check_commit(dir: &Path, commit: &str) -> Result<()> {
    ensure!(
        format(commit)? == text(dir, &["rev-parse", "--show-object-format"])?,
        "wrong object ID format"
    );
    ensure!(
        text(dir, &["cat-file", "-t", commit])? == "commit",
        "not a commit"
    );
    Ok(())
}

pub fn resolve(repo: &Path, revision: &str) -> Result<String> {
    ensure!(
        !revision.is_empty() && !revision.starts_with('-'),
        "invalid revision"
    );
    let dir = repository(repo)?;
    let names = if revision.starts_with("refs/") {
        ensure!(
            revision.starts_with("refs/heads/") || revision.starts_with("refs/tags/"),
            "expected a local branch or tag"
        );
        vec![revision.to_owned()]
    } else {
        vec![
            format!("refs/heads/{revision}"),
            format!("refs/tags/{revision}"),
        ]
    };
    output(git(&dir).args(["check-ref-format", &names[0]]), None)?;
    let refs = output(
        git(&dir)
            .args(["for-each-ref", "--format=%(objectname) %(refname)"])
            .args(&names),
        None,
    )?;
    let mut matches = refs.split(|b| *b == b'\n').filter_map(|line| {
        let split = line.iter().position(|b| *b == b' ')?;
        names
            .iter()
            .any(|name| name.as_bytes() == &line[split + 1..])
            .then_some(&line[..split])
    });
    let id = matches.next();
    if format(revision).is_ok() {
        ensure!(id.is_none(), "ambiguous revision");
        check_commit(&dir, revision)?;
        return Ok(revision.to_ascii_lowercase());
    }
    let id = std::str::from_utf8(id.context("unknown revision")?)?;
    ensure!(matches.next().is_none(), "ambiguous revision");
    let commit = text(
        &dir,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{id}^{{commit}}"),
        ],
    )?;
    format(&commit)?;
    Ok(commit)
}

fn lock(parent: &Path, commit: &str) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(parent.join(format!(".{commit}.lock")))?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(file)
}

fn complete(base: &Path, commit: &str) -> Result<bool> {
    match base.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        other => ensure!(other?.is_dir(), "invalid base directory"),
    }
    directory(&base.join("tree"))?;
    directory(&base.join("objects"))?;
    let pack = base.join("objects/pack");
    directory(&pack)?;
    let mut marker = String::new();
    regular(&base.join("complete"))?
        .take(132)
        .read_to_string(&mut marker)?;
    let (stored, hash) = marker.split_once('\n').context("incomplete base")?;
    ensure!(
        stored == commit && format(hash)? == format(commit)?,
        "wrong base"
    );
    for ext in ["pack", "idx"] {
        ensure!(
            regular(&pack.join(format!("pack-{hash}.{ext}")))?
                .metadata()?
                .len()
                > 0,
            "empty pack file"
        );
    }
    Ok(true)
}

pub fn prepare(repo: &Path, commit: &str, base: &Path) -> Result<()> {
    format(commit)?;
    ensure!(
        base.is_absolute() && base.file_name() == Some(OsStr::new(commit)),
        "invalid base key"
    );
    let parent = base.parent().context("missing base parent")?;
    directory(parent)?;
    let _lock = lock(parent, commit)?;
    if complete(base, commit)? {
        return Ok(());
    }
    let source = repository(repo)?;
    check_commit(&source, commit)?;
    let objects = output(
        git(&source).args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ]),
        None,
    )?;
    let alternate = OsStr::from_bytes(objects.strip_suffix(b"\n").context("missing object path")?);
    let parent_dir = File::open(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".import-")
        .tempdir_in(parent)?;
    let dir = stage.path().join("git");
    init(&dir, commit)?;
    let hash = String::from_utf8(output(
        git(&dir)
            .env(
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                std::env::join_paths([alternate])?,
            )
            .args(["pack-objects", "--revs", "--no-use-bitmap-index"])
            .arg(dir.join("objects/pack/pack")),
        Some(commit),
    )?)?;
    let hash = hash.trim_end();
    ensure!(format(hash)? == format(commit)?, "invalid pack ID");
    output(
        git(&dir).args([
            "-c",
            "fsck.badFilemode=error",
            "-c",
            "fsck.zeroPaddedFilemode=error",
            "-c",
            "fsck.fullPathname=error",
            "fsck",
            "--full",
            "--strict",
            "--no-reflogs",
            "--no-dangling",
            commit,
        ]),
        None,
    )
    .context("incomplete or invalid Git history")?;
    let tree = stage.path().join("tree");
    fs::create_dir(&tree)?;
    let entries = output(
        git(&dir).args(["ls-tree", "-rtz", "--full-tree", commit]),
        None,
    )?;
    extract(&dir, &tree, &entries)?;
    fs::rename(dir.join("objects"), stage.path().join("objects"))?;
    fs::remove_dir_all(dir)?;
    fs::write(stage.path().join("complete"), format!("{commit}\n{hash}"))?;
    seal(stage.path())?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    flush_volume(&parent_dir)?;
    fs::rename(stage.path(), base)?;
    parent_dir.sync_all()?;
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn flush_volume(parent: &File) -> Result<()> {
    #[cfg(target_os = "linux")]
    let result = unsafe { libc::syncfs(parent.as_raw_fd()) };
    #[cfg(target_os = "macos")]
    let result = {
        unsafe extern "C" {
            fn fsync_volume_np(fd: libc::c_int, flags: libc::c_int) -> libc::c_int;
        }
        const SYNC_VOLUME_FULLSYNC: libc::c_int = 0x01;
        const SYNC_VOLUME_WAIT: libc::c_int = 0x02;
        unsafe { fsync_volume_np(parent.as_raw_fd(), SYNC_VOLUME_FULLSYNC | SYNC_VOLUME_WAIT) }
    };
    if result != 0 {
        return Err(io::Error::last_os_error()).context("flush staged base");
    }
    Ok(())
}

fn seal(root: &Path) -> Result<()> {
    let metadata = root.symlink_metadata()?;
    let as_root = metadata.uid() == 0;
    if as_root && metadata.gid() != 0 {
        lchown(root, Some(0), Some(0))?;
    }
    let mut dirs = vec![root.to_owned()];
    let mut index = 0;
    while index < dirs.len() {
        for entry in fs::read_dir(&dirs[index])? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if as_root && entry.metadata()?.gid() != 0 {
                lchown(entry.path(), Some(0), Some(0))?;
            }
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if !kind.is_symlink() {
                let file = regular(&entry.path())?;
                let mode = if entry.path().starts_with(root.join("objects")) {
                    0o444
                } else if file.metadata()?.permissions().mode() & 0o111 != 0 {
                    0o755
                } else {
                    0o644
                };
                file.set_permissions(Permissions::from_mode(mode))?;
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                file.sync_all()?;
            }
        }
        index += 1;
    }
    for dir in dirs.iter().rev() {
        let file = File::open(dir)?;
        file.set_permissions(Permissions::from_mode(0o755))?;
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        file.sync_all()?;
    }
    Ok(())
}

fn extract(dir: &Path, tree: &Path, entries: &[u8]) -> Result<()> {
    let mut child = git(dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = write_tree(
        tree,
        entries,
        child.stdin.take().unwrap(),
        BufReader::new(child.stdout.take().unwrap()),
    );
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "cannot read Git blobs");
    Ok(())
}

fn safe_name(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..")
        && !name.eq_ignore_ascii_case(b".git")
        && !name.eq_ignore_ascii_case(b"git~1")
}

fn write_tree(
    tree: &Path,
    entries: &[u8],
    mut input: ChildStdin,
    mut data: BufReader<ChildStdout>,
) -> Result<()> {
    let mut links = Vec::new();
    for entry in entries.split(|b| *b == 0).filter(|entry| !entry.is_empty()) {
        let tab = entry
            .iter()
            .position(|b| *b == b'\t')
            .context("missing tree path")?;
        let header = std::str::from_utf8(&entry[..tab])?;
        let (mode, id) = header.rsplit_once(' ').context("missing object ID")?;
        let path = &entry[tab + 1..];
        ensure!(
            path.split(|b| *b == b'/').all(safe_name),
            "unsafe source path"
        );
        let file = tree.join(OsStr::from_bytes(path));
        if mode == "040000 tree" {
            fs::create_dir(file)?;
            continue;
        }
        ensure!(
            matches!(mode, "100644 blob" | "100755 blob" | "120000 blob"),
            "unsupported Git entry: {mode}"
        );
        writeln!(input, "{id}")?;
        let mut response = String::new();
        data.read_line(&mut response)?;
        let size: u64 = response
            .trim_end()
            .strip_prefix(&format!("{id} blob "))
            .context("missing blob")?
            .parse()?;
        let mut bytes = (&mut data).take(size);
        if mode == "120000 blob" {
            ensure!((1..=4096).contains(&size), "invalid symbolic link length");
            let mut target = Vec::new();
            bytes.read_to_end(&mut target)?;
            let target = Path::new(OsStr::from_bytes(&target));
            ensure!(target.is_relative(), "absolute symbolic link");
            links.push((file, target.to_owned()));
        } else {
            let mut out = File::create_new(file)?;
            io::copy(&mut bytes, &mut out)?;
            if mode == "100755 blob" {
                out.set_permissions(Permissions::from_mode(0o755))?;
            }
        }
        ensure!(bytes.limit() == 0, "short blob");
        let mut end = [0];
        data.read_exact(&mut end)?;
        ensure!(end[0] == b'\n', "invalid blob framing");
    }
    for (path, target) in &links {
        symlink(target, path)?;
    }
    for (path, target) in links {
        validate_link(tree, path.parent().unwrap(), &target, &mut 1)?;
    }
    Ok(())
}

fn validate_link(tree: &Path, parent: &Path, target: &Path, count: &mut usize) -> Result<PathBuf> {
    let mut path = parent.to_owned();
    for component in target.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                ensure!(path != tree, "symbolic link leaves the source tree");
                path.pop();
            }
            Component::Normal(name) if safe_name(name.as_bytes()) => {
                path.push(name);
                match path.symlink_metadata() {
                    Ok(meta) if meta.is_symlink() => {
                        *count += 1;
                        ensure!(*count <= 40, "too many symbolic links");
                        path =
                            validate_link(tree, path.parent().unwrap(), &path.read_link()?, count)?;
                    }
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
            _ => bail!("unsafe symbolic link target"),
        }
    }
    Ok(path)
}
