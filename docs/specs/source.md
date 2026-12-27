# WT-01: Committed source

[Feature map](../feature-map.md) · Planned

A **base** is the file tree from one commit. The [daemon](daemon.md)
selects an operator-registered repository and checks the caller's access.
Resolve the requested revision once to a full commit ID. Use the repository
identity and that ID as the base key. Report the ID to the caller.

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
   Check the tree against the commit. Seal both before publication.
   Publish the complete generation with one atomic rename on the same
   filesystem. Serialize publication per key. Reuse the winner.

Keep writable backing paths under a service-only directory. Expose the
source to OverlayFS only through a read-only mount. Do not use hard links
to a checkout. Do not grant agents another writable path to the same
files. Never update a published base in place. Refuse collection while
any workspace or pending operation holds a reference.

## VM checks

Race two imports of one revision. Confirm both use one complete generation.
Move the branch and change the checkout during import. Compare the result
with the original commit. A later request for the branch must see the new
commit without changing the old view.

Stop the service before publication. On restart, reject incomplete
generations and retry from the commit. Test each rejected entry type and
verify no partial base is visible. Attempt a direct write through each
exposed path and try to remove a referenced base. Both operations must
fail. Check the original bytes and modes again.
