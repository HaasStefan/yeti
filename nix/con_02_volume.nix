{ pkgs }:
let
  tools = [
    pkgs.coreutils
    pkgs.diffutils
    pkgs.e2fsprogs
    pkgs.util-linux
  ];
  prepare = pkgs.writeShellScript "yeti-prepare-volume" ''
    set -eu
    export PATH=${pkgs.lib.makeBinPath tools}
    disk=$1
    serial=$2
    bytes=$3
    cmdline=$4
    refuse() {
      echo "yeti-volume: $1" >&2
      exit 1
    }
    test "$serial" = yeti-data || refuse "Unexpected disk serial"
    [[ "$bytes" =~ ^[0-9]+$ ]] || refuse "Invalid disk size"
    gib=1073741824
    (( bytes >= 2*gib && bytes <= 256*gib && bytes % gib == 0 )) || refuse "Unsupported disk size"

    if type=$(blkid -p -s TYPE -o value "$disk"); then
      test "$type" = ext4 || refuse "Unexpected filesystem"
      test "$(blkid -p -s LABEL -o value "$disk")" = yeti-data || refuse "Unexpected volume label"
      e2fsck -p "$disk" || test "$?" = 1
    else
      test "$?" = 2 || refuse "Cannot identify volume"
      [[ " $cmdline " == *" yeti.initialize=1 "* ]] || refuse "Initialization not requested"
      cmp -n "$bytes" /dev/zero "$disk" || refuse "Volume is not blank"
      mkfs.ext4 -q -F -L yeti-data -E nodiscard "$disk"
    fi
  '';
in
{
  inherit prepare;
  test = pkgs.runCommand "con_02_volume" { nativeBuildInputs = tools; } ''
    size=2147483648
    truncate -s "$size" data
    refuse() {
      if ${prepare} data "$@"; then
        echo "Unexpectedly accepted data volume" >&2
        exit 1
      fi
    }
    refuse yeti-data "$size" "init=/init"
    refuse yeti-data "$size" "not-yeti.initialize=1"
    refuse yeti-store "$size" "yeti.initialize=1"
    refuse yeti-data 123 "yeti.initialize=1"
    printf x | dd of=data bs=1 seek=1048576 conv=notrunc
    refuse yeti-data "$size" "yeti.initialize=1"
    test "$(dd if=data bs=1 skip=1048576 count=1)" = x
    truncate -s 0 data
    truncate -s "$size" data
    ${prepare} data yeti-data "$size" "init=/init yeti.initialize=1"
    uuid=$(blkid -p -s UUID -o value data)
    ${prepare} data yeti-data "$size" "init=/init"
    ${prepare} data yeti-data "$size" "yeti.initialize=1"
    e2label data unknown
    refuse yeti-data "$size" "yeti.initialize=1"
    test "$(blkid -p -s UUID -o value data)" = "$uuid"
    touch "$out"
  '';
}
