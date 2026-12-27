# Native container checks

Read [CON-05](../../docs/specs/containers.md#con-05-platform-verification)
and [#33](https://github.com/HaasStefan/yeti/issues/33).
The [workflow](../../.github/workflows/containers.yml) runs
[`con_05_native_lifecycle`](con_05.rs) in a separate Cargo workspace.

From the repository root, run `cargo build --locked -p yeti-cli`.
Set `YETI_TEST_IMAGE` to an absolute path to the extracted guest,
`YETI_TEST_ARCH` to `x86_64` or `aarch64`, and `YETI_TEST_ACCEL` to
`kvm`, `hvf`, `whpx` or explicitly `tcg` for software emulation.
Run `cargo test --locked --manifest-path tests/containers/Cargo.toml --test con_05 -- --nocapture`.
To compile without booting a guest, replace `-- --nocapture` with `--no-run`.

Check `target/con-05-*/events.jsonl` for the test result details.
On Linux, check `kvmAccess` after each launch. CI runs the test as the
runner user with the `kvm` group. Check `target/versions.txt` in the
workflow artifacts for the Git, QEMU and OpenSSH versions.
After a local failure, check for running guests before removing the test directory.
Do not publish the private `home` directory or raw VM logs.
