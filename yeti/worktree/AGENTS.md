# Working on the worktree

Follow the [root instructions](../../AGENTS.md). Trace a change through
[source import](../../docs/specs/source.md), [OverlayFS](../../docs/specs/overlay.md)
and [Git](../../docs/specs/git.md). Check the [daemon](../../docs/specs/daemon.md)
before changing when a reference can be released.

In a two-agent test, compare the base, each view and each private Git
state before and after the operation. Test a direct write separately
from a write through the view. Check the surviving view after cleanup.
