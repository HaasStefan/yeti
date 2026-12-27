use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use yeti_bench::{Method, output};

pub const SERVICE: &str = "/var/lib/yeti";
pub const FIXTURE: &str = "/var/lib/yeti/benchmark";

pub fn data_options(options: &str) -> bool {
    ["rw", "nodev", "nosuid"]
        .iter()
        .all(|option| options.split(',').any(|s| s == *option))
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub private_git: u64,
    pub working: u64,
    pub outputs: u64,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bytes {
    pub fixture: u64,
    pub source: u64,
    pub source_git: u64,
    pub base: u64,
    pub objects: u64,
    pub private_git: u64,
    pub working: u64,
    pub outputs: u64,
    pub dependencies: u64,
    pub retained: u64,
    pub service: u64,
    pub workspaces: BTreeMap<String, Workspace>,
}

#[derive(Default)]
pub struct Layout {
    pub options: String,
    mounts: HashSet<PathBuf>,
}

impl Layout {
    pub fn read(method: Method, views: &[PathBuf]) -> Result<Self> {
        Self::parse(&fs::read_to_string("/proc/self/mountinfo")?, method, views)
    }

    fn parse(info: &str, method: Method, views: &[PathBuf]) -> Result<Self> {
        let mut layout = Self::default();
        let mut expected = HashSet::new();
        if method == Method::Yeti {
            for view in views {
                let id = view
                    .parent()
                    .and_then(Path::file_name)
                    .context("workspace ID")?;
                ensure!(view == &Path::new(SERVICE).join("views").join(id).join("view"));
                ensure!(expected.insert(view.clone()));
                expected.insert(Path::new(SERVICE).join("layers").join(id).join("lower"));
            }
        }
        for line in info.lines() {
            let (left, right) = line.split_once(" - ").context("mount record")?;
            let fields: Vec<_> = left.split_whitespace().collect();
            let tail: Vec<_> = right.split_whitespace().collect();
            ensure!(fields.len() >= 6 && tail.len() >= 3, "invalid mount");
            let path = Path::new(fields[4]);
            if !path.starts_with(SERVICE) {
                continue;
            }
            ensure!(!fields[4].contains('\\'), "escaped mount path");
            if path == Path::new(SERVICE) {
                ensure!(layout.options.is_empty() && tail[0] == "ext4" && fields[3] == "/");
                ensure!(data_options(fields[5]), "expected rw,nodev,nosuid");
                let propagation = &fields[6..];
                ensure!(
                    propagation.iter().any(|s| s.starts_with("shared:"))
                        && !propagation.iter().any(|s| s.starts_with("master:")),
                    "expected a shared data mount with no master"
                );
                layout.options = format!("shared {} {}", fields[5], tail[2]);
            } else {
                ensure!(
                    expected.contains(path) && layout.mounts.insert(path.to_owned()),
                    "unexpected mount {path:?}"
                );
                if path.ends_with("view") {
                    let id = path.parent().and_then(Path::file_name).unwrap();
                    let upper = Path::new(SERVICE).join("layers").join(id).join("upper");
                    let option = format!("upperdir={}", upper.display());
                    ensure!(tail[0] == "overlay" && tail[2].split(',').any(|s| s == option));
                } else {
                    ensure!(tail[0] == "ext4" && fields[5].split(',').any(|s| s == "ro"));
                }
            }
        }
        ensure!(
            !layout.options.is_empty(),
            "missing dedicated ext4 data mount"
        );
        ensure!(layout.mounts == expected, "missing workspace mounts");
        Ok(layout)
    }

    pub fn measure(&self, base: &Path, views: &[PathBuf]) -> Result<(Bytes, u64, u64)> {
        output(Command::new("sync").args(["-f", FIXTURE]))?;
        let usage = output(Command::new("df").args(["-B1", "--output=size,used", FIXTURE]))?;
        let mut values = usage
            .lines()
            .nth(1)
            .context("disk usage")?
            .split_whitespace();
        let capacity = values.next().context("capacity")?.parse()?;
        let used = values.next().context("used")?.parse()?;
        let mut bytes = Bytes::default();
        let mut seen = HashSet::new();
        let device = fs::metadata(FIXTURE)?.dev();
        let mut visit = |path: &Path, size| {
            *bucket(path, base, &mut bytes) += size;
        };
        if base.try_exists()? {
            walk(base, device, &self.mounts, &mut seen, &mut visit)?;
        }
        walk(
            Path::new(SERVICE),
            device,
            &self.mounts,
            &mut seen,
            &mut visit,
        )?;
        let mut physical = std::mem::take(&mut bytes.workspaces);
        for (index, view) in views.iter().enumerate() {
            let root = if view.ends_with("view") {
                view.parent().unwrap()
            } else {
                view
            };
            let id = root
                .file_name()
                .and_then(|n| n.to_str())
                .context("workspace identity")?;
            let row = physical.remove(id).context("missing workspace storage")?;
            bytes.private_git += row.private_git;
            bytes.working += row.working;
            bytes.outputs += row.outputs;
            bytes.workspaces.insert(format!("bench{index:02}"), row);
        }
        ensure!(physical.is_empty(), "unmatched workspace storage");
        Ok((bytes, capacity, used))
    }
}

fn bucket<'a>(path: &Path, base: &Path, bytes: &'a mut Bytes) -> &'a mut u64 {
    if let Ok(relative) = path.strip_prefix("/var/lib/yeti/benchmark/repo/.git") {
        for root in ["worktrees", "refs/heads", "logs/refs/heads"] {
            if let Some((id, _)) =
                split_id(relative, root).filter(|(id, _)| id.starts_with("bench"))
            {
                return &mut bytes.workspaces.entry(id.into()).or_default().private_git;
            }
        }
        return &mut bytes.source_git;
    }
    if path.starts_with("/var/lib/yeti/benchmark/repo") {
        return &mut bytes.source;
    }
    if let Ok(relative) = path.strip_prefix(base) {
        if relative.starts_with("tree") {
            return &mut bytes.base;
        }
        if relative.starts_with("objects") {
            return &mut bytes.objects;
        }
    }
    if path
        .strip_prefix("/var/lib/yeti/saved")
        .is_ok_and(|p| p.components().count() >= 2)
    {
        return &mut bytes.retained;
    }
    let workspace = split_id(path, "/var/lib/yeti/benchmark/worktrees").or_else(|| {
        let (id, relative) = split_id(path, "/var/lib/yeti/layers")?;
        Some((id, relative.strip_prefix("upper").ok()?))
    });
    if let Some((id, relative)) = workspace {
        let row = bytes.workspaces.entry(id.into()).or_default();
        if relative.starts_with(".git") {
            &mut row.private_git
        } else if relative.starts_with("out") {
            &mut row.outputs
        } else {
            &mut row.working
        }
    } else if path.starts_with(FIXTURE) {
        &mut bytes.fixture
    } else {
        &mut bytes.service
    }
}

fn split_id<'a>(path: &'a Path, root: &str) -> Option<(&'a str, &'a Path)> {
    let mut parts = path.strip_prefix(root).ok()?.components();
    let id = parts.next()?.as_os_str().to_str()?;
    Some((id, parts.as_path()))
}

fn walk(
    path: &Path,
    device: u64,
    mounts: &HashSet<PathBuf>,
    seen: &mut HashSet<(u64, u64)>,
    visit: &mut impl FnMut(&Path, u64),
) -> Result<()> {
    if mounts.contains(path) {
        return Ok(());
    }
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.dev() == device,
        "unexpected device at {}",
        path.display()
    );
    if !seen.insert((device, meta.ino())) {
        return Ok(());
    }
    visit(path, meta.blocks() * 512);
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            walk(&entry?.path(), device, mounts, seen, visit)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn perf_01_assigns_physical_storage_to_workspaces() {
        let base = Path::new(SERVICE).join("bases/bench/commit");
        let mut bytes = Bytes::default();
        for path in [
            "benchmark/repo/.git/worktrees/bench00/index",
            "benchmark/repo/.git/refs/heads/bench00",
            "benchmark/worktrees/bench00/.git",
            "benchmark/worktrees/bench00/input",
            "layers/id/upper/.git/HEAD",
            "layers/id/upper/out/bench",
            "layers/id/upper/large.bin",
            "layers/id/work/index",
            "bases/bench/commit/objects/pack/data.pack",
            "saved/1001/bench00-id-1/input",
        ] {
            *bucket(&Path::new(SERVICE).join(path), &base, &mut bytes) += 4096;
        }
        assert_eq!(bytes.workspaces["bench00"].private_git, 3 * 4096);
        assert_eq!(bytes.workspaces["bench00"].working, 4096);
        let upper = &bytes.workspaces["id"];
        assert_eq!(
            (upper.private_git, upper.working, upper.outputs),
            (4096, 4096, 4096)
        );
        assert_eq!(
            (bytes.service, bytes.objects, bytes.retained),
            (4096, 4096, 4096)
        );
    }

    #[test]
    fn perf_01_counts_links_once_and_skips_mounts() -> Result<()> {
        let root = std::env::current_exe()?
            .with_file_name(format!("perf-01-blocks-{}", std::process::id()));
        fs::create_dir(&root)?;
        let data = root.join("data");
        fs::write(&data, [1; 8192])?;
        fs::hard_link(&data, root.join("alias"))?;
        symlink(".", root.join("link"))?;
        let view = root.join("merged");
        fs::create_dir(&view)?;
        fs::write(view.join("data"), [2; 8192])?;
        let mut measured = 0;
        let mut seen = HashSet::new();
        walk(
            &root,
            root.metadata()?.dev(),
            &HashSet::from([view]),
            &mut seen,
            &mut |_, n| measured += n,
        )?;
        let blocks = root.metadata()?.blocks()
            + data.metadata()?.blocks()
            + root.join("link").symlink_metadata()?.blocks();
        fs::remove_dir_all(root)?;
        assert_eq!(seen.len(), 3);
        assert_eq!(measured, blocks * 512);
        Ok(())
    }

    #[test]
    fn perf_01_matches_overlay_and_lower_mounts() -> Result<()> {
        let info = "1 0 8:1 / /var/lib/yeti rw,nosuid,nodev shared:8 - ext4 /dev/vdb rw\n\
                    2 1 8:1 /bases/bench/abc/tree /var/lib/yeti/layers/id/lower ro - ext4 /dev/vdb rw\n\
                    3 1 0:1 / /var/lib/yeti/views/id/view rw - overlay overlay rw,upperdir=/var/lib/yeti/layers/id/upper";
        let views = [PathBuf::from("/var/lib/yeti/views/id/view")];
        let layout = Layout::parse(info, Method::Yeti, &views)?;
        assert_eq!(layout.mounts.len(), 2);
        for propagation in ["", "master:1", "shared:8 master:1"] {
            assert!(
                Layout::parse(&info.replace("shared:8", propagation), Method::Yeti, &views)
                    .is_err()
            );
        }
        assert!(Layout::parse(&info.replace(",nodev", ""), Method::Yeti, &views).is_err());
        assert!(Layout::parse(&info.replace(",nosuid", ""), Method::Yeti, &views).is_err());
        assert!(Layout::parse(info, Method::Git, &[]).is_err());
        assert!(
            Layout::parse(
                &info.replace("id/upper", "other/upper"),
                Method::Yeti,
                &views
            )
            .is_err()
        );
        assert!(
            Layout::parse(
                &info.replace("ro - ext4", "rw - ext4"),
                Method::Yeti,
                &views
            )
            .is_err()
        );
        Ok(())
    }
}
