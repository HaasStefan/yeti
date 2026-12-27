{
  lib,
  runCommand,
  fetchurl
}:
let
  lock = builtins.readFile ./workspace/pnpm-lock.yaml;
  resolutions = builtins.filter builtins.isList (
    builtins.split "resolution: [{]integrity: (sha512-[A-Za-z0-9+/=]+), tarball: (https://registry[.]npmjs[.]org/([A-Za-z0-9@./_-]+)/-/([A-Za-z0-9._-]+[.]tgz))[}]" lock
  );
  nested = {
    "convert-source-map-2.0.0.tgz" = "@babel/core";
    "semver-7.8.6.tgz" = "@angular/compiler-cli";
    "string-width-8.3.0.tgz" = "yargs";
  };
  unpack =
    entry:
    let
      tarball = fetchurl {
        hash = builtins.elemAt entry 0;
        url = builtins.elemAt entry 1;
      };
      name = builtins.elemAt entry 2;
      file = builtins.elemAt entry 3;
      parent = lib.optionalString (nested ? ${file}) "${nested.${file}}/node_modules/";
      dest = lib.escapeShellArg "node_modules/${parent}${name}";
    in
    ''
      test ! -f ${dest}/package.json
      mkdir -p ${dest}
      tar -xzf ${tarball} --strip-components=1 -C ${dest}
    '';
in
assert builtins.length resolutions == builtins.length (lib.splitString "resolution:" lock) - 1;
runCommand "task_07_fixtures" { } ''
  mkdir -p "$out"
  cp ${./task_07.mjs} "$out/task_07.mjs"
  cp -r ${./workspace} "$out/workspace"
  cd "$out/workspace"
  chmod u+w .
  ${lib.concatMapStrings unpack resolutions}
''
