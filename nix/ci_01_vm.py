import datetime
import hashlib
import json
import re
import shlex
import time

cluster = (coordinator, alpha, beta)
peers = (alpha, beta)
items = {f"item-{letter}" for letter in "abcde"}
tasks = items | {"receipt", "verify"}
state = "/var/lib/yeti/ci-check"
runtime = "/run/ci-check"
cache_dir = f"{state}/remote"
timeout = datetime.timedelta(seconds=60)


def agent(command: str) -> str:
    script = "export PATH=/run/current-system/sw/bin; " + command
    return f"cd / && runuser -u alice -- /bin/sh -eu -c {shlex.quote(script)}"


def user(vm, command: str) -> str:
    return vm.succeed(agent(command), timeout=timeout).strip()


def boot(nodes: tuple) -> dict[str, float]:
    started = {}
    identities = set()
    for vm in nodes:
        started[vm.name] = time.monotonic()
        vm.start()
    for vm in nodes:
        vm.wait_for_unit("multi-user.target")
        vm.wait_for_unit("yeti-fspyd.service", timeout=timeout)
        vm.wait_until_succeeds(agent("yeti list"), timeout=timeout)
        vm.succeed(
            'test -z "$(ip -4 route show default)"',
            "findmnt -n -t ext4 -O nodev,nosuid --mountpoint /var/lib/yeti",
            "for f in /etc/yeti/{task-guest-v1,task_04_probe.o,ci-guest-v1}; do "
            'test -s "$f" && test "$(stat -Lc %u:%a "$f")" = 0:444 || exit 1; done',
            "grep -Ex '[0-9a-f]{64}' /etc/yeti/ci-guest-v1",
            "test $(wc -c < /etc/yeti/ci-guest-v1) = 65",
        )
        identity = user(
            vm,
            "test $(id -u) = 1001; test $(id -g) = 1001; "
            "cat /etc/yeti/ci-guest-v1; uname -rm; "
            "readlink -f /run/current-system/sw /run/current-system/kernel /bin/sh; "
            "sha256sum /etc/yeti/task_04_probe.o",
        )
        identities.add(identity)
    assert len(identities) == 1, identities
    print("CI-01 guest identity", identities.pop())
    return started


def measure(nodes: tuple, started: dict[str, float], summary: dict) -> None:
    lifetimes = {}
    for vm in nodes:
        vm.shutdown()
        lifetimes[vm.name] = round(1000 * (time.monotonic() - started[vm.name]))
    assert lifetimes.keys() == started.keys()
    print(
        "CI-01 cold comparison",
        json.dumps(
            {
                "mode": "local" if len(nodes) == 1 else "distributed",
                "runId": summary["runId"],
                "elapsedMs": summary["elapsedMs"],
                "criticalChainMs": summary["criticalChainMs"],
                "workers": summary["workers"],
                "bootThroughShutdownMs": lifetimes,
                "vmMinutes": sum(lifetimes.values()) / 60000,
            },
            sort_keys=True,
        ),
    )


def credentials() -> None:
    issuer = "/run/ci-issuer"
    key = "-newkey ec -pkeyopt ec_paramgen_curve:P-256 -noenc"
    coordinator.succeed(
        f"install -d -m 0700 {issuer}; cd {issuer}; umask 077; "
        f"openssl req -x509 {key} -days 1 -subj /CN=ci-test-ca "
        "-addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign "
        "-keyout ca.key -out ca.pem"
    )
    ca = coordinator.succeed(f"base64 -w0 {issuer}/ca.pem").strip()
    grants = []
    for serial, vm in enumerate(cluster, 1):
        user(
            vm,
            f"cd {runtime}; umask 077; echo {shlex.quote(ca)} | base64 -d > ca.pem; "
            f"openssl req -new {key} -subj /CN={vm.name} -addext subjectAltName=DNS:{vm.name} "
            "-addext extendedKeyUsage=serverAuth,clientAuth -keyout leaf.key -out leaf.csr",
        )
        csr = user(vm, f"base64 -w0 {runtime}/leaf.csr")
        cert = coordinator.succeed(
            f"cd {issuer}; echo {shlex.quote(csr)} | base64 -d | "
            "openssl x509 -req -CA ca.pem -CAkey ca.key -copy_extensions copy "
            f"-set_serial {serial} -days 1 -out leaf.pem 2>/dev/null; base64 -w0 leaf.pem"
        ).strip()
        digest = user(
            vm,
            f"cd {runtime}; echo {shlex.quote(cert)} | base64 -d > leaf.pem; "
            "openssl x509 -in leaf.pem -outform DER | sha256sum | cut -d' ' -f1",
        )
        assert re.fullmatch("[a-f0-9]{64}", digest), digest
        grant = {"repo": "demo", "project": "receipt", "role": "orchestrator", "sha256": digest}
        if vm is not coordinator:
            grant.update(role="worker", workerId=vm.name)
        grants.append(grant)
    coordinator.succeed(f"rm {issuer}/ca.key")
    for vm, name, entries in (
        (coordinator, "peers", grants[1:]),
        (coordinator, "beta-only", grants[2:]),
        (beta, "cache", grants[:1]),
    ):
        user(vm, f"echo {shlex.quote(json.dumps(entries))} > {runtime}/{name}.json")
    for vm in cluster:
        vm.wait_until_succeeds(
            agent(f"cd {runtime}; openssl verify -CAfile ca.pem leaf.pem"), timeout=timeout
        )


tls = {"CA": f"{runtime}/ca.pem", "CERT": f"{runtime}/leaf.pem", "KEY": f"{runtime}/leaf.key"}


def launch(vm, case: str, root: str, role: str, settings: dict) -> None:
    limit = 900 if role == "cache" else 180
    command = f"exec yeti ci {role} > {runtime}/{case}.reply"
    if role == "worker":
        command = "until nc -4 -z -w 1 coordinator 9443; do sleep 0.1; done; " + command
    vm.succeed(
        shlex.join(
            [
                "systemd-run",
                "--quiet",
                f"--unit=runner-{case}",
                "--uid=alice",
                "--gid=alice",
                f"--working-directory={root}",
                "--property=RemainAfterExit=yes",
                f"--property=RuntimeMaxSec={limit}",
                "--setenv=PATH=/run/current-system/sw/bin",
                *[f"--setenv=YETI_CI_{name}={value}" for name, value in settings.items()],
                "/bin/sh",
                "-ec",
                command,
            ]
        ),
        timeout=timeout,
    )


def diagnose(vm, case: str, reply: dict) -> None:
    summary = reply.get("data", {})
    phases = [(e["elapsedMs"], e["kind"], e["taskId"]) for e in summary.get("events", [])]
    print("CI-01 failure", vm.name, case, summary.get("error", reply.get("error")), phases[-8:])
    _, units = vm.execute(
        "systemctl show -p Id,ActiveState,SubState,Result,ExecMainStatus "
        f"runner-{case}.service yetid.service yeti-fspyd.service",
        timeout=timeout,
    )
    print(units)
    status, listing = vm.execute(agent("yeti list"), timeout=timeout)
    if status != 0:
        return
    for view in json.loads(listing)["data"]:
        path = view.get("path") or ""
        if view["repo"] != "demo" or not re.fullmatch(r"ci-[0-9a-f]{32}", view["name"]):
            continue
        if not re.fullmatch(r"/var/lib/yeti/views/[a-f0-9-]+/view", path):
            continue
        _, files = vm.execute(
            agent(
                f"cd {path}; for f in payload carried line-a line-b line-c line-d line-e "
                "expected receipt verdict; do "
                'if test -f "$f" && ! test -L "$f"; then '
                """stat -c '%n bytes=%s mode=%a links=%h' "$f"; sha256sum "$f"; fi; done"""
            ),
            timeout=timeout,
        )
        print("CI-01 fixture", view["name"], files)


def result(vm, case: str, success: bool | None = True) -> dict:
    unit = f"runner-{case}.service"
    vm.wait_until_succeeds(
        f"systemctl show {unit} -P SubState | grep -Ex 'exited|failed'",
        timeout=datetime.timedelta(seconds=185),
    )
    status = int(vm.succeed(f"systemctl show {unit} -P ExecMainStatus"))
    text = user(vm, f"cat {runtime}/{case}.reply")
    assert text, (vm.name, case, status)
    reply = json.loads(text)
    assert reply["version"] == 1 and reply["ok"] == (status == 0), reply
    if success is not None and reply["ok"] != success:
        diagnose(vm, case, reply)
        raise AssertionError((vm.name, case, "unexpected runner status", status))
    if status != 0:
        assert reply["error"] and reply["message"] and reply["action"], reply
    vm.succeed(f"systemctl stop {unit}")
    return reply


def view(vm, case: str, branch: str) -> tuple[str, dict]:
    reply = json.loads(user(vm, f"yeti create demo {branch} seed-{case}"))
    assert reply["ok"] and reply["data"]["state"] == "ready", reply
    path = reply["data"]["path"]
    assert re.fullmatch(r"/var/lib/yeti/views/[a-f0-9-]+/view", path), path
    commit, tree = user(vm, f"git -C {path} rev-parse HEAD HEAD^{{tree}}").split()
    assert commit == reply["data"]["commit"]
    return path, {"commit": commit, "tree": tree}


def begin(
    case: str,
    branch: str = "main",
    workers: tuple = (),
    cache: bool = False,
    reject: bool = False,
) -> dict:
    print("CI-01 starting", case, branch, [vm.name for vm in workers])
    user(coordinator, f"test ! -e {state}/{case}")
    root, snapshot = view(coordinator, case, branch)
    settings = {"REPO": "demo", "HOME": f"{state}/{case}"}
    if cache:
        settings.update(tls, CACHE="https://beta:9444")
    if workers:
        grants = "beta-only" if reject else "peers"
        settings.update(tls, LISTEN="0.0.0.0:9443", ALLOWLIST=f"{runtime}/{grants}.json")
    for vm in workers:
        mismatch = reject and vm is beta
        path, remote = view(vm, case, "sync" if mismatch else branch)
        assert (remote != snapshot) == mismatch, remote
        worker = dict(tls, REPO="demo", WORKER_ID=vm.name, ORCHESTRATOR="https://coordinator:9443")
        launch(vm, case, path, "worker", worker)
    launch(coordinator, case, root, "orchestrate", settings)
    return snapshot


def events(summary: dict, kind: str) -> list[dict]:
    return [event for event in summary["events"] if event["kind"] == kind]


def finish(case: str, snapshot: dict, success: bool = True, project: str = "receipt") -> dict:
    reply = result(coordinator, case, success)
    assert "data" in reply, reply
    summary = reply["data"]
    assert summary["version"] == 1 and summary["snapshot"] == snapshot, summary
    run_id = summary["runId"]
    assert re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}", run_id)
    timeline = summary["events"]
    for sequence, event in enumerate(timeline, 1):
        assert event["sequence"] == sequence and event["runId"] == run_id, event
    (resolved,) = events(summary, "resolved")
    assert resolved["data"]["graphDigest"] == summary["graphDigest"]
    assert set(resolved["data"]["selected"]) == tasks
    assert timeline[-1]["kind"] == "finished" and timeline[-1]["data"]["state"] == summary["state"]
    directory = f"{state}/{case}/demo/{project}/results"
    published = user(coordinator, f"ls -A {directory}").splitlines()
    if success:
        assert summary["state"] == "succeeded" and summary["error"] is None, summary
        assert published == [run_id] and summary["output"] == f"{directory}/{run_id}", summary
    else:
        assert reply["error"] == "failed" and summary["state"] == "failed", summary
        assert summary["output"] is None and not events(summary, "upload"), summary
        assert all(summary["error"][key] for key in ("code", "message", "action")), summary
        assert not published, published
    print(
        "CI-01",
        case,
        run_id,
        summary["state"],
        "elapsedMs",
        summary["elapsedMs"],
        "criticalChainMs",
        summary["criticalChainMs"],
        summary["error"],
    )
    return summary


def receipt(summary: dict) -> str:
    output = summary["output"]
    return user(
        coordinator,
        f"cd {output}; cmp expected receipt; cmp payload carried; grep -x verified verdict; "
        "sha256sum line-a line-b line-c line-d line-e carried receipt verdict; "
        "stat -c '%a %n' line-a line-b line-c line-d line-e carried receipt verdict",
    )


def verify_order(summary: dict, workers: set[str]) -> None:
    winning = {}
    durations = {name: 0 for name in tasks}
    active = {}
    leases = set()
    capacities = {
        e["data"]["workerId"]: e["data"]["capacity"] for e in events(summary, "registered")
    }
    assert capacities.keys() == workers, capacities
    for event in summary["events"]:
        name = event["taskId"]
        data = event["data"]
        if event["kind"] == "assigned":
            if name == "receipt":
                assert items <= winning.keys(), event
            elif name == "verify":
                assert "receipt" in winning, event
            worker, lease = data["workerId"], data["leaseId"]
            assert worker in workers and lease and lease not in leases, event
            leases.add(lease)
            assert data["cpu"] == 1 and data["memoryMiB"] == 128, event
            active[lease] = (worker, name, event["attempt"])
            capacity = capacities[worker]
            count = sum(owner == worker for owner, _, _ in active.values())
            reserve = worker == "local"
            assert len(active) <= 5
            assert count <= capacity["slots"] and count + int(reserve) <= capacity["cpu"], event
            assert count * 128 + 256 * int(reserve) <= capacity["memoryMiB"], event
        elif event["kind"] == "cache" and data["decision"] == "miss":
            assert data["lookupMs"] >= 0, event
            durations[name] += data["lookupMs"]
        elif event["kind"] == "completed":
            assert active.pop(data["leaseId"]) == (data["workerId"], name, event["attempt"]), event
            if data["state"] == "succeeded":
                assert name not in winning and data["exitCode"] == 0, event
                winning[name] = data["workerId"]
    assert not active and winning.keys() == tasks, summary
    assert set(winning.values()) == workers, winning
    assert {e["data"]["leaseId"] for e in events(summary, "started")} == leases
    assert len(summary["attempts"]) == len(leases) == len(tasks)
    for attempt in summary["attempts"]:
        assert attempt["cache"] == "miss", attempt
        elapsed = attempt["endMs"] - attempt["startMs"]
        assert elapsed >= 0
        durations[attempt["taskId"]] += elapsed
        if attempt["state"] == "succeeded":
            assert attempt["peakKiB"] > 0 and attempt["cpuMs"] >= 0
    chain = max(durations[item] for item in items) + durations["receipt"] + durations["verify"]
    assert 0 < chain == summary["criticalChainMs"] <= summary["elapsedMs"], summary
    assert {usage["workerId"] for usage in summary["workers"]} == workers
    for usage in summary["workers"]:
        assert 0 <= usage["activeMs"] <= usage["elapsedMs"] <= summary["elapsedMs"], usage
        assert usage["peakKiB"] > 0 and usage["cpuMs"] >= 0, usage
    print("CI-01 verified assignments", winning)


def ready_command(vm) -> None:
    vm.wait_until_succeeds(
        "grep -qx 'populated 1' /sys/fs/cgroup/system.slice/yeti-fspyd.service/task-*/cgroup.events",
        timeout=timeout,
    )


def idle(vm) -> None:
    vm.wait_until_succeeds(
        "test -d /sys/fs/cgroup/system.slice/yeti-fspyd.service/manager && "
        "! grep -qsx 'populated 1' /sys/fs/cgroup/system.slice/yeti-fspyd.service/task-*/cgroup.events",
        timeout=timeout,
    )
    vm.wait_until_succeeds(
        agent("""yeti list | jq -e '.ok and all(.data[]; .name | startswith("ci-") | not)'"""),
        timeout=timeout,
    )


def stop_lease(case: str) -> None:
    ready_command(alpha)
    unit = f"runner-{case}.service"
    alpha.succeed(f"systemctl kill --kill-whom=main --signal=STOP {unit}")
    try:
        db = f"{state}/{case}/demo/receipt/yeti.sqlite3"
        condition = "kind='assigned' AND attempt=2" if case == "repeat" else "kind='expired'"
        query = f"SELECT count(*) FROM task_events WHERE {condition}"
        coordinator.wait_until_succeeds(
            agent(f"sqlite3 -readonly {db} {shlex.quote(query)} | grep -E '^[1-9][0-9]*$'"),
            timeout=timeout,
        )
    finally:
        alpha.succeed(f"systemctl kill --kill-whom=main --signal=CONT {unit}")


with subtest("ci_01_identity"):
    started = boot((coordinator,))
    schema = json.loads(user(coordinator, "yeti ci schema"))
    assert schema["ok"] and schema["data"]["transport"] == "yeti.ci.v1", schema
    pinned = begin("solo")
    print("CI-01 receipt source", pinned)
    local = finish("solo", pinned)
    verify_order(local, {"local"})
    control = receipt(local)
    measure((coordinator,), started, local)

with subtest("ci_01_placement"):
    started = boot(cluster)
    credentials()
    snapshot = begin("cluster", workers=peers)
    assert snapshot == pinned
    distributed = finish("cluster", pinned)
    for peer in peers:
        assert result(peer, "cluster")["data"]["workerId"] == peer.name
    assert distributed["graphDigest"] == local["graphDigest"]
    verify_order(distributed, {"local", "alpha", "beta"})
    assert receipt(distributed) == control
    for vm in cluster:
        idle(vm)
    measure(cluster, started, distributed)

with subtest("ci_01_authorization"):
    boot(cluster)
    credentials()
    snapshot = begin("denied", workers=peers, reject=True)
    assert snapshot == pinned
    denied = finish("denied", pinned)
    assert result(alpha, "denied", False)["error"] == "denied"
    assert result(beta, "denied", False)["error"] == "unavailable"
    verify_order(denied, {"local"})
    assert receipt(denied) == control
    alpha.succeed(
        "printf '%064d\\n' 0 > /run/wrong-image; chmod 0444 /run/wrong-image; "
        "mount --bind /run/wrong-image /etc/yeti/ci-guest-v1"
    )
    try:
        snapshot = begin("mismatch", workers=(alpha,))
        mismatch = finish("mismatch", snapshot)
        assert result(alpha, "mismatch", False)["error"] == "unavailable"
        verify_order(mismatch, {"local"})
    finally:
        alpha.succeed("umount /etc/yeti/ci-guest-v1")

with subtest("ci_01_worker_loss"):
    for case, branch in (("repeat", "delayed"), ("noretry", "once")):
        snapshot = begin(case, branch, peers)
        stop_lease(case)
        recovered = case == "repeat"
        outcome = finish(case, snapshot, recovered)
        result(alpha, case, None)
        result(beta, case, None)
        expired = events(outcome, "expired")
        assert expired and all(e["data"]["workerId"] == "alpha" for e in expired), outcome
        if recovered:
            assert receipt(outcome) == control
            assert {e["taskId"] for e in events(outcome, "retry")} == {e["taskId"] for e in expired}
            for event in expired:
                (winner,) = [
                    e
                    for e in events(outcome, "completed")
                    if e["taskId"] == event["taskId"] and e["data"]["state"] == "succeeded"
                ]
                assert winner["attempt"] == 2
                assert winner["data"]["leaseId"] != event["data"]["leaseId"]
                assert winner["sequence"] > event["sequence"]
            winners = {a["taskId"] for a in outcome["attempts"] if a["state"] == "succeeded"}
            assert winners == tasks and len(outcome["attempts"]) == len(tasks) + len(expired)
        else:
            assert not events(outcome, "retry") and "expired" in outcome["error"]["message"]
            assert all(e["taskId"] in items for e in events(outcome, "assigned")), outcome

with subtest("ci_01_cancellation"):
    snapshot = begin("interrupt", "delayed", peers)
    ready_command(alpha)
    coordinator.succeed("systemctl kill --kill-whom=main --signal=INT runner-interrupt.service")
    cancelled = finish("interrupt", snapshot, False)
    assert events(cancelled, "cancel") and not events(cancelled, "retry"), cancelled
    assert all(e["taskId"] in items for e in events(cancelled, "assigned"))
    for peer in peers:
        result(peer, "interrupt", None)
    for vm in cluster:
        idle(vm)

with subtest("ci_01_transfer"):
    snapshot = begin("transfer", "transfer", peers)
    transferred = finish("transfer", snapshot)
    (combine,) = [e for e in events(transferred, "assigned") if e["taskId"] == "receipt"]
    assert combine["data"]["workerId"] in ("alpha", "beta") and combine["data"]["cpu"] == 2
    assert receipt(transferred) == control
    for peer in peers:
        result(peer, "transfer")
    snapshot = begin("conflict", "conflict", peers)
    conflict = finish("conflict", snapshot, False)
    assert "disputed" in conflict["error"]["message"], conflict
    assert all(e["taskId"] in items for e in events(conflict, "assigned"))
    for peer in peers:
        result(peer, "conflict", None)

with subtest("ci_01_cache_sync"):
    launch(
        beta,
        "cache",
        runtime,
        "cache",
        dict(tls, LISTEN="0.0.0.0:9444", ALLOWLIST=f"{runtime}/cache.json", CACHE_DIR=cache_dir),
    )
    beta.wait_for_open_port(9444, addr="127.0.0.1", timeout=timeout)
    beta.wait_until_succeeds(agent(f"test -s {runtime}/cache.reply"), timeout=timeout)
    startup = json.loads(user(beta, f"cat {runtime}/cache.reply"))
    assert startup["ok"] and startup["data"]["role"] == "cache", startup
    snapshot = begin("push", "sync", peers, cache=True)
    pushed = finish("push", snapshot)
    assert receipt(pushed) == control
    for peer in peers:
        result(peer, "push")
    assert {e["taskId"] for e in events(pushed, "upload") if e["data"]["uploaded"]} == tasks
    pull_snapshot = begin("pull", "sync", cache=True)
    assert pull_snapshot == snapshot
    pulled = finish("pull", snapshot)
    assert receipt(pulled) == control and not events(pulled, "assigned"), pulled
    assert {a["taskId"] for a in pulled["attempts"] if a["cache"] == "hit"} == tasks
    remote_hits = {e["taskId"] for e in events(pulled, "cache") if e["data"]["source"] == "remote"}
    assert remote_hits == tasks, remote_hits
    digest = hashlib.sha256(bytes(160 * 1024)).hexdigest()
    blob = f"{cache_dir}/v1/demo/receipt/blobs/{digest}"
    user(beta, f"test -f {blob}; truncate -s 65536 {blob}")
    corrupt_snapshot = begin("corrupt", "sync", cache=True)
    assert corrupt_snapshot == snapshot
    repaired = finish("corrupt", snapshot)
    assert receipt(repaired) == control
    assert {e["taskId"] for e in events(repaired, "assigned")} == {"item-a"}, repaired
    assert user(beta, f"sha256sum {blob}").split()[0] == digest
    clean = finish("changed-control", begin("changed-control", "changed-control"))
    changed = finish("changed", begin("changed", "changed", cache=True))
    assert receipt(changed) == receipt(clean) != control
    assert {e["taskId"] for e in events(changed, "assigned")} == {"item-a", "receipt", "verify"}
    foreign = finish("foreign", begin("foreign", "foreign", cache=True), project="other")
    assert receipt(foreign) == control and foreign["warnings"]
    assert all(a["cache"] == "miss" for a in foreign["attempts"])
    assert {e["taskId"] for e in events(foreign, "upload") if not e["data"]["uploaded"]} == tasks
    user(beta, f"test ! -e {cache_dir}/v1/demo/other")
    warnings = finish("warnings", begin("warnings", "warnings"))
    assert receipt(warnings) == control and not events(warnings, "upload")
    assert all(a["cache"] == "bypass" for a in warnings["attempts"])
    beta.succeed("systemctl stop runner-cache.service")
    offline_snapshot = begin("offline", "sync", cache=True)
    assert offline_snapshot == snapshot
    offline = finish("offline", snapshot)
    assert receipt(offline) == control and offline["warnings"]
    assert all(a["cache"] == "miss" for a in offline["attempts"])
    assert {e["taskId"] for e in events(offline, "upload") if not e["data"]["uploaded"]} == tasks
