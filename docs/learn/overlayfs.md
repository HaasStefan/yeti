# OverlayFS worktrees

How can two agents edit the same source without changing each other's
files? Linux OverlayFS can show each agent a different set of files at
a separate [mount point](./mounts.md).

## How Linux selects a file

The **lower** directory holds the starting files. The **upper**
directory holds changes. You work in the **merged view**, where an
upper file takes the place of a lower file with the same path.

- **Copy-up:** When you open a lower file for writing through the merged
  view, OverlayFS can copy the whole file to the upper directory.
  Even a one-byte change can require a full copy.
- **Whiteout:** When you delete a lower file through the merged view,
  OverlayFS puts a marker in the upper directory. The marker hides
  the lower name. You see neither the file nor the marker in that view.

## Predict what each agent sees

Suppose two worktrees share a read-only base. The file `port` contains
`80`. The file `notes` contains text. Each worktree starts with its own
empty upper directory. A changes `port` to `81`. B deletes `notes`.

Before you read the diagram, predict the value of `port` in B.
Can A still read `notes`?

![One sealed base supplies both worktrees. A sees port 81 and notes. B sees port 80 but no notes.](./worktrees.svg)

**Expected result:** B reads `80` from the base. A still reads `notes`
from the base. Neither the copy in A nor the whiteout in B changes the
base or the other view.

## Yeti design

The planned daemon will seal the [files from one commit](../specs/source.md)
as the shared lower directory. Uncommitted edits stay out. Each
[mount](../specs/overlay.md) will start with a private upper directory
and an empty **work directory** on the same writable filesystem.
The kernel uses this private work directory for temporary operations.

Each worktree will also have [private Git state](../specs/git.md),
including its branch names and staging area. Only immutable Git objects
will be shared through a read-only store.

Reference: [Linux kernel guide to OverlayFS](https://docs.kernel.org/filesystems/overlayfs.html).

Next: [Define the test machine with NixOS](./nixos.md).
