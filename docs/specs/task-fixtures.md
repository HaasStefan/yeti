# TASK-07: Repository build checks

[Feature map](../feature-map.md) · Implemented · [#41](https://github.com/HaasStefan/yeti/issues/41)

Check [Yeti Task](task.md#acceptance-checks) with a small Git repository.
Use the [version 1 interface](task-runtime.md) and real tools. Pin the
guest tools in the Nix lock and JavaScript dependencies in the pnpm lock.
Fetch dependencies during preparation only. Do not run install scripts.
Do not copy build output from the source repository.

## Samples

| Package | Build | Test |
| --- | --- | --- |
| JavaScript | Generate a price module from data read by a child process. | Check the price, currency and working directory. |
| TypeScript | Type-check and compile a cart with `tsc`. | Check the total for multiple quantities. |
| Angular | Compile a component and its external template with `ngc`. | Load the compiled component and check its Angular definition. |
| React | Compile JSX with `tsc`. | Render with React on the server and compare the markup. |
| Rust and JavaScript | Compile the tax calculator with `rustc`. Run it from Node.js to build a price table. | Compare the table and check tax rounding. |

## Angular heap measurements

The [guest](task-observation.md#trust-boundary) does not mount `/proc`.
On Linux, Node.js can then fail to read the resident set size (RSS)
when it calls `process.memoryUsage()`. Angular 20.3.15 calls this
function for `heapUsed` even without profiling. Its `tracePerformance`
option controls the trace file, not the measurement.

Only the `ngc` command loads the
[heap adapter](https://github.com/HaasStefan/yeti/blob/main/tests/task/workspace/packages/angular/ngc-heap.mjs).
It uses the normal Node.js result when available. Only for `ENOENT` from
`uv_resident_set_memory` does it return `heapUsed` alone. It reads the
actual `used_heap_size` from the V8 JavaScript engine. It supplies no
RSS or other fields. All other errors still fail the command. This is
not a general replacement for Node.js memory measurements. It does not
change guest access or Yeti resource accounting.

The native control and the guest run the same strict `ngc` command.
The runner also [forces the missing RSS error](https://github.com/HaasStefan/yeti/blob/main/tests/task/workspace/packages/angular/force-missing-rss.mjs)
in a separate control process. Expect identical output bytes and modes
for the valid template.
Both controls must reject the invalid template with `TS2339` and emit
no component.

## Run the checks

For the native check, use Git with `worktree add --orphan`, Node.js
22.23 or later, Corepack, Rust and a linker. Start at the repository root.
The first command can download the pinned pnpm version and packages.
For later installations, add `--offline` to use the local store.

```sh
(cd tests/task/workspace && corepack pnpm install --frozen-lockfile --ignore-scripts)
node tests/task/task_07.mjs --native
```

Expect `task_07_native`. The [runner](https://github.com/HaasStefan/yeti/blob/main/tests/task/task_07.mjs)
uses a clean control and two Git worktrees. It compares the five builds
and tests. It also checks that Angular rejects an invalid template.
The runner sets `PWD` to `/workspace` for the native control. It does
not change paths in any output.

Run the full check on the [Linux test host](../getting-started.md#check-the-source):

```sh
nix build --no-update-lock-file --no-link -L .#task_07_vm
```

Expect the `task_07_polyglot` subtest in the
[virtual machine check](https://github.com/HaasStefan/yeti/blob/main/nix/task_07_vm.py) to pass.
The [fixture build](https://github.com/HaasStefan/yeti/blob/main/tests/task/fixtures.nix) fetches the archives
in the [lockfile](https://github.com/HaasStefan/yeti/blob/main/tests/task/workspace/pnpm-lock.yaml). It checks
each SHA-512 digest. It puts dependencies in `node_modules` and keeps
conflicting versions under their direct consumers. The guest needs
neither a registry nor a package manager.

In the guest, `node /etc/task_07/task_07.mjs` copies the sample into
two Yeti worktrees of the same `demo` revision. It runs the real CLI
with [project settings](https://github.com/HaasStefan/yeti/blob/main/tests/task/workspace/.yeti/task.json)
and a [TypeScript graph](https://github.com/HaasStefan/yeti/blob/main/tests/task/workspace/.yeti/tasks.ts).
Use the test machine only. It provides the `demo` repository, an empty
`market` project and a writable directory for the control.

## Guest results

The [KVM job on test merge `ebb47dc`](https://github.com/HaasStefan/yeti/actions/runs/52159091222/job/161287533392)
passed all six cases in `task_07_polyglot`. The results apply to the
five pinned samples above. The compiler retry was manual, not an
automatic retry under memory pressure.

## Expected results

1. `task_07_control`: Run the builds and tests without Yeti. Keep the
   results as the control. A native check alone does not verify Yeti.
2. `task_07_cross_worktree`: In the Linux guest, run all tasks with an
   empty cache. Remove outputs before each replay. Expect hits in the
   same worktree and a second worktree at another path. Compare file
   names, bytes, modes and test results. A tag change must affect only
   the new graph snapshot. It must not change cache decisions.
3. `task_07_conflicts`: Reject a duplicate ID, a missing dependency on
   a prior writer and a second writer. Include the task IDs and path in
   conflict reports. Check each warning flag with a populated cache.
   Even the first task must bypass lookup. A new task from the warning
   run must miss on the next strict run. Reject stale writer evidence
   even with a warning flag.
4. `task_07_invalidation`: Change a child input, an absent file, a
   directory listing, the generator and the currency in separate runs.
   Compare each rebuild with a clean control. Check that the first
   worktree did not change and that independent tasks still hit.
5. `task_07_history`: Introduce a TypeScript error. Do not retry the
   compiler or start the cart test. Correct the input and retry manually.
   Clear the cache. Keep the failed and successful runs and the compiler
   diagnostic. Expect misses on the next build.
6. `task_07_template_error`: Run the Angular controls with and without
   RSS. Expect the same valid output and the same rejection of the
   invalid template. See [Angular heap measurements](#angular-heap-measurements).

Fail the check if tools, observation or the guest are unavailable. Report
the failed case. Correct the cause and repeat with fresh worktrees.
