set -e
DM="$1 --home /w/home --offline"
T='{"args":{"id":{"type":"string","valid":false}},"order":["id"],"returns":'
D='{"args":{"d":{"type":"date","valid":false}},"order":["d"],"returns":'
N='{"type":"number","unit":"1"}'
C='{"type":"number","unit":"count"}'
now() { sleep 0.3; date -u +%Y-%m-%dT%H:%M:%S.%6NZ; sleep 0.3; }
day() { echo "{\"cell\":{\"fn\":\"local/date\",\"args\":{\"id\":{\"type\":\"string\",\"value\":\"$1\"}}},\"value\":{\"type\":\"date\",\"value\":\"$2\"},\"licence\":\"CC0-1.0\",\"summary\":\"Synthetic test data.\"}"; }
amount() { echo "{\"cell\":{\"fn\":\"local/amount\",\"args\":{\"id\":{\"type\":\"string\",\"value\":\"$1\"}}},\"value\":{\"type\":\"number\",\"value\":\"$2\"},\"licence\":\"CC0-1.0\",\"summary\":\"Synthetic test data.\"}"; }
$DM define local/date --stored --signature "$T\"date\"}"
$DM define local/amount --stored --signature "$T$N}"
$DM define local/n_all --formula 'count(filter(local.invalid/date(id: *), x -> x = d))' --signature "$D$C}"
$DM define local/total_all --formula 'sum(for_each(local.invalid/amount(id: *), filter(local.invalid/date(id: *), x -> x = d)))' --signature "$D$N}" || echo "NO for_each in 0.7.2"
$DM define local/named --formula 'if where > 1 then where else -where' --signature '{"args":{"where":{"type":"number","unit":"1","valid":false}},"order":["where"],"returns":{"type":"number","unit":"1"}}'
$DM define local/named_let --formula 'let where = local.invalid/amount(id: id) in where * 2' --signature "$T$N}"
$DM define local/named_lambda --formula 'sum(map(local.invalid/amount(id: *), where -> where)) * k' --signature '{"args":{"k":{"type":"number","unit":"1","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}'
ask() { for d in 01 02 03; do $DM get "local/n_all(d: 2026-03-$d)" 2>/dev/null | grep -o '"value":"[^"]*"}*' | tail -1; done; }
{ day a 2026-03-01; day b 2026-03-01; day c 2026-03-02; amount a 10; amount b 5; amount c 7; } > /w/1.jsonl; $DM publish /w/1.jsonl
echo ASKED1; ask
$DM get 'local/named(where: -3)'; $DM get 'local/named_let(id: "a")'; $DM get 'local/named_lambda(k: 1)'
echo BEFORE_MOVE $(now)
day a 2026-03-02 > /w/2.jsonl; $DM publish /w/2.jsonl
echo ASKED2; ask
echo BEFORE_WITHDRAWAL $(now)
echo '{"cell":{"fn":"local/date","args":{"id":{"type":"string","value":"c"}}},"licence":"CC0-1.0","summary":"Synthetic test data.","withdrawn":"Recorded in error."}' > /w/3.jsonl; $DM publish /w/3.jsonl
{ day d 2026-03-03; amount d 4; } > /w/4.jsonl; $DM publish /w/4.jsonl
echo ASKED3; ask
$DM --version || true
