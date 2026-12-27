use serde_json::{Value, json};
use std::env::{self, consts};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use yeti_containers::{Action, Config, connect, error_code, list, manage};
use yeti_protocol::ErrorCode;

fn isolated(test: fn(&Path), simulate: bool) {
    let cwd = env::current_dir().unwrap().canonicalize().unwrap();
    if env::var_os("YETI_TEST_HOST").is_some_and(|root| Path::new(&root) == cwd) {
        test(&cwd);
        return;
    }
    let sandbox = tempfile::tempdir_in(".").unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    for child in ["repo", "second", "image", "bin"] {
        fs::create_dir(root.join(child)).unwrap();
    }
    if simulate {
        let program = root.join(format!("fixture{}", consts::EXE_SUFFIX));
        assert!(
            Command::new("rustc")
                .args(["--edition=2024", "tests/support/guest.rs", "-o"])
                .arg(&program)
                .status()
                .unwrap()
                .success()
        );
        for name in [
            "ssh",
            "ssh-keygen",
            "qemu-system-aarch64",
            "qemu-system-x86_64",
        ] {
            fs::hard_link(
                &program,
                root.join(format!("bin/{name}{}", consts::EXE_SUFFIX)),
            )
            .unwrap();
        }
    }
    let result = Command::new(env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .env("YETI_TEST_HOST", &root)
        .env("YETI_HOME", root.join("home"))
        .env("YETI_IMAGE_DIR", root.join("image"))
        .env("ProgramData", root.join("program data"))
        .env("PATH", root.join("bin"))
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

fn up(image: Option<PathBuf>) -> Action {
    Action::Up {
        image,
        accel: "tcg".into(),
        config: config(),
    }
}

fn config() -> Config {
    Config {
        cpus: 1,
        memory_mib: 1024,
        disk_gib: 2,
        packages: vec![],
    }
}

fn image(root: &Path) -> Value {
    let dir = root.join("image");
    let manifest = json!({
        "version": 1,
        "arch": consts::ARCH,
        "init": "/nix/store/system/init",
        "packages": []
    });
    fs::write(dir.join("image.json"), manifest.to_string()).unwrap();
    for name in ["kernel", "initrd", "store.img"] {
        fs::write(dir.join(name), name).unwrap();
    }
    manifest
}

#[test]
fn con_03_rejects_untrusted_images_and_invalid_resources() {
    isolated(
        |root| {
            let repo = root.join("repo");
            let run = |action| error_code(&manage(&repo, "default", action).unwrap_err());
            assert_eq!(run(up(Some(repo.clone()))), ErrorCode::Invalid);
            let manifest = image(root);
            for (key, invalid) in [
                ("init", json!("/nix/store/system/init yeti.initialize=1")),
                ("arch", json!("other")),
                ("packages", json!(["../host"])),
                ("packages", json!(["git", "git"])),
                ("script", json!("unexpected")),
            ] {
                let mut data = manifest.clone();
                data[key] = invalid;
                fs::write(root.join("image/image.json"), data.to_string()).unwrap();
                assert_eq!(run(up(None)), ErrorCode::Invalid);
            }
            image(root);
            let mut action = up(None);
            if let Action::Up { config, .. } = &mut action {
                config.disk_gib = 257;
            }
            assert_eq!(run(action), ErrorCode::Invalid);
            assert_eq!(run(up(None)), ErrorCode::Unavailable);
            assert_eq!(run(Action::Start), ErrorCode::NotFound);
            assert_eq!(list().unwrap(), json!([]));
        },
        false,
    );
}

#[test]
fn con_03_preserves_disks_and_refuses_uncertain_transitions() {
    isolated(
        |root| {
            image(root);
            let repo = root.join("repo");
            let run = |action| manage(&repo, "default", action);
            let first = std::thread::scope(|scope| {
                let second = scope.spawn(|| run(up(None)).unwrap());
                let first = run(up(None)).unwrap();
                assert_eq!(first, second.join().unwrap());
                first
            });
            let id = first["id"].as_str().unwrap();
            let dir = root.join("home/instances").join(id);
            assert_eq!(first["software"], true);
            assert_eq!(first["state"], "running");
            #[cfg(unix)]
            let launcher = root.join(format!("bin/qemu-system-{}", consts::ARCH));
            #[cfg(unix)]
            fs::rename(&launcher, root.join("offline")).unwrap();
            assert_eq!(run(up(None)).unwrap(), first);
            let mut changed = image(root);
            changed["packages"] = json!(["git"]);
            fs::write(root.join("image/image.json"), changed.to_string()).unwrap();
            assert_eq!(error_code(&run(up(None)).unwrap_err()), ErrorCode::Conflict);
            image(root);
            #[cfg(unix)]
            {
                assert!(
                    run(Action::Rebuild {
                        image: None,
                        config: config()
                    })
                    .is_err()
                );
                assert_eq!(list().unwrap()[0]["state"], "running");
                fs::rename(root.join("offline"), &launcher).unwrap();
            }
            assert_eq!(fs::read_to_string(dir.join("boots")).unwrap(), "new\n");
            assert_eq!(
                error_code(&run(Action::Destroy).unwrap_err()),
                ErrorCode::Conflict
            );
            assert!(connect(&repo, "default").is_ok());
            assert_eq!(run(Action::Stop).unwrap()["state"], "stopped");
            assert!(connect(&repo, "default").is_err());
            let disk = dir.join("data.img");
            let before = disk.metadata().unwrap().len();
            assert_eq!(before, 2 << 30);
            fs::File::options()
                .write(true)
                .open(&disk)
                .unwrap()
                .write_all(b"saved")
                .unwrap();
            assert_eq!(run(Action::Start).unwrap(), first);
            assert_eq!(
                run(Action::Rebuild {
                    image: None,
                    config: config()
                })
                .unwrap(),
                first
            );
            assert_eq!(
                fs::read_to_string(dir.join("boots")).unwrap(),
                "new\nreuse\nreuse\n"
            );
            assert_eq!(run(Action::Stop).unwrap()["state"], "stopped");
            let state = dir.join("state.json");
            let saved = fs::read(&state).unwrap();
            let mut interrupted: Value = serde_json::from_slice(&saved).unwrap();
            interrupted["run"] = json!({"port":22, "pid":0, "ready":false});
            fs::write(&state, interrupted.to_string()).unwrap();
            assert_eq!(list().unwrap()[0]["state"], "unknown");
            for action in [Action::Destroy, Action::Start] {
                assert_eq!(error_code(&run(action).unwrap_err()), ErrorCode::Busy);
            }

            fs::write(state, saved).unwrap();
            let archived = run(Action::Destroy).unwrap();
            assert_eq!(archived["state"], "archived");
            let kept = root
                .join("home/archive")
                .join(archived["archive"].as_str().unwrap())
                .join("instance/data.img");
            assert_eq!(kept.metadata().unwrap().len(), before);
            let mut marker = [0; 5];
            fs::File::open(&kept)
                .unwrap()
                .read_exact(&mut marker)
                .unwrap();
            assert_eq!(&marker, b"saved");
            assert_eq!(list().unwrap(), json!([]));
        },
        true,
    );
}

#[test]
fn con_03_reports_keygen_failure_without_disclosing_output() {
    isolated(
        |root| {
            image(root);
            fs::create_dir_all(root.join("home")).unwrap();
            fs::write(root.join("home/fail-keygen"), []).unwrap();
            let error = manage(&root.join("repo"), "default", up(None)).unwrap_err();
            let message = format!("{error:#}");
            assert!(message.contains("ProgramData"));
            assert!(!message.contains("private-diagnostic"));
            assert_eq!(list().unwrap(), json!([]));
        },
        true,
    );
}

#[test]
fn con_03_confirms_poweroff_after_ssh_disconnect() {
    isolated(
        |root| {
            image(root);
            let repo = root.join("repo");
            let vm = manage(&repo, "default", up(None)).unwrap();
            let dir = root.join("home/instances").join(vm["id"].as_str().unwrap());
            let deny = dir.join("deny");
            fs::write(&deny, []).unwrap();
            let error = manage(&repo, "default", Action::Stop).unwrap_err();
            assert_eq!(error_code(&error), ErrorCode::Denied);
            assert!(!format!("{error:#}").contains("private-diagnostic"));
            assert_eq!(list().unwrap()[0], vm);
            fs::remove_file(deny).unwrap();
            fs::write(dir.join("disconnect"), []).unwrap();
            let result = manage(&repo, "default", Action::Stop).unwrap();
            assert_eq!(result["state"], "stopped");
            assert!(!dir.join("stop").exists());
        },
        true,
    );
}

#[test]
fn con_03_detached_guest_releases_launcher_output() {
    isolated(
        |root| {
            let repo = root.join("repo");
            if env::var_os("YETI_TEST_LAUNCH_ONLY").is_some() {
                image(root);
                manage(&repo, "default", up(None)).unwrap();
                return;
            }
            let started = Instant::now();
            let result = Command::new(env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env("YETI_TEST_LAUNCH_ONLY", "1")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            assert!(started.elapsed() < Duration::from_secs(10));
            assert_eq!(list().unwrap()[0]["state"], "running");
            manage(&repo, "default", Action::Stop).unwrap();
        },
        true,
    );
}

#[test]
fn con_03_retries_unverified_boot_and_ignores_reused_pids() {
    isolated(
        |root| {
            image(root);
            let repo = root.join("repo");
            let run = |action| manage(&repo, "default", action);
            fs::create_dir_all(root.join("home")).unwrap();
            let fail = root.join("home/fail-boot");
            fs::write(&fail, []).unwrap();
            assert!(run(up(None)).is_err());
            let first = list().unwrap()[0].clone();
            assert_eq!(first["state"], "stopped");
            let dir = root
                .join("home/instances")
                .join(first["id"].as_str().unwrap());
            let socket = fs::read_to_string(dir.join("child-address")).unwrap();
            std::net::TcpListener::bind(socket).expect("unverified child still running");
            let state = dir.join("state.json");
            let mut previous: Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
            assert_eq!(previous["initialized"], false);
            previous["accel"] = json!("kvm");
            fs::write(&state, previous.to_string()).unwrap();
            fs::remove_file(fail).unwrap();
            let retry = run(up(None)).unwrap();
            assert_eq!(retry["id"], first["id"]);
            assert_eq!(retry["accel"], "tcg");
            assert_eq!(fs::read_to_string(dir.join("boots")).unwrap(), "new\nnew\n");
            run(Action::Stop).unwrap();
            let mut stale: Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
            assert_eq!(stale["initialized"], true);
            stale["run"] = json!({
                "pid":std::process::id(), "port":22, "identity":"another-start", "ready":true
            });
            fs::write(&state, stale.to_string()).unwrap();
            assert_eq!(list().unwrap()[0]["state"], "stopped");
            assert!(connect(&repo, "default").is_err());
            stale["run"]["identity"] = Value::Null;
            fs::write(&state, stale.to_string()).unwrap();
            assert_eq!(list().unwrap()[0]["state"], "unknown");
            assert_eq!(
                error_code(&run(Action::Destroy).unwrap_err()),
                ErrorCode::Busy
            );
        },
        true,
    );
}

#[test]
fn con_03_rebuilds_explicit_settings_and_pins_start_image() {
    isolated(
        |root| {
            let mut manifest = image(root);
            let repo = root.join("repo");
            let run = |action| manage(&repo, "default", action);
            let first = run(up(None)).unwrap();
            let dir = root
                .join("home/instances")
                .join(first["id"].as_str().unwrap());
            let alt = root.join("alternate");
            fs::create_dir(&alt).unwrap();
            for name in ["kernel", "initrd", "store.img"] {
                fs::write(alt.join(name), name).unwrap();
            }
            manifest["packages"] = json!(["git"]);
            fs::write(alt.join("image.json"), manifest.to_string()).unwrap();
            let rebuild = |config| {
                run(Action::Rebuild {
                    image: Some(alt.clone()),
                    config,
                })
            };
            let changed = Config {
                cpus: 2,
                memory_mib: 2048,
                packages: vec!["git".into()],
                ..config()
            };
            assert_eq!(
                error_code(&rebuild(config()).unwrap_err()),
                ErrorCode::Conflict
            );
            assert_eq!(
                error_code(
                    &rebuild(Config {
                        disk_gib: 3,
                        ..changed.clone()
                    })
                    .unwrap_err()
                ),
                ErrorCode::Conflict
            );
            assert_eq!(list().unwrap()[0], first);
            fs::write(dir.join("change-key"), []).unwrap();
            assert_eq!(
                error_code(&rebuild(changed.clone()).unwrap_err()),
                ErrorCode::Conflict
            );
            fs::remove_file(dir.join("change-key")).unwrap();
            assert_eq!(run(Action::Start).unwrap(), first);
            assert_eq!(rebuild(changed).unwrap(), first);
            run(Action::Stop).unwrap();
            assert_eq!(run(Action::Start).unwrap(), first);
            assert_eq!(fs::read_to_string(dir.join("resources")).unwrap(), "2 2048");
            assert_eq!(error_code(&run(up(None)).unwrap_err()), ErrorCode::Conflict);
            run(Action::Stop).unwrap();
        },
        true,
    );
}

#[test]
fn con_03_isolates_names_and_rejects_changed_keys() {
    isolated(
        |root| {
            image(root);
            let repo = root.join("repo");
            let second = root.join("second");
            let guests = [(&repo, "default"), (&repo, "topic"), (&second, "default")];
            let mut results: Vec<_> = std::thread::scope(|scope| {
                let workers = guests
                    .map(|(repo, name)| scope.spawn(move || manage(repo, name, up(None)).unwrap()));
                workers
                    .into_iter()
                    .map(|worker| worker.join().unwrap())
                    .collect()
            });
            results.sort_by_key(|v| v["id"].as_str().unwrap().to_owned());
            assert_ne!(results[0]["id"], results[1]["id"]);
            assert_ne!(results[1]["id"], results[2]["id"]);
            let all = list().unwrap();
            assert_eq!(all, json!(results));
            assert!(!all.to_string().contains("ssh-ed25519"));
            assert!(!all.to_string().contains("image"));
            for (repo, name) in guests {
                manage(repo, name, Action::Stop).unwrap();
            }
            let vm = manage(&repo, "default", Action::Stop).unwrap();
            let dir = root.join("home/instances").join(vm["id"].as_str().unwrap());
            fs::write(dir.join("change-key"), []).unwrap();
            let error = manage(&repo, "default", Action::Start).unwrap_err();
            assert_eq!(error_code(&error), ErrorCode::Conflict);
            assert!(connect(&repo, "default").is_err());
            assert!(
                list()
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|vm| vm["state"] == "stopped")
            );
        },
        true,
    );
}
