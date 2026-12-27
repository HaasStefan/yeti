use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Full,
    Smoke,
}

impl Profile {
    pub fn commit(self) -> &'static str {
        match self {
            Self::Full => "d597c526a82ae8043446a134f1e2877ce1a8e079",
            Self::Smoke => "b3ff2338c524c2e379bb35527bf294fcda806599",
        }
    }

    pub fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Full => (50_000, 8 * 1024 * 1024),
            Self::Smoke => (32, 64 * 1024),
        }
    }

    pub fn counts(self) -> &'static [usize] {
        match self {
            Self::Full => &[1, 2, 16],
            Self::Smoke => &[2],
        }
    }

    pub fn trials(self) -> usize {
        match self {
            Self::Full => 3,
            Self::Smoke => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Git,
    Yeti,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Initial,
    Create,
    Edit,
    Rewrite,
    Build,
    Cleanup,
}

pub const STAGES: [Stage; 6] = [
    Stage::Initial,
    Stage::Create,
    Stage::Edit,
    Stage::Rewrite,
    Stage::Build,
    Stage::Cleanup,
];

#[derive(Serialize, Deserialize)]
pub struct Action {
    pub commit: String,
    pub timing: Timing,
    pub views: Vec<PathBuf>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Timing {
    pub operation_ns: u64,
    pub flush_ns: u64,
}

impl Timing {
    pub fn finish(&mut self, start: Instant, mut flush: impl FnMut() -> Result<()>) -> Result<()> {
        let returned = Instant::now();
        flush()?;
        let flushed = Instant::now();
        self.operation_ns += u64::try_from((returned - start).as_nanos())?;
        self.flush_ns += u64::try_from((flushed - returned).as_nanos())?;
        Ok(())
    }
}

pub fn output(command: &mut Command) -> Result<String> {
    let result = command.output().with_context(|| format!("{command:?}"))?;
    ensure!(
        result.status.success(),
        "{command:?}: {}: {} {}",
        result.status,
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(String::from_utf8(result.stdout)?)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    for role in ["AUTHOR", "COMMITTER"] {
        command
            .env(format!("GIT_{role}_NAME"), "PERF-01")
            .env(format!("GIT_{role}_EMAIL"), "bench@example.invalid")
            .env(format!("GIT_{role}_DATE"), "2000-01-01T00:00:00Z");
    }
    output(
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .current_dir(dir)
            .args(["-c", "gc.auto=0", "-c", "pack.threads=1"])
            .args(args),
    )
    .map(|s| s.trim_end().to_owned())
}

fn yeti(args: &[&str]) -> Result<Value> {
    let reply: Value = serde_json::from_str(&output(
        Command::new("yeti").env_remove("YETI_SOCKET").args(args),
    )?)?;
    ensure!(
        reply["ok"] == true && reply.get("data").is_some(),
        "{reply}"
    );
    Ok(reply["data"].clone())
}

const PROGRAM: &str = "fn main() { println!(\"PERF-01:{}\", include_str!(\"input\")); }\n";

fn module(index: usize) -> (String, String) {
    (
        format!("src/{:03}/m{index:05}.rs", index / 500),
        format!("pub const VALUE: usize = {index};\n"),
    )
}

fn binary(size: usize, byte: u8) -> Vec<u8> {
    (0..size).map(|i| (i as u8) ^ byte).collect()
}

fn check(path: &Path, expected: &[u8]) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_file() && fs::read(path)? == expected,
        "unexpected contents at {}",
        path.display()
    );
    Ok(())
}

pub fn verify_source(path: &Path, profile: Profile) -> Result<()> {
    let (modules, size) = profile.dimensions();
    for index in 0..modules {
        let (name, contents) = module(index);
        check(&path.join(name), contents.as_bytes())?;
    }
    check(&path.join("main.rs"), PROGRAM.as_bytes())?;
    check(&path.join("input"), b"0")?;
    check(&path.join("large.bin"), &binary(size, 0))
}

pub struct Fixture {
    pub root: PathBuf,
    pub profile: Profile,
    pub method: Method,
    pub count: usize,
}

impl Fixture {
    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn seed(&self) -> Result<()> {
        let repo = self.repo();
        ensure!(
            fs::read_dir(&repo)?.next().is_none(),
            "not an empty repository"
        );
        let (modules, size) = self.profile.dimensions();
        fs::create_dir(repo.join("src"))?;
        for index in 0..modules {
            let (name, contents) = module(index);
            let path = repo.join(name);
            if index % 500 == 0 {
                fs::create_dir(path.parent().unwrap())?;
            }
            fs::write(path, contents)?;
        }
        fs::write(repo.join("main.rs"), PROGRAM)?;
        fs::write(repo.join("input"), b"0")?;
        fs::write(repo.join("large.bin"), binary(size, 0))?;
        git(
            &repo,
            &["init", "--template=", "--object-format=sha1", "-b", "main"],
        )?;
        git(&repo, &["add", "."])?;
        git(&repo, &["commit", "-m", "PERF-01"])?;
        git(&repo, &["repack", "-ad"])?;
        Ok(())
    }

    fn verify_seed(&self) -> Result<String> {
        let repo = self.repo();
        let (modules, _) = self.profile.dimensions();
        ensure!(git(&repo, &["status", "--porcelain"])?.is_empty());
        ensure!(git(&repo, &["ls-files"])?.lines().count() == modules + 3);
        let commit = git(&repo, &["rev-parse", "HEAD"])?;
        ensure!(
            commit == self.profile.commit(),
            "unexpected fixture commit: {commit}"
        );
        Ok(commit)
    }

    fn create(&self, name: &str, commit: &str) -> Result<Option<Value>> {
        if self.method == Method::Yeti {
            return Ok(Some(yeti(&["create", "bench", commit, name])?));
        }
        let path = self.root.join("worktrees").join(name);
        git(
            &self.repo(),
            &[
                "worktree",
                "add",
                "-b",
                name,
                path.to_str().context("Git path")?,
                commit,
            ],
        )?;
        Ok(None)
    }

    fn view(&self, name: &str, commit: &str, created: Option<Value>) -> Result<PathBuf> {
        match self.method {
            Method::Git => Ok(self.root.join("worktrees").join(name)),
            Method::Yeti => {
                let data = match created {
                    Some(data) => data,
                    None => yeti(&["inspect", name])?,
                };
                let path = PathBuf::from(data["path"].as_str().context("missing view")?);
                ensure!(
                    data == json!({"repo":"bench","commit":commit,"name":name,"state":"ready","path":path})
                        && path.starts_with("/var/lib/yeti/views")
                        && path.ends_with("view")
                        && path.canonicalize()? == path,
                    "unexpected workspace: {data}"
                );
                Ok(path)
            }
        }
    }

    fn remove(&self, path: &Path, name: &str) -> Result<Option<Value>> {
        fs::remove_file(path.join("out/bench"))?;
        fs::remove_dir(path.join("out"))?;
        fs::write(path.join("input"), b"0")?;
        fs::write(
            path.join("large.bin"),
            binary(self.profile.dimensions().1, 0),
        )?;
        match self.method {
            Method::Git => {
                git(
                    &self.repo(),
                    &["worktree", "remove", path.to_str().context("Git path")?],
                )?;
                git(&self.repo(), &["branch", "-d", name])?;
                Ok(None)
            }
            Method::Yeti => Ok(Some(yeti(&["remove", name])?)),
        }
    }

    pub fn run(
        &self,
        stage: Stage,
        previous: &[PathBuf],
        mut flush: impl FnMut() -> Result<()>,
    ) -> Result<Action> {
        ensure!(self.profile.counts().contains(&self.count));
        let commit = self.profile.commit();
        let mut timing = Timing::default();
        if stage == Stage::Initial {
            let start = Instant::now();
            self.seed()?;
            timing.finish(start, flush)?;
            let commit = self.verify_seed()?;
            verify_source(&self.repo(), self.profile)?;
            return Ok(Action {
                commit,
                timing,
                views: vec![],
            });
        }
        let names: Vec<_> = (0..self.count).map(|i| format!("bench{i:02}")).collect();
        let mut views = Vec::new();
        if stage != Stage::Create {
            for name in &names {
                views.push(self.view(name, commit, None)?);
            }
            ensure!(views.iter().collect::<HashSet<_>>().len() == self.count);
            ensure!(
                views == previous,
                "workspace identity changed before {stage:?}"
            );
        }
        let size = self.profile.dimensions().1;
        for (i, name) in names.iter().enumerate() {
            let byte = b'a' + i as u8;
            let mut reply = None;
            let start = Instant::now();
            match stage {
                Stage::Initial => unreachable!(),
                Stage::Create => reply = self.create(name, commit)?,
                Stage::Edit => fs::write(views[i].join("input"), [byte])?,
                Stage::Rewrite => fs::write(views[i].join("large.bin"), binary(size, byte))?,
                Stage::Build => {
                    fs::create_dir(views[i].join("out"))?;
                    output(Command::new("rustc").current_dir(&views[i]).args([
                        "main.rs",
                        "-o",
                        "out/bench",
                    ]))?;
                }
                Stage::Cleanup => reply = self.remove(&views[i], name)?,
            }
            timing.finish(start, &mut flush)?;
            if stage == Stage::Create {
                views.push(self.view(name, commit, reply)?);
            } else if let Some(data) = reply {
                ensure!(data == json!({"name":name,"retained_path":null}));
            }
        }
        ensure!(views.iter().collect::<HashSet<_>>().len() == self.count);
        if stage == Stage::Cleanup {
            match self.method {
                Method::Git => {
                    ensure!(
                        git(&self.repo(), &["worktree", "list", "--porcelain"])?
                            .lines()
                            .filter(|line| line.starts_with("worktree "))
                            .count()
                            == 1
                    );
                    ensure!(git(&self.repo(), &["status", "--porcelain"])?.is_empty());
                    ensure!(git(&self.repo(), &["rev-parse", "HEAD"])? == commit);
                }
                Method::Yeti => ensure!(yeti(&["list"])? == json!([])),
            }
            views.clear();
            verify_source(&self.repo(), self.profile)?;
        }
        for (i, path) in views.iter().enumerate() {
            let byte = b'a' + i as u8;
            if stage == Stage::Create {
                ensure!(git(path, &["rev-parse", "HEAD"])? == commit);
                ensure!(git(path, &["status", "--porcelain"])?.is_empty());
                if self.method == Method::Git {
                    ensure!(git(path, &["branch", "--show-current"])? == names[i]);
                }
                ensure!(!path.join("out").try_exists()?);
            }
            check(
                &path.join("input"),
                &[if stage == Stage::Create { b'0' } else { byte }],
            )?;
            let mask = if matches!(stage, Stage::Rewrite | Stage::Build) {
                byte
            } else {
                0
            };
            check(&path.join("large.bin"), &binary(size, mask))?;
            if stage == Stage::Build {
                ensure!(
                    output(Command::new(path.join("out/bench")).current_dir(path))?
                        == format!("PERF-01:{}\n", byte as char)
                );
            }
        }
        check(&self.repo().join("input"), b"0")?;
        check(&self.repo().join("large.bin"), &binary(size, 0))?;
        Ok(Action {
            commit: commit.to_owned(),
            timing,
            views,
        })
    }
}
