# WT-02: Writable views

[Feature map](../feature-map.md) · Implemented · [#3](https://github.com/HaasStefan/yeti/issues/3)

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
Directory permissions protect these paths. [Shared mount propagation](daemon.md#service)
lets the kernel send unmount events to other mount namespaces. It does
not grant access to the directories.

The agent must own the merged root and `.git`. Files and directories in
the view must permit owner operations, including mode changes and explicit
timestamps, before and after copy-up. Group write access is not enough.
Keep the sealed lower unchanged and the backing paths inaccessible.
Mount the view with `nodev` and `nosuid`.

Use an ID-mapped, read-only bind mount of the base as the lower. This
mount shows the stored user and group IDs of zero as the agent's IDs.
Check the mapping and the mount flags before use. Require local ext4,
Linux 6.8 or later and util-linux with `X-mount.idmap`. Keep the service
paths under root control. Reject an unknown mount or a changed layer.

On a write through the merged path, the kernel can copy the lower file to
the upper first. This is **copy-up**. A small edit can copy a large file.
Deleting a lower file adds a marker called a **whiteout** in the upper.
It hides the file in that view only. A file rename must hide the old name
and show the new one. Do not promise that a lower directory rename works
on every kernel. Report the filesystem error if it fails.

## Release and recovery

Keep the owner gate closed during inspection and removal. Record the
boot ID and unique kernel mount IDs under the private layer directory.
Watch the merged root with inotify. Unmount normally. An open handle
can block this step. Require `IN_UNMOUNT` on that watch before cleanup.
Linux sends this event at filesystem shutdown, not when one of several
mounts disappears. A surviving private bind can prevent the event.
Keep the layers and pins on failure. Report `busy` if proof is missing.

For inspection, mount the pair read-only after release. For a retry
after a lost event, require the kernel to grant exclusive use again.
Use `index=on` on every mount. Linux checks the upper and work inode
locks before it prepares the work directory. Do not use a mount table
scan as proof of release. Verify these kernel properties in the VM.
See [OverlayFS admission](https://github.com/torvalds/linux/blob/v6.18/fs/overlayfs/super.c)
and [shutdown notifications](https://github.com/torvalds/linux/blob/v6.18/fs/notify/fsnotify.c).

## VM checks

Run this check as root in the [disposable VM](environment.md#test-the-service). Set
`YETI_OVERLAY_TEST_DIR` to a root-owned directory on the dedicated ext4
disk. Permit traversal, not writes, by the test users on this path and
its parents. Run `cargo test -p yeti-worktree --test wt_02_overlay -- --ignored`.
Expect all four checks to pass. A failed check keeps its fixture for
inspection. Do not delete a fixture with active mounts.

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
