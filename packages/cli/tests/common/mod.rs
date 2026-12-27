use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tempfile::TempDir;

pub struct Fixture {
    pub repo: PathBuf,
    pub home: PathBuf,
    _root: TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let repo = root.path().join("test checkout");
        fs::create_dir_all(repo.join("nested")).unwrap();
        let git = Command::new("git")
            .current_dir(&repo)
            .args(["init", "-q", "-b", "main"])
            .output()
            .unwrap();
        assert!(git.status.success(), "{git:?}");
        Self {
            repo,
            home: root.path().join("state"),
            _root: root,
        }
    }

    pub fn bytes(&self, args: &[&str], status: i32) -> Vec<u8> {
        let output = Command::new(env!("CARGO_BIN_EXE_yeti"))
            .current_dir(self.repo.join("nested"))
            .env("GIT_DIR", self.repo.join("unrelated"))
            .env("YETI_HOME", &self.home)
            .env_remove("YETI_IMAGE_DIR")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert!(output.stdout.ends_with(b"\n"));
        assert_eq!(output.stdout.iter().filter(|&&b| b == b'\n').count(), 1);
        output.stdout
    }

    pub fn run(&self, args: &[&str], status: i32) -> Value {
        let reply: Value = serde_json::from_slice(&self.bytes(args, status)).unwrap();
        assert_eq!(reply["ok"], status == 0);
        if status != 0 {
            assert!(reply["message"].as_str().is_some_and(|s| !s.is_empty()));
            assert!(reply.get("data").is_none());
        }
        reply
    }
}
