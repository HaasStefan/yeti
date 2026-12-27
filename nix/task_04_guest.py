import errno
import json
import os
import socket
import sys


def observe(view: str) -> bytes:
    request = {
        "version": 1,
        "view": view,
        "cwd": ".",
        "command": [
            "sh",
            "-ec",
            "cat inventory/item > receipt; test ! -e inventory/missing; ls -1 inventory; rm obsolete",
        ],
        "env": {},
        "cpu": 1,
        "memory_mib": 256,
    }
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
        connection.settimeout(45)
        connection.connect("/run/yeti/fspy.sock")
        connection.sendall(json.dumps(request).encode())
        connection.shutdown(socket.SHUT_WR)
        return connection.makefile("rb").read()


if os.getuid() == 1001:
    assert os.getgid() == 1001
    reply = json.loads(observe(sys.argv[1]))
    assert reply.get("exit_code") == 0 and reply["version"] == 1, reply
    assert reply["confirmed"] > 0 and reply["peak_kib"] > 0, reply
    assert not reply["resource_failure"] and reply["stdout"] == "item\n", reply
    expected = {
        ("inventory/item", "read"),
        ("inventory/missing", "absent"),
        ("inventory", "enumerate"),
        ("receipt", "write"),
        ("obsolete", "delete"),
    }
    assert expected <= {tuple(pair) for pair in reply["operations"]}, reply
else:
    assert os.getuid() == 1002
    try:
        assert observe(sys.argv[1]) == b""
    except OSError as exc:
        assert exc.errno in (errno.ECONNRESET, errno.EPIPE, errno.ENOTCONN), exc
