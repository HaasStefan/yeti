<script setup>
import FileViews from '../.vitepress/theme/FileViews.vue'
</script>

# OverlayFS worktrees

Linux OverlayFS combines two directories at one [mount point](./mounts.md).
The **lower** directory holds the original files. The **upper** directory
holds changes. When a file exists in both, you see the upper copy.

- **Copy-up:** Opening a lower file for writing can copy the whole file
  to the upper directory, even for a one-byte edit.
- **Whiteout:** Deleting a lower file puts a marker in the upper
  directory. It hides the original without deleting it.

## What each agent sees

Two agents share a read-only base. Each has a separate upper directory.
The file `port` contains `80`. Choose what agent A does with the file.

<FileViews />

## How Yeti would use OverlayFS

The service would use [one Git commit](../specs/source.md) as the shared
base. Uncommitted edits would stay out. Each [mount](../specs/overlay.md)
needs a private upper directory and an empty **work directory** on the
same filesystem. Linux uses the work directory for temporary files.

Each agent would also have [private Git branches and a staging area](../specs/git.md).

Reference: [Linux kernel guide to OverlayFS](https://docs.kernel.org/filesystems/overlayfs.html).
