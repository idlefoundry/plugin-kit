#!/usr/bin/env bash
set -euo pipefail

kit=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
repos=${PLUGIN_REPOS:-"$HOME/Code"}
main=bc57597bfd9239f1ed9d8b22435ece9c53556a77
queue=crates/plugin-kit-queue/src/lib.rs
scratch=$(mktemp -d "$kit/.queue-proof-XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

git -C "$kit" show "$main:$queue" > "$scratch/queue.rs"
nice rustc --edition=2024 --test "$scratch/queue.rs" -o "$scratch/queue-tests"
echo "plugin-kit main $main"
timeout 10 "$scratch/queue-tests" --test-threads=1

nice rustc --edition=2024 --crate-type=rlib --crate-name=plugin_kit_queue \
    "$scratch/queue.rs" -o "$scratch/libplugin_kit_queue.rlib"

check_consumer() {
    local repo=$1 revision=$2 pin=$3 source=$4
    git -C "$kit" diff --exit-code "$pin" "$main" -- "$queue"
    git -C "$repos/$repo" show "$revision:$source" > "$scratch/local_notes.rs"
    nice rustc --edition=2024 --test -A dead_code \
        --extern "plugin_kit_queue=$scratch/libplugin_kit_queue.rlib" \
        "$scratch/local_notes.rs" -o "$scratch/local-notes-tests"
    echo "$repo $revision, kit $pin matches main queue source"
    timeout 10 "$scratch/local-notes-tests" --test-threads=1
}

check_consumer ca-72 bd7f5ad8082c73f67ca5702effa574dd42316102 \
    91faf69ae98045b9c1d3b4846c7831262353be98 crates/ca72-plugin/src/local_notes.rs
check_consumer ca-74 34f039007e069b685db2d9465f1503468d4defdc \
    41eb9d15095884d9658d2da717d8bcdfda1fc21a crates/ca74-plugin/src/local_notes.rs
