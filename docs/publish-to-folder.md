<!--
This walkthrough is a test: tests/files_agent_example.rs runs every ```sh block below, in order, in an empty
directory, against a loopback static server in place of the real host (127.0.0.1:8000 becomes the server's port),
and checks each ```text block against the output of the ```sh block just before it: every line of the text block
matches a line of the output, `...` matching any text. Blocks marked ```sh no-run are shown, not run. Keep it so:
if the command changes, this page fails its test until it says what the command does.
-->

# Publish signed cells from a folder of plain files

`datumesh publish --to-folder` makes a key, signs your functions and cells, and writes a folder that any web server
can serve at your domain: GitHub Pages, Netlify, Cloudflare Pages, S3 behind a CDN, or nginx with a directory. You
need no database and no mesh program. A reader with the `datumesh` command reads a cell from it and verifies the
signature with your key document alone (SPEC.md 9.10, "Hosts of plain files").

This page goes from nothing to a verified read in seven steps. It uses `example.org`; put your own domain in its
place. Steps 5 and 6 are a dry run on your own machine; step 7 is the real thing.

## 1. Keep everything of this walkthrough in one place

The command keeps its configuration, its keys and what it has read in its home. One folder for this walkthrough keeps
your usual home out of it:

```sh
export DATUMESH_HOME="$PWD/datumesh-home"
```

(Install the command first if you have not: `cargo install datumesh`. Until files publishing is released, install the trial build: `cargo install --git https://github.com/datumesh-com/datumesh --branch files-publishing datumesh`.)

## 2. Write the publish lines

One JSON object per line: a function (its name under your domain, its signature and the instant it is bound from),
the catalogue's text for it, and its stored cells (arguments, value, the instants `tx` and `asof`, a licence and a
summary). It is the format `datumesh publish` and `datumesh-mesh publish-stored` read.

```sh
cat > lines.jsonl <<'EOF'
{"bound": "2026-09-01T00:00:00.000000Z", "function": "example.org/fx/rate", "signature": {"args": {"base": {"type": "string", "valid": false}, "date": {"type": "date", "valid": true}, "quote": {"type": "string", "valid": false}}, "order": ["base", "quote", "date"], "returns": {"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}}}
{"catalog": "example.org/fx/rate", "kind": "function", "label": "reference exchange rate", "description": "Units of quote per unit of base, as published by example.org."}
{"asof": "2026-10-01T16:00:00.000000Z", "cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-01"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-01, by example.org.", "tx": "2026-10-01T16:00:00.000000Z", "value": {"type": "number", "value": "1.1695"}}
{"asof": "2026-10-02T16:00:00.000000Z", "cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-02"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-02, by example.org.", "tx": "2026-10-02T16:00:00.000000Z", "value": {"type": "number", "value": "1.1622"}}
{"asof": "2026-10-03T16:00:00.000000Z", "cell": {"args": {"base": {"type": "string", "value": "EUR"}, "date": {"type": "date", "value": "2026-10-03"}, "quote": {"type": "string", "value": "USD"}}, "fn": "example.org/fx/rate"}, "licence": "CC-BY-4.0", "summary": "1 EUR in USD on 2026-10-03, by example.org.", "tx": "2026-10-03T16:00:00.000000Z", "value": {"type": "number", "value": "1.1554"}}
EOF
```

## 3. Publish to a folder

```sh
datumesh publish --to-folder site --host example.org lines.jsonl
```

```text
{"added":[".nojekyll",".well-known/datumesh-files.json",".well-known/datumesh.json","README.txt","_headers","bindings/example.org/fx/rate.json","catalog.json",...],"cells":"3","changed":[],"folder":"site","functions":"1","host":"example.org","key":".../datumesh-home/keys/example.org.key","versions":"3"}
made a key for example.org...
```

The first run made your key: Ed25519, at `$DATUMESH_HOME/keys/example.org.key` with mode 0600. It is never printed and
never written into the folder. Keep it secret and back it up: it is what makes your cells yours. The next run uses it
again, and reads the folder back to add to it: give it only your new lines. It never changes a file it wrote before
except the index files, which only grow.

## 4. Look at what was written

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

## 5. Serve it on your machine (a dry run)

In another terminal, from the same directory:

```sh no-run
python3 -m http.server 8000 --bind 127.0.0.1 --directory site
```

Then tell the reader that `example.org` is, for now, that server, and allow it:

```sh
datumesh allow add example.org
sed -i.bak 's|"peers": {}|"peers": {"example.org": "http://127.0.0.1:8000"}|' "$DATUMESH_HOME/config.json"
rm "$DATUMESH_HOME/config.json.bak"
```

```text
added example.org to the allowlist
```

(`sed -i.bak` works the same with GNU sed and with macOS sed; the second line removes the backup.)

## 6. Read a cell back and verify it

```sh
datumesh get 'example.org/fx/rate(base: "EUR", quote: "USD", date: 2026-10-02)'
```

```text
..."outcome":"ok"...
ok (read from the files at https://example.org/ (as published...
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

(Not covered: as of noon on 3 October the rate of that day was not yet published; it was at 16:00.)

## 7. Publish it for real

Serve the folder at your domain, over https, with any static host. With GitHub Pages:

```sh no-run
cd site
git init -b main && git add -A && git commit -m "datumesh: signed cells"
git remote add origin git@github.com:<you>/<repo>.git && git push -u origin main
# then, in the repository's settings: Pages, deploy from the main branch, custom domain example.org
```

Then take the dry run's `peers` entry out of `$DATUMESH_HOME/config.json` (a reader elsewhere needs none: it reads
`https://example.org/` directly), and read the cell as in step 6. Each time you have new cells, run step 3 again with
the new lines only, and upload the folder again.

What a host of plain files cannot do: compute (a reader evaluates formulas over your cells itself with
`datumesh calc`), search (`find`; your `catalog.json` is the list), or know that a reader has the newest files (the
answer says "as published"). A host that later drops a version can hide it, but nobody can forge one: every receipt is
signed with your key.
