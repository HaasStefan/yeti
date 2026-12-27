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
