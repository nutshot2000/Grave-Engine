#!/usr/bin/env bash
# Every test, several test programs at a time (about a minute, not several).
# Anything that fails is run again by itself, so tests that only trip over
# each other don't look like real failures. Logs: target/test-logs/.
cd "$(dirname "$0")/.." || exit 1
logs=target/test-logs
mkdir -p "$logs"
rm -f "$logs"/*.log "$logs"/*.time
cargo test --release --no-run > "$logs/build.log" 2>&1 || { cat "$logs/build.log"; exit 1; }
grep -oE '\([^)]*deps[^)]*\)' "$logs/build.log" | tr -d '()' | tr '\\' '/' > "$logs/programs.txt"
# Slowest first (as of last time), so none is left running alone at the end.
times=target/test-times.txt
touch "$times"
awk -v times="$times" 'FILENAME==times {t[$2]=$1; next} {n=$0; sub(/.*\//,"",n); sub(/-[0-9a-f]+(\.exe)?$/,"",n); print (n in t ? t[n] : 5), $0}' "$times" "$logs/programs.txt" | sort -rn | cut -d' ' -f2- > "$logs/order.txt"
cores=$(nproc 2>/dev/null || echo 4)
export logs each=$(( cores / 4 > 0 ? cores / 4 : 1 ))
one() { n=$(basename "$1" .exe); s=$SECONDS; "$1" --test-threads="$each" > "$logs/$n.log" 2>&1 || echo "$1"; echo "$((SECONDS - s)) ${n%-*}" > "$logs/$n.time"; }
export -f one
failed=$(xargs -P 4 -I{} bash -c 'one "{}"' < "$logs/order.txt")
cat "$logs"/*.time > "$times"
bad=0
for p in $failed; do
  echo "Again, by itself: $(basename "$p")"
  "$p" --test-threads="$each" > "$logs/$(basename "$p" .exe).log" 2>&1 || { bad=1; grep -A4 -E 'panicked|FAILED' "$logs/$(basename "$p" .exe).log"; }
done
cat "$logs"/*.log | awk '/^test result/ {p+=$4; f+=$6} END {print p " tests passed, " f " failed"}'
ran=$(ls "$logs"/*.time | wc -l); want=$(wc -l < "$logs/programs.txt")
if [ "$want" -eq 0 ] || [ "$ran" -ne "$want" ]; then echo "PROBLEM: only $ran of $want test programs ran"; bad=1; fi
exit $bad
