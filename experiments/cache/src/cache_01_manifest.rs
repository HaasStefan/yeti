use anyhow::{Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Inputs {
    pub commit: String,
    pub tree: String,
    pub nixpkgs: String,
    pub compiler: PathBuf,
    pub compiler_version: String,
    pub linker: PathBuf,
    pub target: String,
    pub opt_level: u8,
    pub dependencies: [String; 0],
    pub entry: String,
}

#[derive(Serialize)]
pub struct Manifest {
    pub inputs: Inputs,
    pub bench_sha256: String,
}

pub fn digest(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file() && meta.mode() & 0o111 != 0);
    Ok(format!("{:x}", Sha256::digest(fs::read(path)?)))
}

impl Manifest {
    pub fn accepts(&self, requested: &Inputs, set: &Path) -> Result<bool> {
        let manifest = set.join("manifest.json");
        let files = set.join("files");
        let bench = files.join("bench");
        if requested != &self.inputs
            || !manifest.is_file()
            || manifest.is_symlink()
            || fs::read(manifest)? != serde_json::to_vec(self)?
            || !files.is_dir()
            || files.is_symlink()
            || fs::read_dir(files)?.count() != 1
            || !bench.is_file()
            || bench.is_symlink()
        {
            return Ok(false);
        }
        Ok(digest(&bench)? == self.bench_sha256)
    }
}
