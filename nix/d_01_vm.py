import base64
import datetime
import json
import re
import shlex
import time
import typing

from jsonschema import Draft202012Validator


root = "/var/lib/yeti"
repo = "/var/lib/repos/demo"
timeout = datetime.timedelta(seconds=45)
codes = {
    "failed": 1,
    "invalid": 2,
    "unavailable": 3,
    "not_found": 4,
    "denied": 4,
    "conflict": 5,
    "busy": 5,
    "needs_retention": 6,
}


def json_line(output: str):
    assert output.endswith("\n") and output.count("\n") == 1 and "\r" not in output
    return json.loads(output)


def validator(schema: dict):
    assert schema["$schema"] == "https://json-schema.org/draft/2020-12/schema"
    Draft202012Validator.check_schema(schema)
    return Draft202012Validator(schema)


def check_catalog(catalog: dict):
    assert catalog["version"] == 1 and catalog["success_exit"] == 0
    assert {code: item["exit"] for code, item in catalog["errors"].items()} == codes
    requests = {
        "create": {"repo": "demo", "revision": "main", "name": "fix"},
        "list": {},
        "inspect": {"name": "fix"},
        "remove": {"name": "fix", "retain": True},
    }
    workspace = {
        "name": "fix",
        "repo": "demo",
        "commit": "a" * 40,
        "state": "ready",
        "path": "/var/lib/yeti/views/id/view",
    }
    results = {
        "create": workspace,
        "list": [workspace],
        "inspect": workspace | {"state": "recovery", "path": None, "failed_step": "mount"},
        "remove": {"name": "fix", "retained_path": "/var/lib/yeti/saved/1001/fix-id"},
    }
    assert set(catalog["commands"]) == set(requests)
    responses = {}
    for op, fields in requests.items():
        command = catalog["commands"][op]
        request = validator(command["request"])
        valid = {"version": 1, "op": op, **fields}
        request.validate(valid)
        for field in valid:
            incomplete = valid.copy()
            del incomplete[field]
            assert not request.is_valid(incomplete), (op, field)
        invalid = [{"version": 2}, {"version": "1"}, {"op": "unknown"}, {"uid": 1002}]
        if op != "list":
            invalid.extend([{"name": "../fix"}, {"name": 1}])
        if op == "create":
            invalid.extend([{"revision": "--help"}, {"repo": "../demo"}])
        if op == "remove":
            invalid.append({"retain": "true"})
        for change in invalid:
            assert not request.is_valid(valid | change), (op, change)

        response = validator(command["response"])
        responses[op] = response
        success = {"ok": True, "data": results[op]}
        response.validate(success)
        assert not response.is_valid(success | {"unknown": True}), op
        assert not response.is_valid({"ok": True, "data": None}), op
        failure = {"ok": False, "error": "unavailable", "message": "Check the service."}
        response.validate(failure)
        for change in ({"error": "unknown"}, {"message": 3}, {"data": results[op]}):
            assert not response.is_valid(failure | change), (op, change)

    assert not responses["create"].is_valid({"ok": True, "data": results["inspect"]})
    for change in (
        {"state": "unknown"},
        {"state": "recovery", "path": None},
        {"path": None},
        {"path": "relative"},
        {"path": "/a/../b"},
        {"commit": "abc"},
        {"owner": 1001},
    ):
        bad_record = workspace | change
        assert not responses["inspect"].is_valid({"ok": True, "data": bad_record}), change
        assert not responses["list"].is_valid({"ok": True, "data": [bad_record]}), change
    assert not responses["remove"].is_valid(
        {"ok": True, "data": {"name": "fix", "retained_path": "relative"}}
    )
    return responses


def as_agent(user: str, command: str) -> str:
    return f"cd / && runuser -u {user} -- /bin/sh -eu -c {shlex.quote(command)}"


def inside(user: str, path: str, command: str) -> str:
    return machine.succeed(as_agent(user, f"cd {shlex.quote(path)} && {command}")).strip()


def cli(user: str, args: str, error: str | None = None, retry_busy: bool = False) -> typing.Any:
    deadline = time.monotonic() + 10
    while True:
        status, output = machine.execute(as_agent(user, f"yeti {args}"))
        reply = json_line(output)
        responses[args.split()[0]].validate(reply)
        if not (retry_busy and status == 5 and reply.get("error") == "busy"):
            break
        assert time.monotonic() < deadline, reply
        time.sleep(0.2)
    if error is not None:
        assert status == codes[error] and reply["ok"] is False, reply
        assert reply["error"] == error and reply["message"], reply
        return None
    assert status == 0 and reply["ok"] is True, reply
    return reply["data"]


def start_service() -> None:
    machine.succeed("systemctl restart yetid.service")
    machine.wait_for_unit("yetid.service", timeout=timeout)
    output = machine.wait_until_succeeds(as_agent("alice", "yeti list"), timeout=timeout)
    responses["list"].validate(json_line(output))
    machine.succeed(
        f"findmnt -n -o PROPAGATION --mountpoint {root} | grep -x shared",
        'pid=$(systemctl show -p MainPID --value yetid.service); '
        'test "$(readlink /proc/$pid/ns/mnt)" = "$(readlink /proc/1/ns/mnt)"'
    )


def create(user: str, name: str, commit: str) -> str:
    record = cli(user, f"create demo main {name}")
    assert record["state"] == "ready" and record["commit"] == commit, record
    assert record["repo"] == "demo" and record["name"] == name, record
    path = record["path"]
    assert re.fullmatch(f"{root}/views/[a-zA-Z0-9_-]+/view", path), path
    assert cli(user, f"inspect {name}") == record
    return path


def commit_as(user: str, path: str) -> str:
    inside(user, path, "git add -A")
    inside(user, path, f"git -c user.name={user} -c user.email={user}@example.org commit -qm edit")
    assert inside(user, path, "git status --porcelain") == ""
    return inside(user, path, "git rev-parse refs/heads/work")


def prepare_edits(user: str, path: str) -> str:
    inside(user, path, f"echo {user} > data")
    tip = commit_as(user, path)
    inside(
        user,
        path,
        f"echo {user}-staged > data && git add data && printf '{user}\\000pending\\n' > data",
    )
    return tip


def check_edits(user: str, path: str, tip: str, expected: bytes) -> None:
    assert inside(user, path, "git rev-parse HEAD") == tip
    assert inside(user, path, "git show HEAD:data") == user
    assert inside(user, path, "git show :data") == f"{user}-staged"
    assert base64.b64decode(inside(user, path, "base64 -w0 data"), validate=True) == expected


def hold(unit: str, command: str, namespace: bool = False) -> None:
    prefix = "/run/current-system/sw/bin/unshare --user --map-root-user --mount --propagation private "
    machine.succeed(
        f"systemd-run --uid=alice --unit={unit} --setenv=PATH=/run/current-system/sw/bin "
        f"{prefix if namespace else ''}/bin/sh -eu -c {shlex.quote(command)}"
    )
    machine.wait_until_succeeds(f"test -e /home/alice/{unit}.ready", timeout=timeout)


machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("yeti-data.service")
print(machine.succeed("uname -r", "git --version", "mount --version"))

with subtest("ax_01_schema"):
    machine.succeed("test ! -e /run/yeti/daemon.sock", as_agent("alice", 'test "$(id -u)" = 1001'))
    command = as_agent("alice", "yeti schema") + " | base64 -w0"
    first = base64.b64decode(machine.succeed(command), validate=True)
    assert first == base64.b64decode(machine.succeed(command), validate=True)
    envelope = json_line(first.decode("utf-8"))
    assert envelope["ok"] is True
    responses = check_catalog(envelope["data"])
    cli("alice", "list", "unavailable")

with subtest("wt_02_overlay_privileged"):
    tests = f"{root}/overlay-tests"
    machine.succeed(f"chmod 0711 {root}", f"install -d -m 0711 {tests}")
    result = machine.succeed(
        f"YETI_OVERLAY_TEST_DIR={tests} wt_02_overlay --ignored --test-threads=1"
    )
    print(result)
    for case in ("copy_up", "busy_restart", "private_namespace", "reject_unknown_mount"):
        assert f"wt_02_overlay_{case} ... ok" in result, result
    machine.succeed(f"rmdir {tests}")

with subtest("d_01_service_start"):
    machine.succeed(
        f"install -d -m 0700 {repo}",
        f"git -C {repo} init -b main",
        f"echo original > {repo}/data",
        f"echo keep > {repo}/delete",
        f"echo run > {repo}/script",
        f"git -C {repo} add .",
        f"git -C {repo} -c user.name=Operator -c user.email=operator@example.org commit -m base",
        f"git -C {repo} branch ambiguous",
        f"git -C {repo} tag ambiguous",
        f"echo staged > {repo}/data",
        f"git -C {repo} add data",
        f"echo dirty > {repo}/data",
        f"echo untracked > {repo}/extra",
        f"mount --bind {repo} {repo}",
        f"mount -o remount,bind,ro {repo}",
        f"findmnt -n -O ro --mountpoint {repo}",
        f'test "$(stat -c %d {repo})" != "$(stat -c %d {root})"',
    )
    machine.fail(f"touch {repo}/write-test")
    original = machine.succeed(f"git -C {repo} rev-parse HEAD").strip()
    source = f"{root}/bases/demo/{original}"
    start_service()
    assert machine.succeed("stat -c %U:%G:%a /run/yeti").strip() == "root:yeti:750"
    assert machine.succeed("stat -c %U:%G:%a /run/yeti/daemon.sock").strip() == "root:yeti:660"
    for user in ("alice", "bob"):
        machine.fail(as_agent(user, f"ls {repo}"))
        assert cli(user, "list") == []

with subtest("cli_01_invalid_and_denied"):
    cli("alice", "create demo main ../bad", "invalid")
    cli("alice", "create demo ambiguous wrong", "invalid")
    cli("alice", "create other main wrong", "denied")
    assert cli("alice", "list") == []

with subtest("d_01_concurrent_create"):
    race = as_agent(
        "alice",
        """
        cd /home/alice
        mkfifo gate1 gate2
        trap 'rm -f gate1 gate2 reply1 reply2' EXIT
        (read -r start <gate1; exec yeti create demo main race) >reply1 &
        first=$!
        (read -r start <gate2; exec yeti create demo main race) >reply2 &
        second=$!
        exec 3>gate1 4>gate2
        echo go >&3
        echo go >&4
        for child in "$first" "$second"; do
            status=0
            wait "$child" || status=$?
            echo "$status"
        done
        cat reply1 reply2
        """,
    )
    lines = machine.succeed(race, timeout=timeout).splitlines(keepends=True)
    assert len(lines) == 4, lines
    replies = {int(lines[i]): json_line(lines[i + 2]) for i in range(2)}
    for raced in replies.values():
        responses["create"].validate(raced)
    assert set(replies) == {0, 5}, replies
    assert replies[5]["ok"] is False and replies[5]["error"] == "conflict", replies
    winner = cli("alice", "inspect race")
    assert replies[0] == {"ok": True, "data": winner}
    assert winner["state"] == "ready" and winner["commit"] == original, winner
    assert winner["name"] == "race" and winner["repo"] == "demo", winner
    assert cli("alice", "list") == [winner]
    assert inside("alice", winner["path"], "git status --porcelain") == ""
    assert cli("alice", "remove race") == {"name": "race", "retained_path": None}
    assert cli("alice", "list") == []

with subtest("d_01_disk_full_retention_retry"):
    disk = "/dev/disk/by-id/virtio-yeti-data"
    machine.succeed(
        f'test "$(findmnt -n -t ext4 -o SOURCE --mountpoint {root})" -ef {disk}',
        f'test "$(blockdev --getsize64 {disk})" -eq 1073741824',
    )
    full = create("alice", "full", original)
    inside(
        "alice",
        full,
        "echo edited > data && dd if=/dev/zero of=payload bs=1M count=64 conv=fsync status=none",
    )
    before = inside("alice", full, "sha256sum data payload")
    free, size = map(int, machine.succeed(f"stat -f -c '%f %S' {root}").split())
    reserve = free * size - 32 * 1024**2
    assert 0 < reserve < 1024**3, reserve
    ballast = f"{root}/retention-reserve"
    try:
        machine.succeed(f"fallocate -l {reserve} {ballast}")
        cli("alice", "remove full --retain", "failed")
        machine.wait_until_succeeds(
            "journalctl -b -u yetid.service --no-pager -o cat | grep -F 'os error 28'",
            timeout=timeout,
        )
    finally:
        machine.succeed(f"rm -f {ballast}", f"sync -f {root}")
    assert cli("alice", "inspect full")["path"] == full
    assert inside("alice", full, "sha256sum data payload") == before
    assert machine.succeed(f"ls -A {root}/saved/1001").strip() == ""
    assert machine.succeed(f"ls -A {root}/staging").strip() == ""
    recovered = cli("alice", "remove full --retain")["retained_path"]
    assert recovered.startswith(f"{root}/saved/1001/full-")
    assert inside("alice", recovered, "sha256sum data payload") == before
    inside("alice", recovered, "rm payload")
    machine.succeed(f"test ! -e {full}")
    assert cli("alice", "list") == []

with subtest("wt_01_shared_commit"):
    alice = create("alice", "same", original)
    assert cli("bob", "list") == []
    cli("bob", "inspect same", "not_found")
    cli("alice", "create demo main same", "conflict")
    bob = create("bob", "same", original)
    assert alice != bob
    for user, path, peer in (("alice", alice, bob), ("bob", bob, alice)):
        assert cli(user, "list") == [cli(user, "inspect same")]
        assert inside(user, path, "git status --porcelain") == ""
        assert inside(user, path, "git branch --show-current") == "work"
        assert inside(user, path, "git rev-parse HEAD") == original
        assert inside(user, path, "cat data") == "original"
        inside(user, path, "test ! -e extra && test -O . && test -O .git && test -O script")
        layer = f"{root}/layers/{path.split('/')[-2]}"
        packs = f"{path.rsplit('/', 1)[0]}/objects/pack"
        peer_packs = f"{peer.rsplit('/', 1)[0]}/objects/pack"
        machine.succeed(
            f"findmnt -n -t overlay -O nodev,nosuid --mountpoint {path}",
            f"findmnt -n -O ro --mountpoint {layer}/lower",
            f"test {layer}/lower/data -ef {source}/tree/data",
            f"test ! -e {layer}/upper/data",
            as_agent(user, f"cat {packs}/*.pack >/dev/null"),
        )
        machine.fail(
            f"echo changed > {layer}/lower/data",
            as_agent(user, f"echo changed > {source}/tree/data"),
            as_agent(user, f"ls {layer}"),
            as_agent(user, f"cat {peer}/data"),
            as_agent(user, f"cat {peer_packs}/*.pack >/dev/null"),
            as_agent(user, f"set -- {packs}/*.pack; : >> \"$1\""),
            as_agent(user, f"umount {path}"),
        )

with subtest("git_01_private_commits"):
    inside("alice", alice, "chmod +x script && echo alice > data && rm delete")
    inside("bob", bob, "test ! -x script && grep -x keep delete && grep -x original data")
    a_tip = commit_as("alice", alice)
    assert inside("alice", alice, "git ls-tree HEAD script").startswith("100755 ")
    assert inside("bob", bob, "git rev-parse HEAD") == original
    inside("bob", bob, "echo bob > data")
    b_tip = commit_as("bob", bob)
    assert a_tip != b_tip
    machine.fail(
        as_agent("bob", f"git -C {bob} cat-file -e {a_tip}"),
        as_agent("alice", f"git -C {alice} cat-file -e {b_tip}"),
    )
    machine.succeed(
        f"grep -x original {source}/tree/data",
        f"grep -x keep {source}/tree/delete",
        f"test ! -x {source}/tree/script",
    )
    start_service()
    for user, path, tip in (("alice", alice, a_tip), ("bob", bob, b_tip)):
        assert cli(user, "inspect same")["path"] == path
        assert inside(user, path, "git rev-parse HEAD") == tip

with subtest("d_01_private_tmp_unmount"):
    idle = create("alice", "idle", original)
    machine.succeed(
        "systemd-run --unit=yeti-passive --service-type=exec --property=PrivateTmp=yes "
        "/run/current-system/sw/bin/sleep infinity"
    )
    pid = machine.succeed("systemctl show -p MainPID --value yeti-passive.service").strip()
    assert pid.isdecimal() and int(pid) > 1
    machine.succeed(
        f'test "$(readlink /proc/{pid}/ns/mnt)" != "$(readlink /proc/1/ns/mnt)"',
        f"grep -F ' {idle} ' /proc/{pid}/mountinfo",
    )
    assert cli("alice", "remove idle") == {"name": "idle", "retained_path": None}
    machine.succeed("systemctl is-active --quiet yeti-passive.service", f"test ! -e {idle}")
    assert f" {idle} " not in machine.succeed(f"cat /proc/{pid}/mountinfo")
    machine.succeed("systemctl stop yeti-passive.service")

with subtest("d_01_busy_file_and_clean_removal"):
    clean = create("alice", "clean", original)
    hold("open-file", f"exec 3<{clean}/data; touch /home/alice/open-file.ready; exec sleep infinity <&3")
    cli("alice", "remove clean", "busy")
    assert cli("alice", "inspect clean")["path"] == clean
    machine.succeed("systemctl stop open-file.service")
    assert cli("alice", "remove clean") == {"name": "clean", "retained_path": None}
    machine.succeed(f"test ! -e {clean}")

with subtest("d_01_failed_retention"):
    cli("bob", "remove same", "needs_retention")
    alternate = ".git/objects/info/alternates"
    inside("bob", bob, f"mv {alternate} backup && echo /bad > {alternate}")
    cli("bob", "remove same --retain", "failed")
    cli("bob", "remove same", "conflict")
    assert cli("bob", "inspect same")["path"] == bob
    inside("bob", bob, f"mv backup {alternate} && grep -x bob data")
    machine.fail(f"test -d {root}/saved/1002 && ls -A {root}/saved/1002 | grep .")
    saved_bob = cli("bob", "remove same --retain")["retained_path"]
    assert saved_bob.startswith(f"{root}/saved/1002/same-")
    machine.succeed(f"test -d {source}", f"test ! -e {bob}")
    machine.fail(as_agent("alice", f"cat {shlex.quote(saved_bob)}/data"))
    cli("bob", "remove same --retain", "not_found")

with subtest("d_01_private_bind_restart"):
    alias = "/home/alice/alias"
    hold(
        "private-bind",
        f"mkdir {alias}; mount --bind {alice} {alias}; "
        "touch /home/alice/private-bind.ready; "
        "until test -e /home/alice/write; do sleep 0.1; done; "
        f"echo late > {alias}/pending; touch /home/alice/written; exec sleep infinity",
        namespace=True,
    )
    machine.fail(f"mountpoint -q {alias}")
    cli("alice", "remove same --retain", "busy")
    start_service()
    cli("alice", "remove same --retain", "busy")
    record = cli("alice", "inspect same")
    assert record["state"] == "recovery" and record["path"] is None, record
    machine.succeed(f"test -d {source}", "touch /home/alice/write")
    machine.wait_until_succeeds("test -e /home/alice/written", timeout=timeout)
    machine.succeed("systemctl stop private-bind.service")
    saved_alice = cli("alice", "remove same --retain", retry_busy=True)["retained_path"]
    assert saved_alice.startswith(f"{root}/saved/1001/same-")
    inside("alice", saved_alice, "grep -x late pending && test -x script && test ! -e delete")

with subtest("git_01_independent_retention_and_cleanup"):
    machine.succeed(f"test ! -e {source}")
    for directory in ("registry", "views", "layers", "staging"):
        assert machine.succeed(f"ls -A {root}/{directory}").strip() == ""
    assert machine.succeed(f"findmnt -Rno TARGET --mountpoint {root}").strip() == root
    for user, path, tip in (("alice", saved_alice, a_tip), ("bob", saved_bob, b_tip)):
        assert cli(user, "list") == []
        assert inside(user, path, "git rev-parse HEAD") == tip
        inside(user, path, f"test ! -e {alternate} && test -O . && test -O .git")
        inside(user, path, f"git fsck --full && git cat-file -e {original} && echo saved > data")
        assert commit_as(user, path) != tip

with subtest("verify_01_interrupted_retention"):
    crash = create("alice", "crash", original)
    peer = create("bob", "peer", original)
    crash_tip = prepare_edits("alice", crash)
    peer_tip = prepare_edits("bob", peer)
    previous = machine.succeed(f"ls -A {root}/saved/1001")
    status, output = machine.execute("verify-01-interrupt", timeout=timeout)
    assert status == codes["unavailable"], (status, output)
    lost = json_line(output)
    responses["remove"].validate(lost)
    assert lost["error"] == "unavailable", lost
    machine.wait_until_succeeds("systemctl is-failed --quiet yetid.service", timeout=timeout)
    assert machine.succeed("systemctl show -p ExecMainStatus --value yetid.service").strip() == "9"

    key = crash.split("/")[-2]
    pending = json.loads(machine.succeed(f"cat {root}/registry/{key}.json"))
    assert pending["phase"] == "removing" and pending["retain"] is True, pending
    staged = machine.succeed(f"ls -A {root}/staging").strip()
    assert re.fullmatch("save-[A-Za-z0-9]{6}", staged), staged
    tree = f"{root}/staging/{staged}/tree"
    machine.succeed(f"test -f {tree}/.git/objects/info/alternates")
    assert base64.b64decode(machine.succeed(f"base64 -w0 {tree}/data")) == b"alice\0pending\n"
    machine.fail(as_agent("alice", f"cat {crash}/data"))

    start_service()
    assert machine.succeed(f"ls -A {root}/staging").strip() == ""
    assert machine.succeed(f"ls -A {root}/saved/1001") == previous
    assert cli("alice", "inspect crash")["path"] == crash
    assert cli("bob", "inspect peer")["path"] == peer
    check_edits("alice", crash, crash_tip, b"alice\0pending\n")
    check_edits("bob", peer, peer_tip, b"bob\0pending\n")
    cli("alice", "remove crash", "conflict")
    inside("alice", crash, "echo renewed >> data")
    saved = cli("alice", "remove crash --retain")["retained_path"]
    assert saved.startswith(f"{root}/saved/1001/crash-")
    machine.succeed(f"test ! -e {crash}", f"test -d {source}")
    machine.fail(as_agent("bob", f"cat {shlex.quote(saved)}/data"))
    check_edits("bob", peer, peer_tip, b"bob\0pending\n")
    peer_saved = cli("bob", "remove peer --retain")["retained_path"]
    assert peer_saved.startswith(f"{root}/saved/1002/peer-")

    machine.succeed(f"test ! -e {source}", f"test ! -e {peer}")
    for directory in ("registry", "views", "layers", "staging"):
        assert machine.succeed(f"ls -A {root}/{directory}").strip() == ""
    assert machine.succeed(f"findmnt -Rno TARGET --mountpoint {root}").strip() == root
    check_edits("alice", saved, crash_tip, b"alice\0pending\nrenewed\n")
    check_edits("bob", peer_saved, peer_tip, b"bob\0pending\n")
    for user, path in (("alice", saved), ("bob", peer_saved)):
        assert cli(user, "list") == []
        inside(user, path, f"test ! -e {alternate} && git fsck --full && git cat-file -e {original}")
