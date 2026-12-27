# Working on Yeti CI

Follow the [root instructions](../../AGENTS.md). Start with
[CI-01](../../docs/specs/ci.md), the [wire API](proto/ci.proto)
and the [shared contract](src/ci_01_contract.rs).

Run `cargo test --locked -p yeti-ci --test ci_01_contract`. Check
the generated client and server with Rust 1.87 and the current toolchain.
The [build script](build.rs) compiles descriptors with `protox`.
Do not edit generated files. Report local checks and the
[Linux guest checks](../../docs/specs/ci.md#acceptance-checks) separately.
