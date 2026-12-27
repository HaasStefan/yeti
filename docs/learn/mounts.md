# Linux mounts

The file `/proc/version` looks like a text file. Its contents come
from the running kernel, not from a disk. A mount makes this possible.

A **mount** attaches a filesystem to a path called a **mount point**.
If you mount a filesystem on a directory, its contents hide the files
that were in the directory. The mount does not delete those files.

## Find the mount for a file

Run these commands as a regular user in a Linux virtual machine (VM)
with `findmnt` from `util-linux`. They only read data.

```sh
cat /proc/version
findmnt --target /proc/version --output TARGET,FSTYPE
```

**Expected result:** The first command shows the running kernel version.
On a standard Linux system, the second command shows:

```text
TARGET FSTYPE
/proc  proc
```

You gave `findmnt` a file name. It returned the mount point `/proc`
and the filesystem type `proc`. This filesystem supplies kernel data
through files. The path alone does not tell you how Linux gets the data.

## Yeti design

Yeti is a [specification](../feature-map.md). The exercises in this
guide do not need Yeti.

A **mount namespace** determines which mounts a process can see.
The planned Yeti daemon must make each workspace mount visible to its
agent. Linux permissions must also let that agent enter the directory
and keep other agents out. Mount visibility and access are separate checks.

References: [findmnt(8)](https://man7.org/linux/man-pages/man8/findmnt.8.html)
and [mount_namespaces(7)](https://man7.org/linux/man-pages/man7/mount_namespaces.7.html).

Next: [Combine two directories with OverlayFS](./overlayfs.md).
