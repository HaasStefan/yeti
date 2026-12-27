import datetime
import re


machine.wait_for_unit("multi-user.target")
machine.wait_for_unit("yeti-data.service")

with subtest("obs_01_prerequisites"):
    print(machine.succeed("uname -r", "git --version", "mount --version", "systemd-detect-virt --vm"))
    machine.succeed(
        "test $(uname -m) = x86_64",
        "test $(id -u alice) = 1001 && test $(id -g alice) = 100",
        "findmnt -n -t ext4 -O rw,nodev,nosuid --mountpoint /var/lib/yeti",
        "mountpoint -q /sys/kernel/tracing || mount -t tracefs tracefs /sys/kernel/tracing",
    )
    for option in ("BPF", "BPF_SYSCALL", "FTRACE_SYSCALLS", "PERF_EVENTS"):
        print(machine.succeed(f"grep -x CONFIG_{option}=y /etc/obs_01.config"))
    print(machine.succeed("sysctl kernel.perf_event_paranoid kernel.unprivileged_bpf_disabled"))
    for hook, fields in (
        ("enter", (("filename", 24), ("flags", 32))),
        ("exit", (("ret", 16),)),
    ):
        event = f"/sys/kernel/tracing/events/syscalls/sys_{hook}_openat"
        layout = machine.succeed(f"test -r {event}/id && cat {event}/format")
        for field, offset in fields:
            size = "[48]" if field == "flags" else "8"
            match = re.search(rf"\b{field};\s*offset:{offset};\s*size:{size};", layout)
            assert match, layout
            print(f"obs_01 {hook} {match.group()}")

root = "/var/lib/yeti/obs_01"
layers = f"{root}/layers"
source = f"{layers}/source"
upper = f"{layers}/upper"
work = f"{layers}/work"
base = f"{root}/base"
view = f"{root}/view"
elapsed: dict[str, int] = {}
for mode in ("off", "on", "unavailable", "loss"):
    with subtest(f"obs_01_{mode}"):
        machine.succeed(
            f"mkdir -m 0755 {root}",
            f"mkdir -m 0700 {layers} {source} {upper} {work} {base} {view}",
            f"chown 1001:100 {upper}",
            f"printf original > {source}/edit && chmod 0600 {source}/edit",
            "mount -n -i -o 'bind,ro,nodev,nosuid,X-mount.idmap=u:0:1001:1 g:0:100:1' "
            f"{source} {base}",
            f"findmnt -n -O ro,nodev,nosuid --mountpoint {base}",
            f"test $(stat -c %u:%g {base}/edit) = 1001:100",
            f"mount -t overlay overlay -o nodev,nosuid,index=on,metacopy=off,"
            f"lowerdir={base},upperdir={upper},workdir={work} {view}",
            f"findmnt -n -t overlay -O rw,nodev,nosuid --mountpoint {view}",
            f"printf original | cmp - {base}/edit && cmp {base}/edit {view}/edit",
            f"test ! -e {upper}/edit",
        )
        cmd = f"/run/current-system/sw/bin/obs_01 {mode}"
        if mode == "unavailable":
            cmd = (
                "systemd-run --wait --pipe --collect --setenv=PATH=/run/current-system/sw/bin "
                "-p SystemCallFilter=~perf_event_open -p SystemCallErrorNumber=EPERM " + cmd
            )
        output = machine.succeed(cmd, timeout=datetime.timedelta(seconds=60))
        print(output)
        timing = re.search(rf"mode={mode} pairs=\d+ elapsed_ns=(\d+)", output)
        assert timing, output
        elapsed[mode] = int(timing.group(1))
        machine.succeed(
            f"printf original | cmp - {base}/edit && cmp {base}/edit {source}/edit",
            f"printf modified | cmp - {view}/edit && cmp {view}/edit {upper}/edit",
            f"umount {view} && umount {base} && rm -r {root}",
        )
        print(f"obs_01 mode={mode} checked_bytes base=original view=modified upper=modified")

print(f"obs_01 workload_delta_ns={elapsed['on'] - elapsed['off']}")
