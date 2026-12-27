mod common;

use common::Fixture;
use serde_json::{Value, json};
use std::fs;

#[test]
fn con_03_offline_catalog() {
    let fixture = Fixture::new();
    let args = ["schema", "containers"];
    let bytes = fixture.bytes(&args, 0);
    assert_eq!(bytes, fixture.bytes(&args, 0));
    let schema: Value = serde_json::from_slice(&bytes).unwrap();
    let catalog = &schema["data"];
    let published: Value = serde_json::from_str(include_str!(
        "../../../docs/public/schemas/container-v1.schema.json"
    ))
    .unwrap();
    assert_eq!(catalog["config"], published);
    let help = fixture.run(&["help"], 0);
    assert_eq!(help["data"]["defaults"], catalog["defaults"]);
    for op in [
        "up",
        "containers",
        "stop",
        "start",
        "rebuild",
        "destroy",
        "sync",
        "vm",
        "exec",
        "export",
        "dashboard",
    ] {
        let cmd = &catalog["commands"][op];
        assert_eq!(cmd["usage"], help["data"]["commands"][op]["usage"]);
        assert_eq!(cmd["request"]["properties"]["op"]["const"], op);
        assert_eq!(cmd["response"]["oneOf"].as_array().unwrap().len(), 2);
    }
    for op in ["start", "rebuild"] {
        let request = &catalog["commands"][op]["request"];
        assert_eq!(
            request["description"],
            help["data"]["commands"][op]["description"]
        );
        assert_eq!(
            request["properties"].get("image").is_some(),
            op == "rebuild"
        );
    }
    assert_eq!(
        fixture.run(&["schema"], 0)["data"]["commands"]
            .as_object()
            .unwrap()
            .len(),
        4
    );
    assert!(!fixture.home.exists());
}

#[test]
fn task_02_dashboard_contract() {
    let fixture = Fixture::new();
    let help = fixture.run(&["help"], 0);
    let command = &help["data"]["commands"]["dashboard"];
    assert_eq!(
        command,
        &json!({
            "usage":"yeti dashboard [--name NAME] WORKTREE [--port PORT]",
            "example":"yeti dashboard fix --port 8080",
            "description":"Serve a ready worktree's task dashboard on 127.0.0.1. Use port 0 to select a free port. Open the printed URL and keep the client running. Press Ctrl+C to stop.",
            "mutates":false
        })
    );
    let catalog = fixture.run(&["schema", "containers"], 0);
    let item = &catalog["data"]["commands"]["dashboard"];
    assert_eq!(
        item["request"]["required"],
        json!(["version", "op", "workspace"])
    );
    assert_eq!(item["request"]["additionalProperties"], false);
    assert_eq!(
        item["request"]["properties"]["port"],
        json!({
            "type":"integer","minimum":0,"maximum":65535,"default":0
        })
    );
    assert_eq!(item["request"]["properties"]["name"]["default"], "default");
    let response = &item["response"]["oneOf"][0]["properties"]["data"];
    assert_eq!(response["required"], json!(["url"]));
    assert_eq!(response["additionalProperties"], false);
    for args in [
        &["dashboard"][..],
        &["dashboard", "../fix"],
        &["dashboard", "--port", "8080", "fix"],
        &["dashboard", "fix", "--name", "review"],
        &["dashboard", "fix", "--port", "65536"],
        &["dashboard", "fix", "--port", "+1"],
        &["dashboard", "fix", "--port", "localhost:80"],
        &["dashboard", "fix", "--port", "0", "--port", "80"],
        &["dashboard", "fix", "--", "sh"],
    ] {
        assert_eq!(
            fixture.run(args, 2),
            json!({
                "version":1,"ok":false,"error":"invalid",
                "message":"Check command arguments with yeti help or yeti schema containers.",
                "action":"correct_input","retry":"never"
            })
        );
    }
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port().to_string();
    let conflict = fixture.run(&["dashboard", "fix", "--port", &port], 5);
    assert_eq!(conflict["error"], "conflict");
    assert!(!fixture.home.exists());
    for args in [
        &["dashboard", "fix"][..],
        &["dashboard", "--name", "review", "fix", "--port", "0"],
    ] {
        assert_eq!(fixture.run(args, 4)["error"], "not_found");
    }
}

#[test]
fn con_03_config_before_host_changes() {
    let fixture = Fixture::new();
    let dir = fixture.repo.join(".yeti");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("container.json");
    for invalid in [
        "{}",
        "version = 1",
        r#"[1,2,2048,8,[]]"#,
        r#"{"version":2}"#,
        r#"{"version":1,"cpus":1,"cpus":2}"#,
        r#"{"version":1,"cpus":null}"#,
        r#"{"version":1,"cpus":0}"#,
        r#"{"version":1,"cpus":17}"#,
        r#"{"version":1,"memoryMiB":511}"#,
        r#"{"version":1,"memoryMiB":32769}"#,
        r#"{"version":1,"diskGiB":1}"#,
        r#"{"version":1,"diskGiB":257}"#,
        r#"{"version":1,"image":"/opt/image"}"#,
        r#"{"version":1,"command":"echo no"}"#,
        r#"{"version":1,"packages":["git","git"]}"#,
        r#"{"version":1,"packages":["../path"]}"#,
        r#"{"version":1,"packages":["git;echo"]}"#,
    ] {
        fs::write(&path, invalid).unwrap();
        let failure = fixture.run(&["up"], 2);
        assert_eq!(failure["error"], "invalid");
        assert_eq!(failure["action"], "correct_input");
    }
    assert!(!fixture.home.exists());
    fs::write(
        &path,
        json!({
            "version":1, "cpus":16, "memoryMiB":512, "diskGiB":256, "packages":["g++","nodejs_22"]
        })
        .to_string(),
    )
    .unwrap();
    let failure = fixture.run(&["up", "--accel", "tcg"], 3);
    assert_eq!(failure["error"], "unavailable");
    assert_eq!(failure["retry"], "after_inspection");
    assert!(failure["message"].as_str().unwrap().contains("--image"));
}

#[test]
fn con_03_rebuild_validates_current_settings_but_start_uses_saved_settings() {
    let fixture = Fixture::new();
    let dir = fixture.repo.join(".yeti");
    fs::create_dir(&dir).unwrap();
    let config = dir.join("container.json");
    fs::write(&config, r#"{"version":1,"memoryMiB":128}"#).unwrap();
    let args = ["rebuild", "--name", "review", "--image", "replacement"];
    let failure = fixture.run(&args, 2);
    assert_eq!(failure["error"], "invalid");
    assert!(failure["message"].as_str().unwrap().contains("memoryMiB"));
    assert!(!fixture.home.exists());
    let start = fixture.run(&["start", "--name", "review"], 4);
    assert_eq!(start["error"], "not_found");
    fs::write(
        &config,
        r#"{"version":1,"cpus":4,"memoryMiB":4096,"packages":["jq"]}"#,
    )
    .unwrap();
    assert_eq!(fixture.run(&args, 4)["error"], "not_found");
}

#[test]
fn con_03_lifecycle_without_image() {
    let fixture = Fixture::new();
    for args in [
        &["containers", "--name", "other"][..],
        &["start", "--name", "../bad"],
        &["start", "--image", "other"],
        &["stop", "--name", "x", "--name", "x"],
        &["up", "--accel", "other"],
        &["up", "--image", "--include-dirty"],
        &["up", "--include-dirty", "--include-dirty"],
        &["destroy", "--force"],
    ] {
        assert_eq!(fixture.run(args, 2)["error"], "invalid");
    }
    assert!(!fixture.home.exists());
    assert_eq!(fixture.run(&["containers"], 0)["data"], json!([]));
    assert_eq!(fixture.run(&["up"], 3)["error"], "unavailable");
    for args in [
        &["start"][..],
        &["stop", "--name", "review"],
        &["rebuild", "--image", "missing"],
        &["destroy"],
    ] {
        let failure = fixture.run(args, 4);
        assert_eq!(failure["error"], "not_found");
        assert_eq!(failure["action"], "check_name");
    }
    assert_eq!(fixture.run(&["containers"], 0)["data"], json!([]));
}

#[cfg(not(unix))]
#[test]
fn con_03_non_unix_local_service() {
    let fixture = Fixture::new();
    assert_eq!(fixture.run(&["list"], 3)["error"], "unavailable");
    assert_eq!(fixture.run(&["inspect", "../bad"], 2)["error"], "invalid");
}
