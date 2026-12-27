# WT-02: Writable views

[Feature map](../feature-map.md) · Planned

Linux OverlayFS combines directories at a mount point. Each workspace uses:

| Directory | Purpose |
| --- | --- |
| Lower | The shared, read-only [source base](source.md). |
| Upper | Private files and changes for this workspace. |
| Work | Private scratch space for the kernel. |
| Merged | The path where the agent works. |

## Mount and edit

Allocate a new upper and an empty work directory on the same writable
filesystem. Never share a pair between mounts. Keep the backing directories
out of agent paths. Place the merged mount inside a service-controlled
directory that only its owner can traverse among agents.

Give the agent write permission in the merged view. For example, grant
the agent group write bits on source files and directories before sealing
the base. The read-only mount and restricted backing paths still prevent
direct writes. Mount the view with `nodev` and `nosuid`.

On a write through the merged path, the kernel can copy the lower file to
the upper first. This is **copy-up**. A small edit can copy a large file.
Deleting a lower file adds a marker called a **whiteout** in the upper.
It hides the file in that view only. A file rename must hide the old name
and show the new one. Do not promise that a lower directory rename works
on every kernel. Report the filesystem error if it fails.

## VM checks

Mount two views of one base. Verify that reading a file does not copy it
and that initial [Git setup](git.md) does not duplicate the source.
In one view, edit a byte of a large file, add a file, remove a lower file,
rename another and edit through a relative symlink. Inspect the upper
from the test harness. Check names, contents and modes in the other view
and base after each operation.

Force a mount failure. Publish no view and retain any uncertain state for
[recovery](daemon.md). Hold a file open during removal. Expect a busy
error, not a forced or detached unmount. Release the file and retry.
Check that the other workspace still works and no mount has leaked.
