# GIT-01: Private Git state

[Feature map](../feature-map.md) · Implemented · [#6](https://github.com/HaasStefan/yeti/issues/6)

A Git object holds data such as a file or a commit. A **ref** gives an
object a name, such as a branch. The **index** records what the next
commit will contain. Linked Git worktrees have separate indexes but
share local branches. Yeti must let two agents commit to the same branch
name independently.

## Start a workspace

At [import](source.md), copy the selected commit and all objects reachable
from it into a complete, immutable object store. Do not borrow files from
the original repository. Reject incomplete history. Allow only authorized
agents to read this store. It includes past revisions, not just the
selected files.

Create a private `.git` in each [merged view](overlay.md). The agent must
own the root and `.git` in both the view and a retained copy. Do not
disable Git ownership checks with `safe.directory` exceptions. Point the
object alternates file at the read-only store. Git can then read existing
objects there and write new ones locally. Keep `HEAD`, refs, index, config,
logs, locks, hooks and new objects private. Do not share a writable Git
directory. Start a private `work` branch at the selected commit. Populate
the index from the tree without checking out the files again.

Call `initialize` only on a new view before the agent has access. Pass
the absolute path of the authorized read-only object store. Do not change
that path while a workspace uses it. Reject an existing `.git`. Do not
copy or change the source files. Use a new Git directory with no templates.
Do not run Git as the service on a view that an agent could change.

Keep the base parent private. Create a separate object path for each
workspace outside the [merged view](overlay.md). Use root-owned `objects`
and `objects/pack` directories with mode `0555`. Add hard links to the
root-owned `0444` files in `base/objects/pack`. A hard link gives the
same file a second name. Never link to a checkout. On restart, check
the owners, modes and file identities before reopening a view.

Use an access control list (ACL) on a service-owned parent directory.
Permit only the authorized agent to traverse this gate. The agent needs
search permission on each parent, read and search permission on the
object directories, and read permission on the pack files. Do not grant
write permission.

## Keep work safe

Pin the store before setup. Keep it through service restarts, failed
removals and recovery. Never prune or repack the store in place. Release
the pin only after the [daemon](daemon.md) has confirmed release of all
views and removed all dependent state. A saved copy must be independent.

A clean `git status` does not mean the work is safe to delete. Treat
new commits as unpublished even if the branch moved back. Check for new
objects, changed refs and other changes to private Git state. Include
staged, unstaged, untracked and ignored files in the removal decision.
If the caller needs these changes, use [retained removal](cli.md).

Record the `fingerprint` result before first access. A fingerprint is a
digest of the directory entries, file contents, link targets, permissions
and private Git data. Compare it only with exclusive access to the view.
Do not follow links or run Git for this check. File times are not part of
the comparison. For a standard version 2 index, ignore the file status
cache and its effect on the index checksum. Git can replace the index
with different group and other read or write permissions. Ignore these
bits on the index file only. Keep the indexed modes, paths, object IDs,
flags and extensions in the comparison. Compare other index formats and
indexes larger than 128 MiB as bytes. A change to an extension can require
retention even when Git reports a clean view. Stop on an inspection error.
Do not run `git status` to refresh the index before the comparison.

For retention, first copy the complete view into a private directory.
Use independent files. Keep the agent as owner. Call `materialize` there
with the pinned store path, not a path from the copy. Reject unexpected
object links and changes to the alternates file. Copy the complete packs
beside the agent's objects. Verify each copy. Remove the alternates file
last. Do not interpret agent configuration. On failure, keep the original
workspace and its pin. Do not publish a partial copy.

Compare the copy with the quiescent view before `materialize`. Pass the
same absolute path as for `initialize`. Keep that path and its pin until
the operation finishes. The saved fingerprint will differ because the
copy now includes the packs and has no alternates file. Check the saved
owner and contents before publication. Do not compare its new fingerprint
with the original baseline to authorize deletion.

## VM checks

Start two clean views. Stage different versions of a file in each. Commit
on `work` in both. Check that the indexes, branch tips and new objects
are independent. Run maintenance in the original repository after moving
its branch. Remove one workspace and restart the daemon. Read old history
and commit again in the survivor.

Test removal with only a local commit, a reset branch, a staged change
and an ignored file in separate runs. Expect refusal without retention.
After retained removal and base collection, verify the saved files,
index, refs and objects without access to the shared store. As the agent,
run `git status` and make a commit in the saved copy.
