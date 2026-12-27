# Yeti Containers

Read the [host lifecycle specification](../../docs/specs/containers.md#con-03-host-lifecycle)
and the [feature map](../../docs/feature-map.md). Start in
[con_03_host.rs](src/con_03_host.rs). Check changes to disk creation,
key pinning and shutdown in the [host tests](tests/con_03_host.rs).

Run `cargo test -p yeti-containers`. Use the
[platform checks](../../docs/specs/containers.md#con-05-platform-verification)
for native QEMU runs. Do not count simulated guests as platform results.
