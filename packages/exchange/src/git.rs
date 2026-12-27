use crate::con_04_exchange::Problem;
use crate::process::{PACK, TIMEOUT, bytes, invoke};
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::{Builder, TempDir};

const INVALID: Problem = Problem("invalid", "Select an existing SHA-1 commit, branch or tag.");
const CONFLICT: Problem = Problem("conflict", "Use a new branch or another environment.");
const BAD_PACK: Problem = Problem(
    "invalid",
    "Transfer a complete, valid Git commit and history.",
);

pub fn oid(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn output(cmd: &mut Command) -> Result<Vec<u8>> {
    let (status, data, _) = invoke(cmd, TIMEOUT, bytes)?;
    ensure!(status.success(), "Git command failed.");
    Ok(data)
}

fn text(cmd: &mut Command) -> Result<String> {
    let value = String::from_utf8(output(cmd)?)?;
    Ok(value.trim_end_matches(['\r', '\n']).to_owned())
}

fn input(line: &str) -> Result<File> {
    let mut file = tempfile::tempfile()?;
    writeln!(file, "{line}")?;
    file.rewind()?;
    Ok(file)
}

fn private_dir(parent: Option<&Path>) -> Result<TempDir> {
    let mut builder = Builder::new();
    builder.prefix("yeti-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    Ok(match parent {
        Some(parent) => builder.tempdir_in(parent)?,
        None => builder.tempdir()?,
    })
}

pub struct Repo<'a> {
    root: &'a Path,
    program: PathBuf,
    bare: bool,
    snapshot: Option<TempDir>,
    filter_overrides: Vec<String>,
}

impl<'a> Repo<'a> {
    pub fn checkout(root: &'a Path) -> Result<Self> {
        let checkout = root.canonicalize()?;
        let binary = format!("git{}", std::env::consts::EXE_SUFFIX);
        let program = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|path| path.is_absolute())
            .filter_map(|path| path.join(&binary).canonicalize().ok())
            .find(|path| path.is_file() && !path.starts_with(&checkout))
            .context("Install Git outside the checkout.")?;
        Ok(Self {
            root,
            program,
            bare: false,
            snapshot: None,
            filter_overrides: Vec::new(),
        })
    }

    pub fn bare(root: &'a Path) -> Result<Self> {
        Ok(Self {
            bare: true,
            ..Self::checkout(root)?
        })
    }

    fn git(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.env_clear();
        for key in [
            "PATH",
            "HOME",
            "USERPROFILE",
            "SystemRoot",
            "WINDIR",
            "LOCALAPPDATA",
            "XDG_CONFIG_HOME",
            "TMP",
            "TEMP",
            "TMPDIR",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command
            .current_dir(self.root)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .env("LC_ALL", "C")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "gc.auto=0",
                "-c",
                "core.splitIndex=false",
                "--git-dir",
                if self.bare { "." } else { ".git" },
            ]);
        if self.bare {
            command
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
        if let Some(stage) = &self.snapshot {
            for setting in &self.filter_overrides {
                command.arg("-c").arg(setting);
            }
            command
                .env("GIT_INDEX_FILE", stage.path().join("index"))
                .env("GIT_OBJECT_DIRECTORY", stage.path().join("objects"));
        }
        command
    }

    pub fn check_format(&self) -> Result<()> {
        ensure!(
            text(self.git().args(["rev-parse", "--show-object-format"]))? == "sha1",
            Problem("invalid", "Only SHA-1 repositories are supported.")
        );
        Ok(())
    }

    fn reference(&self, name: &str) -> Result<Option<String>> {
        let (status, data, _) = invoke(
            self.git()
                .args(["show-ref", "--verify", "--hash", "--", name]),
            TIMEOUT,
            bytes,
        )?;
        if status.success() {
            let id = String::from_utf8(data)?.trim_end().to_owned();
            ensure!(oid(&id), INVALID);
            Ok(Some(id))
        } else {
            let (status, _, _) = invoke(
                self.git()
                    .args(["show-ref", "--verify", "--quiet", "--", name]),
                TIMEOUT,
                bytes,
            )?;
            ensure!(status.code() == Some(1), INVALID);
            Ok(None)
        }
    }

    pub fn resolve(&self, revision: &str) -> Result<String> {
        self.check_format()?;
        let mut selected = revision.to_owned();
        if revision != "HEAD" {
            ensure!(!revision.starts_with('-') && revision != "@", INVALID);
            let names = if revision.starts_with("refs/") {
                ensure!(
                    revision.starts_with("refs/heads/") || revision.starts_with("refs/tags/"),
                    INVALID
                );
                vec![revision.to_owned()]
            } else {
                vec![
                    format!("refs/heads/{revision}"),
                    format!("refs/tags/{revision}"),
                ]
            };
            output(self.git().args(["check-ref-format", &names[0]])).context(INVALID)?;
            let mut found = oid(revision);
            for name in names {
                if let Some(id) = self.reference(&name)? {
                    ensure!(!found, INVALID);
                    selected = id;
                    found = true;
                }
            }
            ensure!(found, INVALID);
        }
        let commit = text(self.git().args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{selected}^{{commit}}"),
        ]))
        .context(INVALID)?;
        ensure!(oid(&commit), INVALID);
        Ok(commit)
    }

    pub fn dirty(&mut self, base: &str) -> Result<String> {
        let changed = Problem(
            "conflict",
            "Select the current HEAD to include local changes.",
        );
        ensure!(base == self.resolve("HEAD")?, changed);
        let objects = text(self.git().args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ]))?;
        ensure!(!objects.contains(['\n', '\r']), INVALID);
        let stage = private_dir(None)?;
        let directory = stage.path().join("objects");
        fs::create_dir_all(directory.join("info"))?;
        fs::write(directory.join("info/alternates"), format!("{objects}\n"))?;
        let keys = output(
            self.git()
                .args(["config", "--null", "--name-only", "--list"]),
        )?;
        for key in keys.split(|byte| *byte == 0) {
            if let Some(driver) = key.strip_prefix(b"filter.") {
                let key = std::str::from_utf8(key)?;
                if driver.ends_with(b".clean") || driver.ends_with(b".process") {
                    self.filter_overrides.push(format!("{key}="));
                } else if driver.ends_with(b".required") {
                    self.filter_overrides.push(format!("{key}=false"));
                }
            }
        }
        self.snapshot = Some(stage);
        output(self.git().args(["read-tree", base]))?;
        output(self.git().args(["add", "--all", "--", "."]))?;
        let tree = text(self.git().arg("write-tree"))?;
        ensure!(oid(&tree) && base == self.resolve("HEAD")?, changed);
        if tree == text(self.git().args(["rev-parse", &format!("{base}^{{tree}}")]))? {
            return Ok(base.to_owned());
        }
        let mut command = self.git();
        for role in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{role}_NAME"), "Yeti")
                .env(format!("GIT_{role}_EMAIL"), "snapshot@yeti.invalid")
                .env(format!("GIT_{role}_DATE"), "@946684800 +0000");
        }
        let id = text(command.args([
            "commit-tree",
            "--no-gpg-sign",
            &tree,
            "-p",
            base,
            "-m",
            "Yeti snapshot",
        ]))?;
        ensure!(oid(&id), INVALID);
        Ok(id)
    }

    pub fn pack(&self, commit: &str, mut file: File) -> Result<File> {
        ensure!(oid(commit), INVALID);
        let (status, mut file, _) = invoke(
            self.git()
                .args([
                    "pack-objects",
                    "--revs",
                    "--stdout",
                    "--no-use-bitmap-index",
                ])
                .stdin(input(commit)?),
            TIMEOUT,
            move |pipe| {
                copy_pack(pipe, &mut file)?;
                Ok(file)
            },
        )?;
        ensure!(status.success(), BAD_PACK);
        file.rewind()?;
        Ok(file)
    }

    pub fn new_branch(&self, branch: &str) -> Result<String> {
        self.check_format()?;
        let invalid = Problem("invalid", "Choose a valid new Git branch name.");
        let name = format!("refs/heads/{branch}");
        ensure!(
            !branch.starts_with('-')
                && !branch.starts_with("refs/")
                && !matches!(branch, "@" | "HEAD"),
            invalid
        );
        output(self.git().args(["check-ref-format", &name])).context(invalid)?;
        ensure!(self.reference(&name)?.is_none(), CONFLICT);
        let worktrees = output(self.git().args(["worktree", "list", "--porcelain", "-z"]))?;
        let target = format!("branch {name}");
        ensure!(
            !worktrees
                .split(|b| *b == 0)
                .any(|line| line == target.as_bytes()),
            CONFLICT
        );
        Ok(name)
    }

    fn index(&self, pack: &File) -> Result<()> {
        let mut stream = pack.try_clone()?;
        stream.rewind()?;
        let data = output(
            self.git()
                .args(["index-pack", "--stdin", "--strict"])
                .stdin(stream),
        )
        .context(BAD_PACK)?;
        ensure!(
            data.len() == 46 && data.starts_with(b"pack\t") && data.ends_with(b"\n"),
            BAD_PACK
        );
        if self.bare {
            let hash = std::str::from_utf8(&data[5..45])?;
            ensure!(oid(hash), BAD_PACK);
            let indexed = self.root.join(format!("objects/pack/pack-{hash}.pack"));
            ensure!(
                indexed.metadata()?.len() == pack.metadata()?.len(),
                BAD_PACK
            );
        }
        Ok(())
    }

    pub fn publish(&self, pack: File, id: &str, name: &str, previous: Option<&str>) -> Result<()> {
        ensure!(oid(id), BAD_PACK);
        let stage = private_dir(self.bare.then_some(self.root))?;
        let quarantine = Repo::bare(stage.path())?;
        output(
            quarantine
                .git()
                .args(["init", "--bare", "--template=", "--object-format=sha1"]),
        )?;
        quarantine.index(&pack)?;
        ensure!(
            text(quarantine.git().args(["cat-file", "-t", id])).context(BAD_PACK)? == "commit",
            BAD_PACK
        );
        let unreachable = output(quarantine.git().args([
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
            "--unreachable",
            id,
        ]))
        .context(BAD_PACK)?;
        ensure!(unreachable.is_empty(), BAD_PACK);
        if let Some(old) = previous {
            ensure!(oid(old), INVALID);
            output(
                quarantine
                    .git()
                    .args(["merge-base", "--is-ancestor", old, id]),
            )
            .context(CONFLICT)?;
        }
        self.index(&pack)?;
        let update = match previous {
            None => format!("create {name} {id}"),
            Some(old) => format!("update {name} {id} {old}"),
        };
        output(
            self.git()
                .args(["update-ref", "--stdin"])
                .stdin(input(&format!("option no-deref\n{update}"))?),
        )
        .context(CONFLICT)?;
        Ok(())
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn import(&self, pack: File, id: &str, busy: bool) -> Result<()> {
        self.check_format()?;
        let name = "refs/heads/main";
        let previous = self.reference(name)?;
        ensure!(
            !busy || previous.as_deref() == Some(id),
            Problem(
                "conflict",
                "Keep active worktrees and select another environment."
            )
        );
        self.publish(pack, id, name, previous.as_deref())
    }
}

pub fn copy_pack(reader: impl Read, file: &mut File) -> Result<()> {
    let size = io::copy(&mut reader.take(PACK + 1), file)?;
    ensure!((32..=PACK).contains(&size), BAD_PACK);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn con_04_import_refuses_live_changes_and_divergence() -> Result<()> {
        let checkout = tempfile::tempdir()?;
        let source = Repo::checkout(checkout.path())?;
        let disk = tempfile::tempdir()?;
        let catalog = Repo::bare(disk.path())?;
        for repo in [&source, &catalog] {
            let mut command = repo.git();
            command.args(["init", "--template=", "--object-format=sha1", "-b", "main"]);
            if repo.bare {
                command.arg("--bare");
            }
            output(&mut command)?;
        }
        let commit = |label: &str| -> Result<String> {
            output(source.git().args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-m",
                label,
            ]))?;
            source.resolve("HEAD")
        };
        let transfer =
            |id: &str, busy| catalog.import(source.pack(id, tempfile::tempfile()?)?, id, busy);
        let first = commit("first")?;
        let second = commit("second")?;
        transfer(&first, false)?;
        transfer(&first, true)?;
        assert!(transfer(&second, true).is_err());
        assert_eq!(catalog.resolve("main")?, first);
        transfer(&second, false)?;
        assert!(transfer(&first, false).is_err());
        assert_eq!(catalog.resolve("main")?, second);
        Ok(())
    }
}
