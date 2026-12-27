use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::{check, mount};

const DATA: &str = "/var/lib/yeti";
const TABLE: &str = "/proc/self/mountinfo";
const NAMESPACE: &str = "/proc/self/ns/mnt";

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Mount {
    View,
    Lower,
}

fn siblings<'a>(table: &'a str, root: &Path) -> Result<Vec<&'a str>> {
    let active = root
        .parent()
        .and_then(Path::file_name)
        .and_then(|id| id.to_str())
        .context("missing workspace identity")?;
    ensure!(
        root == Path::new(DATA).join("views").join(active).join("view"),
        "invalid workspace mount"
    );
    let mut data = None;
    let mut mounts = BTreeMap::new();
    for line in table.lines() {
        let (entry, fs) = line.split_once(" - ").context("invalid mount table")?;
        let mut fields = entry.split(' ');
        let id = fields.next().context("missing mount ID")?;
        let parent = fields.next().context("missing mount parent")?;
        let target = fields.nth(2).context("missing mount target")?;
        let flags = fields.next().context("missing mount flags")?;
        let worktree = if target == DATA {
            None
        } else if let Some(rest) = target.strip_prefix("/var/lib/yeti/views/") {
            Some((Mount::View, rest, "view", "overlay "))
        } else if let Some(rest) = target.strip_prefix("/var/lib/yeti/layers/") {
            Some((Mount::Lower, rest, "lower", "ext4 "))
        } else {
            continue;
        };
        ensure!(
            !fields.any(|tag| tag.starts_with("shared:")
                || tag.starts_with("master:")
                || tag.starts_with("propagate_from:"))
                && ["nodev", "nosuid"]
                    .iter()
                    .all(|flag| flags.split(',').any(|item| item == *flag)),
            "workspace mounts must be private, nodev and nosuid"
        );
        let Some((mount, rest, leaf, kind)) = worktree else {
            ensure!(
                fs.starts_with("ext4 ") && data.replace(id).is_none(),
                "unexpected data mount"
            );
            continue;
        };
        let (owner, name) = rest
            .split_once('/')
            .context("unexpected workspace mount path")?;
        ensure!(
            name == leaf
                && fs.starts_with(kind)
                && owner.len() == 36
                && owner.bytes().enumerate().all(|(n, byte)| match n {
                    8 | 13 | 18 | 23 => byte == b'-',
                    _ => byte.is_ascii_hexdigit(),
                })
                && mounts.insert((mount, owner), (parent, target)).is_none(),
            "unexpected or stacked workspace mount"
        );
    }
    let data = data.context("missing data mount")?;
    ensure!(
        mounts.contains_key(&(Mount::View, active))
            && mounts.contains_key(&(Mount::Lower, active))
            && mounts.values().all(|(parent, _)| *parent == data),
        "workspace mount hierarchy changed"
    );
    Ok(mounts
        .into_iter()
        .filter_map(|((_, owner), (_, target))| (owner != active).then_some(target))
        .collect())
}

pub(super) fn isolate(root: &Path) -> Result<File> {
    let pin = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(root)?;
    let original = fs::metadata(NAMESPACE)?;
    check(unsafe { libc::unshare(libc::CLONE_NEWNS | libc::CLONE_NEWNET | libc::CLONE_NEWIPC) })?;
    let private = fs::metadata(NAMESPACE)?;
    ensure!(
        private.dev() == original.dev() && private.ino() != original.ino(),
        "unchanged mount namespace"
    );
    mount("none", "/", libc::MS_REC | libc::MS_PRIVATE)?;
    let table = fs::read_to_string(TABLE)?;
    for target in siblings(&table, root)? {
        let path = CString::new(target)?;
        check(unsafe { libc::umount2(path.as_ptr(), libc::UMOUNT_NOFOLLOW) })?;
    }
    ensure!(
        siblings(&fs::read_to_string(TABLE)?, root)?.is_empty(),
        "unrelated worktree still mounted"
    );
    Ok(pin)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVE: &str = "aaaaaaaa-0000-4000-8000-000000000000";
    const OTHER: &str = "bbbbbbbb-0000-4000-8000-000000000000";

    fn table() -> String {
        format!(
            "1 0 0:1 / / rw - tmpfs tmpfs rw\n\
            2 1 8:0 / /var/lib/yeti rw,nodev,nosuid - ext4 /dev/vda rw\n\
            3 2 8:0 /bases/a /var/lib/yeti/layers/{ACTIVE}/lower ro,nodev,nosuid - ext4 /dev/vda rw\n\
            4 2 0:2 / /var/lib/yeti/views/{ACTIVE}/view rw,nodev,nosuid - overlay overlay rw\n\
            5 2 8:0 /bases/a /var/lib/yeti/layers/{OTHER}/lower ro,nodev,nosuid - ext4 /dev/vda rw\n\
            6 2 0:3 / /var/lib/yeti/views/{OTHER}/view rw,nodev,nosuid - overlay overlay rw\n"
        )
    }

    #[test]
    fn task_04_private_namespace_releases_only_sibling_overlays_then_lowers() -> Result<()> {
        let root = Path::new(DATA).join("views").join(ACTIVE).join("view");
        let table = table();
        assert_eq!(
            siblings(&table, &root)?,
            [
                format!("{DATA}/views/{OTHER}/view"),
                format!("{DATA}/layers/{OTHER}/lower"),
            ]
        );
        let retained = table
            .lines()
            .filter(|line| !line.contains(OTHER))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(siblings(&retained, &root)?.is_empty());
        Ok(())
    }

    #[test]
    fn task_04_rejects_propagating_stacked_or_unverified_mounts() {
        let root = Path::new(DATA).join("views").join(ACTIVE).join("view");
        let table = table();
        for invalid in [
            table.replace("nosuid - ext4", "nosuid shared:7 - ext4"),
            table.replace("nosuid - overlay", "nosuid master:2 - overlay"),
            table.replace("6 2 ", "6 4 "),
            table.replace(OTHER, "../registry"),
            table.replace(" - overlay ", " - tmpfs "),
            table.replace(&format!("{OTHER}/view"), &format!("{OTHER}/view/nested")),
            table.replace(OTHER, ACTIVE),
            table
                .lines()
                .filter(|line| !line.contains(ACTIVE))
                .collect::<Vec<_>>()
                .join("\n"),
        ] {
            assert!(siblings(&invalid, &root).is_err());
        }
    }
}
