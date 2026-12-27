# GIT-01: Private Git state

[Feature map](../feature-map.md) · Planned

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
