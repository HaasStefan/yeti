use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};
use globset::GlobBuilder;
use serde::de::DeserializeOwned;
use unicode_normalization::UnicodeNormalization;

use crate::model::{Config, Graph, Task};

pub const CONFIG_SCHEMA: &str = include_str!("../../../docs/public/schemas/task-v1.schema.json");
pub const GRAPH_SCHEMA: &str =
    include_str!("../../../docs/public/schemas/task-graph-v1.schema.json");

const RESOLVER: &str = include_str!("../dsl/index.ts");

fn parse<T: DeserializeOwned>(input: &[u8], source: &str) -> Result<T> {
    let mut reader = serde_json::Deserializer::from_slice(input);
    let value = serde_path_to_error::deserialize(&mut reader).map_err(|error| {
        let path = error.path().to_string();
        if path.ends_with(".env") || path.contains(".env.") {
            anyhow!("{source}: {path}: expected an object mapping environment names to strings")
        } else {
            anyhow!("{source}: {error}")
        }
    })?;
    reader.end().map_err(|error| anyhow!("{source}: {error}"))?;
    Ok(value)
}

pub fn config(root: &Path) -> Result<Config> {
    directory(root, ".yeti")?;
    let settings = ".yeti/task.json";
    let path = root.join(settings);
    ensure!(
        fs::symlink_metadata(&path).context(settings)?.is_file(),
        "{settings} must be a regular file, not a symlink"
    );
    let input = fs::read_to_string(path).context(settings)?;
    ensure!(
        input.trim_start().starts_with('{'),
        "{settings}: expected a JSON object"
    );
    let config: Config = parse(input.as_bytes(), settings)?;
    config.validate()?;
    Ok(config)
}

pub fn load(root: &Path) -> Result<(Config, Graph)> {
    load_with(root, false)
}

pub fn load_isolated(root: &Path) -> Result<(Config, Graph)> {
    load_with(root, true)
}

fn load_with(root: &Path, isolated: bool) -> Result<(Config, Graph)> {
    let root = root.canonicalize().context("open the workspace root")?;
    let config = config(&root)?;
    let entry = ".yeti/tasks.ts";
    ensure!(
        fs::symlink_metadata(root.join(entry))
            .context(entry)?
            .is_file(),
        "{entry} must be a regular file, not a symlink"
    );
    let graph = resolve(&root, isolated).map_err(|error| {
        if isolated {
            anyhow!("Cannot resolve .yeti/tasks.ts. Check Node.js 22.23 or newer, the default export, task graph and working directories.")
        } else {
            error
        }
    })?;
    Ok((config, graph))
}

fn directory(root: &Path, relative: &str) -> Result<()> {
    let mut path = root.to_path_buf();
    for component in Path::new(relative).components() {
        path.push(component);
        ensure!(
            fs::symlink_metadata(&path)
                .with_context(|| relative.to_owned())?
                .is_dir(),
            "{relative} must contain only directories, not symlinks"
        );
    }
    Ok(())
}

fn isolated_node() -> Result<Command> {
    let bin = Path::new("/run/current-system/sw/bin");
    let executable = if Path::new("/etc/yeti/task-guest-v1").try_exists()? {
        bin.join("node")
    } else {
        let search = std::env::var_os("PATH").context("locate Node.js")?;
        std::env::split_paths(&search)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("node"))
            .find(|path| path.is_file())
            .context("locate Node.js")?
    };
    let mut node = Command::new(executable);
    node.env_clear().env("PATH", bin).stderr(Stdio::null());
    Ok(node)
}

fn resolve(root: &Path, isolated: bool) -> Result<Graph> {
    let (mut node, launch) = if isolated {
        (
            isolated_node()?,
            "for (const key of Object.keys(process.env)) if (key !== 'PATH') delete process.env[key];\nawait run()",
        )
    } else {
        (Command::new("node"), "await run()")
    };
    let output = node
        .current_dir(root)
        .args([
            "--experimental-strip-types",
            "--input-type=module-typescript",
            "--eval",
        ])
        .arg(format!("{RESOLVER}\n{launch}"))
        .output()
        .context("run .yeti/tasks.ts with Node.js 22.23 or newer")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (before, frame) = stdout.rsplit_once('\x1e').unwrap_or((&stdout, ""));
    let (payload, after) = frame.split_once('\n').unwrap_or((frame, ""));
    let diagnostics = || {
        format!(
            "stdout: {before}{after}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    };
    ensure!(
        output.status.success() && !payload.is_empty(),
        ".yeti/tasks.ts did not return a graph ({}). Check the default export and Node.js 22.23 or newer.\n{}",
        output.status,
        diagnostics()
    );
    let mut graph = parse(payload.as_bytes(), ".yeti/tasks.ts")
        .map_err(|error| anyhow!("{error}\n{}", diagnostics()))?;
    validate(&mut graph)?;
    let mut checked = BTreeSet::new();
    for task in &graph.tasks {
        if checked.insert(&task.cwd) {
            directory(root, &task.cwd)
                .map_err(|error| anyhow!("task {} cwd: {error:#}", task.id))?;
        }
    }
    Ok(graph)
}

pub fn validate(graph: &mut Graph) -> Result<()> {
    ensure!(graph.version == 1, "graph version must be 1");
    graph.tasks.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    for task in &mut graph.tasks {
        normalize(task).map_err(|error| anyhow!("task {:?}: {error}", task.id))?;
    }
    let mut index = BTreeMap::new();
    for (i, task) in graph.tasks.iter().enumerate() {
        ensure!(
            index.insert(task.id.as_str(), i).is_none(),
            "duplicate task ID: {}",
            task.id
        );
    }
    check_edges(&graph.tasks, &index)
}

fn normalize(task: &mut Task) -> Result<()> {
    let id = task.id.as_bytes();
    ensure!(
        id.first()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b"_@".contains(b))
            && id
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || b"_@.:/+-".contains(b)),
        "id must match ^[A-Za-z0-9_@][A-Za-z0-9_@.:/+-]*$"
    );
    ensure!(
        task.command.first().is_some_and(|cmd| !cmd.is_empty())
            && !task.command.iter().any(|arg| arg.contains('\0')),
        "command must start with an executable and contain no NUL characters"
    );
    ensure!(
        relative(&task.cwd),
        "cwd must be workspace-relative without .. or backslashes"
    );
    ensure!(task.cpu != Some(0), "cpu must be positive");
    ensure!(
        task.memory_mib
            .is_none_or(|n| (1..=9_007_199_254_740_991).contains(&n)),
        "memoryMiB must be a positive safe integer"
    );
    ensure!(task.weight > 0, "weight must be positive");
    for key in task.env.keys().chain(&task.ignore_env) {
        ensure!(
            key.as_bytes().first().is_some_and(|b| !b.is_ascii_digit())
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "env and ignoreEnv names must match ^[A-Za-z_][A-Za-z0-9_]*$"
        );
    }
    ensure!(
        !task.env.values().any(|s| s.contains('\0')),
        "env values cannot contain NUL"
    );
    for pattern in &task.ignore_paths {
        ensure!(
            relative(pattern) && !pattern.starts_with('!'),
            "ignorePaths requires workspace-relative globs without inversion"
        );
        GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .map_err(|error| anyhow!("ignorePaths: {error}"))?;
    }
    task.name = metadata("name", &task.name)?;
    if let Some(package) = &mut task.package {
        *package = metadata("package", package)?;
    }
    if let Some(kind) = &mut task.kind {
        *kind = metadata("kind", kind)?;
    }
    for tag in &mut task.tags {
        *tag = metadata("tags", tag)?;
    }
    let mut labels = BTreeMap::new();
    for (key, value) in &task.labels {
        let key = metadata("label key", key)?;
        let value = metadata("label value", value)?;
        ensure!(
            labels.insert(key, value).is_none(),
            "duplicate label key after NFC normalization"
        );
    }
    task.labels = labels;
    task.deps.sort_unstable();
    for pair in task.deps.windows(2) {
        ensure!(pair[0] != pair[1], "duplicate dependency: {}", pair[0]);
    }
    for list in [&mut task.tags, &mut task.ignore_env, &mut task.ignore_paths] {
        list.sort_unstable();
        list.dedup();
    }
    Ok(())
}

fn relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', '\0'])
        && !matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
        && !path.split('/').any(|part| part == "..")
}

fn metadata(field: &str, text: &str) -> Result<String> {
    ensure!(
        !text.trim().is_empty() && !text.chars().any(char::is_control),
        "{field} must be nonblank and contain no control characters"
    );
    Ok(text.nfc().collect())
}

fn check_edges(tasks: &[Task], index: &BTreeMap<&str, usize>) -> Result<()> {
    let mut complete = vec![false; tasks.len()];
    let mut active = vec![None; tasks.len()];
    let mut stack = Vec::new();
    for root in 0..tasks.len() {
        if complete[root] {
            continue;
        }
        active[root] = Some(0);
        stack.push((root, 0));
        while let Some((i, next)) = stack.last_mut() {
            let task = &tasks[*i];
            let Some(dep) = task.deps.get(*next) else {
                complete[*i] = true;
                active[*i] = None;
                stack.pop();
                continue;
            };
            *next += 1;
            let Some(&j) = index.get(dep.as_str()) else {
                bail!("task {} has unknown dependency: {dep}", task.id);
            };
            if let Some(start) = active[j] {
                let mut cycle: Vec<_> = stack[start..]
                    .iter()
                    .map(|(i, _)| tasks[*i].id.as_str())
                    .collect();
                cycle.push(dep);
                bail!("task cycle: {}", cycle.join(" -> "));
            }
            if !complete[j] {
                active[j] = Some(stack.len());
                stack.push((j, 0));
            }
        }
    }
    Ok(())
}

pub fn select(graph: &Graph, targets: &[String]) -> Result<Graph> {
    if targets.is_empty() {
        let mut all = graph.clone();
        all.tasks.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        return Ok(all);
    }
    let tasks: BTreeMap<_, _> = graph.tasks.iter().map(|task| (&task.id, task)).collect();
    let mut selected = BTreeSet::new();
    let mut pending: Vec<_> = targets.iter().collect();
    while let Some(id) = pending.pop() {
        if selected.insert(id) {
            let task = tasks
                .get(id)
                .with_context(|| format!("unknown task: {id}"))?;
            pending.extend(&task.deps);
        }
    }
    Ok(Graph {
        version: graph.version,
        tasks: selected.into_iter().map(|id| tasks[id].clone()).collect(),
    })
}
