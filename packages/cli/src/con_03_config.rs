use crate::con_03_host::Failure;
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::LazyLock;
use yeti_containers::Config;

pub static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../docs/public/schemas/container-v1.schema.json"
    ))
    .unwrap()
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Settings {
    version: u32,
    cpus: u32,
    #[serde(rename = "memoryMiB")]
    memory_mib: u32,
    #[serde(rename = "diskGiB")]
    disk_gib: u32,
    packages: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let default = |field: &str| SCHEMA["properties"][field]["default"].as_u64().unwrap() as u32;
        Self {
            version: 0,
            cpus: default("cpus"),
            memory_mib: default("memoryMiB"),
            disk_gib: default("diskGiB"),
            packages: Vec::new(),
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Config, Failure> {
    let invalid = || {
        Failure::invalid(
            "Use a version 1 JSON object in .yeti/container.json. Check yeti schema containers.",
        )
    };
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(invalid());
    }
    let settings: Settings = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let fields = &SCHEMA["properties"];
    if settings.version != fields["version"]["const"] {
        return Err(invalid());
    }
    for (field, value) in [
        ("cpus", settings.cpus),
        ("memoryMiB", settings.memory_mib),
        ("diskGiB", settings.disk_gib),
    ] {
        let min = fields[field]["minimum"].as_u64().unwrap();
        let max = fields[field]["maximum"].as_u64().unwrap();
        if !(min..=max).contains(&u64::from(value)) {
            return Err(Failure::invalid(format!(
                "Set {field} in .yeti/container.json to an integer from {min} to {max}."
            )));
        }
    }
    let mut packages = settings.packages;
    yeti_containers::validate_packages(&mut packages).map_err(Failure::host)?;
    Ok(Config {
        cpus: settings.cpus,
        memory_mib: settings.memory_mib,
        disk_gib: settings.disk_gib,
        packages,
    })
}

pub fn read(repo: &Path) -> Result<Config, Failure> {
    let dir = repo.join(".yeti");
    let path = dir.join("container.json");
    let invalid = || {
        Failure::invalid(
            "Use a readable regular .yeti/container.json without links, at most 64 KiB.",
        )
    };
    for item in [&dir, &path] {
        match fs::symlink_metadata(item) {
            Err(e) if e.kind() == ErrorKind::NotFound => return parse(br#"{"version":1}"#),
            Ok(meta) if (item == &dir && meta.is_dir()) || (item == &path && meta.is_file()) => {}
            _ => return Err(invalid()),
        }
    }
    const LIMIT: usize = 64 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| invalid())?;
    if bytes.len() > LIMIT {
        return Err(invalid());
    }
    parse(&bytes)
}
