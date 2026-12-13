#!/usr/bin/env bash
set -euo pipefail

name=$1
claude_dir=$2
runs=$3
shift 3
bin=/opt/bench
out=${BENCH_OUT:?}
home=$(mktemp -d)
mkdir -p "$home/codex" "$out"

read -r -a extra <<<"${BENCH_ENV:-}"
environment=(env -i "PATH=/usr/bin:/bin" "HOME=$home" "CODEX_HOME=$home/codex" "CLAUDE_CONFIG_DIR=$claude_dir" CCUSAGE_TELEMETRY_DISABLED=1 "${extra[@]}")

for label in base candidate; do
	"${environment[@]}" "$bin/$label" "$@" >"$out/$name-$label.json"
done
if ! cmp -s "$out/$name-base.json" "$out/$name-candidate.json"; then
	echo "::error::$name: base and candidate reports differ"
	exit 1
fi

for label in base candidate; do
	strace -f -c -o "$out/$name-$label-strace.txt" "${environment[@]}" "$bin/$label" "$@" >/dev/null
done
calls=$(awk '$NF == "total" { print $(NF - 2) }' "$out/$name-base-strace.txt")
threads() { awk '$NF ~ /^clone/ { sum += $4 } END { print sum + 0 }' "$out/$name-$1-strace.txt"; }

hyperfine -N --warmup 2 --runs "$runs" --export-json "$out/$name.json" \
	-n base "${environment[*]} $bin/base $*" \
	-n candidate "${environment[*]} $bin/candidate $*" >/dev/null

read -r base candidate < <(jq -r '[.results[].mean * 1000 | floor] | @tsv' "$out/$name.json")
line="| $name | $(nproc) | ${base} ms | ${candidate} ms | $(awk -v b="$base" -v c="$candidate" 'BEGIN { printf "%+.1f%%", (c - b) / b * 100 }') | $calls | threads $(threads base)/$(threads candidate) |"
echo "BENCH $line"
echo "$line" >>"$out/summary.md"
