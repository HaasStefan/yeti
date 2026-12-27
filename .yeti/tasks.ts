export default {
  version: 1,
  tasks: [
    {
      id: "rust:fmt",
      name: "Check Rust formatting",
      kind: "lint",
      command: [
        "rustfmt", "--check", "--edition", "2024",
        "benchmarks/src/lib.rs",
        "benchmarks/src/perf_01.rs",
        "packages/cli/src/main.rs",
        "packages/containers/src/lib.rs",
        "packages/daemon/src/lib.rs",
        "packages/daemon/src/main.rs",
        "packages/exchange/src/lib.rs",
        "packages/exchange/src/bin/yeti-guest.rs",
        "packages/protocol/src/lib.rs",
        "packages/task/src/lib.rs",
        "packages/task/src/main.rs",
        "packages/worktree/src/lib.rs"
      ]
    },
    {
      id: "dashboard:test",
      name: "Test the Task dashboard",
      kind: "test",
      command: [
        "node", "--test", "--experimental-test-isolation=none",
        "packages/task/web/tests/*.test.mjs"
      ]
    }
  ]
}
