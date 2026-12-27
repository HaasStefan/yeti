import json
from shlex import quote


def as_agent(user: str, command: str) -> str:
    return f"cd / && runuser -u {user} -- /bin/sh -eu -c {quote(command)}"


start_all()
for node in (base, extended):
    node.wait_for_unit("multi-user.target")
    node.wait_for_unit("yeti-data.service")
    print(node.succeed("uname -r", "git --version", "mount --version"))
    node.succeed(
        "findmnt -n -t ext4 -O rw,nodev,nosuid --mountpoint /var/lib/yeti",
        "findmnt -n -o PROPAGATION --mountpoint /var/lib/yeti | grep -x private",
        "grep -w overlay /proc/filesystems",
    )

with subtest("env_01_extension"):
    base.fail("command -v hello")
    assert extended.succeed("hello").strip() == "Hello, world!"

with subtest("env_01_unavailable"):
    base.succeed("test ! -e /run/yeti/daemon.sock")
    status, output = base.execute(as_agent("alice", "yeti list"))
    assert status == 3, (status, output)
    reply = json.loads(output)
    assert reply["ok"] is False and reply["error"] == "unavailable", reply

with subtest("env_01_overlay"):
    probe = "/var/lib/yeti/probe"
    layers = f"{probe}/layers"
    lower = f"{layers}/lower"
    base.succeed(
        f"install -d -m 0755 {probe}",
        f"install -d -m 0700 {layers}",
        f"install -d -m 0770 -g yeti {lower}",
        f"echo original > {lower}/edit",
        f"echo keep > {lower}/remove",
        f"chgrp yeti {lower}/*",
        f"chmod 0660 {lower}/*",
        f"mount --bind {lower} {lower}",
        f"mount -o remount,bind,ro {lower}",
        f"findmnt -n -O ro --mountpoint {lower}",
    )
    base.fail(f"echo changed > {lower}/edit")
    for user, peer in (("alice", "bob"), ("bob", "alice")):
        upper = f"{layers}/{user}-upper"
        work = f"{layers}/{user}-work"
        view = f"{probe}/{user}"
        base.succeed(
            f"install -d -m 0700 -o {user} {upper}",
            f"install -d -m 0700 {work} {view}",
            f"mount -t overlay overlay -o nodev,nosuid,lowerdir={lower},"
            f"upperdir={upper},workdir={work} {view}",
            f"findmnt -n -t overlay -O nodev,nosuid --mountpoint {view}",
            as_agent(user, f'test "$(id -u)" -ne 0 && test "$(id -u)" != "$(id -u {peer})"'),
            as_agent(user, f"cd {view} && grep -x original edit && grep -x keep remove"),
            f"test ! -e {upper}/edit",
            as_agent(user, f"cd {view} && git init -b main && git add ."),
            as_agent(
                user,
                f"cd {view} && git -c user.name={user} "
                f"-c user.email={user}@example.org commit -m base",
            ),
            f"test ! -e {upper}/edit",
        )
        base.fail(
            as_agent(user, f"ls {layers}"),
            as_agent(user, f"echo changed > {lower}/edit"),
            as_agent(user, f"umount {view}"),
        )

    base.fail(
        as_agent("alice", f"ls {probe}/bob"),
        as_agent("bob", f"ls {probe}/alice"),
    )
    base.succeed(
        as_agent("alice", f"cd {probe}/alice && echo changed > edit && rm remove"),
        f"grep -x changed {layers}/alice-upper/edit",
        as_agent("alice", f"cd {probe}/alice && grep -x changed edit && test ! -e remove"),
        as_agent("bob", f"cd {probe}/bob && grep -x original edit && grep -x keep remove"),
        f"grep -x original {lower}/edit",
        f"grep -x keep {lower}/remove",
        f"umount {probe}/alice {probe}/bob {lower}",
        f"rm -r {probe}",
    )
