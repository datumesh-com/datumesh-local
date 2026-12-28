#!/bin/bash
# How the two homes beside this script were made, by the RELEASED 0.7.2 (datumesh-0.7.2-x86_64-unknown-linux-musl, its sha256 checked):
#   docker run --rm --network none -v <dir>:/w python:3.13-slim bash /w/make.sh        with the binary at <dir>/datumesh
# Their host is laptop.invalid, as a machine never trusts a key of its own host. Their keys were made for them alone.
#   no-tx/  rows published without a `tx`, some of them corrected or withdrawn, beside rows that have one: what 0.7.2 leaves out.
#   tx/     the same functions, every row with a `tx`; bundle.json is what 0.7.2 exported of it.
set -e
N='{"type":"number","unit":"1"}'
S='{"type":"string","valid":false}'
now() { sleep 0.05; date -u +%Y-%m-%dT%H:%M:%S.%6NZ; }
home() { # name
  DM="/w/datumesh --home /w/$1 --offline"
  $DM key >/dev/null 2>&1
  python3 - "/w/$1/config.json" <<'P'
import re, sys
p = sys.argv[1]
s = re.sub(r'\n\s*"host"\s*:\s*"[^"]*",?', '', open(p).read())
i = s.index("\n{") + 2
open(p, "w").write(s[:i] + '\n  "host": "laptop.invalid",' + s[i:])
P
  rm -f /w/$1/store* /w/$1/index* /w/$1/machine.key
  $DM define local/amount --stored --signature "{\"args\":{\"id\":$S},\"order\":[\"id\"],\"returns\":$N}"
  $DM define local/line --stored --signature "{\"args\":{\"doc\":$S,\"no\":$S},\"order\":[\"doc\",\"no\"],\"returns\":$N}"
  $DM define local/level --stored --signature "{\"args\":{},\"order\":[],\"returns\":$N}"
  for f in 'total sum(laptop.invalid/amount(id: *))' 'lines sum(laptop.invalid/line(doc: *, no: *))' 'twice laptop.invalid/level() * 2'; do
    $DM define "local/${f%% *}" --formula "${f#* }" --signature "{\"args\":{},\"order\":[],\"returns\":$N}"
  done
}
arg() { echo "\"$1\":{\"type\":\"string\",\"value\":\"$2\"}"; }
num() { echo "\"value\":{\"type\":\"number\",\"value\":\"$1\"}"; }
GONE='"withdrawn":"Recorded in error."'
row() { # function, arguments, outcome, and "tx" for a line that has one
  local t=""
  if [ "$4" = tx ]; then local i; i=$(now); t="\"tx\":\"$i\",\"asof\":\"$i\","; fi
  echo "{$t\"cell\":{\"fn\":\"local/$1\",\"args\":{$2}},$3,\"licence\":\"CC0-1.0\",\"summary\":\"Synthetic test data.\"}" > /tmp/row.jsonl
  $DM publish /tmp/row.jsonl
}
ask() { for f in total lines twice; do $DM get "local/$f()" 2>/dev/null | grep -o '"value":"[^"]*"}' ; done; }

home no-tx
row amount "$(arg id a)" "$(num 10)" tx
row amount "$(arg id b)" "$(num 5)"
row amount "$(arg id c)" "$(num 7)"
row amount "$(arg id f)" "$(num 1)" tx
row line "$(arg doc x),$(arg no 1)" "$(num 4)"
row line "$(arg doc x),$(arg no 2)" "$(num 8)" tx
row level "" "$(num 3)"
ask
row amount "$(arg id b)" "$(num 6)"
row amount "$(arg id f)" "$(num 2)"
row amount "$(arg id d)" "$(num 100)"
row amount "$(arg id d)" "$GONE"
ask

home tx
row amount "$(arg id a)" "$(num 10)" tx
row amount "$(arg id b)" "$(num 5)" tx
row line "$(arg doc x),$(arg no 1)" "$(num 4)" tx
row line "$(arg doc x),$(arg no 2)" "$(num 8)" tx
row level "" "$(num 3)" tx
ask
row amount "$(arg id b)" "$(num 6)" tx
ask
$DM export --out /w/tx/bundle.json
$DM --version
