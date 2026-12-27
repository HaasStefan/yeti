# WT-01: Committed source

[Feature map](../feature-map.md) · In progress · [#5](https://github.com/HaasStefan/yeti/issues/5)

A **base** is the file tree from one commit. The [daemon](daemon.md)
selects an operator-registered repository and checks the caller's access.
Resolve the requested revision once to a full commit ID. Use the repository
identity and that ID as the base key. Report the ID to the caller.

Use a local branch name, a tag name or a full commit ID. Use
`refs/heads/NAME` or `refs/tags/NAME` to select one of two equal names.
Accept annotated tags that point to commits. Reject revision expressions,
options and shortened object IDs. The service must control the registered
repository, its configuration and the search path for Git. Use a complete
local repository. Do not fetch missing objects.

## Import

1. Reject missing, ambiguous or non-commit revisions. Read the Git tree
   and blobs, not the caller's checkout or index. A dirty checkout is
   valid. Its staged, unstaged, untracked and ignored changes stay out.
2. Accept directories, regular files, executable files and relative
   symbolic links within the tree. Preserve blob bytes and the executable
   bit. Do not run hooks or content filters. Never follow links on import.
   Reject escaping links, unsafe path components, `.git`, submodules and
   unknown entry types. Fail the whole import if an object is missing.
3. Include no Git administration data, external dependencies, build
   outputs or caches from the working directory. A file tracked in the
   commit is source, even if an ignore rule now matches it.
4. Build a private staging tree and its [Git object store](git.md).
   The registered repository can be read-only and on a different disk.
   Write the pack and its temporary files only in the staging repository.
   Let only the pack command read the source as an alternate object store.
   Check the staged objects with `git fsck --strict` without this alternate.
   Extract the files from those objects. Check each link target one
   component at a time. Expand links before you process `..`. Reject
   absolute targets, loops, more than 40 expansions and paths into `.git`.
   A relative target can name a file that does not exist.
   Seal both before publication. Flush all pending writes on the data
   volume before the rename. Use `syncfs` on Linux and `fsync_volume_np`
   on macOS. Wait for completion. Stop on an error.
   Publish the complete generation with one atomic rename on the same
   filesystem. Serialize publication per key. Reuse the winner.

Keep writable backing paths under a service-only directory. Expose the
source to OverlayFS only through a read-only mount. Do not use hard links
to a checkout. Do not grant agents another writable path to the same
files. Never update a published base in place. Refuse collection while
any workspace or pending operation holds a reference.

## Service interface

Call `resolve` once. Pass its result to `prepare` with the full base path.
Create the parent directory first. Keep it private. Use one lock file per
commit in that directory. Do not delete a lock file during service use.
Only reuse a published generation with a matching completion record.
An interrupted import can leave a private staging directory. Remove it
only when no importer can use it. Do not repair a damaged base in place.

The service runs as root. Set directories and executable files to `0755`.
Set other source files to `0644`. These modes do not seal the files.
Before it grants access, the daemon must mount the source read-only
and protect the [object path](git.md).
The import needs space for the tree and a complete Git pack. A pack
stores Git objects in one file. Stream file contents. Keep the list of
entries in memory. Do not use the working directory as a fallback.

## VM checks

Import a repository with read-only object directories. Expect the
source to stay unchanged. Remove the registered repository. Check
that Git can read the full history from the published store.

Race two imports of one revision. Confirm both use one complete generation.
Move the branch and change the checkout during import. Compare the result
with the original commit. A later request for the branch must see the new
commit without changing the old view.

Stop the service before publication. On restart, reject incomplete
generations and retry from the commit. Test each rejected entry type and
verify no partial base is visible. Attempt a direct write through each
exposed path and try to remove a referenced base. Both operations must
fail. Check the original bytes and modes again.
