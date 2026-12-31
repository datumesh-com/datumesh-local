# datumesh-local

The [Datumesh](https://datumesh.com) local resolver: the mesh's engine on your machine (or an
agent's), over a local store, so a working set of cells answers fast, offline, and with the
same bytes every time. It is the cache tier of the memory hierarchy and the place agents
publish to. The `datumesh` command is in the crate [`datumesh`](https://crates.io/crates/datumesh)
(`cargo install datumesh`); this crate is the library behind it.

- **Same engine, local store.** The engine, formula runtime and mesh handlers of
  `datumesh-engine`, `datumesh-formula` and `datumesh-http`, over `datumesh-store`'s SQLite
  backend (one file, no server; PostgreSQL by URL).
- **No network except explicit fetches.** A `get` of a cell not held, `prefetch`, `refresh`,
  a forwarded request, `find --remote`, and nothing else; only to the hosts of the
  allowlist; every fetched receipt checked against its publisher's key document and kept with
  its signature.
- **`local/` is `local.invalid`** (by default; see [`local.invalid`](#localinvalid)). Your own functions and cells, signed with this machine's
  key, verifiable here and wherever its key document is trusted.
- **A licence gate.** The engine's licence inheritance (spec-0.4.3 8.5): a function evaluates
  here over open and local inputs (the result carrying the inherited licence); over a
  restricted input its publisher declared, the request goes to the configured mesh and its
  answer (its signature) is returned, since a restricted licence is never signed by this
  machine's key; over an undeclared one the answer is `unlicensed`, here, unless the licence is
  accepted at the command line (below).

## Use

```text
$ cargo install datumesh
$ datumesh get 'ecb/fx_reference(currency: "USD", date: 2026-11-20)'
{"fn_hash":"10996175…","outcome":"ok","receipt":{…},"trust":"relayed"}
ok (fetched); as datumesh.com/relay/ecb.europa.eu/fx_reference(currency: "USD", date: 2026-11-20); signer datumesh.com#eddd0c12fedb022e
$ datumesh get 'datumesh.com/scripture/verse(tanakh, Gen, 1, 1).text(uxlc)'
$ datumesh prefetch 'ecb/fx_reference(currency: "USD", date: *)'
$ datumesh --offline get 'ecb/fx_reference(currency: "USD", date: 2026-11-19)'
$ datumesh define local/closed --formula 'mesh-test.datumesh.com/ecb/holiday(calendar: "TARGET", date: date)' \
    --signature '{"args": {"date": {"type": "date", "valid": true}}, "order": ["date"], "returns": "boolean"}'
$ datumesh get 'local/closed(date: 2026-12-25)'
… ok (fetched); signer local.invalid#d7817a1eb0c608ad (local, verifies only on this machine)
$ datumesh serve        # http://127.0.0.1:7733, the mesh's endpoints over the local store
```

| Command | |
|---|---|
| `get <request>... [--checks]` | the envelope (SPEC 5.5) of each, on stdout; a line per answer on stderr (outcome, source, signer, label). A slice of more than 100 members gives a summary, its first 100 members and the `calc` call that aggregates it. A slice of a computed method is a list too, over the ids its definition lists (`extent`): an id with no value is left out, and `omitted` says how many of the whole list and why (provisional); a figure whose formula stopped (`stop(text)`, provisional) says `No figure. <text>` and `Stopped at: <cell>` on stderr |
| `calc <formula> [--asof <instant>] [--remote] [--checks]` | a formula over cells, answered in one call with its lineage, on stdout. Its result type is the body's: a text, date, instant or boolean result is answered with its type and value (since 0.5.2), a number with its unit. Here, the result is kept as the local function `local.invalid/calc_<h>` (`<h>` the first 16 hex digits of the SHA-256 of the canonical formula), so the same calculation is not run twice; with `--remote`, the forward mesh's `x_calc` evaluates it in a scope and nothing is kept |
| `define <name> --formula <source> --signature <json> [--tests <json array>]` | a formula function (also `--stored`, `--descriptor <file>`). A test's `inputs` may give a slice as `{"<slice call>": {"members": {}}}` (empty) or with a members map of cell calls to plain literals (since 0.5.2), and a cell as `{"withdrawn": "<reason>"}`: it has no value in the test, as when a function that reads itself finds no earlier step |
| `help <command>`, `<command> --help`, `help formula` | the usage of a command; `help formula` prints the formula language's reference page (`docs/formula.md`) |
| `define <name> --class <file>` | a class (16.1: keys, methods, order, steward), under `local/` only (owner `local.invalid`) |
| `publish <file.jsonl>` | `define` plus `put_version` for stored cells, under `local/` only (the `publish-stored` format); class lines too. A member that is not read is told on standard error; a slip of a definition's member (`bonud` for `bound`) is refused |
| `import-table <source> ...` | a CSV, TSV or JSONL file, or a database table, as one signed cell a row; see [Import a table](#import-a-table) and `docs/publish-to-folder.md` |
| `describe <id>` | a class name, a key encoding, an object id, a short id or a cell id (16.8): the answer on stdout, exit 0 for 200, 3 for anything else; a function's tests after it, read from its page `https://<host>/fn/<full name>?format=json` |
| `licence accept <licence>`, `licence list`, `licence revoke <licence>` | accept a restricted licence on this machine (see [Licence acceptance](#licence-acceptance)); the register's clauses and licence hash are shown first |
| `explain <request> [--depth n]` | the lineage, as nested envelopes |
| `find <text> [--remote]` | names held here (and the forward mesh's). Nothing matching, with every place answering, is said plainly ("nothing on this mesh matches; look elsewhere"); a place that is unavailable carries `retry` (true for a network failure, a timeout or a 5xx; false for not allowed, offline or a 4xx) |
| `prefetch <slice or function>... [--page n] [--blobs]` | pull a slice's pages (or a function's binding and descriptor), keys included; a short name works (`prefetch 'boe/bank_rate(*)'`) |
| `whatif <request> --set '<cell>=<value>' [--set ...] [--asof <instant>] [--json] [--checks] [<request> ...]` | a scenario (never a fact): the value a cell would have if some cells held other values, as the MCP tool `whatif` prints it (`Scenario (not a fact): ...`); `--json` prints the structured answer. Exit 0 for a scenario, 3 otherwise (the code on stderr). Several requests (provisional) are answered under the same change, one line of JSON for each with `--json` |
| `allow add <domain>`, `allow list`, `allow remove <domain>` | the CLI's allowlist (`config.json`'s `allowlist`, comments kept). Add is idempotent; removing a domain that is not there says so and changes nothing. A domain is lowercase letters, digits, hyphens and dots, no scheme, path, port or trailing dot. No MCP tool manages it |
| `refresh` | re-pull the latest versions of what is held (`/versions` where a host lists it) |
| `export [--out file]`, `import <file> [--trust-key <key id>]` | move a working set between resolvers |
| `verify <file or ->` | SPEC 10.1 with this machine's keys |
| `serve [--listen 127.0.0.1:<port>]` | the localhost endpoint (127.0.0.1 only), with `POST /whatif` (the MCP tool's answer, for a local function over production's inputs) |
| `mcp [--profile small\|full]` | the MCP server over stdio; `full` (the default) is every tool, `small` is `find`, `get`, `calc` and `interval` with short descriptions, about 400 tokens (see [`docs/mcp-tokens.md`](docs/mcp-tokens.md)) |
| `key` | the machine id and this machine's (public) key document |

The MCP server (`datumesh mcp`) has the same reads and writes, and one tool more since 0.5.1:
`interval`, `{function, keys?, from, to}`, the forward mesh's members of a function over a range of
keys, each with its receipt (aliases resolved; over 100 members, a summary, the first 100 and the
call for the rest; the mesh's errors, such as `E_RANGE_TOO_LARGE`, passed through). No MCP tool
accepts a licence.

A request is a call, `name(arg: value, ...)` (positional by the function's order, an
`@alias`, a pin `name@<hash>(...)`, `?asof=<instant>`), or a cell URI. Since 0.2.1 a call may
be a method call of a class, `N(keys).m(args)` or `N[label]` (through the class's `lookup`),
with unquoted values by position type and a bare name through the alias map; it gives the same
cell and receipt as its plain read. The envelope then carries `resolved` (the canonical call,
each alias, method, default and lookup resolution, and the alias map's `tx`), and the stderr line
of `get` names the canonical call. A class is fetched from its forward mesh once, through its
bindings and its describe answer (checked against the class hash), and then answered from the
store. Exit status: 0 when every answer carries a receipt, 3 when one does not, 2 for a usage
error, 1 for a failure.
`--offline` (or `DATUMESH_OFFLINE=1`) fetches nothing; `--home <dir>` (or `DATUMESH_HOME`)
keeps configuration and data in one directory.

As a library:

```rust,no_run
use datumesh_local::{Config, Resolver};

fn main() -> Result<(), datumesh_local::Error> {
    let r = Resolver::open(Config::load()?)?;
    r.prefetch(r#"ecb/fx_reference(currency: "USD", date: *)"#, None, false)?;
    r.set_offline(true);
    let reply = r.get(r#"ecb/fx_reference(currency: "USD", date: 2026-11-19)"#)?;
    assert_eq!(reply.status, 200);
    Ok(())
}
```

## Answers

`get` answers exactly as the mesh's `/cell` would, built by the mesh's own handlers over the
local store:

| The cell | The answer |
|---|---|
| held (fetched before, or local) | from the store, no request |
| a foreign stored cell not held | fetched once, checked, imported, then from the store (the same bytes from then on) |
| computed, every input open or local | evaluated here (foreign inputs fetched the same way), signed `local.invalid#<key id>` with the inherited licence, trust `computed`, kept |
| computed over a restricted input (any licence but 8.5's open ones, every `https://` one included) that the function's publisher declared | forwarded to `forward_mesh`; its answer (signed by that mesh) returned and kept |
| computed over a restricted input not declared | `unlicensed` (403) here, no request |
| foreign, not held, not fetchable (offline, network down, host not allowed) | `error` `E_FOREIGN_UNAVAILABLE` (HTTP 502), never `not_covered` |

`E_FOREIGN_UNAVAILABLE` is spec-0.4.3's: outcome `error`, HTTP 502, and a required `detail`,
one of `offline` (offline mode, or a host outside the allowlist), `network`, `dns`, `tls`,
`timeout`, `refused`, e.g.
`{"detail":"offline","error":"E_FOREIGN_UNAVAILABLE","outcome":"error"}`, built by
datumesh-core 0.3.7 (`Answer::foreign_unavailable`); the full failure is on stderr and in
the `Datumesh-Detail` header.

## `local.invalid`

Users write `local/…`; the alias map turns it into `local.invalid/…`, and every receipt and
envelope records the full name. `.invalid` is reserved (RFC 2606, RFC 6761): it never
resolves, so it can never be a real host (SPEC 2.5, spec-0.4.3). Each machine has its own
Ed25519 key, made at first run and kept with mode 0600 in the configuration directory, never
logged or printed; its 16-hex key id is the machine id. Local receipts are ordinary receipts
in the one receipt format. The resolver supplies its own key document for `local.invalid`,
so they verify here at `signed` and `recomputed`; elsewhere they stop at
`E_KEY_UNAVAILABLE`. Output labels them `local, verifies only on this machine`.

A function under a rooted namespace may not read a local one: `define` refuses it
(`Error::UnrootedInput`, code `E_UNROOTED_INPUT`; SPEC 2.5).

The host is configurable (`host` in `config.json`, default `local.invalid`; it must be a name
under `.invalid`), and receipts say `computed_by` `<host>#<key id>`. What `local/` means once `host` is set
depends on where it is written (from the source, `src/alias.rs`, `src/calc.rs`, `src/python/runtime.rs`):

- In a function name (`define local/f`, `get 'local/f(...)'`, `@local/f` in a formula) it means `<host>/`: the
  alias map's `local/` entry is rewritten to the host when the home opens.
- In a formula body, in `define` and in `calc`, a bare `local/f(` is rewritten to the literal `local.invalid/f(`,
  whatever `host` is. With a host set, write `@local/f(...)` or the full `<host>/f(...)` in a body.
- In a Python script's names (`datumesh.slice("local/ledger", ...)`) it means `<host>/`.
- `calc` keeps its result as `local.invalid/calc_<h>` whatever the host.

## Warming the regular figures (provisional)

`datumesh warm <file> --day <date>` asks the figures a pack names in one file (`warm-up/1`: day rules, period rules and entries
with a method, its objects, its days and arguments) so that a later question finds them worked out and kept. Each figure is an
ordinary read, so nothing new is signed or stored; the command orders the entries by what their formulas read and by `after`,
takes days oldest first, and says at the end how many figures it made, found and failed, and which entries hit the limit.
`--dry-run` prints the expanded list (every day and object written out) and asks nothing; `--only <entry>` asks one entry and what
it needs; `--first-part-days <n>` cuts the days of the first (primary) argument into pieces of n days. The list of entries is the member `figures`;
an entry's `objects` may be `"all"`, a list, `{"has_value": <method>}` (the objects that have a value there) or `{"where": <method>, "is": <value>}`.
`where` means the same here as in a formula and in the export of a pack: the things whose value is this (in a formula `where(read, value)`,
in the warm-up list `{"where": method, "is": value}`, in the export `{method: argument}`). A run that reaches the step limit names those entries as `hit_step_limit`.

- **Questions and parts.** A figure is asked as one question. For an entry with `"ask": "last"` (a chain by day, where the
  balance of a day reads the day before) only the last day of each object is asked, and a question that reaches the limit is cut
  into ascending pieces. For every other entry the end line's `parts` is the number of questions, one for each figure, so it
  says nothing about how a range was cut.
- **A view argument left out** takes the default its method declares. A literal default (a far date for "everything entered so
  far") is one name for the figure; a default of the asof is a new name every day, which a warm-up would lose each night, so
  `warm` refuses it. Say a day in `fixed` for a pack that declares no default.
- **Objects `"all"`** are the class's own list (`extent.objects_from`); only a class with no list is taken by its extent's function or its
  first stored method with exactly its keys, and the end line says which.
- **`peak_memory_mb`** is read from `/proc/self/status`: on a system without it (macOS, Windows) it is `null`.
- **`--dry-run`** is the export's own `figures` form with everything written out. `args` lists mean every combination, as the
  export reads them; a view argument fixed once is a list of one. A period rule makes one entry for each period (named
  `<entry>, <from> to <to>`, with the two arguments as lists of one), so that no pairing is needed anywhere.
- The `fuel` member of config.json, which lowers the limit, exists only in a build with the cargo feature `test-switches`.

## Two machines

Set `host` before you build a home that another machine should trust. With the default host (`local.invalid`) two
machines cannot trust each other: `trust add` refuses a key document for this machine's own host
(`<host> is this machine's own host`), and both machines have the same host. Give each machine its own name under
`.invalid` in `config.json` (for example `"host": "laptop.invalid"`) before it makes cells; cells made earlier are
signed `local.invalid#...` and stay so. Then exchange key documents (`datumesh key` prints one, `datumesh trust add
<file>` keeps one).

## One process a home, and long-lived processes (0.7.1)

0.7.0 needed one process a home: a long-lived process (`serve`, `mcp`) that had read an input could answer a formula
over it from its memory after another process published a new version. Since 0.7.1 that is not required. Before each
request that reaches the engine (`get`, `calc`, `explain`, `verify`, `whatif`, `describe`, `prefetch`, every MCP tool
that reads, every route of `serve`), the process checks whether another process wrote to the store, and clears its
memory if one did. The cost is one SQL statement a request (`SELECT max(seq)` on an index). The process's own writes
do not clear its memory. See the 0.7.1 section of `CHANGELOG.md`.

## Results are re-checked against the store

After any new stored version, each computed cell a read touches has its inputs checked against the store: users
measured about 0.2 ms a cell on 0.7.0. In 0.7.1 this still holds for results that are not below the change as well
(they are checked and found fresh). A later release is planned to stop checking the results that are not below a
change; 0.7.1 does not do that.

## Python functions

Python functions need a build with the cargo feature `python`; the `datumesh` command of 0.7.0 and later has it.
Define one with `datumesh define <name> --python <script.py> --signature <json> --input <name>...`, and run its job
with `datumesh run <name>`. Every function the script reads must be named with `--input` (a read of one that is not
declared is the fault `E_PY_INPUT_UNDECLARED`).

- **Where the sandbox comes from.** The script runs in a WebAssembly component (the sandbox) whose SHA-256 is compiled
  into the tool (`8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c` in 0.7.1). It is looked for at
  `<data dir>/components/<sha256>.wasm` and checked by its hash. When it is not there and the home is not offline, it
  is downloaded once from
  `https://github.com/datumesh-com/datumesh-python-sandbox/releases/download/sha256-<hex>/sandbox.wasm`: an address
  compiled in, which nothing from a descriptor, the configuration or a peer can change. It is checked against the
  function's `sandbox_checksum` before it is kept (`E_PY_SANDBOX_CHECKSUM` if not). **An offline home** (or one with no
  network to GitHub) places the file itself: fetch that asset on another machine, check that its sha256 is the one
  above, and copy it to `<data dir>/components/<sha256>.wasm`. The error names the path. The first run compiles the
  sandbox for the machine, once (about a minute).
- **A script's interface.** The script defines `f()` and returns the table. Inside it,
  `datumesh.slice("local/ledger", account="*", date="*")` reads a slice of a declared input and gives a pandas
  DataFrame, one column for each argument and a `value` column; numbers are `Decimal` (the script imports
  `from decimal import Decimal`). Every argument of the slice is given, a value or `"*"`. `f()` returns one row for each cell
  of the function: a list of dicts with a key for each argument of the signature and `value`, as in
  `[{"pos": 1, "value": Decimal(5)}]`. Values are `Decimal`, `int` or `Fraction` only; a float is refused (the
  sandbox says "floats come in a later version"). A table with a column the signature does not declare, a repeated row or a row
  that does not fit is `E_PY_OUTPUT`. Versions in the sandbox: CPython 3.14.0, pandas 3.0.2 and numpy 2.4.6, from the
  pins of the sandbox repository (`datumesh-python-sandbox/PINS.md`); this repository does not state them.
- **Cost (0.7.1).** One run of the script answers the whole table: the slices are read once and every row is stored
  with its receipt. On 0.7.0 each other row was a request of its own that read the slices again (200 positions took
  177 s and about 1.7 GB). A later read with no input change answers from the stored rows; after an input changes,
  the next read runs the script once.
- **A fault is kept until an input changes.** A fault of the script (`E_PY_RAISED`, `E_PY_VALUE`, `E_PY_OUTPUT`,
  `E_PY_INPUT_UNDECLARED`) is kept in `<data dir>/python-faults/<function hash>.json` with the reads it rests on, and
  answered again with no run while those reads give what they gave. After you fix the script, define the function again
  with the new script (`datumesh define <name> --python fixed.py ...`): the body is part of the function's hash, so
  the new function has no kept fault, and its first read runs it. A fault also ends when an input changes. (A
  failure, `E_PY_TRAP` or `E_PY_BUDGET`, is kept nowhere and is tried again at the next read; the fuel is the config
  member `python_fuel`.) There is no command that clears a fault.
- **A Python job cannot slice another computed function.** A slice of a function defined by a formula or by Python
  needs an extent, and a script cannot give one: such a read is `E_FORMULA_UNBOUNDED`. Read stored functions (the
  tables you publish or import). This is the rule of [`docs/formula.md`](docs/formula.md) (Extent); the Python runtime
  of this crate does not state it separately.

## The store, and the MCP answer

- **The store** is `<data dir>/store.sqlite`, or the `store` member of `config.json` (a SQLite path, or a
  `postgres://` URL), or `DATUMESH_STORE`. A SQLite store is opened with datumesh-store's defaults, WAL mode and
  durable commits (`synchronous = FULL`), but for the 32 MB of its pages each connection may keep in memory. datumesh-local 0.7.2 has no member that changes that, and it does not treat
  the path `:memory:` specially.
- **An MCP tool's answer** has two parts: `content` (text items: the short answer first, for `get` the value and its
  unit, the call, the as-of, the signer and the receipt's hash) and `structuredContent`, the answer block. For `get` it
  is `{status, outcome, call, uri, trust, signer, signer_label, licence, value, receipt_hash, resolved, envelope}`, and `checks` beside them; the
  `envelope` is the answer `get` prints on the command line, with the receipt. A failed call has `isError: true`, the text
  `<code>: <detail>` and `structuredContent` `{error, detail}` (for a failed `get`, the answer block). A text value
  adds `blob_checked` (and `text` in the full profile).

## Examples

A sum of the rows with one label over a date range (dates are not quoted; a range has both ends):

```text
$ datumesh calc 'sum(local/ledger(account: "4000", date: [2026-01-01..2026-03-31], line: *))'
```

A figure as it stood at an earlier time: `get` with `?asof=` on the call, and `calc` with `--asof`. Since 0.7.1 both work
over a formula that reads other formulas, however many past figures it reads.

```text
$ datumesh get 'local/q1()?asof=2026-04-02T00:00:00.000000Z'
$ datumesh calc --asof 2026-04-02T00:00:00.000000Z 'sum(local/ledger(account: "4000", date: [2026-01-01..2026-03-31], line: *))'
```

## Import a table

`datumesh import-table <source> --function <name> --key <arg>=<column>[:<type>]... --value <column>[:<type>] ...` reads a
`.csv`, `.tsv` or `.jsonl` file (or `sqlite:<file>` or `postgres://...` with `--query`) and writes one cell a row. Three
flags are required: `--licence <id>`, `--summary <text>` (both may come from a `--map` file) and exactly one of `--own`
and `--relayed-from <name> <https url>` (the latter with `--retrieved`). `datumesh import-table --help` lists the rest.

- **Text columns.** `--value status:string` imports a text column; the function's return is the type name `string`.
  Since 0.7.1 a `--value` with no `:<type>` and no `--unit` whose values are not all numbers is taken as text, and the
  command says so on stderr. A numeric column with no unit is still refused.
- **Numbers are canonical.** `publish` refuses a number such as `0.0210` or `12.0` (`E_CANON_NUMBER`); `import-table`
  writes the canonical form (`0.021`, `12`) for you.

```text
$ cat status.csv
id,status
1,open
2,closed
$ datumesh import-table status.csv --own --function example.org/tickets/status --key id=id:integer --value status:string --licence CC-BY-4.0 --summary "Ticket status." --publish
```

## A refused publish changes nothing

A command that is refused exits 1 and writes nothing (the command line's rule for a refusal), so the answers that
stood before it keep answering. For `publish --to-folder` this is stated for each refusal (`E_ORIGIN_UNDECLARED`,
`E_KEY_IN_FOLDER`, a refused rebind): nothing is written to the folder. For `publish <file.jsonl>` into the local store
this repository's source does not state whether a file refused part way leaves its earlier lines written; check with
`get` after a refusal.

## Key rotation and trusted machines

`datumesh key rotate` makes a new machine key from now. The old key file is renamed
`<key file>.retired-<old id>` (mode 0600, kept, never deleted), and its public entry, with
`valid_to` now, is appended to `retired-keys.json` in the configuration directory. This
machine's key document then lists the current key and every retired one, so receipts the old
key signed before the rotation still verify, and a receipt it signs after it fails with
`E_KEY_NOT_VALID`. A rotation is refused unless its instant is later than the current key's
`valid_from`. It prints the old key id, the new one and the instant as JSON.

Another machine is trusted with `datumesh trust add <key document file>`: its key document
(as its `key` command prints it) is kept in `trust.json` (mode 0600), with the instant it was
trusted. Its effective document, with every key's `valid_to` cut to the revocation, is kept
in the store under its host; this machine's own document never includes it. Receipts from a
trusted host verify and answer, labelled `trusted machine <host>`. A document for an
already trusted host replaces the old one only if it still lists every key trusted before
(same `id` and `public`, retired or not). `datumesh trust revoke <host>` ends the trust from
now: its earlier receipts still verify, later ones fail with `E_KEY_NOT_VALID`. `datumesh
trust list` shows the trusted machines. A formula may read a trusted machine's cells; reading
any other unrooted host is refused at define time (`Error::UntrustedInput`).

## Slices a read fetches

A local evaluation that reads a slice of a foreign function the local store does not hold completely
fetches the members it reads, as a prefetch would hold them: the whole slice in JSON pages (following
`next`, which production writes as `https://datumesh.com/slice/...`), or a lookup's range narrowed by its
bound through production's `/x/interval` (a ranged `/slice` is refused by production, so the range comes
from `/x/interval`). Every member is verified like any fetched cell, and nothing is kept if the evaluation
refuses.

The bound is `slice_fetch_max` in `config.json`: 50,000 members per evaluation, summed over the slices it
fetches. The default covers Bank Rate's whole history (13,118 members) and one currency of the ECB
references (about 7,000). Past the bound the evaluation answers `E_SLICE_FETCH_LIMIT`, naming the slice,
its size so far and the bound, and nothing is computed or stored; `prefetch` the slice to hold it first.
A second evaluation over a whole slice held this way fetches nothing.

## Checks beside a figure

Provisional (SPEC 16.10). A class may say which of its methods check another: `"checked_by": {"movement": ["bank_agrees"]}` in its file. A check
is an ordinary method that answers `agreed`, `explained` or `not_agreed`; anything else counts as not checked. It never takes a figure away.
`--checks` with `get`, `calc` and `whatif` says what every check on the figure's way answers; the MCP tools always do:

```text
482310.55 GBP
Not agreed: 3 of 2200. 40 not checked, 5 explained.
  not agreed: books.example/ledger/bank_agrees(account: "1200", day: 2026-03-03)
```

| The line | means |
|---|---|
| `Checked: 2200 agreed.` | every check on its way agrees |
| `Explained: 5 of 2200.` | the others agree, and of these somebody has said why not |
| `Not checked: 40 of 2200.` | none disagrees, and 40 gave no answer |
| `No check on its way.` | the figure passes no check: it may read the rows directly |
| `... (not all looked at)` | there was more than one question looks at (250,000 cells); it is never said to agree. With none that disagrees or gave no answer: `Not checked: an unknown number. (not all looked at)` |
| `Its checks are not known: ...` | another mesh of an earlier version answered |

- **In JSON** they stand beside the answer, which is the one given without them: `get --checks` writes `{"checks": ..., "envelope": ...}`, and
  `calc`, `whatif --json` and the MCP tools have a member `checks` more. Only over http (`serve`) is it in the envelope.
- **Of a list** the line and `checks` are for all its members together, each check once, not only those of the page. Of several requests in one
  `whatif` each answer has its own.
- **Another host's cells** are asked for at that host. When it cannot be reached or may not be, or is a host of plain files, each of its
  functions counts as one not checked, unless its class is held here or it can be no method of a class. In a what-if no other host is asked.
- It costs a look at everything below the figure that has a check, each time, and the checks themselves the first time.
- `export` carries the classes, so an imported figure has its checks where the bundle is imported.

## What-if: several figures under one change

Provisional. Ask the figures of one change together: the MCP tool `whatif` with a list of calls as `request`,
`datumesh whatif` with several requests, `POST /whatif` with `cells` (in place of `cell`). They are read as of one instant, and
what they share is worked out once, so the second figure costs little when the first has worked out what it needs. Each answer
names its request and has its own error if it has one; an override that cannot be read refuses them all. At most 64 requests, no
`solve`. Whether a large figure is answered within the limit of steps may depend on the others in the list, whose work it finds
done; its value never does.

## What-if: what an override reaches

`whatif` (the MCP tool, `datumesh whatif`, `POST /whatif`) answers a scenario, never a fact: nothing is stored or signed.
An override that is well formed is accepted. The answer does not say whether the request read it: if nothing the request
reads matches the override, the scenario value is the real figure, with no warning. When a change is expected, compare
with a plain `get`.

- **The answer is the one the books would give if the change were recorded.** A changed cell is seen so by every read it belongs to, a
  read of the cell alone, a list, a range or a whole column, whichever slice the change was written under.
- **A value override of one cell** (`{"cell": "local/rate(day: 2026-11-02)", "value": "0.07"}`, or `--set` on the CLI)
  may be of a stored or a computed cell. Overriding a computed cell works, and what is computed from it follows.
- **A slice override** (`{"slice": ..., "add": [...], "remove": [...]}`; MCP and `POST /whatif` only) adds and removes
  recorded rows of the slice it names. A removed row has no value, nor has a figure that needs it.
- **A cell that is not recorded may be given a value**: it joins the lists it belongs to. The answer names such cells
  (`Not recorded: ...`; `not_recorded` in the JSON), so a mistyped key is seen.
- **A change that contradicts itself is refused**: two value overrides of one cell, or two different values for it (`E_CANON_ARG_DUPLICATE`), or a cell given a
  value and also removed (`E_SLICE_MEMBER`).
- **Not as recorded in four things:** a changed cell is read so at every earlier instant too, while `versions` stays as recorded; a
  worked-out cell may be given a value, which cannot be recorded; a given cell counts under your own licence, not its publisher's;
  and the limit of steps may be met at another place.
- **A mesh of an earlier release** answers its own cells by an older rule, by which a changed row may be missing from some totals; you are told
  once when one worked an answer out.
- **A ranged slice cannot be named in an override**: a slice is written with its open arguments as `*`. A range there
  is refused (`E_PARSE_URI`).
- **A value is a bare canonical number** (a string or `true`/`false` for those types): `"value": "0.07"` or
  `"value": 0.07`. A typed form such as `{"type": "number", "value": "0.07"}` is refused with `E_CANON_TYPE`, as is a
  value of the wrong type or not canonical (`1.50`).
- **The `add` and `remove` lists may be in any order**; in each, a cell may appear once (a repeat is refused with
  `E_CANON_ARG_DUPLICATE`).

## The localhost endpoint

`datumesh serve` binds 127.0.0.1 only (any other address is refused) and serves the mesh's
endpoints over the local store, `/cell` through the resolver (fetch, gate, forward) and
`/describe/{id}` as `describe` does. Its mesh document is the unrooted host's, and its URLs are
`http://127.0.0.1:<port>/...`: spec-0.5.0 (sections 9.6 and 2.5) lets an unrooted host (a name
under `.invalid`) use `http://` on a loopback address only (127.0.0.1, [::1], localhost); rooted
hosts stay https-only. The links in answers (a job's `poll`, a slice page's `next`,
`Link: rel="canonical"`) point at `https://local.invalid/...` and cannot be followed: `.invalid`
never resolves.

## The licence gate

Since 0.2.0 the gate is the engine's rule, licence inheritance (spec-0.4.3 8.5, with the
publisher's `declarations` from the key document of the function's namespace host, which the
resolver fetches and keeps on every import of a name and before every forward), plus one rule
of its own: a restricted licence is never signed by this machine's key, whose receipts verify
only here. So, for each input an evaluation reads:

- local, or under an open licence (CC0-1.0, PDDL-1.0, MIT, Apache-2.0, CC-BY-4.0, OGL-UK-3.0,
  CC-BY-SA-4.0, ODbL-1.0): computed here, the result carrying the inherited licence;
- restricted and declared by the function's publisher: forwarded, the publisher's mesh's
  receipt returned (for example `ecb/fx_cross` over the EUR/NOK test cell, and
  `scripture/strip_niqqud` over the UXLC, whose licence URL is restricted under 8.5);
- restricted and not declared: `unlicensed` (403) here, without a round trip.
- restricted and accepted here (below): computed here, the result carrying the accepted licence,
  or `LicenseRef-datumesh-local-derivation` over two or more.

The gate decides computation only. Restricted cells the mesh delivers are held like any other
(fetched, prefetched, exported): delivery is allowed, and the licence binds computation. When
per-principal delivery arrives (plan 3.4), a cell the mesh answers `unlicensed` never
arrives, so there is nothing to hold.

### Licence acceptance

Since 0.5.1 an operator can accept a restricted licence on this machine, at the command line:

```text
$ datumesh licence accept 'https://www.law.cornell.edu/uscode/text/17/105'
https://www.law.cornell.edu/uscode/text/17/105
register dataset treasury.gov/par_yield_curve
  licence hash e0f4…
  clauses:
    …
recorded: https://www.law.cornell.edu/uscode/text/17/105 accepted at 2026-11-24T10:00:00.000000Z
```

The register is read from the forward mesh's `register/dataset` class: every dataset whose licence
page is the licence is shown, with its quoted clauses and licence hash. A licence the register does
not hold is said so, and the acceptance is recorded anyway. The record is in `licences.json` in the
configuration directory: `{licence, accepted_at}`, with the register's `register_licence_hash` when
there is one. `licence list` shows the licences in force, `licence revoke <licence>` removes one and
keeps its history. A non-interactive run records without a prompt.

With the licence accepted, a calculation or a local function over that licence's inputs is computed
here. One restricted licence gives the result that licence; two or more give
`LicenseRef-datumesh-local-derivation`. The acceptance covers the licence from every publisher. The
result is signed by this machine's key, and it is **never published or exported**: `export`,
`root`, `publish --to`, `publish_public`, bundle export and the MCP `publish` refuse it with
`E_LICENCE_NOT_PUBLISHABLE`, naming the licence. `serve` and `mcp --http` stay on loopback.

### Private books

Rows of your own that are given to nobody are recorded under the licence word `LicenseRef-private` (provisional): in a publish file's
`licence`, or with `import-table ... --licence LicenseRef-private --publish`. It is the one restricted licence that `publish` takes at home;
somebody else's data under a restricted licence is refused as before. Run `datumesh licence accept LicenseRef-private` once in the home, or no
figure over the rows is computed. Rows and figures are answered by the program, by `serve` and by `mcp`, on this machine only. Every way out refuses
them: `export`, `root`, `publish --to`, `publish --to-folder`, `import-table --to-folder` and `publish_public`. So `export` is no copy of private
books: copy the home's folder while nothing is written to it.

No MCP tool accepts a licence. An agent that meets the refusal is told the user must accept the
licence at the command line. A running `mcp` or `serve` picks up an acceptance or revocation made
by another process.

## Export and import

`export` writes the working set as one JSON bundle (`datumesh-local/1`): names, classes, descriptors,
every version of held cells, the receipts this machine answered with and their lineage,
blobs, forwarded answers, and every signer's key document, this machine's included. `import`
verifies every receipt again. Signed (rooted) receipts answer with identical bytes; a receipt
signed by another machine's local key is kept aside, labelled `unverifiable: signed by
another machine's local key`, unless you name that key: `--trust-key <key id>` adds it to
this machine's `local.invalid` key document, and its receipts verify and answer.
(Since 0.3.0, `--trust-key` trusts the host of the bundle's key document that carries the
key, as `trust add` does, and is refused for this machine's own host: see the section above.
The bundle's key document is never merged into this machine's.)

## Rooting

`datumesh root --namespace <ns> --key <file> [--export <file>] <name>...` republishes this
machine's names under a rooted namespace `<ns>` (for example `mesh-test.datumesh.com/scratch_1_8b`)
whose key this machine holds (CONTRACT-1.8b L5). The names (`local/...` or full) are the rooting
set; `local.invalid/x` becomes `<ns>/x`. The key file is read in place: mode 0600, a 64-hex seed
on its first line (or a machine key file). It is never written to the configuration, the store
or the output. The host's key document is fetched through the client (the allowlist or `peers`),
and the key's id must be in it with a window holding now.

- A stored function keeps its descriptor, so its hash is kept. The latest version of each held
  cell of it is re-signed by the namespace key: the same cell (rooted), `fn_hash`, arguments,
  `value`, `valid`, `licence` and `summary`, with `tx` = `asof` = `issued` = now, `publisher` the
  namespace, and the namespace's host as signer.
- A formula's inputs in the set are rewritten to the rooted names, so its hash changes. An input
  that is not in the set, under this machine's host, is refused (`E_UNROOTED_INPUT`).
- Computed cells are never copied or re-signed: they are listed under `computed`, as rooted calls,
  so the mesh can recompute them.

Without `--export` this is a dry run: it writes nothing and prints the plan as one JSON line
(`namespace`, `key_id`, `functions` with `from`, `to`, `from_hash`, `to_hash`, `kind`, `cells`,
`computed`). With `--export <file>` it also writes a bundle 1 (`datumesh_http::bundle::build`,
mode 0600, a new file) that `datumesh-mesh import-signed` imports. Checks run in order and the
first failure is reported with nothing written, not even the export file. Nothing is sent
anywhere except the key document request.

## Configuration

`config.json` in the configuration directory (`$XDG_CONFIG_HOME/datumesh`,
`~/Library/Application Support/datumesh`, `%APPDATA%\datumesh`), installed with comments at
first run, beside the machine key and the alias map; the store and the resolver's index in
the data directory (`$XDG_DATA_HOME/datumesh` on Linux). Members: `allowlist` (default
`datumesh.com` and the test mesh `mesh-test.datumesh.com`), `forward_mesh` (default `datumesh.com`;
a home made before 0.5.1 keeps its `mesh-test.datumesh.com`, and is told on every command), `offline`,
`licence` (the licence of receipts for cells without inputs), `peers`, `timeout_seconds`,
`store`, `key_file`, `aliases_file`, `slice_fetch_max` (the most members one evaluation fetches for the
slices it reads and does not hold, default 50000; see [Slices a read fetches](#slices-a-read-fetches)),
`cache_mb` (provisional; not written into a new home's file, missing means 256, add the line to change it; also `DATUMESH_CACHE_MB`: the megabytes of answers and lists kept in memory between
requests, a whole number, default 256, 0 keeps nothing; what else a long `serve` or `mcp` process keeps follows it, about
520 MB in all at the default, and what a question needs while it is answered comes on top, as do the pages of the store
kept once read, whatever `cache_mb` says: up to 32 MB for each of its connections, of which at most 2 stay open when idle, 64 MB, and each question answered beside others has its own meanwhile; a larger value makes repeated
reads faster and uses more memory, a smaller one the opposite, and no figure changes, but with a small value or 0 fewer
`stale` answers can be given when another mesh cannot be reached; anything else is refused at start).
`open_licences`, the open list of 0.1.0 and 0.1.1, is
deprecated: still accepted, ignored (the gate needs no configuration).

The alias map (`aliases.json`) is a file, read at start and by `refresh`. Its default (0.5.1) is
`local/` → `local.invalid/`, and production's short names: `ecb/` → `datumesh.com/relay/ecb.europa.eu/`,
`treasury/` → `datumesh.com/relay/treasury.gov/`, `boe/` → `datumesh.com/relay/bankofengland.co.uk/`,
`scripture/` → `datumesh.com/scripture/`, `earth/` → `datumesh.com/earth/`. An existing home's file is
not rewritten; a short name its file lacks (`boe/` in a home made before 0.5.1, say) is taken from the
defaults in memory, and a short name the file has is the file's.

### Alias map file

The file is `{"entries": [{"short": ..., "full": ..., "tx": ...}, ...]}`. Each entry says that
`short` stands for `full` from the instant `tx` on (a lexical instant, SPEC 3.4).

- A `short` ending in `/` is a prefix entry, and its `full` ends in `/` too:
  `{"short": "ecb/", "full": "mesh-test.datumesh.com/ecb/", "tx": "2026-11-10T00:00:00.000000Z"}`.
  A call `ecb/fx_rate(...)` names `mesh-test.datumesh.com/ecb/fx_rate(...)`.
- A bare `short` (no `/`) may stand for any full name. A request (`get`, `prefetch`, `describe`)
  that resolves a bare name to a class (a class is bound at that name) not under
  `datumesh.com/std/` is refused with a local error (`Error::Request`; the message names
  `datumesh.com/std/`). It is not an envelope: a define code is not an answer's error. A bare
  name for a function (not a class) is not limited.
- A request is resolved at its asof (`?asof=`, else now): for each short name, the entry with
  the greatest `tx` not after that instant. An entry with a later `tx` does not exist yet.
  The answer's `resolved.aliases_tx` is the greatest `tx` among the entries that applied.
- A formula source may write a prefix alias as `@ecb/fx_rate(...)`: it is expanded to the full
  name before the formula is defined, so its hash is that of the source written in full. A
  bare `@name` is looked up among the bare entries.
- The older shape, `{"<short>": "<full>", ..., "tx": "<instant>"}`, is still read: every entry
  gets that `tx`.

Step 2.2 generates this file from the cells `datumesh.com/std/default(name: "<short>")`: each
cell's value is the entry's `full`, and its receipt's `tx` is the entry's `tx`.

## wasm

With `--no-default-features --features wasm`, the crate is the core's verification and the
call parser for `wasm32-unknown-unknown` (`verify`, `parse_call`; JSON in and out, through
`wasm-bindgen`), without the engine. `tools/wasm_smoke.sh` builds it and runs a Node test.

## Versions

datumesh-local 0.3.1 fixes `publish` across file systems; 0.3.0 added the MCP server (stdio and Streamable HTTP, MCP 2026-07-28), key
rotation, a host per machine and trusted machines, rooting into bundle 1, alias entries with
`tx`, and rule A, on datumesh-core 0.3.8, datumesh-engine 0.4.2, datumesh-formula 0.3.0,
datumesh-http 0.3.0 and datumesh-store 0.4.2 (spec-0.5.0). 0.2.2 (0.2.1 was tagged, not
published) followed spec-0.5.0 (classes in requests, describe, the loopback mesh document).
0.2.0 followed spec-0.4.2 (with spec-0.4.3's `E_FOREIGN_UNAVAILABLE` and unrooted namespaces). MSRV 1.97.

## License

Apache-2.0.
