{ rustPlatform, yeti }:
rustPlatform.buildRustPackage {
  pname = "task_06_schedule";
  inherit (yeti) src version;
  cargoLock.lockFile = ../Cargo.lock;
  dontCargoUseSystemLibs = true;
  buildPhase = ''
    runHook preBuild
    set -o pipefail
    cargo test --release --locked -p yeti-task --test task_06_schedule task_06_exhaustive -- --nocapture \
      2>&1 | tee verification.log
    grep -F 'test task_06_exhaustive_four ... ok' verification.log
    runHook postBuild
  '';
  doCheck = false;
  installPhase = ''
    runHook preInstall
    install -Dm444 verification.log "$out/verification.log"
    runHook postInstall
  '';
}
