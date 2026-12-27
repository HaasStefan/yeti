use yeti_protocol::{
    Data, ErrorCode, MAX_FRAME_BYTES, Removal, Reply, Request, State, Workspace, read_reply,
    read_request, write_reply, write_request,
};

fn request(line: &str) -> std::io::Result<Request> {
    read_request(format!("{line}\n").as_bytes())
}

#[test]
fn d_01_requests_reject_extra_fields_and_bad_types() {
    for line in [
        r#"{"version":2,"op":"list"}"#,
        r#"{"version":"1","op":"list"}"#,
        r#"{"op":"list"}"#,
        r#"{"version":1,"op":"list","owner":0}"#,
        r#"{"version":1,"op":"list","path":null}"#,
        r#"{"version":1,"op":1}"#,
        r#"{"version":1,"op":{"list":null}}"#,
        r#"{"version":1,"op":"list","op":"remove","name":"x","retain":false}"#,
        r#"{"version":1,"version":1,"op":"list"}"#,
        r#"{"version":1,"op":"inspect","name":"a","name":"b"}"#,
        r#"{"version":1,"op":"remove","name":"a","retain":"true"}"#,
        r#"{"version":1,"op":"remove","name":"a"}"#,
        r#"{"version":1,"op":"create","repo":"a","revision":"main","name":"b","uid":1}"#,
        r#"{"version":1,"op":"destroy"}"#,
        r#"{"version":1,"op":"list"} {}"#,
        r#"[1,"list"]"#,
    ] {
        assert!(request(line).is_err(), "{line}");
    }
}

#[test]
fn d_01_checks_peer_names_and_revisions() {
    for name in ["", "-fix", "_x", "a/b", "..", "x.y", "á", &"x".repeat(65)] {
        for (repo, workspace) in [(name, "x"), ("x", name)] {
            let line = format!(
                r#"{{"op":"create","repo":"{repo}","revision":"v1","name":"{workspace}","version":1}}"#
            );
            assert!(request(&line).is_err(), "{line}");
        }
    }
    for revision in [
        "",
        "--help",
        "../main",
        "refs/remotes/origin/main",
        "/main",
        "topic//a",
        "a/",
        "a.lock/b",
        "a/.b",
        "a..b",
        "main~1",
        "topic@{1}",
        "main:path",
        "a^",
        "a?",
        "x*",
        "x[",
        "x\\y",
        "x y",
        "x\n",
        "x\0",
        "main.",
        "@",
    ] {
        let line = serde_json::json!({"version":1,"op":"create","repo":"a","name":"x","revision":revision});
        assert!(request(&line.to_string()).is_err(), "{line}");
    }
    for revision in [
        "topic/fix",
        "v1.0.0",
        "refs/heads/main",
        "refs/tags/v1",
        &"a".repeat(40),
        &"f".repeat(64),
    ] {
        let create = Request::Create {
            repo: "A-0_".repeat(16),
            revision: revision.into(),
            name: "0".into(),
        };
        let mut output = Vec::new();
        write_request(&mut output, &create).unwrap();
        assert_eq!(read_request(output.as_slice()).unwrap(), create);
    }
}

#[test]
fn d_01_limits_frames_and_requires_a_line_feed() {
    let mut input = br#"{"version":1,"op":"list"}"#.to_vec();
    assert!(read_request(input.as_slice()).is_err());
    input.resize(MAX_FRAME_BYTES - 1, b' ');
    input.push(b'\n');
    assert_eq!(read_request(input.as_slice()).unwrap(), Request::List {});
    input.insert(0, b' ');
    assert!(read_request(input.as_slice()).is_err());
    assert!(read_request(&b"{\"version\":1,\"op\":\"list\xff\"}\n"[..]).is_err());
    let error = Reply::error(ErrorCode::Failed, "x".repeat(MAX_FRAME_BYTES));
    let mut output = Vec::new();
    assert!(write_reply(&mut output, &error).is_err());
    assert!(output.is_empty());
}

fn workspace() -> Workspace {
    Workspace {
        name: "fix".into(),
        repo: "demo".into(),
        commit: "a".repeat(40),
        state: State::Ready,
        path: Some("/work/fix".into()),
        failed_step: None,
    }
}

#[test]
fn d_01_replies_match_the_operation_and_recovery_state() {
    let recovery = Workspace {
        name: "next".into(),
        state: State::Recovery,
        path: None,
        failed_step: Some("mount".into()),
        ..workspace()
    };
    let inspect = Request::Inspect {
        name: "next".into(),
    };
    let list = Request::List {};
    let remove = Request::Remove {
        name: "next".into(),
        retain: true,
    };
    for (request, data, other) in [
        (&inspect, Data::Workspace(recovery.clone()), &list),
        (&list, Data::List(vec![workspace(), recovery]), &remove),
        (
            &remove,
            Data::Removed(Removal {
                name: "next".into(),
                retained_path: Some("/var/lib/yeti/saved/1000/next-1".into()),
            }),
            &inspect,
        ),
    ] {
        let reply = Reply::Success { data };
        let mut output = Vec::new();
        write_reply(&mut output, &reply).unwrap();
        assert_eq!(read_reply(output.as_slice(), request).unwrap(), reply);
        assert!(read_reply(output.as_slice(), other).is_err());
    }
}

#[test]
fn d_01_replies_reject_inconsistent_records_and_unknown_fields() {
    let record = serde_json::to_string(&workspace()).unwrap();
    let list = Request::List {};
    let remove = Request::Remove {
        name: "fix".into(),
        retain: false,
    };
    for line in [
        r#"{"ok":false,"data":[]}"#,
        r#"{"ok":true,"error":"busy","message":"Wait."}"#,
        r#"{"ok":false,"error":"unknown","message":"Wait."}"#,
        r#"{"ok":false,"error":{"busy":null},"message":"Wait."}"#,
        r#"{"ok":false,"error":"failed","message":""}"#,
        r#"{"ok":true,"data":[],"uid":0}"#,
        r#"{"ok":true,"data":[],"data":[]}"#,
        r#"{"ok":true,"data":{"name":"fix"}}"#,
        r#"{"ok":true,"data":{"name":"other","retained_path":null}}"#,
        r#"{"ok":true,"data":{"name":"fix","retained_path":"/saved"}}"#,
        r#"{"ok":true,"data":["fix",null]}"#,
        &format!(r#"{{"ok":true,"data":[{record},{record}]}}"#),
        &format!(
            r#"{{"ok":true,"data":[{}]}}"#,
            record.replace("\"ready\"", r#"{"ready":null}"#)
        ),
        &format!(
            r#"{{"ok":true,"data":[{},{}]}}"#,
            record.replace("fix", "z"),
            record
        ),
        &format!(
            r#"{{"ok":true,"data":[{}]}}"#,
            record.replace("ready", "recovery")
        ),
        &format!(
            r#"{{"ok":true,"data":[{}]}}"#,
            record.replace("/work/fix", "fix")
        ),
        &format!(
            r#"{{"ok":true,"data":[{}]}}"#,
            record.replace(&"a".repeat(40), "abcdef")
        ),
        &format!(
            r#"{{"ok":true,"data":[["fix","demo","{}","ready","/work/fix"]]}}"#,
            "a".repeat(40)
        ),
    ] {
        let input = format!("{line}\n");
        for request in [&list, &remove] {
            assert!(read_reply(input.as_bytes(), request).is_err(), "{line}");
        }
    }
}
