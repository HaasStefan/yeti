use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use yeti_protocol::valid_commit;

use crate::d_01_registry::Record;
use crate::verify_01_removal::pinned;

pub fn check_mount(table: &str, root: &str) -> Result<()> {
    let mut entries = table
        .lines()
        .filter(|line| line.split(' ').nth(4) == Some(root));
    let line = entries.next().context("missing dedicated data mount")?;
    let (mount, fs) = line.split_once(" - ").context("invalid mount table")?;
    let mut fields = mount.split(' ');
    ensure!(
        fields.nth(3) == Some("/"),
        "expected the root of the data disk"
    );
    let options = fields.nth(1).context("missing mount flags")?;
    let mut shared = false;
    for field in fields {
        ensure!(!field.starts_with("master:"), "data mount has a master");
        if let Some(id) = field.strip_prefix("shared:") {
            shared = id.parse::<u32>()? != 0;
        }
    }
    ensure!(
        entries.next().is_none()
            && shared
            && fs.starts_with("ext4 ")
            && ["rw", "nodev", "nosuid"]
                .iter()
                .all(|flag| options.split(',').any(|o| o == *flag)),
        "requires a shared ext4 data mount with rw,nodev,nosuid"
    );
    Ok(())
}

pub fn trusted(path: &Path) -> Result<Metadata> {
    let meta = path
        .symlink_metadata()
        .with_context(|| path.display().to_string())?;
    ensure!(
        meta.uid() == unsafe { libc::geteuid() }
            && !meta.is_symlink()
            && (meta.mode() & 0o022 == 0
                || (path == Path::new("/nix/store") && meta.mode() & 0o1002 == 0o1000)),
        "unsafe service path: {}",
        path.display()
    );
    Ok(meta)
}

pub fn generated(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|token| token.len() == 6 && token.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn retired(name: &str) -> bool {
    name.strip_prefix("retired-").is_some_and(|id| {
        id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                14 => b == b'4',
                19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
                _ => b.is_ascii_hexdigit() && !b.is_ascii_uppercase(),
            })
    })
}

pub fn layout(path: &Path, allowed: &[&str]) -> Result<()> {
    ensure!(trusted(path)?.is_dir(), "expected a service directory");
    for entry in path.read_dir()? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().context("invalid entry name")?;
        ensure!(allowed.contains(&name), "unknown entry: {name}");
        if matches!(name, "complete" | "mount-state" | "tracked") {
            ensure!(entry.file_type()?.is_file(), "unexpected file type: {name}");
        } else {
            ensure!(entry.file_type()?.is_dir(), "unexpected entry type: {name}");
        }
    }
    Ok(())
}

pub fn stage(path: &Path, import: bool) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("invalid staging name")?;
    if import && generated(name, ".import-") {
        layout(path, &["git", "tree", "objects", "complete"])
    } else if !import && generated(name, "save-") {
        layout(path, &["tree"])
    } else {
        ensure!(!import && retired(name), "unknown staging name");
        layout(path, &["tree", "objects", "complete"])
    }
}

pub fn known_workspaces(root: &Path, records: &[Record]) -> Result<()> {
    let ids: HashSet<_> = records.iter().map(|r| r.id.as_str()).collect();
    for dir in ["views", "layers"] {
        for entry in root.join(dir).read_dir()? {
            let path = entry?.path();
            ensure!(
                trusted(&path)?.is_dir()
                    && path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|id| ids.contains(id)),
                "unregistered workspace path: {}",
                path.display()
            );
        }
    }
    Ok(())
}

pub fn orphan(base: &Path, repo: &str, commit: &str, records: &[Record]) -> Result<bool> {
    if pinned(repo, commit, records.iter()) {
        return Ok(false);
    }
    ensure!(valid_commit(commit), "unknown base key");
    layout(base, &["tree", "objects", "complete"])?;
    for name in ["tree", "objects", "objects/pack"] {
        ensure!(
            trusted(&base.join(name))?.is_dir(),
            "missing base directory"
        );
    }
    layout(&base.join("objects"), &["info", "pack"])?;
    let marker = base.join("complete");
    let meta = trusted(&marker)?;
    ensure!(
        meta.is_file() && meta.len() == (2 * commit.len() + 1) as u64,
        "invalid completion record"
    );
    let contents = fs::read_to_string(marker)?;
    let (stored, hash) = contents.split_once('\n').context("missing pack ID")?;
    ensure!(
        stored == commit && valid_commit(hash) && hash.len() == commit.len(),
        "wrong generation"
    );
    let pack = base.join("objects/pack");
    let stem = format!("pack-{hash}");
    for ext in ["pack", "idx"] {
        ensure!(
            pack.join(format!("{stem}.{ext}"))
                .symlink_metadata()?
                .is_file(),
            "missing pack file"
        );
    }
    for entry in pack.read_dir()? {
        let path = entry?.path();
        let file = trusted(&path)?;
        ensure!(
            path.file_stem().and_then(|s| s.to_str()) == Some(&stem)
                && matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("pack" | "idx" | "rev")
                )
                && file.is_file()
                && file.len() > 0
                && file.nlink() == 1
                && file.mode() & 0o222 == 0,
            "invalid or referenced pack"
        );
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use tempfile::tempdir;

    #[test]
    fn d_01_read_only_repository_parents_do_not_need_write_access() -> Result<()> {
        let dir = tempdir()?;
        let parent = dir.path().join("repos");
        let repo = parent.join("demo");
        fs::create_dir_all(&repo)?;
        for path in [&repo, &parent] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o555))?;
            assert!(trusted(path)?.is_dir());
        }
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    #[test]
    fn d_01_requires_shared_data_propagation_without_a_master() {
        let line = "7 2 8:0 / /data rw,nosuid,nodev shared:3 - ext4 /dev/vda rw";
        check_mount(line, "/data").unwrap();
        for bad in [
            line.replace(" shared:3", ""),
            line.replace("shared:3", "shared:3 master:1"),
            line.replace(" / ", " /subtree "),
            line.replace("nodev", "exec"),
            format!("{line}\n{line}"),
        ] {
            assert!(check_mount(&bad, "/data").is_err());
        }
    }

    #[test]
    fn d_01_staging_checks_names_layout_and_links() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path();
        let save = tempfile::Builder::new().prefix("save-").tempdir_in(root)?;
        let import = tempfile::Builder::new()
            .prefix(".import-")
            .tempdir_in(root)?;
        let old = root.join("retired-3a21dcc9-7eb2-4cf9-8e58-ba6a77de18f0");
        fs::create_dir(&old)?;
        fs::create_dir(import.path().join("git"))?;
        stage(import.path(), true)?;
        stage(save.path(), false)?;
        stage(&old, false)?;
        assert!(stage(import.path(), false).is_err());
        let link = root.join("save-abcdef");
        symlink(&old, &link)?;
        assert!(stage(&link, false).is_err());
        symlink(root, save.path().join("tree"))?;
        assert!(stage(save.path(), false).is_err());
        fs::write(old.join("unknown"), b"keep")?;
        assert!(stage(&old, false).is_err());
        fs::set_permissions(import.path(), fs::Permissions::from_mode(0o777))?;
        assert!(stage(import.path(), true).is_err());
        Ok(())
    }

    #[test]
    fn d_01_orphans_require_known_layers_and_no_pins_or_aliases() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path();
        for name in ["views", "layers", "tree", "objects", "objects/pack"] {
            fs::create_dir(root.join(name))?;
        }
        let commit = "1".repeat(40);
        let record: Record = serde_json::from_value(serde_json::json!({
            "id":"test","uid":1001,"gid":100,"name":"task","repo":"demo",
            "commit":commit,"phase":"creating","retain":false
        }))?;
        let records = [record];
        fs::create_dir(root.join("layers/test"))?;
        known_workspaces(root, &records)?;
        assert!(known_workspaces(root, &[]).is_err());
        assert!(!orphan(root, "demo", &commit, &records)?);
        let base = root.join(&commit);
        fs::create_dir(&base)?;
        for name in ["tree", "objects"] {
            fs::rename(root.join(name), base.join(name))?;
        }
        assert!(orphan(&base, "demo", &commit, &[]).is_err());
        fs::write(base.join("complete"), format!("{commit}\n{commit}"))?;
        let path = base.join(format!("objects/pack/pack-{commit}"));
        for ext in ["pack", "idx"] {
            let file = path.with_extension(ext);
            fs::write(&file, b"content")?;
            fs::set_permissions(file, fs::Permissions::from_mode(0o444))?;
        }
        assert!(orphan(&base, "demo", &commit, &[])?);
        fs::hard_link(path.with_extension("pack"), root.join("alias"))?;
        assert!(orphan(&base, "demo", &commit, &[]).is_err());
        Ok(())
    }
}
