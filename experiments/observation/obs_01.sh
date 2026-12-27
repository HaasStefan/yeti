set -euo pipefail

test "$(uname -sm)" = "Linux x86_64"
test -c /dev/kvm && test -r /dev/kvm && test -w /dev/kvm || {
  echo "OBS-01 requires a Linux KVM builder with read and write access to /dev/kvm." >&2
  exit 1
}

export CARGO_TARGET_DIR="$PWD/target/obs_01"
export TMPDIR="$CARGO_TARGET_DIR/tmp"
mkdir -p "$TMPDIR"
export RUSTUP_TOOLCHAIN=nightly-2026-03-05
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src
rustc -Vv
cargo install --locked --version 0.10.3 bpf-linker --root "$CARGO_TARGET_DIR/tools"
export PATH="$CARGO_TARGET_DIR/tools/bin:$PATH"
AYA_BPF_TARGET_ARCH=x86_64 cargo build --locked --release -Z build-std=core \
  --manifest-path experiments/observation/Cargo.toml -p obs_01_probe --target bpfel-unknown-none
sha256sum "$CARGO_TARGET_DIR/bpfel-unknown-none/release/obs_01_probe"
git rev-parse HEAD
nix --version
nix flake metadata --no-update-lock-file
nix build --no-update-lock-file --impure --no-link -L -f nix/obs_01_vm.nix
