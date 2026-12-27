use anyhow::{Context, Result, ensure};
use cache_01::{Inputs, Manifest, digest};
use serde_json::{Value, json};
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;
use std::time::Instant;
use yeti_bench::{Fixture, Method, Profile, Stage, output, verify_source};

const ROOT: &str = "/var/lib/yeti/cache-01";
const SET: &str = "layers/set";
const PROFILE: Profile = Profile::Smoke;

fn command(args: &[&str]) -> Result<String> {
    output(Command::new(args[0]).args(&args[1..]))
}

fn alice(args: &[&str]) -> Result<String> {
    output(
        Command::new("runuser")
            .args(["-u", "alice", "--"])
            .args(args)
            .current_dir("source"),
    )
}

fn timed<T>(operation: impl FnOnce() -> Result<T>) -> Result<(T, u64)> {
    let start = Instant::now();
    let result = operation()?;
    command(&["sync", "-f", "."])?;
    Ok((result, start.elapsed().as_nanos().try_into()?))
}

fn allocated(dir: &str) -> Result<u64> {
    Ok(command(&["du", "-s", "-B1", dir])?
        .split_whitespace()
        .next()
        .context("missing block count")?
        .parse()?)
}

fn inputs(linker: &str, opt_level: u8) -> Result<Inputs> {
    let commit = alice(&["git", "rev-parse", "HEAD"])?.trim().to_owned();
    ensure!(commit == PROFILE.commit());
    alice(&["git", "add", "-A"])?;
    let tree = alice(&["git", "write-tree"])?.trim().to_owned();
    let nixpkgs = fs::read_to_string("/etc/cache-01/nixpkgs")?
        .trim()
        .to_owned();
    let compiler = fs::canonicalize("/run/current-system/sw/bin/rustc")?;
    let compiler_version = alice(&[compiler.to_str().unwrap(), "-vV"])?;
    let target = "x86_64-unknown-linux-gnu";
    ensure!(compiler_version.contains(&format!("host: {target}")));
    ensure!(tree.len() == 40 && nixpkgs.len() == 40);
    Ok(Inputs {
        commit,
        tree,
        nixpkgs,
        compiler,
        compiler_version,
        linker: fs::canonicalize(format!("/etc/cache-01/{linker}"))?,
        target: target.into(),
        opt_level,
        dependencies: [],
        entry: "main.rs".into(),
    })
}

fn check(user: &str, dir: &str, approved: Option<&str>, expected: &str) -> Result<Value> {
    let path = format!("{ROOT}/{dir}/bench");
    let hash = digest(Path::new(&path))?;
    if let Some(approved) = approved {
        ensure!(hash == approved, "digest mismatch: {dir}");
    }
    let stdout = command(&["runuser", "-u", user, "--", &path])?;
    ensure!(stdout == expected, "{dir}: {stdout:?}");
    Ok(json!({"sha256":hash, "stdout":stdout, "logical_bytes":fs::metadata(path)?.len()}))
}

fn build(inputs: &Inputs, dir: &str, expected: &str) -> Result<Value> {
    ensure!(fs::read_dir(dir)?.next().is_none());
    let path = format!("{ROOT}/{dir}/bench");
    let (_, elapsed_ns) = timed(|| {
        alice(&[
            inputs.compiler.to_str().unwrap(),
            &inputs.entry,
            "--target",
            &inputs.target,
            &format!("-Clinker={}", inputs.linker.display()),
            &format!("-Copt-level={}", inputs.opt_level),
            "-o",
            &path,
        ])
    })?;
    let mut result = check("alice", dir, None, expected)?;
    result["ns"] = elapsed_ns.into();
    Ok(result)
}

fn cold(inputs: &Inputs, dir: &str, expected: &str) -> Result<Value> {
    ensure!(!Path::new(dir).try_exists()?);
    command(&["install", "-d", "-m700", "-o", "alice", dir])?;
    let mut result = build(inputs, dir, expected)?;
    result["allocated_bytes"] = allocated(dir)?.into();
    Ok(result)
}

fn prepare(trusted: &Manifest) -> Result<Value> {
    let (_, ns) = timed(|| {
        fs::create_dir_all("layers/set/files")?;
        command(&[
            "install",
            "-m775",
            "-g",
            "yeti",
            "cold/bench",
            "layers/set/files/bench",
        ])?;
        fs::write("layers/set/manifest.json", serde_json::to_vec(trusted)?)?;
        command(&["mount", "--bind", SET, SET])?;
        command(&["mount", "-o", "remount,bind,ro", SET])
    })?;
    command(&[
        "findmnt",
        "-n",
        "-O",
        "ro",
        "--mountpoint",
        &format!("{ROOT}/{SET}"),
    ])?;
    Ok(json!({"ns":ns, "allocated_bytes":allocated(SET)?}))
}

fn reuse(trusted: &Manifest, user: &str) -> Result<Value> {
    let backing = format!("layers/{user}");
    let upper = format!("{backing}/upper");
    let work = format!("{backing}/work");
    let (_, ns) = timed(|| {
        ensure!(trusted.accepts(&inputs("cc", 0)?, Path::new(SET))?);
        fs::create_dir(&backing)?;
        command(&["install", "-d", "-m700", "-o", user, &upper])?;
        command(&["install", "-d", "-m700", &work, user])?;
        let options = format!(
            "nodev,nosuid,lowerdir={ROOT}/{SET}/files,upperdir={ROOT}/{upper},workdir={ROOT}/{work}"
        );
        command(&["mount", "-t", "overlay", "overlay", "-o", &options, user])
    })?;
    let mut result = check(user, user, Some(&trusted.bench_sha256), "PERF-01:0\n")?;
    ensure!(!Path::new(&upper).join("bench").try_exists()?);
    result["ns"] = ns.into();
    result["allocated_bytes"] = allocated(&backing)?.into();
    Ok(result)
}

fn unchanged(trusted: &Manifest) -> Result<()> {
    ensure!(trusted.accepts(&trusted.inputs, Path::new(SET))?);
    ensure!(!Path::new("layers/bob/upper/bench").try_exists()?);
    check("bob", "bob", Some(&trusted.bench_sha256), "PERF-01:0\n")?;
    Ok(())
}

fn copy_up(trusted: &Manifest) -> Result<Value> {
    let (_, ns) = timed(|| {
        command(&[
            "runuser",
            "-u",
            "alice",
            "--",
            "dd",
            "if=/dev/zero",
            "of=alice/bench",
            "bs=1",
            "count=1",
            "conv=notrunc",
            "status=none",
        ])
    })?;
    let original = fs::read("layers/set/files/bench")?;
    let copied = fs::read("layers/alice/upper/bench")?;
    ensure!(copied[0] == 0 && original[0] != 0 && copied[1..] == original[1..]);
    ensure!(fs::read("alice/bench")? == copied);
    let bytes = allocated("layers/alice")?;
    unchanged(trusted)?;
    command(&["runuser", "-u", "alice", "--", "rm", "alice/bench"])?;
    let mut rebuilt = build(&trusted.inputs, "alice", "PERF-01:0\n")?;
    ensure!(rebuilt["sha256"] == trusted.bench_sha256);
    rebuilt["allocated_bytes"] = allocated("layers/alice")?.into();
    unchanged(trusted)?;
    Ok(json!({"ns":ns, "logical_bytes":copied.len(), "allocated_bytes":bytes, "rebuild":rebuilt}))
}

fn invalidate(trusted: &Manifest, case: &str) -> Result<Value> {
    let mut set = SET;
    let mut linker = "cc";
    let mut opt_level = 0;
    let mut expected = "PERF-01:0\n";
    match case {
        "source" => {
            alice(&["/bin/sh", "-c", "printf 1 > input"])?;
            expected = "PERF-01:1\n";
        }
        "flags" => opt_level = 2,
        "toolchain" => linker = "clang",
        "corrupt" | "incomplete" => {
            set = case;
            command(&["cp", "-r", SET, set])?;
            if case == "corrupt" {
                fs::write("corrupt/files/bench", b"damaged")?;
            } else {
                let mut manifest = serde_json::to_value(trusted)?;
                manifest["inputs"].as_object_mut().unwrap().remove("tree");
                fs::write("incomplete/manifest.json", serde_json::to_vec(&manifest)?)?;
            }
        }
        _ => unreachable!(),
    }
    let (requested, reject_ns) = timed(|| {
        let requested = inputs(linker, opt_level)?;
        ensure!(
            !trusted.accepts(&requested, Path::new(set))?,
            "reused {case}"
        );
        Ok(requested)
    })?;
    let fresh = cold(&requested, &format!("{case}-fresh"), expected)?;
    let control = cold(&requested, &format!("{case}-control"), expected)?;
    ensure!(fresh["sha256"] == control["sha256"]);
    if case == "source" {
        alice(&["/bin/sh", "-c", "printf 0 > input"])?;
        ensure!(inputs("cc", 0)? == trusted.inputs);
    }
    Ok(json!({
        "case":case, "reject_ns":reject_ns, "tree":requested.tree,
        "linker":requested.linker, "opt_level":opt_level, "candidate_bytes":allocated(set)?,
        "fresh":fresh, "control":control
    }))
}

fn trial() -> Result<()> {
    let (initial, identify_ns) = timed(|| inputs("cc", 0))?;
    ensure!(initial.tree == alice(&["git", "rev-parse", "HEAD^{tree}"])?.trim());
    let control = cold(&initial, "cold", "PERF-01:0\n")?;
    let trusted = Manifest {
        inputs: initial,
        bench_sha256: control["sha256"].as_str().unwrap().into(),
    };
    let preparation = prepare(&trusted)?;
    let alice_view = reuse(&trusted, "alice")?;
    let bob_view = reuse(&trusted, "bob")?;
    let edit = copy_up(&trusted)?;
    let mut rejected = Vec::new();
    for case in ["source", "flags", "toolchain", "corrupt", "incomplete"] {
        rejected.push(invalidate(&trusted, case).context(case)?);
    }
    unchanged(&trusted)?;
    verify_source(Path::new("repo"), PROFILE)?;
    verify_source(Path::new("source"), PROFILE)?;
    let record = json!({
        "boot_id":fs::read_to_string("/proc/sys/kernel/random/boot_id")?.trim(),
        "kernel":command(&["uname", "-rm"])?.trim(), "git":command(&["git", "--version"])?.trim(),
        "manifest":trusted, "identify_ns":identify_ns, "cold":control, "prepare":preparation,
        "reuse":{"alice":alice_view, "bob":bob_view}, "copy_up":edit, "rejected":rejected
    });
    println!("{record}");
    Ok(())
}

fn main() -> Result<()> {
    ensure!(cfg!(target_os = "linux") && env::current_dir()? == Path::new(ROOT));
    let marker = Path::new("/run/cache-01").symlink_metadata()?;
    ensure!(marker.is_file() && marker.uid() == 0 && marker.mode() & 0o022 == 0);
    ensure!(fs::read_to_string("/run/cache-01")? == "disposable CACHE-01\n");
    ensure!(fs::metadata(".")?.dev() == fs::metadata("/dev/disk/by-id/virtio-yeti-data")?.rdev());
    match env::args().nth(1).as_deref() {
        Some("seed") => {
            ensure!(command(&["id", "-un"])?.trim() == "alice");
            Fixture {
                root: ROOT.into(),
                profile: PROFILE,
                method: Method::Git,
                count: 2,
            }
            .run(Stage::Initial, &[], || Ok(()))?;
            Ok(())
        }
        Some("trial") => {
            ensure!(command(&["id", "-u"])?.trim() == "0");
            trial()
        }
        _ => anyhow::bail!("expected seed or trial"),
    }
}
