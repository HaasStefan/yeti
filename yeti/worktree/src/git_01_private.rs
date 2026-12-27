use crate::git_plumbing::{directory, format, git, init, output, regular};
use anyhow::{Context, Result, ensure};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Seek};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, lchown};
use std::path::{Path, PathBuf};

fn alternate(objects: &Path) -> Result<Vec<u8>> {
    directory(objects)?;
    let mut line = objects.as_os_str().as_bytes().to_vec();
    ensure!(
        objects.is_absolute() && !line.contains(&b'\n') && !line.contains(&b'\r'),
        "expected an absolute object store path on one line"
    );
    line.push(b'\n');
    Ok(line)
}

fn owner(path: &Path, uid: u32, gid: u32) -> Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.uid() != uid || meta.gid() != gid {
        lchown(path, Some(uid), Some(gid))?;
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.uid() == uid && meta.gid() == gid,
            "incorrect Git owner"
        );
    }
    Ok(())
}

fn private(path: &Path, uid: u32, gid: u32) -> Result<()> {
    let kind = path.symlink_metadata()?.file_type();
    ensure!(kind.is_file() || kind.is_dir(), "unexpected Git entry");
    if kind.is_dir() {
        for child in fs::read_dir(path)? {
            private(&child?.path(), uid, gid)?;
        }
    }
    let mode = if kind.is_dir() { 0o700 } else { 0o600 };
    fs::set_permissions(path, Permissions::from_mode(mode))?;
    owner(path, uid, gid)
}

pub fn initialize(view: &Path, objects: &Path, commit: &str, uid: u32, gid: u32) -> Result<()> {
    directory(view)?;
    let line = alternate(objects)?;
    let dir = view.join(".git");
    init(&dir, commit)?;
    fs::write(dir.join("objects/info/alternates"), line)?;
    ensure!(
        output(git(&dir).args(["cat-file", "-t", commit]), None)? == b"commit\n",
        "not a commit"
    );
    output(
        git(&dir).args(["update-ref", "refs/heads/work", commit]),
        None,
    )?;
    output(git(&dir).args(["read-tree", commit]), None)?;
    output(git(&dir).args(["config", "core.bare", "false"]), None)?;
    private(&dir, uid, gid)?;
    owner(view, uid, gid)
}

fn normalize_index(bytes: &mut Vec<u8>) -> Option<()> {
    if bytes.get(..8)? != b"DIRC\0\0\0\x02" {
        return None;
    }
    let count = u32::from_be_bytes(bytes.get(8..12)?.try_into().ok()?);
    let hash_len = if bytes.len() >= 32
        && Sha1::digest(&bytes[..bytes.len() - 20])[..] == bytes[bytes.len() - 20..]
    {
        20
    } else if bytes.len() >= 44
        && Sha256::digest(&bytes[..bytes.len() - 32])[..] == bytes[bytes.len() - 32..]
    {
        32
    } else {
        return None;
    };
    let mut start = 12;
    let mut offsets = Vec::new();
    for _ in 0..count {
        let name = start + 42 + hash_len;
        let end = name + bytes.get(name..)?.iter().position(|b| *b == 0)? + 1;
        offsets.push(start);
        start += (end - start).next_multiple_of(8);
    }
    if start > bytes.len() - hash_len {
        return None;
    }
    for offset in offsets {
        bytes[offset..offset + 24].fill(0);
        bytes[offset + 28..offset + 40].fill(0);
    }
    bytes.truncate(bytes.len() - hash_len);
    Some(())
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

fn children(path: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(path)?
        .map(|child| child.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort_unstable();
    Ok(paths)
}

pub fn fingerprint(view: &Path) -> Result<String> {
    directory(view)?;
    let mut hash = Sha256::new();
    let index = view.join(".git/index");
    let mut pending = vec![view.to_owned()];
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata()?;
        field(&mut hash, path.strip_prefix(view)?.as_os_str().as_bytes());
        let mode = if path == index && meta.is_file() {
            meta.mode() & !0o066
        } else {
            meta.mode()
        };
        hash.update(mode.to_be_bytes());
        hash.update(meta.uid().to_be_bytes());
        hash.update(meta.gid().to_be_bytes());
        if meta.is_dir() {
            pending.extend(children(&path)?);
        } else if meta.is_symlink() {
            field(&mut hash, path.read_link()?.as_os_str().as_bytes());
        } else {
            let mut file = regular(&path)?;
            if path == index && meta.len() <= 128 * 1024 * 1024 {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                hash.update([u8::from(normalize_index(&mut bytes).is_some())]);
                field(&mut hash, &bytes);
            } else {
                hash.update([0]);
                hash.update(meta.len().to_be_bytes());
                ensure!(io::copy(&mut file, &mut hash)? == meta.len(), "short file");
            }
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn check_objects(dir: &Path) -> Result<()> {
    let mut pending = vec![dir.to_owned()];
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            pending.extend(children(&path)?);
        } else {
            ensure!(
                meta.is_file() && meta.nlink() == 1,
                "unexpected Git object link"
            );
        }
    }
    Ok(())
}

fn copy_pack(source: &Path, target: &Path, uid: u32, gid: u32) -> Result<()> {
    let mut from = regular(source)?;
    if !target.try_exists()? {
        let mut to = File::create_new(target)?;
        io::copy(&mut from, &mut to)?;
        to.set_permissions(Permissions::from_mode(0o444))?;
        owner(target, uid, gid)?;
        to.sync_all()?;
        from.rewind()?;
    }
    let mut expected = Sha256::new();
    let mut actual = Sha256::new();
    io::copy(&mut from, &mut expected)?;
    io::copy(&mut regular(target)?, &mut actual)?;
    ensure!(
        expected.finalize() == actual.finalize(),
        "pack copy mismatch"
    );
    Ok(())
}

pub fn materialize(saved_view: &Path, objects: &Path, uid: u32, gid: u32) -> Result<()> {
    directory(saved_view)?;
    let admin = saved_view.join(".git");
    directory(&admin)?;
    let local = admin.join("objects");
    directory(&local)?;
    let info = local.join("info");
    let packs = local.join("pack");
    directory(&info)?;
    directory(&packs)?;
    for path in [admin.join("commondir"), info.join("http-alternates")] {
        ensure!(
            matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound),
            "unexpected external Git data"
        );
    }
    check_objects(&local)?;
    let link = info.join("alternates");
    let expected = alternate(objects)?;
    let mut contents = Vec::new();
    regular(&link)?
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut contents)?;
    ensure!(contents == expected, "unexpected Git alternate");
    let shared = objects.join("pack");
    directory(&shared)?;
    let files = children(&shared)?;
    let pack = files
        .iter()
        .find(|path| path.extension().is_some_and(|s| s == "pack"))
        .context("missing object pack")?;
    let id = pack
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("pack-"))
        .context("invalid pack name")?;
    format(id)?;
    ensure!(
        files.contains(&pack.with_extension("idx")),
        "missing pack index"
    );
    for source in &files {
        ensure!(
            source.file_stem() == pack.file_stem()
                && matches!(
                    source.extension().and_then(|s| s.to_str()),
                    Some("idx" | "pack" | "rev")
                ),
            "unexpected shared object file"
        );
        copy_pack(source, &packs.join(source.file_name().unwrap()), uid, gid)?;
    }
    owner(saved_view, uid, gid)?;
    owner(&admin, uid, gid)?;
    fs::remove_file(link)?;
    Ok(())
}
