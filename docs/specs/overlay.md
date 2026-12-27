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

The agent must own the merged root and `.git`. Files and directories in
the view must permit owner operations, including mode changes and explicit
timestamps, before and after copy-up. Group write access is not enough.
Keep the sealed lower unchanged and the backing paths inaccessible.
Mount the view with `nodev` and `nosuid`.

Per-view user ID mapping is a candidate, not a requirement. Prove it works
with the selected kernel and filesystems before use. Reject setup if the
ownership checks fail.

On a write through the merged path, the kernel can copy the lower file to
the upper first. This is **copy-up**. A small edit can copy a large file.
Deleting a lower file adds a marker called a **whiteout** in the upper.
It hides the file in that view only. A file rename must hide the old name
and show the new one. Do not promise that a lower directory rename works
on every kernel. Report the filesystem error if it fails.

## VM checks

Mount two views of one base. Verify that reading a file does not copy it
and that initial [Git setup](git.md) does not duplicate the source.
As each agent, run `chmod +x` on a tracked non-executable file. Set an
explicit past timestamp on another. Stage and commit the mode change.
Verify the executable bit in the commit and the timestamp in the view.
In one view, edit a byte of a large file, add a file, remove a lower file,
rename another and edit through a relative symlink. Inspect the upper
from the test harness. Check names, contents and modes in the other view
and base after each operation.

Force a mount failure. Publish no view and retain any uncertain state for
[recovery](daemon.md). Hold a file open during removal. Expect a busy
error, not a forced or detached unmount. Release the file and retry.
Check that the other workspace still works and no mount has leaked.
