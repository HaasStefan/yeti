use crate::cli_01_client::{DEADLINE, error_exit};
use serde_json::{Map, Value, json};
use std::ffi::OsString;
use yeti_protocol::{ErrorCode, VERSION};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

fn commands() -> Value {
    json!({
        "create": {
            "usage": "yeti create REPO REVISION NAME",
            "example": "yeti create demo main fix",
            "mutates": true
        },
        "list": {"usage": "yeti list", "example": "yeti list", "mutates": false},
        "inspect": {"usage": "yeti inspect NAME", "example": "yeti inspect fix", "mutates": false},
        "remove": {
            "usage": "yeti remove NAME [--retain]",
            "example": "yeti remove fix --retain",
            "mutates": true
        }
    })
}

fn errors() -> Map<String, Value> {
    use ErrorCode::*;
    let mut errors = Map::new();
    for (code, action, retry, guidance) in [
        (
            Invalid,
            "correct_input",
            "never",
            "Check the command and revision with yeti schema.",
        ),
        (
            Unavailable,
            "check_service_and_inspect",
            "after_inspection",
            "The outcome is unknown. Check the service and run yeti inspect NAME before repeating a change.",
        ),
        (
            NotFound,
            "check_name",
            "never",
            "Run yeti list to check workspace names.",
        ),
        (
            Denied,
            "check_access",
            "never",
            "Check repository access with the operator.",
        ),
        (
            Conflict,
            "inspect",
            "after_inspection",
            "Run yeti inspect NAME. Choose a free name or keep the original retention choice.",
        ),
        (
            Busy,
            "release_workspace",
            "after_release",
            "Close files and release private mounts before retrying.",
        ),
        (
            NeedsRetention,
            "keep_or_retain",
            "never",
            "Keep the workspace or save it with yeti remove NAME --retain.",
        ),
        (
            Failed,
            "inspect_and_repair",
            "after_repair",
            "Run yeti inspect NAME. Correct the fault and keep --retain if previously requested.",
        ),
    ] {
        errors.insert(
            json!(code).as_str().unwrap().into(),
            json!({"exit":error_exit(code), "action":action, "retry":retry, "guidance":guidance}),
        );
    }
    errors
}

fn object(properties: Value) -> Value {
    let required: Vec<_> = properties.as_object().unwrap().keys().collect();
    json!({
        "type": "object", "properties": properties, "required": required,
        "additionalProperties": false
    })
}

fn name() -> Value {
    json!({"type":"string", "pattern":r"^[A-Za-z0-9][A-Za-z0-9_-]{0,63}(?![\s\S])"})
}

fn request(op: &str) -> Value {
    let mut fields = json!({"version":{"const":VERSION}, "op":{"const":op}});
    if op != "list" {
        fields["name"] = name();
    }
    if op == "create" {
        fields["repo"] = name();
        fields["revision"] = json!({
            "type":"string", "minLength":1,
            "description":"Branch, tag or full commit ID. Use refs/heads/ or refs/tags/ to disambiguate.",
            "not":{"pattern":r"^-|^refs/(?!heads/|tags/)|^@$|\.$|\.\.|@\{|[\u0000-\u0020\u007f~^:?*\[\\]|(^|/)([./]|$)|\.lock(/|$)"}
        });
    }
    if op == "remove" {
        fields["retain"] = json!({"type":"boolean", "default":false});
    }
    let mut schema = object(fields);
    schema["$schema"] = json!(DRAFT);
    schema
}

fn path() -> Value {
    json!({"type":"string", "pattern":"^/", "not":{"pattern":r"\u0000|/\.\.?(/|(?![\s\S]))"}})
}

fn text() -> Value {
    json!({"type":"string", "pattern":r"\S"})
}

fn workspace(ready_only: bool) -> Value {
    let mut record = object(json!({
        "name":name(), "repo":name(),
        "commit":{"type":"string", "pattern":r"^[A-Fa-f0-9]{40}([A-Fa-f0-9]{24})?(?![\s\S])"},
        "state":true, "path":true
    }));
    if ready_only {
        record["properties"]["state"] = json!({"const":"ready"});
        record["properties"]["path"] = path();
    } else {
        record["properties"]["failed_step"] = text();
        record["oneOf"] = json!([
            {"properties":{"state":{"const":"ready"}, "path":path(), "failed_step":false}},
            {"properties":{"state":{"enum":["creating","removing"]}, "path":{"type":"null"}, "failed_step":false}},
            {"properties":{"state":{"const":"recovery"}, "path":{"type":"null"}}, "required":["failed_step"]}
        ]);
    }
    record
}

fn response(op: &str, codes: &[&String]) -> Value {
    let data = match op {
        "list" => json!({"type":"array", "items":workspace(false), "uniqueItems":true}),
        "remove" => object(json!({
            "name":name(), "retained_path":{"oneOf":[path(), {"type":"null"}]}
        })),
        _ => workspace(op == "create"),
    };
    json!({
        "$schema":DRAFT,
        "oneOf":[
            object(json!({"ok":{"const":true}, "data":data})),
            object(json!({"ok":{"const":false}, "error":{"enum":codes}, "message":text()}))
        ]
    })
}

pub fn discover(arguments: &[OsString]) -> Option<Value> {
    let mut commands = match arguments {
        [op] if op == "--help" || op == "help" => {
            return Some(json!({
                "commands":commands(), "schema":"yeti schema [COMMAND]",
                "start":"Run yeti list. Use a registered repository for yeti create."
            }));
        }
        [op] if op == "schema" => commands(),
        [op, name] if op == "schema" => {
            let name = name.to_str()?;
            json!({(name):commands().get(name)?})
        }
        _ => return None,
    };
    let errors = errors();
    let codes: Vec<_> = errors.keys().collect();
    for (op, command) in commands.as_object_mut().unwrap() {
        command["request"] = request(op);
        command["response"] = response(op, &codes);
    }
    Some(json!({
        "version":1, "success_exit":0, "timeout_seconds":DEADLINE.as_secs(),
        "commands":commands, "errors":errors
    }))
}
