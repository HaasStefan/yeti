import datetime
import json
import os
import pathlib


root = "/var/lib/yeti/cache-01"
machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("yeti-data.service")

with subtest("cache_01_source_control"):
    machine.succeed(
        "findmnt -n -t ext4 -O rw,nodev,nosuid --mountpoint /var/lib/yeti",
        "umask 0022; printf 'disposable CACHE-01\\n' > /run/cache-01",
        f"mkdir -m755 {root}",
        f"install -d -m700 {root}/layers",
        f"install -d -m700 -o alice {root}/repo",
        f"cd {root} && runuser -u alice -- cache-01 seed",
        f"cd {root} && cp -a repo source && chown -R root:root repo",
        f"mount --bind {root}/repo {root}/repo",
        f"mount -o remount,bind,ro {root}/repo",
        f"findmnt -n -O ro --mountpoint {root}/repo",
    )

with subtest("cache_01_reuse_and_invalidation"):
    machine.succeed(
        f"cd {root} && cache-01 trial > /run/cache-01.json",
        timeout=datetime.timedelta(minutes=5),
    )
    machine.fail(
        f"runuser -u alice -- ls {root}/bob",
        f"runuser -u bob -- ls {root}/alice",
        f"runuser -u alice -- ls {root}/layers",
        f"runuser -u bob -- ls {root}/layers",
    )
    machine.succeed(
        f"cd {root}/repo && git --no-optional-locks status --porcelain > /run/cache-01-status",
        "test ! -s /run/cache-01-status",
        f"cd {root} && umount alice bob layers/set repo",
    )
    raw = machine.succeed("cat /run/cache-01.json")
    record = json.loads(raw)
    (pathlib.Path(os.environ["out"]) / "cache-01.json").write_text(raw)
    print("CACHE-01 " + json.dumps(record, separators=(",", ":")))
