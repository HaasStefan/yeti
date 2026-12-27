use crate::ax_01_schema::{DRAFT, commit, name, object, revision, service_data, text};
use crate::cli_01_client::error_exit;
use crate::con_03_config::SCHEMA;
use crate::con_03_host::ACCELERATORS;
use serde_json::{Map, Value, json};
use yeti_protocol::{ErrorCode, VERSION};

pub const COMMANDS: [(&str, &str, &str); 11] = [
    (
        "up",
        "yeti up [--name NAME] [--revision REV] [--include-dirty] [--image DIR] [--accel auto|kvm|hvf|whpx|tcg]",
        "yeti up --image /trusted/image",
    ),
    ("containers", "yeti containers", "yeti containers"),
    ("start", "yeti start [--name NAME]", "yeti start"),
    ("stop", "yeti stop [--name NAME]", "yeti stop"),
    (
        "rebuild",
        "yeti rebuild [--name NAME] [--image DIR]",
        "yeti rebuild --name review --image /trusted/image",
    ),
    (
        "destroy",
        "yeti destroy [--name NAME]",
        "yeti destroy --name review",
    ),
    (
        "sync",
        "yeti sync [--name NAME] [--revision REV] [--include-dirty]",
        "yeti sync --revision HEAD",
    ),
    (
        "vm",
        "yeti vm [--name NAME] -- <create|inspect|list|remove> [ARGS...]",
        "yeti vm -- create repo main fix",
    ),
    (
        "exec",
        "yeti exec [--name NAME] WORKTREE -- CMD [ARGS...]",
        "yeti exec fix -- git status",
    ),
    (
        "export",
        "yeti export [--name NAME] WORKTREE BRANCH",
        "yeti export fix review/fix",
    ),
    (
        "dashboard",
        "yeti dashboard [--name NAME] WORKTREE [--port PORT]",
        "yeti dashboard fix --port 8080",
    ),
];

pub fn commands() -> Map<String, Value> {
    let mut commands: Map<String, Value> = COMMANDS
        .iter()
        .map(|&(op, usage, example)| {
            (
                op.into(),
                json!({"usage":usage, "example":example, "mutates":!matches!(op, "containers" | "dashboard")}),
            )
        })
        .collect();
    commands["start"]["description"] = json!(
        "Start with the recorded image and settings. Ignore YETI_IMAGE_DIR and .yeti/container.json."
    );
    commands["rebuild"]["description"] = json!(
        "Read .yeti/container.json again. Apply cpus, memoryMiB and packages with a matching image. Keep diskGiB unchanged. Do not import Git changes."
    );
    commands["dashboard"]["description"] = json!(
        "Serve a ready worktree's task dashboard on 127.0.0.1. Use port 0 to select a free port. Open the printed URL and keep the client running. Press Ctrl+C to stop."
    );
    commands
}

pub fn defaults() -> Value {
    let settings = &SCHEMA["properties"];
    json!({
        "name":"default", "revision":"HEAD", "include_dirty":false, "accel":"auto",
        "config":{
            "version":VERSION, "cpus":settings["cpus"]["default"],
            "memoryMiB":settings["memoryMiB"]["default"], "diskGiB":settings["diskGiB"]["default"],
            "packages":settings["packages"]["default"]
        }
    })
}

pub fn recovery(code: ErrorCode) -> Value {
    use ErrorCode::*;
    let (action, retry, guidance) = match code {
        Invalid => (
            "correct_input",
            "never",
            "Check yeti schema containers and .yeti/container.json.",
        ),
        Unavailable => (
            "check_host_and_inspect",
            "after_inspection",
            "The outcome may be unknown. Check host requirements, yeti containers, guest work and host refs before repeating a change.",
        ),
        NotFound => (
            "check_name",
            "never",
            "Run yeti containers or yeti vm -- list to check the name.",
        ),
        Denied => (
            "check_access",
            "never",
            "Check permissions and guest identity.",
        ),
        Conflict => (
            "inspect",
            "after_inspection",
            "Check active instances, worktrees and destination refs. Do not overwrite existing work.",
        ),
        Busy => (
            "release_workspace",
            "after_release",
            "Wait for other operations and close open files.",
        ),
        NeedsRetention => (
            "keep_or_retain",
            "never",
            "Keep the worktree or run yeti vm -- remove NAME --retain.",
        ),
        Failed => (
            "inspect_and_repair",
            "after_repair",
            "Check yeti containers and inspect the guest before repair.",
        ),
    };
    json!({"exit":error_exit(code), "action":action, "retry":retry, "guidance":guidance})
}

fn branch() -> Value {
    json!({"allOf":[revision(), {"not":{"pattern":"^HEAD$|^refs/"}}],
        "description":"Unused short host branch name."})
}

fn request(op: &str) -> Value {
    let mut fields = json!({"version":{"const":VERSION}, "op":{"const":op}});
    let mut required = vec!["version", "op"];
    if op != "containers" {
        fields["name"] = name();
        fields["name"]["default"] = json!("default");
    }
    if matches!(op, "up" | "sync") {
        fields["revision"] = revision();
        fields["revision"]["default"] = json!("HEAD");
        fields["include_dirty"] = json!({"type":"boolean", "default":false});
    }
    if matches!(op, "up" | "rebuild") {
        fields["image"] = json!({"type":"string", "minLength":1, "not":{"pattern":r"^-|\u0000"},
            "description":"Trusted image directory outside the checkout. If omitted, use YETI_IMAGE_DIR, then the recorded path if available."});
    }
    if op == "up" {
        fields["accel"] = json!({"enum":ACCELERATORS, "default":"auto"});
    }
    if matches!(op, "export" | "exec" | "dashboard") {
        fields["workspace"] = name();
        required.push("workspace");
    }
    if op == "dashboard" {
        fields["port"] = json!({"type":"integer","minimum":0,"maximum":65535,"default":0});
    }
    if op == "export" {
        fields["branch"] = branch();
        required.push("branch");
    }
    if op == "exec" {
        fields["args"] = json!({
            "type":"array", "minItems":1,
            "prefixItems":[{"type":"string", "minLength":1, "not":{"pattern":r"\u0000"}}],
            "items":{"type":"string", "not":{"pattern":r"\u0000"}}
        });
        required.push("args");
    }
    if op == "vm" {
        fields["args"] = json!({"type":"array", "oneOf":[
            {"prefixItems":[{"const":"list"}], "minItems":1, "items":false},
            {"prefixItems":[{"const":"inspect"},name()], "minItems":2, "items":false},
            {"prefixItems":[{"const":"create"},name(),revision(),name()], "minItems":4, "items":false},
            {"prefixItems":[{"const":"remove"},name(),{"const":"--retain"}], "minItems":2, "items":false}
        ]});
        required.push("args");
    }
    json!({"$schema":DRAFT, "type":"object", "properties":fields, "required":required, "additionalProperties":false})
}

fn instance(op: &str) -> Value {
    let mut fields = json!({
        "id":text(), "name":name(), "arch":{"enum":["aarch64","x86_64"]},
        "state":{"enum":["running","stopped","unknown"]},
        "accel":{"enum":["kvm","hvf","whpx","tcg"]}, "software":{"type":"boolean"}
    });
    if op == "up" {
        fields["commit"] = commit();
    }
    if op == "destroy" {
        fields["state"] = json!({"const":"archived"});
        fields["archive"] = text();
    }
    object(fields)
}

fn response(op: &str, errors: &Map<String, Value>) -> Value {
    let data = match op {
        "containers" => json!({"type":"array", "items":instance(op), "uniqueItems":true}),
        "sync" => object(json!({"commit":commit()})),
        "vm" => {
            json!({"oneOf":[service_data("inspect"),service_data("list"),service_data("remove")]})
        }
        "exec" => object(
            json!({"exit_code":{"type":"integer"}, "stdout":{"type":"string"}, "stderr":{"type":"string"}}),
        ),
        "export" => object(json!({"commit":commit(), "branch":branch()})),
        "dashboard" => object(
            json!({"url":{"type":"string","pattern":r"^http://127\.0\.0\.1(?::(?:[1-9][0-9]{0,3}|[1-5][0-9]{4}|6[0-4][0-9]{3}|65[0-4][0-9]{2}|655[0-2][0-9]|6553[0-5]))?/(?![\s\S])"}}),
        ),
        _ => instance(op),
    };
    let codes: Vec<_> = errors.keys().collect();
    json!({"$schema":DRAFT, "oneOf":[
        object(json!({"version":{"const":VERSION}, "ok":{"const":true}, "data":data})),
        object(json!({"version":{"const":VERSION}, "ok":{"const":false}, "error":{"enum":codes},
            "message":text(), "action":text(), "retry":text()}))
    ]})
}

pub fn catalog() -> Value {
    use ErrorCode::*;
    let mut errors = Map::new();
    for code in [
        Invalid,
        Unavailable,
        NotFound,
        Denied,
        Conflict,
        Busy,
        NeedsRetention,
        Failed,
    ] {
        errors.insert(json!(code).as_str().unwrap().into(), recovery(code));
    }
    let mut commands = commands();
    for (op, command) in &mut commands {
        command["request"] = request(op);
        if let Some(description) = command.get("description").cloned() {
            command["request"]["description"] = description;
        }
        command["response"] = response(op, &errors);
    }
    json!({
        "version":VERSION, "success_exit":0, "commands":commands, "errors":errors,
        "defaults":defaults(), "config_path":".yeti/container.json", "config":*SCHEMA,
        "capabilities":{"accelerators":ACCELERATORS, "software":"tcg", "guest_repo":"repo", "guest_branch":"main"}
    })
}
