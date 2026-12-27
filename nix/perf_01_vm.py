import datetime
import json
import os
import pathlib
import re


profile = os.environ["PERF_01_PROFILE"]
method = os.environ["PERF_01_METHOD"]
count = int(os.environ["PERF_01_COUNT"])
trial = int(os.environ["PERF_01_TRIAL"])
revision = os.environ["PERF_01_REVISION"]
assert re.fullmatch("[0-9a-f]{40}", revision)
assert method in ("git", "yeti")
assert (profile == "smoke" and count == 2 and trial == 1) or (
    profile == "full" and count in (1, 2, 16) and trial in (1, 2, 3)
)

disk = "/dev/disk/by-id/virtio-yeti-data"
root = "/var/lib/yeti"
name = f"{profile}-{count}-{trial}-{method}"

with subtest(f"perf_01_{name}"):
    machine.wait_for_unit("multi-user.target", timeout=datetime.timedelta(minutes=3))
    machine.wait_for_file(disk, timeout=datetime.timedelta(seconds=30))
    try:
        machine.fail("systemctl is-active --quiet yetid.service", f"mountpoint -q {root}")
        machine.succeed(
            f"test -b {disk}",
            f'test "$(blockdev --getsize64 {disk})" = 6442450944',
            f"wipefs --noheadings --output TYPE {disk} > /run/perf-01-signatures",
            "test ! -s /run/perf-01-signatures",
            f"mkfs.ext4 -q -N 1048576 -E lazy_itable_init=0,lazy_journal_init=0 {disk}",
            "systemctl start var-lib-yeti.mount yeti-data.service",
            f"findmnt -n -t ext4 -O rw,nodev,nosuid --mountpoint {root}",
            f"findmnt -n -o PROPAGATION --mountpoint {root} | grep -x shared",
            f'test "$(stat -f -c %c {root})" -ge 1000000',
            f"chmod 0711 {root}",
            "umask 0022; printf 'disposable PERF-01\\n' > /run/perf-01",
        )
        machine.succeed(
            f"cd / && umask 0022 && yeti-bench run {profile} {method} {count} {trial} {revision}"
            " > /run/perf-01.json 2> /run/perf-01.log",
            timeout=datetime.timedelta(minutes=20),
        )
        raw = machine.succeed("cat /run/perf-01.json")
        record = json.loads(raw)
        assert record["conditions"]["revision"] == revision
        assert record["conditions"]["profile"] == profile
        assert (record["method"], record["count"], record["trial"]) == (method, count, trial)
        target = pathlib.Path(os.environ["out"]) / "records" / f"{name}.json"
        with target.open("x") as report:
            report.write(raw)
    except Exception:
        for command in (
            "cat /run/perf-01.log",
            "journalctl -b --no-pager -u yetid.service -u yeti-data.service -u var-lib-yeti.mount",
            f"df -h {root}; df -i {root}; findmnt -R --mountpoint {root}",
        ):
            print(machine.execute(command + " 2>&1")[1])
        raise
