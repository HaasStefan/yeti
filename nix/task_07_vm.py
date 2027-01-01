import datetime
import json
import re
import shlex


def agent(command: str, path: str = "/", user: str = "alice") -> str:
    script = f"export PATH=/run/current-system/sw/bin; cd {shlex.quote(path)}; {command}"
    return f"cd / && runuser -u {user} -- /bin/sh -eu -c {shlex.quote(script)}"


def inside(path: str, command: str) -> str:
    return machine.succeed(agent(command, path))


def task(path: str, args: str, error: str | None = None) -> dict:
    status, output = machine.execute(agent(f"yeti task {args}", path))
    reply = json.loads(output)
    assert reply["version"] == 1, reply
    if error:
        assert status != 0 and not reply["ok"] and reply["error"] == error, reply
        assert reply["message"] and reply["action"], reply
        return reply
    assert status == 0 and reply["ok"], reply
    return reply["data"]


def worktree(name: str, repo: str = "demo") -> str:
    reply = json.loads(inside("/", f"yeti create {repo} main {name}"))
    assert reply["ok"] and reply["data"]["state"] == "ready", reply
    assert reply["data"]["repo"] == repo, reply
    path = reply["data"]["path"]
    assert re.fullmatch(r"/var/lib/yeti/views/[0-9a-f-]+/view", path), path
    return path


def run(path: str, decision: str, flags: str = "") -> str:
    result = task(path, f"run test {flags}")
    assert result["state"] == "succeeded", result
    attempts = result["attempts"]
    assert len(attempts) == 2 and {a["taskId"] for a in attempts} == {"build", "test"}, result
    assert all(a["state"] == "succeeded" and a["cache"] == decision for a in attempts), result
    return result["runId"]


def repository_check(path: str, phase: str, expected: dict[str, str]) -> str:
    result = task(path, "run")
    assert result["state"] == "succeeded" and not result["warnings"], result
    attempts = result["attempts"]
    decisions = {a["taskId"]: a["cache"] for a in attempts}
    assert len(attempts) == len(expected) and decisions == expected, attempts
    for attempt in attempts:
        assert attempt["state"] == "succeeded" and attempt["attempt"] == 1, attempt
        if attempt["cache"] == "hit":
            assert attempt["exitCode"] is None and attempt["cpuMs"] == attempt["peakKiB"] == 0
        else:
            assert attempt["exitCode"] == 0 and attempt["peakKiB"] > 0, attempt
    print(f"FACT-02 {phase} run={result['runId']} checks={decisions}")
    return result["runId"]


def api(
    origin: str,
    route: str,
    payload: dict | None = None,
    *,
    error: tuple[int, str] | None = None,
    request_origin: str | None = None,
) -> dict:
    request = ["curl", "-sS", "--max-time", "10", "-w", r"\n%{http_code}"]
    request.extend(["-H", f"Origin: {request_origin or origin}"])
    if payload is not None:
        request.extend(["--json", json.dumps(payload)])
    request.append(f"{origin}/api/{route}")
    body, status = inside("/", shlex.join(request)).rstrip().rsplit("\n", 1)
    reply = json.loads(body)
    if error is not None:
        assert not reply["ok"] and (int(status), reply["error"]) == error, reply
        assert reply["message"], reply
        return reply
    assert status == "200" and reply["ok"], reply
    return reply["data"]


def start_dashboard(path: str, unit: str) -> str:
    address = f"/home/alice/{unit}.url"
    machine.succeed(
        f"systemd-run --unit={unit} --uid=alice --gid=alice --setenv=PATH=/run/current-system/sw/bin "
        f"--working-directory={path} /bin/sh -c 'exec yeti task serve --port 0 > {address}'"
    )
    machine.wait_until_succeeds(f"test -s {address}", timeout=datetime.timedelta(seconds=30))
    url = json.loads(inside("/", f"cat {address}"))["data"]["url"]
    assert re.fullmatch(r"http://127\.0\.0\.1:\d+/", url), url
    return url.rstrip("/")


def allocated(*paths: str) -> int:
    output = machine.succeed(shlex.join(["du", "-sc", "-B1", *paths]))
    return int(output.splitlines()[-1].split()[0])


def data_space() -> tuple[int, int, int, int]:
    output = inside("/", "stat -f -c '%S %b %a %f' /var/lib/yeti")
    fragment, blocks, available, free = map(int, output.split())
    return fragment, blocks, available, free


def project_worktrees(origin: str, commit: str) -> dict[str, dict]:
    fragment, blocks, before, free_before = data_space()
    data = api(origin, "worktrees")
    size, count, after, free_after = data_space()
    assert data["project"] == "dashboard-check" and data["repo"] == "project", data
    assert data["active"] == "project-home", data
    assert data["totalBytes"] == fragment * blocks == size * count > 0, data
    available, remainder = divmod(data["availableBytes"], fragment)
    assert available >= 0 and remainder == 0, data
    churn_blocks = 64
    low, high = sorted((before, after))
    assert low - churn_blocks <= available <= high + churn_blocks, (before, available, after)
    if min(free_before, free_after) > high:
        assert available < min(free_before, free_after), data
    base = f"/var/lib/yeti/bases/project/{commit}"
    assert data["sharedBytes"] == allocated(f"{base}/tree", f"{base}/objects") > 0, data
    rows = {row["name"]: row for row in data["worktrees"]}
    assert len(rows) == len(data["worktrees"]) == len({row["id"] for row in rows.values()})
    for row in rows.values():
        assert row["repo"] == "project" and row["commit"] == commit and row["state"] == "ready"
        assert row["createdMs"] > 0 and row["ageMs"] >= 0, row
        assert re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}", row["id"]), row
        layer = f"/var/lib/yeti/layers/{row['id']}"
        assert row["privateBytes"] == allocated(f"{layer}/upper", f"{layer}/work") > 0, row
    private_bytes = sum(row["privateBytes"] for row in rows.values())
    worktree_bytes = private_bytes + data["sharedBytes"]
    assert worktree_bytes + data["availableBytes"] <= data["totalBytes"], data
    return rows


def removal(row: dict, retain: bool = False) -> dict:
    return {
        "repo": row["repo"],
        "name": row["name"],
        "id": row["id"],
        "retain": retain,
        "confirm": True,
    }


def check_points(points: list[dict], start: int, end: int, memory_limit: int) -> list[int]:
    assert len(points) >= 2, points
    previous_time, previous_cpu = start, 0
    for point in points:
        elapsed, data = point["elapsedMs"], point["data"]
        assert set(data) == {"cpuMs", "memoryKiB"}, point
        assert all(type(n) is int for n in (elapsed, data["cpuMs"], data["memoryKiB"])), point
        assert previous_time <= elapsed <= end and previous_cpu <= data["cpuMs"], point
        assert 0 <= data["memoryKiB"] <= memory_limit, point
        previous_time, previous_cpu = elapsed, data["cpuMs"]
    return [point["elapsedMs"] for point in points]


def resource_windows(origin: str, observed: dict) -> tuple[dict[str, tuple[int, int]], list[int]]:
    run_id = observed["run"]["id"]
    events = api(origin, f"runs/{run_id}/events?limit=1")
    assert events["events"][0]["sequence"] == events["next"]
    timeline = events["events"]
    while events["next"] < observed["sequence"]:
        after = events["next"]
        events = api(origin, f"runs/{run_id}/events?after={after}&limit=500")
        assert after < events["next"] <= observed["sequence"], events
        timeline.extend(events["events"])
    duration = observed["run"]["finishedMs"] - observed["run"]["startedMs"]
    guest = []
    executions = {
        (a["taskId"], a["attempt"]): a for a in observed["attempts"] if a["cache"] != "hit"
    }
    commands: dict[tuple[str, int], list[dict]] = {key: [] for key in executions}
    for event in timeline:
        assert event["runId"] == run_id and event["kind"] != "guestResourceUnavailable", event
        if event["kind"] == "guestResource":
            assert event["taskId"] is None and event["attempt"] is None, event
            assert event["data"]["memoryKiB"] > 0, event
            guest.append(event)
        elif event["kind"] in ("resource", "sample"):
            key = (event["taskId"], event["attempt"])
            assert key in commands, event
            commands[key].append(event)
    times = check_points(guest, 0, duration, guest_ram_kib)
    assert times[0] == 0 and times[-1] == duration and guest[0]["data"]["cpuMs"] == 0, guest
    for attempt in observed["attempts"]:
        assert times[0] <= attempt["startMs"] <= attempt["endMs"] <= times[-1], attempt
    windows = {}
    for key, attempt in executions.items():
        *points, total = commands[key]
        assert total["kind"] == "sample" and total["elapsedMs"] == attempt["endMs"], total
        assert total["data"] == {"cpuMs": attempt["cpuMs"], "peakKiB": attempt["peakKiB"]}, total
        assert all(point["kind"] == "resource" for point in points), points
        ticks = check_points(points, attempt["startMs"], attempt["endMs"], attempt["peakKiB"])
        assert points[-1]["data"]["cpuMs"] == attempt["cpuMs"], points
        windows[attempt["taskId"]] = (ticks[0], ticks[-1])
    return windows, times


graph = r"""
const compile: string = "build"
export default ({ graph, task }) => graph([
  task({id: compile, memoryMiB: 256, tags: ["ts"], command: ["sh", "-ec", `
    cat src/item > artifact
    echo "$PWD" >> artifact
    if test -e stamp; then cat stamp >> artifact; fi
    ls -1 src >> artifact
    chmod 0755 artifact
    echo compiled
  `]}),
  task({id: "test", memoryMiB: 256, deps: [compile], command: ["cat", "artifact"]}),
  task({id: "fail", command: ["sh", "-c", "echo deliberate >&2; exit 7"]}),
  task({id: "blocked", deps: ["fail"], command: ["touch", "released"]})
])
"""

machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("yeti-fspyd.service")
machine.wait_until_succeeds(agent("yeti list"), timeout=datetime.timedelta(seconds=45))
guest_ram_kib = int(inside("/", "grep '^MemTotal:' /proc/meminfo").split()[1])
print(machine.succeed("uname -r", "git --version", "node --version", "rustc --version"))

with subtest("task_01_guest_activation"):
    machine.succeed(
        "systemd-detect-virt --vm",
        "grep -x 1 /etc/yeti/task-guest-v1",
        "test -s /etc/yeti/task_04_probe.o",
        'test "$(stat -c %u:%g:%a /var/lib/yeti/tasks/1001)" = 1001:1001:700',
        'test "$(stat -c %U:%G:%a /run/yeti/fspy.sock)" = root:yeti:660',
        agent('test "$(id -u):$(id -g)" = 1001:1001'),
    )
    machine.fail(agent("ls /var/lib/yeti/tasks/1001", user="bob"))
    schema = task("/", "schema")
    assert schema["version"] == 1 and "run" in schema["commands"], schema
    first, second = worktree("first"), worktree("second")
    assert first != second

with subtest("task_04_aya_observations"):
    raw = worktree("audit")
    result = inside(raw, 'YETI_TASK_04_VIEW="$PWD" task_04_spy --ignored --test-threads=1')
    assert "task_04_observes_guest_descendants ... ok" in result, result
    print(result)
    inspect = f"python3 /etc/task_04.py {raw.split('/')[-2]}"
    inside(raw, "mkdir inventory; echo original > inventory/item; touch obsolete")
    machine.succeed(agent(inspect, user="bob"))
    inside(raw, "test ! -e receipt && test -f obsolete")
    inside(raw, inspect)
    inside(raw, "cmp inventory/item receipt && test ! -e obsolete")

with subtest("task_04_unrelated_view_retirement"):
    active, unused = worktree("observer-active"), worktree("observer-unused")
    assert active != unused
    for view in (active, unused):
        assert not inside(view, "git --no-optional-locks status --porcelain")
    hold = r"""
    export default ({ graph, task }) => graph([
      task({id: "hold", cpu: 1, memoryMiB: 128, command: ["bash", "-ec", `
        released=no
        trap 'released=yes' USR1
        echo "$$" > started
        while test "$released" = no && (( SECONDS < 45 )); do :; done
        test "$released" = yes
        cat README > finished
      `]})
    ])
    """
    inside(
        active,
        """mkdir .yeti; echo '{"version":1,"project":"observer-retirement"}' > .yeti/task.json; """
        f"printf %s {shlex.quote(hold)} > .yeti/tasks.ts",
    )
    machine.succeed(
        "systemd-run --unit=observer-hold --uid=alice --gid=alice --property=RuntimeMaxSec=60 "
        f"--working-directory={active} --setenv=PATH=/run/current-system/sw/bin "
        "/bin/sh -c 'exec yeti task run hold > /home/alice/observer-hold.json'"
    )
    ready_timeout = datetime.timedelta(seconds=20)
    machine.wait_until_succeeds(agent("test -s started", active), timeout=ready_timeout)
    pid = inside(active, "cat started").strip()
    assert pid.isdecimal() and int(pid) > 1, pid
    observing = f"grep -Eq '^0::/system.slice/yeti-fspyd[.]service/task-[0-9]+$' /proc/{pid}/cgroup"
    machine.succeed(observing)
    try:
        removed = machine.succeed(
            agent("yeti remove observer-unused"), timeout=datetime.timedelta(seconds=10)
        )
        assert json.loads(removed) == {
            "ok": True,
            "data": {"name": "observer-unused", "retained_path": None},
        }, removed
        machine.succeed(f"test ! -e {unused}")
        inside(active, "test ! -e finished")
        views = {row["name"]: row for row in json.loads(inside("/", "yeti list"))["data"]}
        assert "observer-unused" not in views
        assert views["observer-active"]["state"] == "ready"
        assert views["observer-active"]["path"] == active
    finally:
        machine.succeed(observing, agent(f"kill -USR1 {pid}"))
    machine.wait_until_succeeds("test -s /home/alice/observer-hold.json", timeout=ready_timeout)
    observed = json.loads(inside("/", "cat /home/alice/observer-hold.json"))
    assert observed["ok"] and observed["data"]["state"] == "succeeded", observed
    (attempt,) = observed["data"]["attempts"]
    assert attempt["cache"] == "miss" and attempt["exitCode"] == 0 and attempt["peakKiB"] > 0
    inside(active, "cmp README finished")

with subtest("task_03_typescript_graph"):
    for path in (first, second):
        inside(
            path,
            "mkdir .yeti src; echo original > src/item; "
            """echo '{"version":1,"project":"guest-check"}' > .yeti/task.json; """
            f"printf %s {shlex.quote(graph)} > .yeti/tasks.ts",
        )
        resolved = task(path, "graph")
        assert [node["id"] for node in resolved["tasks"]] == ["blocked", "build", "fail", "test"]
    task(first, "run unknown", "invalid")

with subtest("task_04_incomplete_observation"):
    probe = "/etc/yeti/task_04_probe.o"
    machine.succeed(f"touch /run/invalid-probe; mount --bind /run/invalid-probe {probe}")
    try:
        failure = task(first, "run test", "failed")
        reason = failure["message"].lower()
        assert "attach" in reason or "fspy" in reason, failure
        inside(first, "test ! -e artifact")
    finally:
        machine.succeed(f"umount {probe}")

with subtest("task_05_replay_and_invalidation"):
    cold = run(first, "miss")
    expected = "original\n/workspace\nitem\n"
    assert inside(first, "cat artifact") == expected
    inside(second, "test ! -e artifact")
    inside(first, "rm artifact")
    run(first, "hit")
    machine.succeed("systemctl restart yeti-fspyd.service")
    warm = run(second, "hit")
    for path in (first, second):
        assert inside(path, "cat artifact") == expected
        assert inside(path, "stat -c %a artifact").strip() == "755"
    for edit, content in [
        ("echo changed > src/item", "changed\n/workspace\nitem\n"),
        ("echo present > stamp", "changed\n/workspace\npresent\nitem\n"),
        ("touch src/new", "changed\n/workspace\npresent\nitem\nnew\n"),
    ]:
        inside(second, f"rm artifact; {edit}")
        run(second, "miss")
        assert inside(second, "cat artifact") == content
        assert inside(first, "cat artifact") == expected
    inside(second, "rm artifact")
    run(second, "bypass", "--warn-missing")

with subtest("task_01_failure_and_history"):
    task(first, "run blocked", "failed")
    inside(first, "test ! -e released")
    latest = task(second, "history --limit 1")["runs"][0]
    assert latest["state"] == "failed", latest
    failed = task(second, f"inspect {latest['id']}")
    assert len(failed["attempts"]) == 1 and failed["attempts"][0]["exitCode"] == 7, failed
    assert failed["attempts"][0]["taskId"] == "fail", failed
    assert task(first, f"logs {latest['id']}")["logs"][0]["stderr"] == "deliberate\n"
    detail = task(second, f"inspect {cold}")
    assert detail["run"]["state"] == "succeeded" and detail["events"], detail
    assert detail["run"]["revision"] == inside(first, "git rev-parse HEAD").strip()
    assert all(a["peakKiB"] > 0 and a["cpuMs"] >= 0 for a in detail["attempts"]), detail
    inside(first, "test -d /var/lib/yeti/tasks/1001/guest-check")

with subtest("task_02_dashboard_api"):
    origin = start_dashboard(first, "dashboard")
    assert "<title>Yeti Task</title>" in inside("/", f"curl -fsS {origin}/")
    for asset in ("app.js", "style.css"):
        inside("/", f"curl -fsS {origin}/{asset} -o /dev/null")
    assert api(origin, "runs?limit=1")["runs"][0]["id"] == latest["id"]
    observed = api(origin, f"runs/{cold}")
    assert observed["taskCount"] == 4
    assert len(observed["attempts"]) == 2, observed
    windows, _ = resource_windows(origin, observed)
    assert set(windows) == {"build", "test"}
    replay = api(origin, f"runs/{warm}")
    assert len(replay["attempts"]) == 2 and all(a["cache"] == "hit" for a in replay["attempts"])
    replay_windows, _ = resource_windows(origin, replay)
    assert not replay_windows, replay_windows
    logs = api(origin, f"runs/{cold}/logs?task=build&attempt=1&stream=stdout")
    assert logs["text"] == "compiled\n", logs
    query = {"runId": warm, "snapshotVersion": 1, "sequence": "latest", "selected": "test"}
    page = api(origin, "graph", {"requestId": "one", "query": query, "limit": 1})
    assert page["next"] and page["edges"] == [{"from": "build", "to": "test"}], page
    cursor = {"requestId": "two", "viewId": page["viewId"], "cursor": page["next"], "limit": 1}
    tail = api(origin, "graph", cursor)
    assert tail["next"] is None and not tail["edges"], tail
    assert [(node["id"], node["cache"]) for node in page["nodes"] + tail["nodes"]] == [
        ("build", "hit"),
        ("test", "hit"),
    ]
    machine.succeed("systemctl stop dashboard.service")

with subtest("task_02_worker_lint_overlap"):
    lint = worktree("lints")
    lint_graph = r"""
    export default ({ graph, task }) => graph(["a", "b", "c", "d"].map(name => task({
      id: `lint:${name}`, kind: "lint", cpu: 1, memoryMiB: 128,
      command: ["sh", "-ec", `read -r script < ${name}.sh; { echo "$script"; sleep 3; } | sh -n`]
    })))
    """
    settings = {
        "version": 1,
        "project": "lint-check",
        "cpu": 4,
        "memoryMiB": 512,
        "maxParallelism": 4,
    }
    inside(
        lint,
        'mkdir .yeti; for name in a b c d; do echo "echo $name" > "$name.sh"; done; '
        f"printf %s {shlex.quote(json.dumps(settings))} > .yeti/task.json; "
        f"printf %s {shlex.quote(lint_graph)} > .yeti/tasks.ts",
    )
    lint_id = task(lint, "run")["runId"]
    origin = start_dashboard(lint, "lint-dashboard")
    observed = api(origin, f"runs/{lint_id}")
    attempts = observed["attempts"]
    assert len(attempts) == 4 and observed["run"]["state"] == "succeeded", observed
    assert all(a["cache"] == "miss" and a["exitCode"] == 0 for a in attempts), attempts
    lanes = {a["taskId"]: a["worker"] for a in attempts}
    assert set(lanes) == {"lint:a", "lint:b", "lint:c", "lint:d"}, lanes
    assert set(lanes.values()) == {1, 2, 3, 4}, lanes
    windows, guest_times = resource_windows(origin, observed)
    last_start = max(start for start, _ in windows.values())
    first_end = min(end for _, end in windows.values())
    assert last_start < first_end, windows
    assert any(last_start < t < first_end for t in guest_times), (windows, guest_times)
    print("task_02_worker_lint_overlap", lanes, windows)
    lint_query = {
        "runId": lint_id,
        "snapshotVersion": 1,
        "sequence": observed["sequence"],
        "filters": [{"field": "kind", "value": "lint"}],
    }
    page = api(origin, "graph", {"requestId": "lints", "query": lint_query, "limit": 1})
    paged = {}
    while True:
        (node,) = page["nodes"]
        assert node["kind"] == "lint" and not page["edges"], page
        assert node["id"] in lanes and node["id"] not in paged, page
        paged[node["id"]] = node["attempts"][0]["worker"]
        if page["next"] is None:
            break
        cursor = {
            "requestId": f"lints-{len(paged)}",
            "viewId": page["viewId"],
            "cursor": page["next"],
            "limit": 1,
        }
        page = api(origin, "graph", cursor)
    assert paged == lanes, paged
    selected = next(name for name, lane in lanes.items() if lane == 4)
    lint_query["filters"] = [{"field": "id", "value": selected}]
    filtered = api(origin, "graph", {"requestId": "one-lint", "query": lint_query})
    (node,) = filtered["nodes"]
    assert node["id"] == selected and node["attempts"][0]["worker"] == 4, filtered
    machine.succeed("systemctl stop lint-dashboard.service")

with subtest("task_05_cache_clear"):
    cleared = task(second, "cache clear")
    assert cleared["entries"] > 0 and cleared["reclaimedBytes"] > 0, cleared
    assert not cleared["failures"] and not cleared["skipped"], cleared
    assert task(first, f"inspect {cold}") == detail
    inside(first, "rm artifact")
    run(first, "miss")

with subtest("fact_02_yeti_self_test"):
    source = "/var/lib/repos/yeti"
    revision = machine.succeed("cat /etc/fact_02_revision").strip()
    snapshot = machine.succeed(f"git -C {source} rev-parse HEAD").strip()
    assert revision == "unavailable" or re.fullmatch("[0-9a-f]{40}", revision), revision
    assert re.fullmatch("[0-9a-f]{40}", snapshot), snapshot
    print(f"FACT-02 flake revision={revision} guest snapshot={snapshot}")
    original = worktree("self-cold", "yeti")
    edited = worktree("self-warm", "yeti")
    assert original != edited
    status = "git status --porcelain --ignored --untracked-files=all"
    for view in (original, edited):
        assert inside(view, "git rev-parse HEAD").strip() == snapshot
        assert not inside(view, status)
    metadata = json.loads(inside(original, "cargo metadata --offline --locked --no-deps --format-version=1"))
    expected_checks = {
        f"rust:fmt:{p['name']}": (p["name"], "lint")
        for p in metadata["packages"]
        if any({"lib", "bin"}.intersection(t["kind"]) for t in p["targets"])
    }
    affected = "rust:fmt:yeti-task"
    assert {affected, "rust:fmt:yeti-ci"} <= expected_checks.keys(), expected_checks
    expected_checks["dashboard:test"] = ("yeti-task", "test")
    checks = task(original, "graph")["tasks"]
    assert {t["id"]: (t["package"], t["kind"]) for t in checks} == expected_checks, checks
    assert all(not t["deps"] for t in checks), checks
    assert not task(original, "history")["runs"]
    initial = repository_check(original, "cold", dict.fromkeys(expected_checks, "miss"))
    logs = task(original, f"logs {initial} --limit 100")["logs"]
    tap = next(log["stdout"] for log in logs if log["taskId"] == "dashboard:test")
    for case in (
        "task_02_activity",
        "task_02_workers",
        "task_02_log_groups",
        "task_02_theme",
        "task_08_cache_view",
        "wt_03_inventory",
    ):
        assert re.search(rf"^ok \d+ - {case}\b", tap, re.MULTILINE), case
    hits = dict.fromkeys(expected_checks, "hit")
    replay_id = repository_check(edited, "second worktree", hits)
    replay_logs = task(edited, f"logs {replay_id} --limit 100")["logs"]
    assert len(replay_logs) == len(hits) and {log["taskId"] for log in replay_logs} == hits.keys()
    assert not any(log["stdout"] or log["stderr"] for log in replay_logs)
    rust = "packages/task/src/lib.rs"
    inside(edited, f"printf '\\npub fn fact_02_probe() {{}}\\n' >> {rust}")
    repository_check(edited, "valid edit", hits | {affected: "miss"})
    inside(edited, f"git restore -- {rust}; printf '\\npub fn fact_02_probe( ){{}}\\n' >> {rust}")
    rejected = task(edited, "run", "failed")
    assert affected in rejected["message"], rejected
    failed_run = task(edited, "history --limit 1")["runs"][0]
    assert failed_run["state"] == "failed" and failed_run["revision"] == snapshot, failed_run
    failed_id = failed_run["id"]
    attempts = task(edited, f"inspect {failed_id}")["attempts"]
    (failure,) = [a for a in attempts if a["taskId"] == affected]
    assert failure["state"] == "failed" and failure["cache"] == "miss" and failure["exitCode"] == 1
    logs = task(edited, f"logs {failed_id} --limit 100")["logs"]
    diff = next(log for log in logs if log["taskId"] == affected)
    assert re.search(rf"Diff in .*{re.escape(rust)}:", diff["stdout"] + diff["stderr"])
    print(f"FACT-02 expected {affected} failure: {rust} exit=1 run={failed_id}")
    assert inside(edited, status).strip() == f"M {rust}"
    assert not inside(original, status)
    assert inside(original, "git rev-parse HEAD").strip() == snapshot
    assert not machine.succeed(f"cd {source} && {status}")
    assert machine.succeed(f"git -C {source} rev-parse HEAD").strip() == snapshot
    machine.succeed(f"diff -qr --exclude=.git {source} /var/lib/yeti/bases/yeti/{snapshot}/tree")

with subtest("task_07_polyglot"):
    machine.succeed("install -d -m 0700 -o alice -g alice /var/lib/yeti/task-check")
    results = machine.succeed(
        agent("node /etc/task_07/task_07.mjs", "/var/lib/yeti/task-check"),
        timeout=datetime.timedelta(minutes=30),
    )
    print(results)
    for case in ("control", "cross_worktree", "invalidation", "conflicts", "history"):
        assert f"task_07_{case}:" in results, results

with subtest("task_08_project_cache"):
    cache_view = worktree("cache-home")
    cache_graph = r"""
    export default ({ graph, task }) => graph([
      task({id: "alpha", memoryMiB: 128,
            command: ["sh", "-ec", "cat README > left; printf private > unique; echo produced"]}),
      task({id: "beta", memoryMiB: 128, command: ["sh", "-ec", "cat README > right"]}),
      task({id: "reader", command: ["cat", "unique"]})
    ])
    """
    inside(
        cache_view,
        """mkdir .yeti; echo '{"version":1,"project":"page-cache"}' > .yeti/task.json; """
        f"printf %s {shlex.quote(cache_graph)} > .yeti/tasks.ts",
    )
    origin = start_dashboard(cache_view, "cache-dashboard")
    inside("/", f"curl -fsS {origin}/cache.js -o /dev/null")
    empty = api(origin, "cache")
    assert empty["project"] == "page-cache" and empty["inventory"]["entryCount"] == 0, empty
    assert empty["history"]["runCount"] == 0 and empty["history"]["reuseRate"] is None
    shared = len(inside(cache_view, "cat README").encode())
    runs = []
    for decision in ("miss", "hit", "bypass"):
        if runs:
            inside(cache_view, "rm left right unique")
        flag = " --warn-missing" if decision == "bypass" else ""
        result = task(cache_view, f"run alpha beta{flag}")
        assert {a["taskId"]: a["cache"] for a in result["attempts"]} == {
            "alpha": decision,
            "beta": decision,
        }, result
        runs.append(result["runId"])
    before = api(origin, "cache?offset=0&limit=50")
    assert before["project"] == "page-cache" and before["server"]["uptimeMs"] >= 0
    history = before["history"]
    assert history["runCount"] == 3 and history["activeRunCount"] == 0, history
    assert history["hit"] == history["miss"] == history["bypass"] == 2, history
    assert history["reuseRate"] == 0.5 and [r["runId"] for r in history["trend"]] == runs
    inventory = before["inventory"]
    assert inventory["entryCount"] == inventory["artifactCount"] == 2, inventory
    assert inventory["artifactBytes"] == shared + 7 and inventory["logicalBytes"] == 2 * shared + 7
    ids = {entry["taskId"]: entry["id"] for entry in inventory["entries"]}
    assert set(ids) == {"alpha", "beta"} and len(set(ids.values())) == 2, ids
    selection = {"project": "page-cache", "ids": [ids["alpha"]]}
    whole = {"project": "page-cache", "all": True}
    api(origin, "cache/preview", whole, request_origin="http://localhost", error=(403, "forbidden"))
    api(origin, "cache/preview", {**whole, "project": "guest-check"}, error=(403, "forbidden"))
    unconfirmed = api(origin, "cache/preview", selection)
    api(
        origin,
        "cache/evict",
        {**selection, "token": unconfirmed["token"]},
        error=(400, "invalid_request"),
    )
    stale = api(origin, "cache/preview", whole)
    preview = api(origin, "cache/preview", selection)
    assert preview["entries"] == 1 and preview["reclaimableBytes"] == 7, preview
    assert preview["sharedBytes"] == shared and not preview["failures"] and not preview["skipped"]
    assert api(origin, "cache")["inventory"] == inventory
    evicted = api(origin, "cache/evict", {**selection, "token": preview["token"], "confirm": True})
    assert evicted["entries"] == 1 and evicted["reclaimedBytes"] == 7, evicted
    assert not evicted["skipped"] and not evicted["failures"], evicted
    api(
        origin,
        "cache/evict",
        {**whole, "token": stale["token"], "confirm": True},
        error=(409, "stale_preview"),
    )
    after = api(origin, "cache")
    assert after["history"] == history, after
    remaining = after["inventory"]
    assert remaining["entryCount"] == remaining["artifactCount"] == 1, remaining
    assert remaining["artifactBytes"] == shared and remaining["entries"][0]["id"] == ids["beta"]
    logs = api(origin, f"runs/{runs[0]}/logs?task=alpha&attempt=1&stream=stdout")
    assert logs["text"] == "produced\n", logs
    inside(cache_view, 'cmp README left; cmp README right; test "$(cat unique)" = private')
    denied = task(cache_view, "run reader", "failed")
    assert "missing dependency" in denied["message"] and "unique" in denied["message"], denied
    inside(cache_view, "rm left right unique")
    rebuilt = task(cache_view, "run alpha beta")
    assert {a["taskId"]: a["cache"] for a in rebuilt["attempts"]} == {
        "alpha": "miss",
        "beta": "hit",
    }, rebuilt
    inside(cache_view, "cmp README right; git diff --exit-code -- README")
    print("task_08_project_cache", history, evicted)
    machine.succeed("systemctl stop cache-dashboard.service")

with subtest("wt_03_dashboard_worktrees"):
    home = worktree("project-home", "project")
    commit = inside(home, "git rev-parse HEAD").strip()
    assert re.fullmatch("[0-9a-f]{40}", commit), commit
    machine.succeed(agent("yeti create project main bob-only", user="bob"))
    origin = start_dashboard(home, "worktree-dashboard")
    inside("/", f"curl -fsS {origin}/worktrees.js -o /dev/null")
    initial_rows = project_worktrees(origin, commit)
    assert set(initial_rows) == {"project-home"}, initial_rows
    current = initial_rows["project-home"]
    assert current["id"] == home.split("/")[-2]
    api(origin, "worktrees/remove", removal(current, True), error=(403, "forbidden"))
    create = {"repo": "project", "name": "replace", "revision": "main"}
    api(origin, "worktrees/create", {**create, "repo": "demo"}, error=(403, "forbidden"))
    api(
        origin,
        "worktrees/create",
        create,
        request_origin="http://localhost",
        error=(403, "forbidden"),
    )
    for name in ("replace", "project-edit"):
        created = api(origin, "worktrees/create", {**create, "name": name})
        assert created == {"repo": "project", "name": name, "state": "ready", "commit": commit}
    rows = project_worktrees(origin, commit)
    assert set(rows) == {"project-home", "replace", "project-edit"}, rows
    edit = rows["project-edit"]
    private = f"/var/lib/yeti/views/{edit['id']}/view"
    upper = f"/var/lib/yeti/layers/{edit['id']}/upper/payload"
    machine.succeed(f"test ! -e {upper}")
    inside(private, "printf x | dd of=payload bs=1 count=1 conv=notrunc,fsync status=none")
    machine.succeed(f"test -f {upper}")
    changed = project_worktrees(origin, commit)
    growth = changed["project-edit"]["privateBytes"] - edit["privateBytes"]
    assert growth >= allocated(upper) > 0, changed
    for name in ("project-home", "replace"):
        assert changed[name]["privateBytes"] == rows[name]["privateBytes"], changed
    inside(home, "cmp -n 1048576 payload /dev/zero")
    api(origin, "worktrees/remove", removal(edit), error=(409, "needs_retention"))
    inside(private, 'test "$(head -c 1 payload)" = x')
    prior = rows["replace"]
    for invalid in ({"id": None}, {"confirm": False}, {"force": True}):
        api(origin, "worktrees/remove", removal(prior) | invalid, error=(400, "invalid_request"))
    busy = f"/var/lib/yeti/views/{prior['id']}/view"
    machine.succeed(
        "systemd-run --unit=wt-holder --service-type=exec --uid=alice --gid=alice "
        f"--working-directory={busy} /run/current-system/sw/bin/sleep 60"
    )
    try:
        api(origin, "worktrees/remove", removal(prior), error=(409, "busy"))
    finally:
        machine.succeed("systemctl stop wt-holder.service")
    removed = api(origin, "worktrees/remove", removal(prior))
    assert removed == {"name": "replace", "retained": False}, removed
    api(origin, "worktrees/create", create)
    replacement = project_worktrees(origin, commit)["replace"]
    assert replacement["id"] != prior["id"]
    api(origin, "worktrees/remove", removal(prior), error=(409, "conflict"))
    machine.succeed("systemctl stop yetid.service")
    try:
        api(origin, "worktrees", error=(503, "unavailable"))
    finally:
        machine.succeed("systemctl start yetid.service yeti-fspyd.service")
    machine.wait_until_succeeds(agent("yeti list"), timeout=datetime.timedelta(seconds=45))
    restarted = project_worktrees(origin, commit)
    for row in (current, replacement, edit):
        found = restarted[row["name"]]
        assert found["id"] == row["id"] and found["createdMs"] == row["createdMs"], found
    saved = api(origin, "worktrees/remove", removal(edit, True))
    assert saved == {"name": "project-edit", "retained": True}, saved
    inside("/", 'test "$(head -c 1 /var/lib/yeti/saved/1001/project-edit-*/payload)" = x')
    assert set(project_worktrees(origin, commit)) == {"project-home", "replace"}
    machine.succeed(agent("yeti inspect bob-only", user="bob"))
    print("wt_03_dashboard_worktrees", "copy-up bytes", growth, "base", commit)
    machine.succeed("systemctl stop worktree-dashboard.service")
