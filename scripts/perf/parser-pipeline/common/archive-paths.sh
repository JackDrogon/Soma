#!/usr/bin/env bash
# Shared archive paths; measurements must never write over the retained evidence.
archive_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
root=$(git -C "$archive_dir" rev-parse --show-toplevel)
output_root=${PARSER_PERF_OUT:-$root/_ref/tmp/parser-perf}
lock_dir=$root/_ref/tmp

archive_output() {
    local requested=$1 name=$2 resolved
    [[ $requested != - ]] || requested="$output_root/$name"
    resolved=$(realpath -m -- "$requested")
    case "$resolved/" in
        "$archive_dir/"*) printf 'TRACE archive FAILED output is retained evidence: %s\n' "$resolved" >&2; return 1 ;;
    esac
    printf '%s\n' "$resolved"
}
