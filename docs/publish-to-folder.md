<!--
This walkthrough is a test: tests/files_agent_example.rs runs every ```sh block below, in order, in an empty
directory, against a loopback static server in place of the real host (127.0.0.1:8000 becomes the server's port),
and checks each ```text block against the output of the ```sh block just before it: every line of the text block
matches a line of the output, `...` matching any text. Blocks marked ```sh no-run are shown, not run. The block
marked ```sh install is not run by that test: the test checks that it installs the trial build, and CI's install-line
job runs it. Keep it so: if the command changes, this page fails its test until it says what the command does.
-->

# Publish signed cells from a folder of plain files

To publish a table (a CSV file or a database table), use `datumesh import-table`: one command reads the table, signs
one cell per row with a key it makes for you, and writes a folder that any web server can serve at your domain: GitHub
Pages, Netlify, Cloudflare Pages, S3 behind a CDN, or nginx with a directory. For lines you write yourself,
`datumesh publish --to-folder` does the same from publish lines (step 4). You need no database and no mesh program.
A reader with the `datumesh` command reads a cell from it and verifies the signature with your key document alone
(SPEC.md 9.10, "Hosts of plain files").

This page goes from nothing to a verified read in ten steps. It uses `example.org`; in its place, use the domain where
the folder will be served, your own domain.
The files layout is provisional: a later release will ask you to write the folder again.
Steps 7 and 8 are a dry run on your own machine; step 10 is the real thing.

## 1. Install the command, and keep everything of this walkthrough in one place

Until files publishing is released, it is in the trial build of the `datumesh` command:

```sh install
cargo install --git https://github.com/datumesh-com/datumesh --branch files-publishing datumesh
```

The command keeps its configuration, its keys and what it has read in its home. One folder for this walkthrough keeps
your usual home out of it:

```sh
export DATUMESH_HOME="$PWD/datumesh-home"
```

**Where the key lives.** The first run for a domain makes its Ed25519 key at `$DATUMESH_HOME/keys/<domain>.key` (mode
0600) and says so on stderr; it is never printed and never written into the folder. Keep it secret and back it up: it
is what makes your cells yours. Keep it out of the folder you publish: both commands refuse a key that is inside the
folder (`E_KEY_IN_FOLDER`: it would be published with the folder), whether it is the home's key, `--signing-key` or
its old name `--key`.

## 2. Publish a table with `import-table`

A CSV file whose first line names its columns: here the mean sea level at three stations, as another body published it.
The command asks whose data it is: `--relayed-from <name> <url>` for a table taken from another body (its DNS name and
the `https://` address it was taken from), or `--own` for your own data. The name is the DNS name of the body that publishes the data, not the site that hosts the file: data in a GitHub
repository is named after its owner, as in `--relayed-from tidewater-survey.example https://forge.example/tidewater/harbour-levels`.
A body known on a code-hosting site only by a short owner name (`tidewater`) has a DNS name too: it is the address of
the body's own website, which is where the body says who it is (its home page, or the footer of its pages): write that name, not the owner name.
`--retrieved` is required with `--relayed-from`: it says when you fetched the data from the source, and is written on every
cell's source. Give an instant (`2025-03-14T09:30:00Z`), a date (`2025-03-14`, written as midnight UTC) or `now` (the time
of the run). Each row becomes a cell: `--key` maps a column
to an argument of the function (its type after a colon), `--value` is the column of the value, `--unit` its unit.

```sh
cat > levels.csv <<'EOF'
station,obs_month,level_mm
Aberlady,2024-12,6921
Brightwater,2024-12,7004
Carrowmore,2024-12,6877
EOF
datumesh import-table levels.csv --relayed-from tidewater-survey.example https://forge.example/tidewater/harbour-levels --retrieved 2025-03-14 --function quayside.example/harbour/mean_level --key station=station:string --key month=obs_month:month --value level_mm --unit mm --licence CC-BY-4.0 --summary "Mean sea level in mm, as relayed from the Tidewater Survey." --to-folder data-site
```

```text
...
```

`--retrieved 2025-03-14` is written on every cell's source as `2025-03-14T00:00:00.000000Z`: a date is midnight UTC.

The function (`--function`) is a name under your domain: the host (a DNS name), a `/`, then segments, and the last
segment, the function itself, must be a name: lowercase a-z and 0-9, words joined by single `_`, starting with a
letter. `quayside.example/harbour/mean-level` is refused with `E_CANON_NAME`, because `"mean-level"` has a
`-`; write `quayside.example/harbour/mean_level`.

The same command reads a database: `sqlite:<file>` with `--query` (a read-only SELECT), or `postgres://...`. This one is
your own data, a table of the area of woodland planted each year, with a year as an argument (`--key year=year:year`):

```sh no-run
datumesh import-table sqlite:woodland.db --query "SELECT district, year, planted_ha FROM planting" --own --function data.example.org/woodland/planted_area --key district=district:string --key year=year:year --value planted_ha --unit ha --licence CC-BY-4.0 --summary "Woodland planted each year, in hectares, by example.org." --to-folder data-site
```

A text table imports the same way (the return is the type name `string`, not a number): one line,

```
datumesh import-table status.csv --own --function example.org/tickets/status --key id=id:integer --value status:string --licence CC-BY-4.0 --summary "Ticket status." --publish
```

A text table has a text column as its value: `--value status:string`, or `--value status` with no type and no `--unit`
when the values are not all numbers (since 0.7.1). The input is a CSV file whose first line names the columns:

```
id,status
1,open
2,closed
```

`--licence`, `--summary` and the choice `--own | --relayed-from <name> <url>` are required (a `--map` mapping file may
supply the licence and the summary). A `--value` with no `:<type>` and no `--unit` whose values are not all numbers is
taken as text, and the command says so on stderr; a numeric column with no unit is still refused. That reading takes
every row (up to the row limit, or `--limit`) before the import starts, chunked or not.

A `--key` with no type (`--key year=year`) is inferred from the column's values (a month, a date, a year, an integer,
else a string), and the command says on stderr which type it took; write the type to set it. The folder's receipts are
checked after writing (the `checked ...` line of stderr, step 5). `datumesh import-table --help` lists every flag.

## 3. The types of an argument

Each argument of a function has a type, and a `--key` or a signature writes it:

- `string`: any text.
- `date`: a day, `YYYY-MM-DD`, for example `2026-10-02`.
- `boolean`: `true` or `false`.
- `integer`: a whole number, `-?(0|[1-9][0-9]*)`: `42`, not `042` or `+42`.
- `year`: four digits, `0001` to `9999`: `2021`.
- `month`: `YYYY-MM`, for example `2024-03`.

A number is written in its canonical spelling (`12`, not `12.0`, and `0.021`, not `0.0210`: `E_CANON_NUMBER`, which `publish` raises); `import-table` writes the canonical form for you.

## 4. Write the publish lines yourself

When your data is not a table, write publish lines: one JSON object per line. A function (its name under your domain,
its signature and the instant it is bound from), the catalogue's text for it, and its stored cells (arguments, value,
a licence and a summary). It is the format `datumesh publish` and `datumesh-mesh publish-stored` read. A cell line
needs no `tx` and no `asof`: both default to now, the clock of the run (`asof` to its `tx`, as 8.2 rule 1 says), which
is what you want for data you publish as you record it. What `bound`, `tx` and `asof` mean, and how to set other
instants, is step 9.

```sh
cat > lines.jsonl <<'EOF'
{"bound": "2026-09-01T00:00:00.000000Z", "function": "example.org/fx/rate", "signature": {"args": {"base": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote", "date"], "returns": {"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}}}
{"catalog": "example.org/fx/rate", "kind": "function", "label": "reference exchange rate", "description": "Units of quote per unit of base, as published by example.org."}
{"cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-01"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-01, by example.org.", "value": {"type": "number", "value": "1.1695"}}
{"cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-02"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-02, by example.org.", "value": {"type": "number", "value": "1.1622"}}
{"cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-03"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-03, by example.org.", "value": {"type": "number", "value": "1.1554"}}
EOF
```

## 5. Publish to a folder, and check it

`publish --to-folder` needs `--own` (the data is yours), or a `source` on every cell line (the relay form that
`import-table --relayed-from` writes); else it refuses with `E_ORIGIN_UNDECLARED` and writes nothing.

```sh
datumesh publish --to-folder site --host example.org --own lines.jsonl
```

```text
{"added":[".nojekyll",".well-known/datumesh-files.json",".well-known/datumesh.json","README.txt","_headers","bindings/example.org/fx/rate.json","catalog.json",...],"cells":"3","changed":[],"folder":"site","functions":"1","host":"example.org","key":".../datumesh-home/keys/example.org.key","versions":"3"}
made a key for example.org...
checked site: 3 of 3 receipts verify against its key document
```

A refused publish leaves the previous state answering: it exits 1 and writes nothing to the folder, so a reader keeps getting the cells of the last good run.

The first run made your key. The next run uses it again, and reads the folder back to add to it: give it only your new
lines. It never changes a file it wrote before except the index files, which only grow. Both commands check the folder
after writing, every receipt of it. `datumesh check-folder` checks a folder at any time, on disk, without serving it and with no network:

```sh
datumesh check-folder site
```

```text
{"descriptors":"1","folder":"site","host":"example.org","receipts":"3","verified":"3"}
checked site: 3 of 3 receipts verify against its key document
```

It exits 1 and names the file and the code of each receipt that does not verify.

## 6. Look at what was written

```sh
find site -type f | LC_ALL=C sort
```

```text
site/.nojekyll
site/.well-known/datumesh-files.json
site/.well-known/datumesh.json
site/README.txt
site/_headers
site/bindings/example.org/fx/rate.json
site/catalog.json
site/descriptors/....json
site/members/example.org/fx/rate.json
site/receipts/....json
site/versions/....json
```

- `.well-known/datumesh.json` is your key document: your public key. `.well-known/datumesh-files.json` says where
  everything else is.
- `receipts/` holds a signed receipt per cell version, named by its hash, and `descriptors/` the function, named by
  its hash. These never change: cache them for ever.
- `bindings/`, `versions/`, `members/` and `catalog.json` are the index files: which function a name is bound to, the
  versions of each cell, the cells of each function (in place of slices), and your catalogue, which a listing reads.
  They grow at each run: cache them briefly.
- `.nojekyll` lets GitHub Pages serve `.well-known`; `_headers` gives Netlify and Cloudflare Pages those cache rules;
  `README.txt` says the same for any other host.

## 7. Serve it on your machine (a dry run)

In another terminal, from the same directory:

```sh no-run
python3 -m http.server 8000 --bind 127.0.0.1 --directory site
```

Then tell the reader that `example.org` is, for now, that server, and allow it:

```sh
datumesh allow add example.org
```

```text
added example.org to the allowlist
```

```sh
datumesh peers add example.org http://127.0.0.1:8000
```

```text
added example.org to peers: http://127.0.0.1:...
```

A reader reads a host at `https://<host>/` only, unless a `peers` entry maps the host to another origin (`datumesh peers add <host> <origin>`, `datumesh peers list`,
`datumesh peers remove <host>`): that entry is the way to read a folder served over plain http, here or on your own
network. When https to a host is refused or fails, `get` says so and names the command to run.

## 8. Read a cell back and verify it

```sh
datumesh get 'example.org/fx/rate(base: "EUR", quote: "USD", date: 2026-10-02)'
```

```text
..."outcome":"ok"...
ok (read from the files at http://127.0.0.1:.../ (peers entry for example.org, as published...
...signer example.org#...
```

`get` verified the receipt before showing it: its signature, with your key document alone. The JSON line is the
envelope, with the receipt in it; the line after it says where the answer came from. A cell as of a past instant is
read from its versions file, by the rule a mesh uses:

```sh
datumesh get 'example.org/fx/rate(base: "EUR", quote: "USD", date: 2026-10-03)?asof=2026-10-03T12:00:00.000000Z'
```

```text
..."outcome":"not_covered"...
```

(Not covered: the cells of step 4 have no `tx` of their own, so they took the run's clock, and as of an earlier instant they did not exist yet.)

## 9. Choose `tx`, `asof` and `bound` for your own lines

A cell line of step 4 carries no instants, and they default to now; when now is not what you mean, they are the one
choice the command cannot make for you. Their meanings
are the specification's (SPEC.md 8.2 "Time", 9.7 "Bindings", 9.10 "Hosts of plain files"):

- **`tx`**, on a cell line: the transaction time at which the value was recorded.
- **`asof`**, on a cell line: the transaction time the receipt answers as of. Always `tx <= asof <= issued`, where
  `issued` is the instant `publish` signs, its clock at the run (`E_TIME_ORDER` otherwise): neither is later than now.
  A publisher of stored cells should set `asof = tx` (8.2, rule 1). A reader asking as of an instant takes the last
  version whose `tx` and `asof` are both at or before it (9.10): before a version's `asof`, nobody reads it.
- **`bound`**, on a function line: the start of the name's binding, the `since` of its bindings file (9.7, 9.10).
  From that instant the name denotes this function; as of an earlier instant the name is unbound, and a read is not
  covered with `E_NAME_UNBOUND`, whatever cells you published. A later start is allowed (9.7): `publish` writes it
  and warns that the name is unbound until then. A start earlier than the clock of whatever writes the files is
  backdating, which 9.7 forbids, except when importing the history of a namespace not yet bound there: step 4's
  function line is such an import, at a fixed instant so that this page prints the same at every run.
- The day or the year a value is for is not one of these: it is an argument of the cell (its valid time, as `date`
  is here), whatever day you publish it.

**Worked choice.** On 3 December 2026 at 09:00 UTC you first publish a statistics office's annual figures for 2000 to
2025, which the office released on 20 November:

- the year of each figure is an argument of its cell: `2025`, not an instant;
- `tx` is the instant your lines record the figures, the run: `2026-12-03T09:00:00.000000Z`;
- `asof` is the same instant (`asof = tx`): the figures answer from now on, and no answer as of an earlier instant
  changes;
- `bound` is the first instant the name is offered, now as well: `2026-12-03T09:00:00.000000Z`. A later `bound`
  leaves every read until then not covered;
- the office's release date goes in the summary ("as released by the office on 20 November 2026"); a later
  correction is a new line for the same cell, with its own later `tx` and `asof`, and the earlier version stays.

A value published later than it was recorded keeps both instants: `tx` when it was recorded, `asof` when it starts to
answer, as the specification's example receipt does (8.1, `receipt/stored-number`). The rate of 4 October, fixed at
16:00 that day and published the next morning at 09:00:

```sh
cat > more.jsonl <<'EOF'
{"asof": "2026-10-05T09:00:00.000000Z", "cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-04"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-04, by example.org.", "tx": "2026-10-04T16:00:00.000000Z", "value": {"type": "number", "value": "1.1587"}}
EOF
datumesh publish --to-folder site --host example.org --own more.jsonl
```

```text
..."cells":"1",..."functions":"0",..."versions":"1"}
```

The second run reads the folder back and adds the one cell. Read it before and after its `asof`:

```sh
datumesh get 'example.org/fx/rate(base: "EUR", quote: "USD", date: 2026-10-04)?asof=2026-10-05T08:00:00.000000Z'
```

```text
..."outcome":"not_covered"...
```

```sh
datumesh get 'example.org/fx/rate(base: "EUR", quote: "USD", date: 2026-10-04)?asof=2026-10-05T10:00:00.000000Z'
```

```text
..."outcome":"ok"...
```

(At 08:00 on 5 October the rate was recorded but not yet published; at 10:00 it was.)

## 10. Publish it for real

Serve the folder at your domain, over https, with any static host. With GitHub Pages:

```sh no-run
cd site
git init -b main && git add -A && git commit -m "datumesh: signed cells"
git remote add origin git@github.com:<you>/<repo>.git && git push -u origin main
# then, in the repository's settings: Pages, deploy from the main branch, custom domain example.org
```

Then take the dry run's entry out with `datumesh peers remove example.org` (a reader elsewhere needs none: it reads
`https://example.org/` directly), and read the cell as in step 8. Each time you have new cells, run step 5 again with
the new lines only, as step 9 did, and upload the folder again.

What a host of plain files cannot do: compute (a reader evaluates formulas over your cells itself with
`datumesh calc`), search (`find`; your `catalog.json` is the list), or know that a reader has the newest files (the
answer says "as published"). A host that later drops a version can hide it, but nobody can forge one: every receipt is
signed with your key.
