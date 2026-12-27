use serde_json::json;
use yeti_protocol::{Data, Reply, Request, read_reply, read_request, write_reply, write_request};

#[test]
fn wt_03_requests_use_ids_not_paths_or_owner_overrides() {
    let list = json!({"version":1,"op":"worktrees","active":"id-a"});
    let create =
        json!({"version":1,"op":"create_worktree","active":"id-a","name":"fix","revision":"main"});
    let remove = json!({"version":1,"op":"remove_worktree","active":"id-a","name":"fix","identity":"id-b","retain":true});
    for frame in [&list, &create, &remove] {
        let request = read_request(format!("{frame}\n").as_bytes()).unwrap();
        let mut bytes = Vec::new();
        write_request(&mut bytes, &request).unwrap();
        assert_eq!(
            &serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            frame
        );
        for (field, value) in [
            ("active", json!("../view")),
            ("uid", json!(1001)),
            ("repo", json!("demo")),
            ("path", json!("/view")),
        ] {
            let mut invalid = frame.clone();
            invalid[field] = value;
            assert!(read_request(format!("{invalid}\n").as_bytes()).is_err());
        }
    }
    for (mut frame, field, value) in [
        (create.clone(), "revision", json!("-option")),
        (create, "name", json!("bad/name")),
        (remove.clone(), "identity", json!("view/id")),
        (remove.clone(), "force", json!(true)),
        (remove.clone(), "retain", json!(1)),
    ] {
        frame[field] = value;
        assert!(read_request(format!("{frame}\n").as_bytes()).is_err());
    }
    let mut missing = remove;
    missing.as_object_mut().unwrap().remove("identity");
    assert!(read_request(format!("{missing}\n").as_bytes()).is_err());
}

#[test]
fn wt_03_inventory_validates_scope_state_order_and_unknown_values() {
    let request = Request::Worktrees {
        active: "id-a".into(),
    };
    let row = json!({
        "identity":"id-a", "name":"active", "repo":"demo", "commit":"a".repeat(40),
        "state":"ready", "created_ms":null, "private_bytes":null
    });
    let mut second = row.clone();
    second["identity"] = json!("id-b");
    second["name"] = json!("edit");
    second["private_bytes"] = json!(4096);
    let frame = json!({"ok":true,"data":{
        "active":"id-a","repo":"demo","shared_bytes":null,"worktrees":[row, second]
    }});
    let input = format!("{frame}\n");
    let reply = read_reply(input.as_bytes(), &request).unwrap();
    let Reply::Success {
        data: Data::Worktrees(inventory),
    } = &reply
    else {
        panic!()
    };
    assert_eq!(inventory.worktrees[0].private_bytes, None);
    assert_eq!(inventory.worktrees[1].private_bytes, Some(4096));
    assert_eq!(
        (inventory.total_bytes, inventory.available_bytes),
        (None, None)
    );
    let mut disk = frame.clone();
    disk["data"]["total_bytes"] = json!(8192);
    assert!(read_reply(format!("{disk}\n").as_bytes(), &request).is_err());
    disk["data"]["available_bytes"] = json!(0);
    assert!(read_reply(format!("{disk}\n").as_bytes(), &request).is_ok());
    disk["data"]["available_bytes"] = json!(8193);
    assert!(read_reply(format!("{disk}\n").as_bytes(), &request).is_err());
    let mut bytes = Vec::new();
    write_reply(&mut bytes, &reply).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        frame
    );
    assert!(read_reply(&bytes[..], &Request::List {}).is_err());
    assert!(
        read_reply(
            &bytes[..],
            &Request::Worktrees {
                active: "id-b".into()
            }
        )
        .is_err()
    );
    for (field, value) in [
        ("state", json!("recovery")),
        ("identity", json!("id-b")),
        ("identity", json!("missing")),
        ("name", json!("edit")),
        ("name", json!("z")),
        ("repo", json!("other")),
        ("commit", json!("main")),
        ("private_bytes", json!(-1)),
        ("path", json!("/private")),
    ] {
        let mut invalid = frame.clone();
        invalid["data"]["worktrees"][0][field] = value;
        assert!(read_reply(format!("{invalid}\n").as_bytes(), &request).is_err());
    }
}

#[test]
fn wt_03_changes_match_name_and_retention() {
    let create = Request::CreateWorktree {
        active: "id-a".into(),
        name: "fix".into(),
        revision: "main".into(),
    };
    let remove = |retain| Request::RemoveWorktree {
        active: "id-a".into(),
        name: "fix".into(),
        identity: "id-b".into(),
        retain,
    };
    let created = json!({"ok":true,"data":{
        "name":"fix","repo":"demo","commit":"a".repeat(40),"state":"ready","path":"/view"
    }});
    let removed = json!({"ok":true,"data":{"name":"fix","retained_path":"/saved/copy"}});
    for (request, mut reply) in [(create, created), (remove(true), removed)] {
        assert!(read_reply(format!("{reply}\n").as_bytes(), &request).is_ok());
        assert!(read_reply(format!("{reply}\n").as_bytes(), &remove(false)).is_err());
        reply["data"]["name"] = json!("other");
        assert!(read_reply(format!("{reply}\n").as_bytes(), &request).is_err());
    }
}
