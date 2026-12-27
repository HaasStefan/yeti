use std::fs;

use serde_json::{Value, json};
use tempfile::TempDir;
use yeti_task::model::{Graph, Policy};
use yeti_task::task_03_graph::{config, load, load_isolated, select, validate};

fn checkout(source: &str) -> TempDir {
    let dir = tempfile::tempdir_in(".").unwrap();
    let yeti = dir.path().join(".yeti");
    fs::create_dir(&yeti).unwrap();
    fs::write(
        yeti.join("task.json"),
        r#"{"version":1,"project":"web-app"}"#,
    )
    .unwrap();
    fs::write(yeti.join("tasks.ts"), source).unwrap();
    dir
}

fn graph(tasks: Value) -> Graph {
    serde_json::from_value(json!({"version": 1, "tasks": tasks})).unwrap()
}

#[test]
fn task_03_typescript_dsl() {
    let dir = checkout(
        r#"
        type Name = "build" | "test"
        const build: Name = "build"
        export default ({task, graph}) => graph([
          task({id:"test", command:["node", "test.js"], deps:["lint", build]}),
          task({id:build, command:["node", "build.js"], tags:["é", "ci", "e\u0301"],
                package:"@repo/web", kind:"compile", labels:{z:"Z", a:"Cafe\u0301"}}),
          task({id:"other", command:["echo", ""]}),
          task({id:"lint", command:["lint"], deps:[build]})
        ])
    "#,
    );
    fs::write(dir.path().join("package.json"), r#"{"type":"commonjs"}"#).unwrap();
    let (config, all) = load(dir.path()).unwrap();
    assert_eq!(
        (
            config.cpu,
            config.memory_mib,
            config.max_parallelism,
            config.max_retries
        ),
        (2, 2048, 2, 1)
    );
    assert!(config.cache_enabled());
    assert_eq!(all, select(&all, &[]).unwrap());
    let result = select(&all, &["test".into(), "lint".into()]).unwrap();
    assert_eq!(
        result
            .tasks
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        ["build", "lint", "test"]
    );
    assert_eq!(result.tasks[0].name, "build");
    assert_eq!(result.tasks[0].tags, ["ci", "é"]);
    assert_eq!(result.tasks[0].labels["a"], "Café");
    assert_eq!(result.tasks[2].deps, ["build", "lint"]);
    assert!(
        select(&all, &["missing".into()])
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
}

#[test]
fn task_03_custom_resolver() {
    let dir = checkout(
        r#"
        import { readFile } from "node:fs/promises"
        import { join } from "node:path"
        import { command } from "./command.ts"
        export default async ({root, task, graph}) => {
          const names: string[] = JSON.parse(await readFile(join(root, "projects.json"), "utf8"))
          console.log("loading projects")
          process.once("beforeExit", () => console.log("loaded"))
          return graph(names.map(name => task({id:`${name}:build`, name, command:command(name)})))
        }
    "#,
    );
    let root = dir.path();
    fs::write(
        root.join(".yeti/task.json"),
        r#"{"version":1,"project":"web-app","doubleWrite":"warn","maxRetries":0}"#,
    )
    .unwrap();
    fs::write(
        root.join(".yeti/command.ts"),
        "export const command = (name: string) => ['node', name]",
    )
    .unwrap();
    fs::write(root.join("projects.json"), r#"["web","api"]"#).unwrap();
    let (config, first) = load(root).unwrap();
    assert_eq!(config.double_write, Policy::Warn);
    assert!(!config.cache_enabled());
    assert_eq!(first.tasks[0].command, ["node", "api"]);
    fs::write(root.join("projects.json"), r#"["api","web"]"#).unwrap();
    assert_eq!(load(root).unwrap().1, first);
    fs::write(root.join("projects.json"), r#"["web"]"#).unwrap();
    assert_eq!(load(root).unwrap().1.tasks.len(), 1);
}

#[test]
fn task_03_invalid_settings() {
    let dir = checkout("import {writeFileSync} from 'node:fs'; writeFileSync('ran', 'yes')");
    assert_eq!(config(dir.path()).unwrap().project, "web-app");
    for input in [
        r#"{"version":2,"project":"app"}"#,
        r#"{"version":1}"#,
        r#"{"version":1,"project":"../app"}"#,
        r#"{"version":1,"project":"app","maxParallelism":0}"#,
        r#"{"version":1,"project":"app","cpu":0}"#,
        r#"{"version":1,"project":"app","memoryMiB":0}"#,
        r#"{"version":1,"project":"app","maxRetries":-1}"#,
        r#"{"version":1,"project":"app","doubleWrite":"ignore"}"#,
        r#"{"version":1,"project":"app","missingDependency":"warning"}"#,
        r#"{"version":1,"project":"app","project":"app2"}"#,
        r#"{"version":1,"project":"app","unknown":true}"#,
        r#"{"version":1,"project":"app"} {}"#,
        r#"[1,"app",2,2048,2,1,"error","error"]"#,
    ] {
        fs::write(dir.path().join(".yeti/task.json"), input).unwrap();
        assert!(load(dir.path()).is_err(), "{input}");
        assert!(!dir.path().join("ran").exists(), "{input}");
    }
}

#[test]
fn task_03_invalid_graph() {
    let task = json!({"id":"build","name":"Build","command":["node"]});
    for (key, value) in [
        ("id", json!("-bad")),
        ("name", json!(" ")),
        ("tags", json!(["ci\n"])),
        ("labels", json!({"é":"a","e\u{301}":"b"})),
        ("command", json!([])),
        ("command", json!([""])),
        ("command", json!(["node", "a\0b"])),
        ("cwd", json!("C:/windows")),
        ("cwd", json!("..\\escape")),
        ("env", json!({"A=B":"x"})),
        ("ignoreEnv", json!(["*"])),
        ("ignorePaths", json!(["!exclude"])),
        ("ignorePaths", json!(["../outside"])),
        ("ignorePaths", json!(["["])),
        ("cpu", json!(0)),
        ("memoryMiB", json!(0)),
        ("weight", json!(0)),
        ("deps", json!(["missing"])),
        ("deps", json!(["build"])),
    ] {
        let mut invalid = task.clone();
        invalid[key] = value;
        assert!(validate(&mut graph(json!([invalid]))).is_err(), "{invalid}");
    }
    let mut duplicate = graph(json!([task, task]));
    assert!(
        validate(&mut duplicate)
            .unwrap_err()
            .to_string()
            .contains("duplicate task ID: build")
    );
    let mut cycle = graph(json!([
        {"id":"b","name":"B","command":["b"],"deps":["a"]},
        {"id":"a","name":"A","command":["a"],"deps":["b"]}
    ]));
    assert!(
        validate(&mut cycle)
            .unwrap_err()
            .to_string()
            .contains("a -> b -> a")
    );
}

#[test]
fn ci_01_resolver_receives_only_guest_prefixed_path() {
    let dir = checkout(
        r#"
        export default ({task, graph}) => graph([task({
          id: "build",
          command: ["node", ...Object.keys(process.env)],
          tags: [process.env.PATH]
        })])
        "#,
    );
    let (settings, graph) = load_isolated(dir.path()).unwrap();
    assert_eq!(settings.project, "web-app");
    assert_eq!(graph.tasks[0].command, ["node", "PATH"]);
    assert_eq!(graph.tasks[0].tags, ["/run/current-system/sw/bin"]);
}

#[test]
fn ci_01_resolver_hides_output_and_validation_diagnostics() {
    let dir = checkout("");
    for source in [
        r#"console.log("private-stdout"); console.error("private-stderr"); throw Error("private-cause")"#,
        r#"export default {version:1,tasks:[], "private-field":true}"#,
        r#"export default {version:1,tasks:[{id:"private-id",name:"Build",command:[]}]}"#,
        r#"export default {version:1,tasks:[{id:"build",name:"Build",command:["node"],cwd:"private-dir"}]}"#,
    ] {
        fs::write(dir.path().join(".yeti/tasks.ts"), source).unwrap();
        let error = load_isolated(dir.path()).unwrap_err();
        let detail = format!("{error:#}");
        assert!(
            detail.contains(".yeti/tasks.ts") && !detail.contains("private-"),
            "{detail}"
        );
    }
}

#[test]
fn task_03_resolver_failures() {
    let dir = checkout(
        r#"
        console.log("project x")
        console.error("failed to read metadata")
        throw new Error("no project")
    "#,
    );
    let error = load(dir.path()).unwrap_err().to_string();
    for message in ["project x", "failed to read metadata", "no project"] {
        assert!(error.contains(message), "{error}");
        assert!(!error.lines().next().unwrap().contains(message));
    }
    for (source, message) in [
        ("export default []", "graph object"),
        ("export default {version:2,tasks:[]}", "version"),
        ("export default {version:1,tasks:[],extra:false}", "extra"),
        ("export default {toJSON(){return [1,[]]}}", "toJSON"),
        (
            "export default {version:1,tasks:[{id:'a',name:'A',command:['x'],env:'hidden-value'}]}",
            "tasks[0].env",
        ),
        (
            "export default {version:1,tasks:[{id:'a',name:'A',command:['x'],labels:new Map()}]}",
            "labels",
        ),
        (
            "export default {version:1,tasks:[{id:'a',command:['x']}]}",
            "name",
        ),
        (
            "export default {version:1,tasks:[],extra:undefined}",
            "extra",
        ),
        (
            "export default {version:1,tasks:[{id:'a',name:'A',command:['x'],cpu:Infinity}]}",
            "cpu",
        ),
    ] {
        fs::write(dir.path().join(".yeti/tasks.ts"), source).unwrap();
        let error = load(dir.path()).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        assert!(!error.contains("hidden-value"), "{error}");
    }
}

#[test]
fn task_03_working_directories() {
    let dir = checkout(
        r#"export default {version:1,tasks:[{id:"x",name:"X",command:["pwd"],cwd:"src/web"}]}"#,
    );
    let root = dir.path();
    assert!(load(root).unwrap_err().to_string().contains("src/web"));
    fs::create_dir_all(root.join("src/web")).unwrap();
    assert_eq!(load(root).unwrap().1.tasks[0].cwd, "src/web");
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        fs::rename(root.join("src"), root.join("other")).unwrap();
        symlink("other", root.join("src")).unwrap();
        assert!(load(root).unwrap_err().to_string().contains("symlink"));
        fs::rename(root.join(".yeti/tasks.ts"), root.join("graph.ts")).unwrap();
        symlink("../graph.ts", root.join(".yeti/tasks.ts")).unwrap();
        assert!(
            load(root)
                .unwrap_err()
                .to_string()
                .contains(".yeti/tasks.ts")
        );
    }
}

#[test]
fn task_03_deep_chain() {
    let template = graph(json!([{"id":"a","name":"A","command":["x"]}]))
        .tasks
        .remove(0);
    let mut chain = Graph {
        version: 1,
        tasks: (0..10_000)
            .map(|i| {
                let mut task = template.clone();
                task.id = i.to_string();
                if i < 9999 {
                    task.deps.push((i + 1).to_string());
                }
                task
            })
            .collect(),
    };
    validate(&mut chain).unwrap();
    assert_eq!(
        select(&chain, &["0".to_owned()]).unwrap().tasks.len(),
        10_000
    );
}
