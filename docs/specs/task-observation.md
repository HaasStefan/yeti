# TASK-04: Build dependency observation

[Feature map](../feature-map.md) · Implemented · [#38](https://github.com/HaasStefan/yeti/issues/38)

This is the guest contract for [file observation](task.md#file-observation).
It is not a result of the [optional experiment](observation.md). Do not
run the service or the probe on a host. The checks below need a dedicated
disposable NixOS virtual machine (VM).

## Trust boundary

Require the guest image marker `/etc/yeti/task-guest-v1` and a VM check. Start
`yeti-fspyd` as root in the guest. Use only `/run/yeti/fspy.sock`.
Accept one bounded request per connection. Check the kernel peer identity
on both ends. Require the guest agent (user and group 1001), its ready
registry record and its mounted private view. Do not accept a process ID,
mount source, probe, environment file or alternate endpoint.

Create a private mount namespace. Give the child a new root with
`/workspace`, read-only guest tools, `/dev/null` and private scratch
space. Do not expose service state, guest homes, host mounts, the network
or process files. Drop all groups and root privileges. Block privilege
gain. Use a fixed guest `PATH`, `HOME`, `TMPDIR`, `PWD` and `LC_ALL`.
Pass only explicit task variables in addition to these. Do not log their
values. Enforce CPU and memory maxima in a fresh Linux control group
(cgroup) before releasing the child.

Pin the selected ready overlay in the service namespace for the life
of the request. After creating a distinct private mount namespace,
verify that mount changes cannot propagate to the service. Release
only the inherited copies of other worktree overlays and their lower
mounts. Verify that none remain and that `/workspace` identifies the
pinned overlay. Stop before execution on any mismatch. Do not remove
mounts or files in the service namespace. An unrelated task must not
delay [worktree removal](overlay.md) until its command exits.

For `tgkill`, check the stopped caller's Linux thread group and target
membership. Permit signals only within that group. Do not permit
`kill`, `tkill` or signals to other processes.

Install a kernel syscall filter before execution. Return `ENOSYS` for
`clone3` and the three `io_uring` operations. Return `EAFNOSUPPORT` for
socket creation and `ENETUNREACH` for `connect`. Verify each denial.
Programs can fall back to observed synchronous file calls. A private
Unix socket pair can carry data between a task and its descendants.
It cannot connect to another process or service.

## CI-01 attempt cancellation

This extension supports [worker leases](ci.md#dispatch-and-leases).
It needs separate guest verification. The worker owns the lease clock.
It requests cancellation on revocation or expiry. A remote control
stream disconnect alone does not cancel a live lease.

Keep the ordinary version 1 request and reply unchanged. Read its JSON
request up to the write half-close. For a cancellable request, send a
zero byte, a four-byte big-endian length and one bounded version 2 JSON
request on the same authenticated local socket. Keep the write half
open. Its closure or loss of this local connection stops only this
request. Accept no further commands, target IDs, paths or signals.

Check for cancellation before launch. After launch, stop the complete
attempt cgroup, reap traced descendants and verify that `cgroup.events`
reports `populated 0`. Only then acknowledge the stop. A cancellation
before launch needs no cgroup. Cancellation returns no execution,
outputs or reusable evidence. If normal completion wins the race, the
worker must still discard its result after revocation. A lost reply
or unverified exit does not prove that capacity is free. Discard the
attempt view and never publish its partial writes.

For a failed cancellable request, return a bounded `fspy_` reason code
and a separate stop confirmation. A syscall reason can include the
syscall number and an error number. Never include paths, arguments,
environment values or task output in these codes. Confirm a stop only
before launch or after verifying that the attempt cgroup is empty.
A confirmed failure still cannot publish outputs. Treat unknown codes,
malformed replies and transport failures after submission as unconfirmed.

## Evidence

Use Linux child tracing from the first command through the last descendant.
Do not attach to an existing process. Resolve path arguments against the
stopped child's working directory or directory descriptor. Check syscall
results, including negative results. A missing path is not a denied read.
Use Aya to check file syscall entry and exit independently. Filter in the
kernel by the dedicated cgroup and user before collecting syscall numbers,
thread IDs or results. Do not collect argument strings with the kernel
probe. Match outcomes by thread and syscall. Reject loss, unmatched
events, unsupported operations and missing telemetry.

If `copy_file_range` returns `EBADF`, `EINVAL`, `ENOSYS`, `EOPNOTSUPP`
or `EXDEV`, it copied no bytes. Keep the observed opens. Do not infer a
read or write from that failed copy. Observe any fallback reads and
writes normally. Reject other errors for a workspace copy.

For a single-path `ENOENT` result, keep the missing path as an input.
If `open` with `O_CREAT`, `creat` or `mkdir` fails because the parent
is missing, keep the absent parent as an input too. A failed create
does not count as a write. If the task creates the directory and file
on retry, keep both initial absences and both final outputs. Reuse the
entry only when the initial absences match. Reject failed renames if
the observer cannot identify the missing operand.

Shells and Node.js can query terminal attributes on standard streams
and redirected files. Check the Linux 32-bit `ioctl` request number and
the kernel result. Accept `ENOTTY` for known terminal queries. Do not
record a failed terminal query as file access. Do not mount a terminal
or accept unknown device requests. Record successful byte-count queries
on workspace files as metadata checks.

Permit `mincore` to query page residency in the caller's own address
space. This advisory query does not change files or replace observation
of file opens. Shared file mappings remain unsupported.

Return normalized [observations](task-runtime.md#records) relative to
`/workspace`. Count successful read opens as inputs, even without a later
read. Include metadata probes, absent paths, enumeration, creation,
writes, replacements and deletions. Keep the input state before changes.
Check final changes against observed writers. Reject ambiguous paths,
unsupported links, special files, unsupported system calls and changes
without matching evidence. Do not infer access from a directory diff.
Stop on missing tools, attach failure or incomplete evidence. Discard
staged results, inspect the private view and rerun after correction.

## Initial implementation limits

Finish the preceding batch and all cache replays for the next batch.
Before launching any command, the [client](https://github.com/HaasStefan/yeti/blob/main/packages/task/src/task_04_spy.rs)
captures one immutable snapshot of regular files and directory entries
for all misses in the ready batch. It uses the
[cache digests](https://github.com/HaasStefan/yeti/blob/main/packages/task/src/task_05_cache.rs). Share this
snapshot across the workers. Do not walk the workspace again while
commands run. Recheck only the observed inputs and final outputs of each
task. A changed input invalidates the result. Unrelated writes must not
invalidate it. Take a fresh snapshot for each subsequent batch.
The task writes directly in the ready view. Failure does not roll those
changes back. Do not retry a partial write. Inspect or replace the view.

The [guest service](https://github.com/HaasStefan/yeti/blob/main/packages/fspy/src/task_04.rs) supports native
64-bit x86 and Arm syscall interfaces. It uses `PTRACE_TRACEME` in its
own child and an [Aya probe](https://github.com/HaasStefan/yeti/blob/main/packages/fspy/probe/src/main.rs)
on `raw_syscalls`. This is not a general-purpose debugger. The service
does not accept a tracing target. It records no syscall arguments in
the probe. The child cannot open the service socket. It has no `/proc`
mount. Tools that require it can fail.

Set `PATH` to `/run/current-system/sw/bin`. The polyglot guest needs
`node`, `rustc` and `cc` there. The Nix compiler wrapper executes the
compiler in `/nix/store`. The pinned Rust compiler can locate its sysroot
from its driver library. Do not mount guest process files to provide
`/proc/self/exe`.

Use regular files and directories. Do not use links, device operations,
shared file mappings, `io_uring` or directory moves with untracked
children. The service treats a successful create or truncate open as a
possible write. It does not distinguish unchanged bytes from a rewrite.
The request limit is 256 KiB. The task output limit is 1 MiB per stream.
The service withholds a stream that contains an explicit nonempty
environment value. The observation limits are 100,000 workspace events
and 8 MiB of combined names. Exceeding a limit stops the run.

## Guest checks

The [KVM job on test merge `ebb47dc`](https://github.com/HaasStefan/yeti/actions/runs/52159091222/job/161287533392)
passed `task_04_aya_observations` with the real Aya probe. All three
[guest tests](https://github.com/HaasStefan/yeti/blob/6c5c3aa87c7fad8e9cf708a68cef27f6cec6afdb/packages/task/tests/task_04_spy.rs)
passed: descendant access, concurrent writers and
`task_04_samples_running_guest_cgroup`. The VM rejected a second user.
`task_04_incomplete_observation` stopped the build with an invalid probe.
These results apply to the x86-64 guest and the tested operations.

Run [task_04_observes_guest_descendants](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_04_spy.rs)
in a fresh ready view with the [guest test](https://github.com/HaasStefan/yeti/blob/main/nix/task_07_vm.py).
Expect the child to read an input, probe a missing name, list a directory,
create a file and remove another. Compare the normalized operations and
final bytes.

Run [task_04_concurrent_independent_writers_recheck_inputs](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_04_spy.rs).
Start two independent tasks that read separate inputs and write separate
outputs at the same time. Change one input and remove both outputs.
Expect a miss for the changed task and a hit for the other.

Run `task_04_cancel_waits_for_guest_descendants` and
`task_04_control_disconnect_stops_only_its_request` with the same
[guest tests](https://github.com/HaasStefan/yeti/blob/main/packages/task/tests/task_04_spy.rs).
Cancel after a child starts. Check that it cannot complete a delayed
write and that the worker receives no execution. Drop the local
connection on another attempt. Check that an independent command
can still finish. The CI-01 cancellation checks are not covered by
the earlier KVM result.

### Additional acceptance cases

In [task_04_unrelated_view_retirement](https://github.com/HaasStefan/yeti/blob/main/nix/task_07_vm.py),
create two ready views before starting a long task in the first view.
Remove the unused second view while the task runs. Expect immediate
retirement without recovery and a successful read from the first view.
This regression needs separate guest verification.

Check a second user and an unrelated process. Neither can contribute
events. Remove the probe, deny attachment and exceed observation bounds
separately. Each run must fail without cache publication. Test memory
pressure with and without writes. Only retry after a confirmed resource
failure with no partial changes. The guest job above does not establish
all these cases.
