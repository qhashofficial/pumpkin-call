#!/bin/sh
# Writes the MIR of all crates of Pumpkin's server to <out>/<commit>/<crate>.mir:
#
#   scripts/mir.sh <checkout of Pumpkin> <out>
#
# This runs `cargo check` of the server, and cargo runs this script again as the compiler of each
# crate of the workspace. More arguments go to cargo.
set -eu

if [ -z "${PUMPKIN_MIR:-}" ]; then
  self=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
  checkout=$1
  mkdir -p "$2"
  out=$(cd "$2" && pwd)/$(git -C "$checkout" rev-parse HEAD)
  shift 2
  # It gets its name when all crates are in it.
  PUMPKIN_MIR=$out.part
  rm -rf "$out" "$PUMPKIN_MIR"
  mkdir "$PUMPKIN_MIR"
  # Under a new path cargo runs it for every crate, also for those that it has compiled before.
  link=$(mktemp -d)
  trap 'rm -r "$link"' EXIT
  ln -s "$self" "$link/mir.sh"
  # The compiler needs more than its usual stack for the largest matches in pumpkin-data.
  export PUMPKIN_MIR RUSTC_WORKSPACE_WRAPPER="$link/mir.sh" CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864
  cd "$checkout"
  cargo check --package pumpkin --bin pumpkin --locked "$@"
  mv "$PUMPKIN_MIR" "$out"
  exit
fi

# Only the code of the server, which a check does not link: no macros, no build scripts, no crate
# that is built for them as well, and no question about the compiler.
name=
[ "${2:-}" != --crate-name ] || name=$3
case "$name $*" in
  " "* | *",link "*) exec "$@" ;;
esac

# This comes first, because cargo goes on with other crates when the usual run writes its files.
mir=$PUMPKIN_MIR/$CARGO_PKG_NAME.mir
new=$mir.new log=$mir.log code=0
# With whole paths `Instant::now` of the standard library can't be taken for one of Pumpkin.
RUSTC_BOOTSTRAP=1 "$@" --emit=mir="$new" -Zmir-include-spans=yes -Zmir-opt-level=0 \
  -Zinline-mir=no -Ztrim-diagnostic-paths=no 2> "$log" || code=$?
"$@"

# With the file written, the compiler looks for the MIR of functions in dependencies, which a
# check does not make. Only these errors may be there, and their sum.
if [ "$code" -ne 0 ]; then
  start='^{".message_type":"diagnostic","message":"'
  missing=$(grep -c "${start}missing optimized MIR for " "$log" || true)
  sum=$(grep -c "${start}aborting due to .*\"level\":\"error\"" "$log" || true)
  errors=$(grep "$start" "$log" | grep -c '"level":"error","spans"' || true)
  if [ "$code" -ne 1 ] || [ "$missing" -eq 0 ] || [ "$errors" -ne $((missing + sum)) ]; then
    echo "error: no MIR of $name, the compiler ended with $code" >&2
    cat "$log" >&2
    exit 1
  fi
fi
# The file is not cut off if its last line is whole and not inside of a function.
if [ -n "$(tail -c 1 "$new")" ] || ! tail -n 1 "$new" | grep -v '{$' | grep -q '^[^ ]'; then
  echo "error: the MIR of $name is cut off" >&2
  exit 1
fi
rm "$log"
# A program can have a library with the same name, which comes first.
if [ -e "$mir" ]; then
  cat "$new" >> "$mir"
  rm "$new"
else
  mv "$new" "$mir"
fi
