use serde_json::{Value, json};
use yeti_task::task_03_graph::{CONFIG_SCHEMA, GRAPH_SCHEMA};

const API: &str = include_str!("../../../../docs/public/schemas/task-cli-v1.schema.json");

pub fn errors() -> Value {
    json!({
        "failed":{"exit":1,"action":"inspect_and_repair","retry":"after_repair"},
        "invalid":{"exit":2,"action":"correct_input","retry":"never"},
        "unavailable":{"exit":3,"action":"check_guest_installation","retry":"after_repair"},
        "not_found":{"exit":4,"action":"check_history","retry":"never"},
        "busy":{"exit":5,"action":"wait_for_run","retry":"after_release"}
    })
}

fn commands() -> Value {
    let mut commands = json!({});
    for (usage, example, mutates) in [
        ("graph", "graph", false),
        (
            "run [TASK...] [--warn-missing] [--warn-double-write]",
            "run web:test",
            true,
        ),
        (
            "history [--limit N] [--before RUN]",
            "history --limit 10",
            false,
        ),
        (
            "inspect RUN [--limit N] [--after SEQUENCE]",
            "inspect 42",
            false,
        ),
        (
            "logs RUN [--limit N] [--after TASK:ATTEMPT]",
            "logs 42",
            false,
        ),
        ("cache clear", "cache clear", true),
        ("serve [--port N]", "serve --port 0", false),
        ("schema", "schema", false),
        ("help", "help", false),
    ] {
        let name = usage
            .split_once(' ')
            .filter(|_| usage != "cache clear")
            .map_or(usage, |pair| pair.0);
        commands[name] = json!({
            "usage":format!("yeti task {usage}"),
            "example":format!("yeti task {example}"), "mutates":mutates
        });
    }
    commands
}

pub fn help() -> Value {
    json!({"version":1, "commands":commands(), "schema":"yeti task schema"})
}

pub fn catalog() -> Value {
    let api: Value = serde_json::from_str(API).unwrap();
    let config: Value = serde_json::from_str(CONFIG_SCHEMA).unwrap();
    let graph: Value = serde_json::from_str(GRAPH_SCHEMA).unwrap();
    let defs = &api["$defs"];
    let mut commands = commands();
    for request in defs["request"]["oneOf"].as_array().unwrap() {
        let name = request["properties"]["op"]["const"].as_str().unwrap();
        let command = &mut commands[name];
        let mut input = request.clone();
        input["$schema"] = api["$schema"].clone();
        input["$defs"] = json!({});
        for key in ["runId", "taskId", "limit", "sequence", "logCursor"] {
            input["$defs"][key] = defs[key].clone();
        }
        command["request"] = input;
        let mut success = defs["success"].clone();
        let key = if name == "cache clear" {
            "cacheClear"
        } else {
            name
        };
        success["properties"]["data"] = defs[key].clone();
        let mut response = json!({
            "$schema":api["$schema"], "oneOf":[success, defs["failure"]], "$defs":{}
        });
        for key in [
            "runId",
            "taskId",
            "sequence",
            "logCursor",
            "state",
            "summary",
            "log",
            "attempt",
            "event",
        ] {
            response["$defs"][key] = defs[key].clone();
        }
        if matches!(name, "inspect" | "graph") {
            response["$defs"]["graph"] = graph.clone();
            if name == "graph" {
                response["oneOf"][0]["properties"]["data"] = json!({"$ref":"#/$defs/graph"});
            }
        }
        command["response"] = response;
    }
    json!({
        "version":1, "success_exit":0, "errors":errors(), "commands":commands,
        "config":config, "graph":graph, "api":api
    })
}
