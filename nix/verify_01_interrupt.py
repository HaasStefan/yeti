import ctypes
import os
from pathlib import Path
import select
import struct
import subprocess
import sys


FAN_CLASS_CONTENT = 0x04
FAN_MARK_ADD = 0x01
FAN_OPEN_PERM = 0x10000
AT_FDCWD = -100
libc = ctypes.CDLL(None, use_errno=True)


def checked(result):
    if result < 0:
        err = ctypes.get_errno()
        raise OSError(err, os.strerror(err))
    return result


def interrupt_at_pack_open():
    root = Path("/var/lib/yeti")
    disk = Path("/dev/disk/by-id/virtio-yeti-data")
    if root.stat().st_dev != disk.stat().st_rdev:
        raise RuntimeError("Expected the disposable Yeti VM data disk")
    unit = "yetid.service"
    pid = int(subprocess.check_output(
        ["systemctl", "show", "-p", "MainPID", "--value", unit]
    ))
    assert pid > 1
    base = root / "bases/demo"
    pack, = base.glob("*/objects/pack/*.pack")
    watch = checked(libc.fanotify_init(FAN_CLASS_CONTENT, os.O_RDONLY))
    checked(libc.fanotify_mark(
        watch, FAN_MARK_ADD, ctypes.c_uint64(FAN_OPEN_PERM),
        AT_FDCWD, os.fsencode(pack),
    ))
    command = ["runuser", "-u", "alice", "--", "yeti", "remove",
               "crash", "--retain"]
    with subprocess.Popen(command, cwd="/") as client:
        try:
            if not select.select([watch], [], [], 15)[0]:
                raise TimeoutError("No permission event for the shared pack")
            event = os.read(watch, 4096)
            _, version, _, _, mask, fd, opener = struct.unpack_from(
                "=IBBHQii", event
            )
            if version != 3 or not mask & FAN_OPEN_PERM or opener != pid:
                raise RuntimeError("Unexpected fanotify permission event")
            if not os.path.samestat(os.fstat(fd), pack.stat()):
                raise RuntimeError("Expected the shared Git pack")
            os.close(fd)
            subprocess.run([
                "systemctl", "kill", "--kill-whom=main", "--signal=SIGKILL",
                unit,
            ], check=True)
        finally:
            os.close(watch)
        return client.wait(timeout=10)


if __name__ == "__main__":
    sys.exit(interrupt_at_pack_open())
