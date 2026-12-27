# eBPF observation

Did a process try to change a file? Did Linux let it open the file?
Did the contents change? Each question needs different evidence.

Linux can run a small **eBPF** program at a **tracepoint**, a place
in the kernel where you can observe an event. For example, `openat`
is a system call that asks Linux to open a file. An entry tracepoint
can show the request. An exit tracepoint can show the result.

## Read two example calls

These are example events, not output from Yeti. Each row pairs the
entry and exit of one `openat` call from the same thread. Both calls
request write access (`O_WRONLY`). Which file changed?

| Path at entry | Result at exit |
| --- | --- |
| `/base/port` | `-EROFS` (read-only filesystem) |
| `/view/port` | `4` |

**Expected result:** You cannot tell which file changed. Linux refused
the first request. The second returned a **file descriptor**, the number
the process can use to write to the file. The process could close it
without writing. Compare the file contents before and after the test
to check for a change.

## Yeti research

The proposed [observation test](../specs/observation.md) will compare
the same operations with tracing off and on in a [disposable NixOS VM](./nixos.md).
A trace can miss events. An empty trace does not prove that no process
wrote to a file.

Read-only mounts and access permissions must protect the sealed base
even if the observer never starts.

References: [Linux BPF documentation](https://docs.kernel.org/bpf/),
[kernel tracepoints](https://docs.kernel.org/trace/tracepoints.html)
and [openat(2)](https://man7.org/linux/man-pages/man2/open.2.html).

Next: Use the [feature map](../feature-map.md) to find the planned
checks for each part of the design.
