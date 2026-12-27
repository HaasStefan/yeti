use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de::Error};

fn version<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    match u32::deserialize(de)? {
        1 => Ok(1),
        _ => Err(D::Error::custom("version must be 1")),
    }
}

fn project<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let slug = String::deserialize(de)?;
    if !(1..=64).contains(&slug.len())
        || !slug.as_bytes()[0].is_ascii_alphanumeric()
        || !slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err(D::Error::custom(
            "project must match ^[a-z0-9][a-z0-9_-]{0,63}$",
        ));
    }
    Ok(slug)
}

fn workspace_path<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let path = String::deserialize(de)?;
    if path.is_empty()
        || path.contains('\0')
        || path.starts_with('/')
        || path.split('/').any(|part| part == "..")
    {
        return Err(D::Error::custom(
            "expected a workspace-relative guest path without '..'",
        ));
    }
    Ok(path)
}

fn root() -> String {
    ".".into()
}

fn one() -> u32 {
    1
}

fn cpu() -> u32 {
    2
}

fn memory_mib() -> u64 {
    2048
}

fn max_parallelism() -> usize {
    2
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Graph {
    #[serde(deserialize_with = "version")]
    pub version: u32,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub name: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default = "root", deserialize_with = "workspace_path")]
    pub cwd: String,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub package: Option<String>,
    pub kind: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    pub cpu: Option<u32>,
    #[serde(rename = "memoryMiB")]
    pub memory_mib: Option<u64>,
    #[serde(default = "one")]
    pub weight: u32,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub ignore_env: Vec<String>,
    #[serde(default)]
    pub ignore_paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    #[default]
    Error,
    Warn,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    #[serde(deserialize_with = "version")]
    pub version: u32,
    #[serde(deserialize_with = "project")]
    pub project: String,
    #[serde(default = "cpu")]
    pub cpu: u32,
    #[serde(rename = "memoryMiB", default = "memory_mib")]
    pub memory_mib: u64,
    #[serde(default = "max_parallelism")]
    pub max_parallelism: usize,
    #[serde(default = "one")]
    pub max_retries: u32,
    #[serde(default)]
    pub missing_dependency: Policy,
    #[serde(default)]
    pub double_write: Policy,
}

impl Config {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.cpu > 0, "cpu must be positive");
        anyhow::ensure!(self.memory_mib > 0, "memoryMiB must be positive");
        anyhow::ensure!(self.max_parallelism > 0, "maxParallelism must be positive");
        Ok(())
    }

    pub fn cache_enabled(&self) -> bool {
        self.missing_dependency == Policy::Error && self.double_write == Policy::Error
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    Metadata,
    Absent,
    Enumerate,
    Write,
    Delete,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Observation {
    #[serde(deserialize_with = "workspace_path")]
    pub path: String,
    pub kind: Access,
    pub digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Attempt {
    pub run_id: String,
    pub task_id: String,
    pub attempt: u32,
    pub state: String,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub cpu_ms: u64,
    #[serde(rename = "peakKiB")]
    pub peak_kib: u64,
    pub cache: String,
    pub reason: Option<String>,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    pub id: String,
    #[serde(deserialize_with = "project")]
    pub project: String,
    pub revision: String,
    pub state: String,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    pub graph: Graph,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub sequence: u64,
    pub run_id: String,
    pub task_id: Option<String>,
    pub attempt: Option<u32>,
    pub elapsed_ms: u64,
    pub kind: String,
    pub data: serde_json::Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct History {
    pub duration_ms: u64,
    pub cpu_ms: u64,
    #[serde(rename = "peakKiB")]
    pub peak_kib: u64,
    pub failures: u32,
    #[serde(default, rename = "pressureMiB")]
    pub pressure_mib: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn task_01_history_preserves_memory_pressure() {
        let mut record = json!({"durationMs":5,"cpuMs":3,"peakKiB":1024,"failures":1});
        let old: History = from_value(record.clone()).unwrap();
        assert_eq!(old.pressure_mib, 0);
        record["pressureMiB"] = json!(128);
        let updated: History = from_value(record.clone()).unwrap();
        assert_eq!(updated.pressure_mib, 128);
        assert_eq!(serde_json::to_value(updated).unwrap(), record);
    }

    #[test]
    fn task_01_project_and_cache_policy() {
        for slug in ["", ".", "../other", "/other", "a/b", "Uppercase"] {
            assert!(from_value::<Config>(json!({"version":1,"project":slug})).is_err());
        }
        let mut settings = json!({"version":1,"project":"web-app"});
        let config: Config = from_value(settings.clone()).unwrap();
        assert!(config.cache_enabled());
        for key in ["missingDependency", "doubleWrite"] {
            settings[key] = json!("warn");
            let config: Config = from_value(settings.clone()).unwrap();
            assert!(!config.cache_enabled());
            settings[key] = json!("error");
        }
        settings["memoryMib"] = json!(512);
        assert!(from_value::<Config>(settings).is_err());
    }

    #[test]
    fn task_01_graph_and_observation_paths() {
        let mut graph = json!({"version":1,"tasks":[{"id":"a","name":"A","command":["pwd"]}]});
        let parsed: Graph = from_value(graph.clone()).unwrap();
        assert_eq!(parsed.tasks[0].cwd, ".");
        for path in ["/workspace", "src/../out", "", "bad\0path"] {
            graph["tasks"][0]["cwd"] = json!(path);
            assert!(from_value::<Graph>(graph.clone()).is_err());
            assert!(from_value::<Observation>(json!({"path":path,"kind":"read"})).is_err());
        }
        graph["tasks"][0]["cwd"] = json!("src");
        graph["version"] = json!(2);
        assert!(from_value::<Graph>(graph).is_err());
    }
}
