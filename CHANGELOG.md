# Changelog

## Unreleased: private rows

Requires the unreleased datumesh-http with `publish::PRIVATE_LICENCE`.

- **One's own rows can be recorded in one's own home under the licence word `private`**: with `publish`, `import-table --publish`,
  `import-file` and the MCP tool `publish`. Before, every restricted licence was refused there, so a company's private books could be recorded only
  under a licence that gives them to everybody. Figures over them need `licence accept private` once and carry the word.
- **Nothing private leaves the home:** `export`, `root`, `publish --to`, `publish --to-folder`, `import-table --to-folder` and the MCP tool
  `publish_public` refuse such rows and the figures over them with `E_LICENCE_NOT_PUBLISHABLE`. So `export` is no copy of such books: copy the folder.
- Every other restricted licence is refused at home as before.
- **Fixed: `publish --to-folder` and `import-table --to-folder` wrote a row under `LicenseRef-datumesh-local-derivation` into the folder**, the word of a
  result over several restricted licences, which no other way out gives (all versions with `--to-folder`). A publisher's own rows under
  its own restricted terms go into a folder as before.

## Unreleased: what-ifs read the lists once

Requires the unreleased datumesh-store with `SqliteOptions::sqlite_cache_mb`, and datumesh-engine with `whatif_current`.

- **A what-if that names no instant keeps the lists of recorded rows it reads in memory**, as recorded and without its changes, for the next question or
  what-if, as an ordinary question does; so does one of several requests, or of a slice. One with an `asof` keeps none. Like a question, such a
  what-if now waits for a write in flight.
- **Change of behaviour: a list in a what-if is in the order of its keys**, as the books give it; it was in the order of the cell ids. A Python
  function whose value depends on the order of the rows can give another figure in a what-if than before. Formulas are as they were.

- **Each connection to the home's store keeps up to 32 MB of the pages it has read**; it was SQLite's own 2 MB, so lists of some thousand rows were
  read from the file again within one question. Questions asked one after the other use one connection. At most 2 stay open
  when idle (8 before), 64 MB beside what `cache_mb` allows; questions side by side open their own and do not wait for one. A PostgreSQL store is as before.

## Unreleased: the first publish into a folder

- **Fixed: `publish --to-folder` refused the first file with a formula when it made the key in the same step** (`E_KEY_NOT_VALID`, "issued is outside
  the key's validity window"); a second try worked. The new key began a moment after the clock its figures are signed with.

## Unreleased: checks beside a figure (SPEC 16.10; provisional)

Requires the unreleased datumesh-core, datumesh-store, datumesh-engine, datumesh-formula and datumesh-http with `checked_by`.

- **A class may name the methods that check a method**, `"checked_by": {"movement": ["bank_agrees"]}`: a check answers `agreed`, `explained` or
  `not_agreed`, and takes no figure away. `describe` shows them. 0.7.2 and earlier refuse such a class.
- **`get --checks`, `calc --checks`, `whatif --checks`** say what the checks on the figure's way answer, in one line and a line for each of the
  first ten that do not agree: `Not agreed: 3 of 2200. 40 not checked, 5 explained.` For `get` and `calc` the words are on stderr. The
  JSON has `checks` beside the answer: `get` gives `{"checks": ..., "envelope": ...}`, the envelope as without the option. Without `--checks`
  nothing changes.
- **The MCP tools `get`, `calc`, `whatif`, `interval` and `explain` always ask**, and say it under the figure and as `checks` in the structured content,
  beside the answer and never in its `envelope`; each answer of a `whatif` with several requests has its own, beside its `scenario`.
- **Of a list, the checks of all its members together**, each check once, not only of those given.
- **`serve`**: `dm_checks=1` at `/cell` and `/slice`, `"checks": true` in `POST /whatif` and `/x/calc`.
- **Another host's cells** are asked for there; one that cannot be asked, or a host of plain files, counts as one `not checked` a function.
- **New: `Resolver::get_with_checks`, `Reply::checks`.**

## Unreleased: classes and all recorded cells in an export

- **Fixed: `export` carried neither classes nor their methods' names**, in every version with classes (0.7.2 too): after an `import` every method of a class
  was `E_NAME_UNBOUND`, though its cells were there. A bundle now has `classes` and `class_bindings`, and `import` binds them and says how many
  (`classes`). A program of before reads the rest of such a bundle. A name bound here to another class stays, as with a function,
  and `import` says so. The bundle of a home without classes is byte for byte what it was.
- **Fixed: a recorded cell published without a `tx` was left out of `export`**, and of what `refresh` and `publish_cells` name.

## Unreleased: the rows whose value is this (SPEC 15.13; provisional)

Requires the unreleased datumesh-core, datumesh-store, datumesh-engine, datumesh-formula and datumesh-http with `where`.

- **`where(read, value)`** is the rows of a recorded function whose value is this: `count(where(local/row/date(row: *), day))`, and with `for_each`
  another column of the same rows. Its figure rests on those rows and on no other. It comes right when a row comes in, leaves or is
  recorded late, in `get`, `calc`, `whatif`, `warm`, `serve` and the MCP tools. The guide says when to take it and when `filter`.
- **`explain` and the lineage of `calc` say what such a list holds**: beside the entry, `rows`, for example `local.invalid/row/date(row: *): rows whose
  value is 2026-03-01`.
- **Of another host's recorded function** the whole list is fetched first, as for any list, and the rows are taken from it; only their licences
  are judged.
- **`publish --to-folder`** works a figure over such rows out again when a row comes in, leaves or gets another cell at a listed key.
- **Back up the home first: 0.7.2 and earlier cannot open it afterwards.** The store gets one more migration (SQLite 20, PostgreSQL 24)
  at its first use, and an older program then refuses it: `the database has migration 20, which this version does not know`. Stop a
  running `serve` or `mcp` of an older version before.

## Unreleased: rows that an export left out

- **Fixed: `export` left out every row that was published without a `tx`**, in every release until 0.7.2, without a word. The home that
  recorded them counted them; a home that imported the bundle did not, and its totals were too small.
- **A home made by an earlier release exports all its rows now.** Export it again, and import that bundle where the first one went.
- Such a row is also in the list of what `publish` wrote.
- **Fixed: `import-file` refused every new function** (`binding start ... is earlier than the mesh clock`), since it bound the name a moment
  before the publish looked at the clock.
- **Fixed: `import` refused every withdrawal** (it stood under `failed`, and the command ended as if all were well), so the other home kept a
  value that had been withdrawn. It takes them now, from bundles of earlier releases too.

## Unreleased: old totals in a published folder

- **Fixed: `publish --to-folder` could leave an old total in the folder**, from 0.7.0 to 0.7.2, at the second publish and later:
  - a total over a list that held exactly one row did not see a second one;
  - a total over a list of worked-out figures did not see a change in the rows below them.
- **A folder that is wrong comes right at its next publish.** `check-folder` could not show it: every receipt was true for its own time.

## Unreleased: a formula that stops (SPEC 15.12; provisional)

Requires the unreleased datumesh-core, datumesh-store, datumesh-engine, datumesh-formula and datumesh-http with the word `stop`.

- **`stop(text)`** gives a figure no value, with the reason its author wrote, and nothing above it has one. `get`, `calc`, `whatif` (one
  request and several), `explain`, `warm`, a slice and `serve` say it: on the command line and in the text of an MCP answer
  `No figure. <text>` and `Stopped at: <cell>`, in the structured content `fault` `E_FORMULA_STOP` and `stop`. A calculation's
  own `stop` names no cell. Exit codes are those of any fault.
- **A list says which texts its left-out ids gave**: `left_out.stops`, `{text: count}`, and in words.
- **A stop that another mesh answers is a stop here**, not a missing input, and its cell is never left out of a list in silence.
- **`publish --to-folder`** leaves out a figure that stops, and names it with its text.
- **Tests**: `"expect": {"fault": "E_FORMULA_STOP"}`, with `"text"` for one text only. The branches of a run that stopped count only for a
  test that expects that stop.
- **New: `Error::Stopped`**, with `Error::code` `E_FORMULA_STOP`.

## Unreleased: the regular figures beforehand

- **`datumesh warm <file> --day <date>`** (provisional) asks a pack's regular figures, listed in one file, so that they are held when
  somebody asks; what goes over the limit of steps is asked in parts. A single question that stops at the limit is asked again as
  long as it goes on from there: a year's figure whose lists were corrected gets through in several asks.

## Unreleased: an error says its code once

- **`calc` said the code of every error twice** ("E_FORMULA_DIV_ZERO: E_FORMULA_DIV_ZERO"), on the command line and in the MCP answer. It
  says it once. No code and no other word changes.

## Unreleased: whether held figures are right

- **`datumesh recheck`** (provisional) answers held figures twice: as `get` would today, and worked out anew from the recorded cells
  alone. It names every difference and the figure where it starts (`starts_at`). A sample of 100 unless `--sample` or `--all` says otherwise;
  it writes nothing and fetches nothing. Exit 0, 1 (a figure differs) or 2 (not done).

## Unreleased: a question that stops at the limit goes on when asked again

- **What a question had finished when it reached the limit of steps is kept** (provisional), at most 10,000 new figures at each stop.
  Asked again, it goes on from there. The message says how many figures were kept; with none it says to ask for a part first. The limit
  itself is unchanged, and so is every figure.
- **A question with an `asof` that reaches the limit says that it keeps nothing.** It said that what a part works out is kept.

## Unreleased: several figures under one change

- **`whatif` takes several requests** (provisional): a list as `request` in the MCP tool, more than one request on the command line, `cells` in
  `POST /whatif`; at most 64. All are read under the same change and as of one instant, and what they share is worked out once.
  Each answer carries its request, and its own error if it has one. One request is answered as before.
- **`DATUMESH_CACHE_MB` holds with `--home` too.** It was read only without it, so a home named on the command line kept its file's
  `cache_mb`, or 256, whatever the variable said. When set it goes before the file, as before; the help says so.
- **The licence of a figure's inputs is judged without opening their receipts a second time**: the engine, which has read them, gives
  licence and signer. What is allowed and what is refused is unchanged.
- **A what-if reaches every list.** Its answer is the one the books would give if the change were recorded. **Answers of released versions
  change:** a row added or removed under one slice is so in every list, range and whole column it belongs to; a removed row read alone has
  no value, nor has a figure that needs it; **a value for a cell that is not recorded, `--set` too, puts the cell in its lists**, as does the
  `vary` of a `solve`; a list over a class's objects counts the objects a change adds and leaves out those it removes; two different
  values for one cell are refused (`E_CANON_ARG_DUPLICATE`), and so are a value and a removal of one cell (`E_SLICE_MEMBER`), with a sentence that
  names the cell. The same value under two lists, or by a value override and under a list, counts once; two value overrides of one cell stay
  refused.
- **The MCP tool `whatif` refuses a member of an override that it does not know**, `members` among them, and names those it does. It passed
  them over, so such a change changed nothing and nothing said so.
- **A what-if names the cells it adds to the books** (provisional): `Not recorded: <call>` in the text, `not_recorded` in the JSON (ten at
  most, then `not_recorded_total`), so a mistyped key is seen. Another mesh's cell that is not held here is asked for first; one that its
  mesh does not tell is not named.
- **A changed cell of another mesh is not fetched** for a what-if: the change says what it holds. A list of another mesh from which a row is
  removed is fetched first when it is not held; it was refused.
- **A mesh that follows the older rule for what-ifs is told of**, once in a process, on standard error and in the tools' text, when it worked a what-if
  out: `<host> follows an older rule for what-ifs: a changed row may be missing from some of its totals.`
- **A scenario of a slice of a computed method** works out what its members share once.
- **A what-if over the limit of steps gives its own advice**: ask for a part of the figure. It said that what a part works out is kept,
  which is so for `get` and never for a what-if.

## Unreleased: nothing written in a definition is passed over

- **A member that is not read is told**, in `publish`, `publish --to-folder` and `define --class`: once for each name, with how many
  places have it and the first (standard error, and `warnings` of the MCP tools). It was ignored without a word. `description` on a
  function line is one (words about a function go in a `catalog` line), `valid` on a cell line another (it is worked out from the
  arguments).
- **A slip in a definition is refused**, on a class, function or formula line and in an inline method: a member that is a slip of a known
  one (`bonud`: did you mean `bound`?), or one that says what is defined where it is not read (`applies_from` on a formula line,
  `source` on a function line), with the line, the member and the known ones. **A change for a file accepted until now:** 0.7.1
  ignored it, so a class with a misspelt `bound` began at once.
- **A refusal names the line of the file as it is**, blank lines and formula lines counted.
- **`applies_from` where there is nothing to apply from is refused**: a class without a parent, a method the parent does not have, a
  recorded method, a value that is no day.
- **The MCP tool `define`** refuses an argument it does not have, and a signature or tests beside a class; it ignored them.

## Unreleased: a test may withdraw a cell

- **A test's `inputs` take `{"withdrawn": "<reason>"}`** for a cell, in the mesh's form and with its checks: the cell has no value in
  that test. So a function that reads itself and never lacks a value, such as a factorial, can have the test of its absent case that
  a public mesh asks for, and be rooted and imported. An input may name the function itself at its first definition.
- **A home that cannot be read is told as that** in `define` with tests, `whatif` and the other places that take a call:
  `store: <call>: <what the store says>`, where the text was `<call>: env`.
- **The check before a public publish counts a computed cell that comes to nothing as absent**, as the mesh does: a balance whose
  earlier day has no value was listed as missing its test.

## Unreleased: another mesh's subclass

- **A subclass of another mesh that inherits a method can be read.** Its `describe` was refused (`E_DESCRIBE`, a fault of
  datumesh-core), and every read through the class said `E_NAME_UNBOUND`. The class that defines the inherited methods is now held
  with it; a subclass whose parent is not found that way is `E_INPUT_UNAVAILABLE`, naming the parent.
- **A class or a name whose fetch failed says so** with its code, not `E_NAME_UNBOUND`. A host that answers `404` for the name has
  answered: the name is not bound there, as before.
- **A method read by its cell URI or in a calculation first no longer locks its class out.** The home held the method's name by itself
  and then could not hold the class, so `N(keys).m()` and `describe N` failed from then on; homes in that state are cured too.

## Unreleased: rooting a formula that reads itself

- **`root` accepts a formula that reads itself** with other arguments (15.12), as a balance reads the day before. It answered that
  the formulas of the set read each other. Formulas that do read each other are accepted too when an argument changes on the
  way, and refused when none does.

## Unreleased: a list over a class's objects (the class layer, SPEC 5.6, 16.1)

- **`get` and `whatif` take a slice of a computed method over its class's keys** when the class names the recorded methods that
  list its objects (`extent.objects_from`): the objects as recorded at the `asof`, or now, those of another host fetched as a slice of them
  is. A scenario's overrides add no object to the list. Another open argument needs its `extent`.
- **`calc` ranges over a class's objects too** (`sum(<class>/m(k: *))`, `count`, a filter on the list), as a definition does; it
  answered `E_FORMULA_UNBOUNDED`. The class of another host is fetched for it, in `calc` and in `define`, where only its method was.
- **An override may say the day it applies from** (`"applies_from"` beside its formula, SPEC 16.3), in `define` and `publish`: before
  that day of the books the parent's method answers. The answer of `define` gives the days back (`applies_from`, only when there is one).
- **A warning, never a refusal, when a class is defined again and loses its list**: a method of `extent.objects_from` is another function
  with no recorded values, where the one before has some. `define` and `publish` say it with both hashes: `Defined::warnings`,
  `Published::warnings`, the member `warnings` of the MCP tools' answers (only when there is one), `warning: ...` on the command
  line's standard error.

## Unreleased: an answer names the limit it reached

- **A question over the fuel of one question says so.** It answered a bare `E_EVAL_UNAVAILABLE`. The code stays, as SPEC 5.5
  and 15.12 have it, and beside the envelope the answer now names the limit (`E_FORMULA_BUDGET`, 10,000,000 steps)
  and what to do: ask it in parts, whose figures are kept. The command line says it on stderr, the MCP tools in the error's
  text, `serve` in the `Datumesh-Detail` header; `calc` and `whatif` say it too. The limit is as it was.
- **A `solve` the limit ended says so.** Its fault is `E_WHATIF_NO_SOLUTION` either way (SPEC 5.9); the words now tell a
  search that found nothing from one that was stopped, with the limit.
- The MCP `get` no longer works a failed question out a second time to look for a note about it.

## Unreleased: a value is of its function's type (SPEC 8.1; provisional)

- **A silent wrong figure is gone.** A number recorded in a function that returns a string compared equal to every string.
  `publish`, `import-table` and `publish --to-folder` (through datumesh-http), `import` of a bundle and every fetch from
  another host now refuse a value whose type is not its function's declared one (`E_RETURN_TYPE`), and, where the return
  declares `classes`, one that is not the key of an object of one of them (`E_KEY_ENCODING`), naming the cell. The check of a
  folder names such a receipt.
- **A value recorded before** is not answered and not calculated with, in a formula or a Python function: `E_RETURN_TYPE`.
  Publish it again with its declared type; the new version answers.

- **A chain or a label over such a value says so.** A link refused for its value (`x.link().rate()`) was answered as if the
  name were not bound.

## Unreleased: a list of worked-out figures

- **`get` answers a slice of a computed method** whose definition lists the ids of its open arguments (`extent`), such as
  `local/balance_sheet(line: *, as_at: 2025-06-30)`, as it does a stored one: in the command line, the MCP tool in both
  profiles and `serve` (with datumesh-http's `/slice`). Each member is what `get` of that one cell answers. An id with no
  value is left out, and the answer says so: `left_out`, `{"count", "reasons"}`, counted over the whole list on every page
  (the text says "left out"; a mesh's `/slice` counts its page). There is no `calc` call when an id was left out: it would
  fail on it. An argument with no ids is refused with `E_FORMULA_UNBOUNDED` and what to do.
- **`whatif` takes such a slice** of this machine's methods: a value for each member, no receipt.
- **`prefetch` of another mesh's computed slice** holds the members' receipts, not as versions of stored cells, and says how
  many ids the mesh left out (`left_out`, only when there are any). A page with no member and a `next` no longer ends the walk.
- **A slice's `next` asks for the slice the request named.** For a slice of more than a page read with an `asof` or a pin,
  `next` was the bare call, so the second page answered as of now, and by the name's present binding. It now carries both. A
  request that names neither has the `next` it had. The `calc` call it suggests has the `asof` too (`{"formula", "asof"}`),
  and is left out for a slice pinned to another function than the name is bound to, which a formula cannot name.
- **A slice of this machine as of an instant** leaves out a member first published after it; it failed with
  `E_FOREIGN_UNAVAILABLE`. For another mesh's slice, a cell is left out only when its host answers `not_covered`; any other
  answer without a receipt (an error, `unlicensed`, `pending`) fails the read with its code and the cell.
- `calc` and `publish --to-folder` find the reads inside an object value's keys (`Ast::children`, unreleased datumesh-formula).
- Needs the unreleased datumesh-http (`/slice` of a computed method, for `serve`).

## Unreleased: many new questions in one process

- **The licence gate opens an input receipt once.** The licence and signer of each input receipt read are held by its
  hash (at most 900,000 receipts, about 45 MB), and an evaluation decides once for each (function, licence, signer)
  instead of once for each member of a list. No decision outlives the evaluation, so an acceptance, a declaration or a
  binding changed by another process is judged by the next one, as before.
- **Fixed: a change missed on a PostgreSQL home.** While another process was writing, the store's order number reads as
  unknown (0); two such readings in a row were taken for "nothing changed", and a version committed in between was not
  seen until the next one. An unknown number now always makes the process look again.
- **A calculation no longer empties the memory.** Every new `calc` binds a name of its own, and each binding cleared the
  engine's memo, so a long `mcp` or `serve` process began every question afresh. A calculation's name is new and nothing
  can have read it: its binding clears nothing. A definition still does, when it binds something.

## 0.7.2 (2026-12-25)

Needs datumesh-engine 0.8.2, datumesh-http 0.7.2 and datumesh-store 0.8.3.

- **Fixed: an old figure could be given as today's**, in every release from 0.6.0 to 0.7.1. Two ways into it:
  - A formula that chooses (`if a then b else c`) went over to its other input while both were equal, someone asked, and that input
    changed later. The figure, and every figure above it, stayed at the old value.
  - A formula fell back (`otherwise(x, y)`) because `x` could not be worked out yet. Once it could, the figures two or more steps
    above (in 0.6.0 to 0.7.0: one or more) stayed at the fallback.
- **What a home already holds is proved once more.** Notes of earlier releases on what a held figure rests on are no longer trusted: each
  held figure is checked against its inputs the first time it is asked for, and worked out again only if one of them changed. The
  first question over a large home takes longer, once. Recorded cells and receipts are not changed.
- **Back up the home first: 0.7.1 and earlier cannot open it afterwards.** The store gets one more migration (SQLite 19, PostgreSQL 23)
  at its first use, and an older program then refuses it: `the database has migration 19, which this version does not know`. Stop a
  running `serve` or `mcp` of an older version before.

## 0.7.1 (2026-12-23)

Needs datumesh-engine 0.8.1, datumesh-http 0.7.1 and datumesh-store 0.8.2.

### The stale read (item 1)

A long-lived process (`serve`, `mcp`) that had read an input computed a formula from it after another process
published a new version, answered the old result and stored it; later readers, fresh processes included, took the
stored result as fresh (the lineage check looked only for input versions recorded after it). Tests first:
`tests/stale_read_071.rs`.

- **Each request catches up with the store first.** Every request that reaches the engine (`get`, `calc`, `explain`,
  `verify`, `whatif`, `describe`, `prefetch`, every MCP tool that reads, and every route of `serve`) reads the store's
  order-number horizon (`SELECT max(seq)` on an index: one statement) and compares it with the horizon the memory
  last caught up with. If it moved, the engine's memo and the mesh's latest answers are cleared. The engine is then
  told the horizon (`Engine::memo_known_through`), so what the request computes is born no later than it: a version
  written by another process after the check is above the result's lineage check, and the next read walks.
- **This process's own writes do not clear the memo.** A fetch, a prefetch, a refresh and a scenario's fetched slices
  tell the mesh of each version they add, as before; the horizon then moves without a clear when the versions
  recorded since are exactly the latest versions of the cells told (order numbers are unique and, on SQLite, have no
  gaps, so the count proves no other process wrote in between). Otherwise the next request clears. A publish, a
  definition and a refresh still clear the memo at their end, as 0.7.0 did; the horizon is read before that clear,
  so a version another process writes after it is seen by the next request.
- **Not stored, and mended on read** (datumesh-engine 0.8.1): a result that read a stored input from memory is not
  stored when that input was replaced meanwhile; a stored result whose direct inputs were replaced before it was
  computed is found stale on read and computed again, which mends a home where 0.7.0 stored one.

### Accounting (items 2 and 4)

Tests first: `tests/accounting_071.rs`.

- **Text tables (item 2).** `import-table --value status:string` wrote the return in the number form and failed with
  `E_CANON_UNIT`; a return that is not a number is now the bare type name (`"returns": "string"`). A `--value` with no
  `:<type>` and no `--unit` whose values are not all numbers is taken as text and said on stderr; a numeric column with
  no type and no unit is still refused. The type is read from every row (up to the row limit, or `--limit`) before the
  import, chunked or not. The help shows `--licence`, `--summary` and the choice `--own | --relayed-from` as required,
  and says a `--map` file may supply the licence and the summary; the import-table section of
  `docs/publish-to-folder.md` has a text-table example.
- **`calc --asof` over a formula that reads a formula (item 4).** It failed with `store: the input receipt <hash> is not
  held`: a read as of a past instant stores nothing (`store_past_reads` off, unchanged), and a computed receipt
  carries its issue time, so asking again gives another hash. The lineage now takes the receipts and slice manifests
  the evaluation itself made, in memory (datumesh-engine 0.8.1 `keep_unstored`), when the store does not hold them:
  every input of the answer, however many past computed figures it reads (a box reading several sums). Nothing more
  is stored. Also tested in `tests/calc_asof_071.rs` (two past computed inputs).

### A Python function runs once for a table (item 3)

Tests first: `tests/python_table_071.rs`. On 0.7.0 `run` over 200 positions (a script reading three slices) took 177 s
and about 1.7 GB, and memory grew about 16 MB a row at 3,000 positions until it was killed; a `calc` over the rows
after one input changed took 104 s.

- **The cause.** The script itself ran once: each other row was then asked as a request of its own, and every such
  request read the function's slices again, each member checked by the licence gate (its receipt read from the store
  and parsed) and the slices' member sets written again. The cost of a row grew with the size of the slices, so a
  table cost rows times members, and each row's answer in the engine's memory held its own copy of the slices it read
  (the 16 MB a row at 3,000 positions, 75,000 legs).
- **One request answers the table.** The evaluation that runs the script tells the engine the table's other rows
  (`datumesh_engine::also_computed`, engine 0.8.1); the engine answers and stores each in the same request, at the
  same asof, from the table the runtime holds: the slices are read once, and every row's receipt cites the reads made,
  as before. Within one evaluation the licence gate decides each input receipt once. A later read with no input change
  answers from the stored rows; after an input changes, the next read runs the script once for the table. 50 rows: from
  13.6 s to about one run's time.
- **Memory.** The rows share the request's slice reads, so nothing grows a row. The sandbox's instance and the guest's
  thread are dropped at the end of each run (as in 0.7.0: they were not what grew).

### A default build reads a Python function's published cell (item 8)

Tests first: `tests/python_cell_read_071.rs` (a files host) and `tests/python_cell_read_071_mesh.rs` (a mesh). A build
without the cargo feature `python` could not read any cell of a Python function: core refuses `lang: python` in every
parse of a descriptor, so the name was never bound and `get` failed with `this build does not take Python functions`.

- **The descriptor is kept by its hash.** From a files host or a mesh, a Python function's descriptor is checked by the
  SHA-256 of its JCS form and stored without the schema parse (`Store::put_descriptor_hashed`, store 0.8.2); from a mesh
  the client checks the hash (datumesh-http 0.7.1). A descriptor under another hash is `E_FILES_DOC` (files host) or
  `E_FN_HASH_MISMATCH` (mesh) and names the hash it has; nothing is bound.
- **Its cells are read as a stored function's.** The published cells answer `ok` with the publisher's receipt, and a
  second read offline answers from the store; a cell nobody published is not computed.
- **Verify.** A leaf receipt is checked by its signature, at `signed`; a computed one (with inputs) also at `signed`,
  since the recompute needs the descriptor parsed: it is never said to be `recomputed`.
- **Unchanged.** `define` of a Python descriptor, `define --python` and `run` are refused as before, naming the feature.
  With the feature on, nothing changes.

## 0.7.0 (2026-12-19)

Route 2 (a folder of plain files as a host: computed outputs, kept pages, rebinding) and Python functions, stage P1 (DRAFT-spec-python-p1.md section 17; CONTRACT-python-functions.md 1-3; ADDENDUM-python-files-and-route2.md 1). Tests first: `tests/files_070_*.rs`, `tests/python_p1.rs`, `tests/python_p1_nofeature.rs`. Needs datumesh-core 0.4.1 (`code.sandbox_checksum` and the `E_PY_` faults). The home index (an index of kept member pages) is not in this release.

### Release notes

- **Rebind.** A folder's function can be bound again: a `function` or `formula` line that differs from the folder's last binding (a different descriptor) is a rebind, and it must start later than that binding; one that does not is refused with its own message. A line that describes the last binding (same code, body and signature) with `bound` equal to its start is not a rebind and writes nothing new; a change of only the unit, the description or another member is a rebind. A rebind carrying its own start is published at that start and starts the members file again.
  - **How a home sees a newer binding:** a cold read with no asof of a stored cell of a files host the home does not hold checks the name's binding at the host once per process and takes a newer one, as `refresh` does, then reads the new function's cell. A name's binding is read at most once per process (`refresh` reads it again). A name first imported from a files host binds its whole history, so a single old cell read as of before a rebind answers from its own versions file and receipt, and a slice as of before a rebind is refused with its reason.
- **What 0.6.2 refused and 0.7.0 accepts:** a `formula` line in a folder (0.6.2: computed functions in a folder are refused). `publish --to-folder` now publishes formula lines and computes their outputs under the host's key, and a function line that carries `formula` is published as a formula line.
- **Binary size.** The binary grows with the cargo feature `python` (wasmtime and the component model). The `datumesh` command 0.7.0, which has the feature, gives its release binary's size beside 0.6.2's in its changelog.

### Route 2 (folder hosts)

- `publish --to-folder` publishes formula lines and computes every held output of them under the named host's key (`computed_by <host>#<key id>`), carrying every input receipt, recursively, and every slice manifest at `manifest/<slice id>/<members hash>`. `check-folder` resolves every `inputs` entry (`E_INPUT_UNAVAILABLE`) on top of the receipt and descriptor checks. A third party reads a computed output from the folder (trust `computed`), with its lineage kept in the home so it verifies offline.
- Every formula's callees are checked against the file and the folder before anything is written (`file:line`, naming the callee). A run computes the outputs of the formulas the folder already binds for new keys, and again the held outputs whose lineage reads a cell that gained a version (or a slice that gained a member).
- Member pages with a `next` are append-only and kept in the home: a cold read fetches the last page again, and a full page only when it is not kept; kept pages are dropped when the binding's `fn_hash` differs. A slice's versions and receipts are fetched on up to 8 threads of the blocking client per host. The cap holds for one read: two reads at once in one process (a library user's two threads) can together ask one host for up to 16.
- Discovery documents (key document, files document, the mesh-document 404 verdict) are kept in the home (`files-discovery/<host>.json`) for one hour; offline uses them with no limit; `refresh` fetches them at once. A files host's bindings file is requested once per process.
- A computed output of a files peer is held (`files-computed/<host>/<cell id>.json`, a pointer to the receipt in the store) and answered with no request; `refresh` and a cold read renew it. `refresh` of a files-host name and its held cells goes through the files, not a mesh document.
- `publish --to-folder` says a refusal first; the unit note follows it and is not printed for a refused run.

### Python functions (stage P1)

Every name here is provisional until the owner approves it.

Python functions, stage P1, stop 2 (DRAFT-spec-python-p1.md section 17; CONTRACT-python-functions.md 1-3; ADDENDUM-python-files-and-route2.md 1). Tests first: `tests/python_p1.rs`, `tests/python_p1_nofeature.rs`. Needs datumesh-core 0.4.1 with its `python` feature, which this crate's `python` feature turns on.

- **The cargo feature `python`** (off by default; implies `resolver`): a function whose descriptor is `lang: python` is evaluated by the sandbox component (sha256 8ef324df...b79c) on wasmtime 50.0.1 with the fixed clocks (every wall clock reads the asof, asked of the engine only when the guest reads it), a fixed random stream, no preopens, a 768 MB memory limit and fuel. The component is taken from `<data dir>/components/<sha256>.wasm`, checked by its hash, and downloaded once when it is not there (below). A missing file in an `--offline` home or one that does not hash to its name is an `error` naming the checksum and the path. A build without the feature refuses such a descriptor (`E_SCHEMA` at `$.code.lang`, from datumesh-core 0.4.1: "this build does not take Python functions"), and `define --python` says the build has no Python runtime.
- **Column mode.** One evaluation of the body computes the whole table as of the asof, and `get` of any output cell stores every row (the runtime answers each cell from the table and replays the reads, so every row's receipt lists the lineage). A fresh instance for each evaluation. A changed input makes the whole table stale. The gate binds `read`, `slice`, `blob` and `asof` to the store at the evaluation's asof; the lineage is the receipt hashes of the cells and blobs read and one `slice:<id>:<members hash>` entry for each slice.
- **Faults** (`E_PY_INPUT_UNDECLARED`, `E_PY_RAISED`, `E_PY_VALUE`, `E_PY_OUTPUT`: `not_covered`) are kept in `<data dir>/python-faults/` with the reads they rest on, and answered again, with no component and no run, while those reads give what they gave. **Failures** (`E_PY_TRAP`, `E_PY_BUDGET`: `error`, `E_EVAL_UNAVAILABLE`, the code in the detail) are kept nowhere. The table is checked against the signature host-side: a missing column or key, a row that does not fit, a repeated row are `E_PY_OUTPUT`.
- **An extra column is `E_PY_OUTPUT`.** A table with columns the signature does not declare is refused, naming them (sorted): the component passes them through, and the detail says a function returns one value a row, and to define one function for each measure or return one long table with the measure as a key column.
- **The compiled component is kept** (`datumesh-pycache`, a crate of this repository, published with datumesh-local): the first evaluation in a home compiles the component (about a minute, and says so once on stderr) and keeps the result in `<data dir>/components/<sha256>.<wasmtime version>.cwasm`, with its checksum in `<data dir>/components-sums/`. A later process loads it only after the checksum matches; a damaged file is compiled again and replaced; a home that cannot be written runs without the cache. The crate holds the only `unsafe` call; this crate keeps `#![forbid(unsafe_code)]`. `DATUMESH_PY_FRESH_ENGINE=<home>` (a test switch, only with the cargo feature `test-switches`) makes evaluations of that home start without the in-process engine, as a new process would.
- **`Config::python_fuel`** (config member `python_fuel`, a whole number): the Python fuel of one evaluation in WebAssembly instructions (default 20,000,000,000). It is kept apart from the engine's request fuel in this stage.
- **`datumesh define <name> --python <file.py> --signature <json> --input <name>...`**: stores a descriptor with the source as the body and the component's checksum as `code.sandbox_checksum`; every `--input` must be a bound function.
- **`datumesh import-file <path> --function <name> [--key k=v]... --media <type> (--own | --relayed-from <name> <url>) [--licence <id>] [--summary <text>]`**: the bytes in the store by hash and one signed stored cell whose value is `<sha256>:<length>:<media>`.
- **`datumesh_local::cli::run_with_clock`**: `cli::run` with a clock for every "now" of the command.
- **`datumesh run <name>`**: runs a Python function's job now, through the code path of `get`, so the rows stored are the ones a `get` stores. It says `run <name>: <n> rows written in <secs> s, fuel used <n>, as of <asof>` (exit 0); when the table is current it evaluates and stores nothing (`<n> rows are current as of <asof>; nothing to run`, exit 0); a fault is shown without evaluating again (exit 1); a failure is tried again next time (exit 1); a name that is not a Python function is exit 2.
- **The sandbox is downloaded once** when it is not in `<home>/components/<sha256>.wasm` and the home is not `--offline`: from the release asset `https://github.com/datumesh-com/datumesh-python-sandbox/releases/download/sha256-<hex>/sandbox.wasm` (the address is compiled in; nothing from a descriptor, the configuration or a peer changes it). It is streamed to a temporary file, checked against the function's `sandbox_checksum`, and renamed into place; a different hash is the failure `E_PY_SANDBOX_CHECKSUM` (both sums named, nothing kept, not memoised). One line on stderr says so before the download. `--offline` says the sandbox is not in the cache and names the path.
- **Known limit:** a build without the feature cannot read a published cell of a Python function, from a folder or a mesh: fetching the cell stores the function's descriptor, which datumesh-core refuses without its `python` feature, so the `get` fails (`E_FILES_DOC ... E_SCHEMA`). No earlier release could read such a cell either. The `datumesh` command has the feature. A later version is to read the stored value and check its receipt without it.
- **Names:** the descriptor member is `code.sandbox_checksum` (it was `code.runtime`; nothing carrying the old name was released).

## 0.6.2 (2026-12-14)

Patch: loading a big table in chunks, no silent drop of computed functions in a folder, `prefetch` from a files-only peer, and a cold `get` over two slices of one peer table. Tests first: `tests/import_table_062_chunks.rs`, `tests/files_062_no_silent_drop.rs`, `tests/prefetch_062_files_peer.rs`, `tests/peer_cold_two_slices_062.rs`.

- **`import-table --allow-chunks`** (with `--publish` or `--to-folder`). It publishes the table 1,000 rows at a time, so the memory a load needs stays small, and the memory refusal of 0.6.1 does not apply.
  - The refusal now ends: `split the table, or load it in chunks with --allow-chunks`.
  - A load that fails part way says `import-table: stopped after N of M rows were published (chunks of 1,000); run the same command again to publish the rest. <cause>`. The rows already published stay, and the same command run again publishes the rest, with no duplicates.
  - Without the flag nothing changes.
- **Computed functions in a folder are refused, not dropped.**
  - **Before:** `publish --to-folder` silently left out a `formula` line, and wrote a function line that carried `formula` as a stored function with an empty body.
  - **Now:** either is refused (exit 1). The message names `<file>:<line>` and the function, and says computed functions in a folder are not supported yet. Nothing is written to the folder.
- **`prefetch` of a slice from a files-only peer works.** It failed with `E_MESH_DOC`, because it always asked the host's mesh document for a `slice` endpoint. It now reads the function's binding and `members/` from the folder, keeps the members that match the slice, and holds their versions and receipts. The probe order of SPEC 9.10 (the mesh document first) is unchanged. The same route serves `refresh` of a held slice.
- **A cold `get` over two different slices of one peer table, through two local callees, works.** It gave `E_EVAL_UNAVAILABLE` with no detail, and worked only after a warm-up `get` of a callee.
  - **The cause:** the files route fetched every member of the function, not only the slice's. A second slice then carried members of the first, which stopped the evaluation.
  - **The fix:** the files route now keeps only the slice's members. The held slice's `members` count is now the slice's own (it counted the whole function).
- **Test switches** are read only in a build with the cargo feature `test-switches`, which is not a default feature and not in release builds. Both are environment variables, for the tests: `DATUMESH_TEST_FREE_MEMORY` (the free memory the refusal sees) and `DATUMESH_TEST_FAIL_CHUNK` (makes chunk n fail).

## 0.6.1 (2026-12-13)

Patch: a faster `import-table --publish` (piece 3, CONTRACT-piece3-final.md), one name rule for `import-table` (fault 1), the two-step route (fault 2), and a refusal of tables that will not fit in memory. Tests first: `tests/piece3_fast_import.rs`, `tests/import_table_061_routes.rs`, `tests/import_table_061_memory.rs`. Requires datumesh-store 0.8.1 (one transaction a `put_cells` call), from crates.io.

**Measured** (release build, 2 CPUs, `import-table --publish` into a fresh home): about **375 cells a second on a two-key table** (100,000 rows, median of 5 runs, 363–393), against 165 on 0.6.0 (3 runs, 161–166), so 2.3 times; and about **270 cells a second on a table with four integer keys** (244,000 rows, 2 runs, 270 and 272). Each key column costs load time: about 0.43 ms a cell for each one, measured as the difference between two and four keys.

- **Faster `import-table --publish`.** `Resolver::publish_cells` writes its index rows (`hold_cell` and the like, in `index.sqlite`) in one transaction per 1,000 cells instead of one commit a cell, and no longer re-reads what the publish already answers: the name's binding at the cell's tx is read once for the cell (it was read twice), and whether a name is bound at all once a name (it was once a cell). The flags and the printed output of `import-table` are unchanged (the golden tests check it). The store's part is in datumesh-store 0.8.1.
  - A reader of the store in another process sees whole groups: http's calls of 1,000 cells (or the total). The function's binding commits before its cells, in its own transaction.
- **Fault 1: one name rule for `import-table`.** Before, `import-table --out --function local/f` was refused with `E_CANON_NAME` (it wanted `local.invalid/f`), and `--publish` refused `@local/f` and `local.invalid/f` with "not under local/". Now every route (`--out`, `--publish`, `--to-folder`, the dry run) takes `local/f`, `@local/f` and `local.invalid/f` (part D, D24) and writes `local.invalid/f`: `--out` gives one file for the three spellings, naming `local.invalid/f` in the function, catalogue and cell lines and in the report.
- **Fault 2: `import-table --out`, then `datumesh publish <file>`, works.** Before, the file carried the instant the `--out` run wrote, and `publish` refused it as earlier than its own clock (rule A). Now, with no `--asof` and no `--bound`, `--out` leaves the times to the publish: the function line has no `bound`, the cell lines have no `tx` and no `asof`, and `publish` takes all three from its own clock (tx = asof = the binding's start). A given `--bound` or `--asof` is written as given (a history import, for a folder). The dry run, `--publish` and `--to-folder` are unchanged. With `--retrieved now` on the `--out` route, retrieved is the instant of the `--out` run, so it may be earlier than the publish's tx (owner, 13 Dec: on the two-step route; the one-run routes keep retrieved = tx exactly).
- **A table that will not fit in memory is refused, not killed.** `import-table --publish` and `--to-folder` hold the whole table in memory while it is published: about 8 KB a row (measured 7.7 KB; about 2.3 GB at 300,000 rows, about 7 to 8 GB at the default limit of 1,000,000 rows). Once the rows are read, the run compares rows x 8 KiB with the free memory (the container's limit less its use, cgroup v2 or v1, the use not counting `inactive_file` page cache; else `MemAvailable`; not checked off Linux). A table that needs more is refused under the usual refusal (exit 1, nothing published, its files removed): `import-table: 450000 rows need about 3.7 GB of memory, 2.4 GB is free; split the table`. `--out` streams and is never refused. No new flag, command or variable. Measured in a container limited to 3 GiB (2.4 GiB free): a table of 468,909 rows was refused on both routes, the kernel killed nothing, and `--out` wrote every row. Streaming the two routes in chunks is for a later release.
- **Test helpers.** The closed-port helpers of `tests/files_trial2.rs` and `tests/p6_fixes.rs` hold a bound, never-listening socket, so no other test can take the port (owner-approved; no assertion changed).
- **Text.** The comment of `src/alias.rs` said the default `ecb/` goes to the test mesh; the default map sends `ecb/` to `datumesh.com/relay/ecb.europa.eu/`, and the comment says so.

## 0.6.0 (2026-12-12)

Units, integer, year and month (CONTRACT-units-year-integer.md; spec-0.7.3, D136 to D141). Tests first: `tests/units_round.rs`.
Dependencies: datumesh-core 0.4.0, datumesh-formula, datumesh-engine and datumesh-store 0.8.0, datumesh-http 0.7.0
(all from crates.io).

### Differences from the trial binary 0.6.0-trial.4

The trial ran on local `c684956` (branch `p6-fixes`) and CLI `929168d`. The release adds the following, each one test first.

- **The compiler fixes (owner, 7 Dec).**
  - A formula with no inputs is defined, published and answered. Its receipt is as the spec has it: empty `inputs`, trust
    `primary`, licence reason `no_inputs`.
  - An alias that resolves to nothing is `E_FORMULA_ALIAS`. The message names the alias and the prefix entry it went through.
    Prefix entries stay as a datumesh-local extension.
- **`datumesh help formula`** prints the formula reference page (docs/formula.md). Its built-ins table is generated from the
  engine's list (`cargo run --example formula_builtins -- --check`). It has a worked loan schedule, checked by a test.
- **`--help` and `help <cmd>`** on every command. `datumesh --help` lists the commands that need no network.
- **One rule for names.** `local/f`, `@local/f` and `local.invalid/f` reach one function with one hash, in define and calc.
  The tool prints only `local.invalid/f`.
  - **Changed:** calc's JSON member `name` is now `local.invalid/calc_<h>` (was `local/calc_<h>`). A script that reads it
    must follow.
  - **Memoised calcs:** a calc that 0.5.x memoised is still found. The stored function was already named
    `local.invalid/calc_<h>`, with the same hash, so only the printed name changed.
  - **The bare-name hint** names `local.invalid/<name>`.
  - **In calc,** `local/f` is rewritten only where it is called, so a bare `local/f` without a call is a division, as in define.
- **Two functions that call each other** are defined with a stub, then rebinding; the page says how. After a redefinition, a
  current read recalculates; a read as of an earlier time returns the old value with the receipt issued then (checked
  12 Dec). The spec's formula.py gives the same values; it has no rebinding step, so that final world was built by hand.
- **`calc`** names the address it read, like `get`.
- **Example names:** the relay example publishes under `quayside.example`; the SQLite example's column is `district`.
- **From P6:** `--unit Ml` suggests `ML` and `mL`; `datumesh units --exact <spelling>` looks a unit up by its exact
  spelling; the dry run says its normalised count covers only the first 100 rows; the page says a retrieved date is written
  as midnight UTC; `licence list` says when nothing is accepted, and that an open licence needs no acceptance; the page says
  how to find a body's DNS name.
- **Builds on every platform the CI covers.**
  - On Windows, `import-table --password-file` no longer checks the file's mode: Windows has no Unix file modes, and the
    file's access is left to the system's own rules. On Unix the 0600 check is unchanged.
  - Builds without the `resolver` feature (wasm) leave out the loader and units modules.
  - `public-api.txt` lists `cli::FORMULA_PAGE`.

### Details

- **A formula with no inputs is defined** (owner, 7 Dec). The spec has no rule against it: its receipt has empty `inputs`, its
  licence is the mesh's own with reason `no_inputs`, and its trust is `primary` when the namespace's host signs it (5.5).
  `Error::NoInputs` is removed (a public enum).
- **An alias that resolves to nothing is `E_FORMULA_ALIAS`.** `@local/g9` through the prefix entry `local/ -> local.invalid/`
  to a name nothing binds is refused at define naming the alias, the entry and the expansion, not `E_FORMULA_UNRESOLVED`.
  A full name with no binding stays `E_FORMULA_UNRESOLVED`.

Part D (CONTRACT-part-d.md, owner's items 22 to 28 and the P6 notes). Tests first: `tests/part_d.rs`.

- **The formula language has one reference page**, `docs/formula.md`, and `datumesh help formula` prints it (the file is built
  into the command). Its Built-ins section is generated from the engine's table (`datumesh_formula::BUILTIN_NAMES`) by
  `cargo run --example formula_builtins -- --write` (`--check` exits 1 when the page is stale); the tool refuses to run when
  the engine accepts a built-in it has no row for. The page has a worked loan schedule that defines three functions (one
  reads itself, month by month) and whose values a test evaluates.
- **Every command answers `--help`**, and `datumesh help <command>` prints the same text (exit 0, first line
  `usage: datumesh <command> ...`). `datumesh --help` has a line `offline (no network needed): ...` naming the commands that
  need no network (the page says the same).
- **One rule for names in define and calc.** `local/f`, `@local/f` and `local.invalid/f` all name `local.invalid/f` in a
  define's name, a define's body and calc, with one `fn_hash` for one body. A bare `f(...)` is `E_FORMULA_UNKNOWN_FUNCTION`
  and the text says to write `local/f`; a bare define name is `E_CANON_NAME` naming `local/<name>`. An unbound name says the
  same in define and calc (`E_FORMULA_UNRESOLVED`, or `E_FORMULA_ALIAS` through `@`). In a body `local/f(` is rewritten only
  where it is called, and not inside a string.
- **`calc` names the address it read**, as `get` does: `read from the files at <origin>/ (peers entry for <host>, as published)`.
- **The examples are renamed**: the relay example's host is `quayside.example` and the sqlite example's column is `district`.
- **P6 notes.** `import-table --unit Ml` suggests `"ML"` and `"mL"` (every listed spelling that differs only in case), and
  `datumesh units --exact <spelling>` prints the one entry spelled so, or exits 1 with the near matches on stderr. A dry run
  over more rows than it reads says its `normalised` count is of the first 100 rows. The walkthrough says a date is written
  `2025-03-14T00:00:00.000000Z`, midnight UTC, next to the relay example, and how to find the DNS name of a body known on a
  code-hosting site by a short owner name. `licence list` with none accepted says `no restricted licence accepted` and
  `an open licence needs no acceptance`.

- **`datumesh units [query] [--json] [--path]`** prints the 727 units of spec-0.7.3 with their meanings, from the units.md
  built into the command. `--json` gives an array of `{"unit", "meaning", "group"}`; `--path` writes the units.md into the
  home and prints its path. No network.
- **Canonical errors name the list.** `E_CANON_UNIT`, `E_CANON_TYPE`, `E_CANON_NUMBER`, `E_CANON_YEAR` and `E_CANON_MONTH`
  are followed by a suggestion (text only: the code and the refusal are the spec's). `466.270` gives `466.27`; a year given
  as a number with a unit names the types `year` and `integer`.
- **`publish` says what it uses.** It prints the meaning of each unit it accepts, the minimum reader (spec-0.7.3) when a unit
  or type is newer than spec-0.7.1, and a warning for a number in `a` or `mo` on an argument named like a year.
Hosts of plain files (SPEC.md 9.10, D129 to D131; CONTRACT-files-publishing). Tests first: `tests/files_publish_tree.rs`,
`tests/files_publish_second_run.rs`, `tests/files_read.rs`, `tests/files_agent_example.rs`, `tests/files_check_vectors.rs`.
The walkthrough is `docs/publish-to-folder.md`.

- **`datumesh publish --to-folder <dir> --host <domain>`** writes a folder that any static web server serves at the domain
  (GitHub Pages, Netlify, S3 behind a CDN, or nginx): the key document, the files document, signed receipts and descriptors
  (named by their hashes, cached for ever), and the index files (bindings, versions, members, and the catalogue). The lines
  are the `publish` format, and the signing is the same as `publish-stored`'s, so the receipts are the mesh's. A key is made
  for the domain when there is none (`<home>/keys/<domain>.key`, mode 0600, never printed); `--key` takes another.
- **A second run adds to the folder.** The folder is read and every receipt checked first. A run adds only what is new:
  index files grow, and a content-addressed file is never changed. A run that would rewrite a file, or use another key, is
  refused before anything is written. A run with nothing new writes nothing.
- **A slice or calc as of an earlier instant after a read of the latest is no longer short.** A held slice answered an
  as-of read from the store only, and the store keeps no older version once a later one is held (datumesh-store's
  `NotLater`), so a member whose version was current at the instant was dropped. Such a member's version as of the instant
  is now fetched and verified, and a calc's inputs are read as of the request's instant. A cell read as of an instant
  is marked in the local index, and a read of the latest fetches it again, so an older stored version is not taken for
  the latest. No change to datumesh-store. (Found by the files-publishing tests, which also cover the mesh path.)
- **The reader.** A name under a host with no mesh document but a files document is read through the files: `get` of a cell,
  of a cell as of an instant, of a slice, and `calc` over its cells. Every receipt is verified with the host's key document
  before it is used, and the answer says it was read from the files, as published.

- **`datumesh import-table <source>`** loads a table and keeps its cells (CONTRACT-table-import.md; tests
  `tests/table_import.rs`, `tests/table_import_postgres.rs`, `tests/table_import_memory.rs`). A source is a `.csv`, `.tsv`
  or `.jsonl` file, `sqlite:<path>` or `postgres://…` with `--query` (a read-only `SELECT`; the password from
  `--password-file`, mode 0600, or `PGPASSWORD`, never on the command line). The description is a mapping file (`--map`)
  or flags (`--function`, `--key`, `--value`, `--unit`, `--licence`, `--summary`, `--attribution`, `--description`,
  `--asof`, `--bound`). Whose data it is is required: `--own`, or `--relayed-from <name> <url>` (the receipt's `source`).
  Output is `--out` (publish lines), `--publish` (the local mesh) or `--to-folder` (a files folder); `--dry-run` describes
  the source and prints the first 100 lines. Canonical numbers (`466.270` becomes `466.27`, a float as its shortest
  decimal) are counted in the report. A row that fails is named by row and column; `--skip-bad` keeps the good rows and
  lists the others. A second run writes only the values that changed. Reads are streamed: a million rows stay under
  200 MB resident.
## 0.5.8 (2026-12-05)

- **Listed names (spec-0.7.1 S3; SPEC 5.5, 16.8).** A mesh may list a function of another mesh: it holds its description, not
  its cells. Tests first: `tests/listed_names.rs`, on the world of `tests/support/listed.rs`.
  - `find` marks a listed result `listed from <mesh>`, the mesh as the mesh gave it: the CLI result's `listed` member, the MCP
    line (both profiles) and, in the full profile, the entry's `listed` and `mesh`. A result the mesh holds is not marked.
  - A listed result is refused as a mesh's name only when its `mesh` is the origin of its host (`https://<host>`) or the peer
    map's origin for it. Any other `mesh` is not used.
  - `get`, `describe`, `explain`, `prefetch` and a calc of a listed name whose host is not allowed answer with the listing
    mesh's code, `E_LISTED_ELSEWHERE` (with `mesh` and `name`, and no `detail` in the envelope), and say that the host is not
    allowed, with `datumesh allow add <host>`. The allowed forward mesh is asked for the name's description; the host is never
    asked, and no answer says `offline` for it. The MCP `get`, `describe` and `calc` tools give the same, with the code, the mesh and
    the name in the error body. `get`, `describe` and `explain` exit 3.
  - `describe` of a listed name is not `E_NAME_UNBOUND`.
  - `calc --remote` (and the MCP `calc` tool) keep `mesh` and `name` of an `E_LISTED_ELSEWHERE` answer.
  - Unknown members of a describe answer are ignored (core 0.3.15, 16.8); a member of another kind is still refused.
  - Public API: `Found::listed`, `Found::mesh`, and the `Error::ListedElsewhere` variant (`mesh`, `name`, `detail`).
  - Dependency: datumesh-core 0.3.15 (spec-0.7.1).

## 0.5.7 (2026-12-02)

A refused read is never an absent cell (item 5 of 2 Dec, CONTRACT-item5-rate-limited-reads.md).
Tests first: `tests/local_057_rate_limited.rs`.

- **A rate-limited read fails as rate limited.** When the mesh keeps answering 429 to a read (a cell, a slice page, a
  mesh document, a register read), the read is refused with `E_RATE_LIMITED`, and the detail names the host and the last
  `Retry-After`, for example `datumesh.com refused the read: rate limited (retry after 1 s)`. A calc says so too, where
  0.5.6 said `E_FORMULA_ABSENT`, "a cell the formula reads has no value". `E_FORMULA_ABSENT` keeps its meaning: the mesh
  answered and the cell has no value.
- **Reads wait out the rate limit for a time.** Every read goes through one helper. It waits each 429 out for its
  `Retry-After` (clamped to 1 to 60 s; a backoff when there is none), until 60 s have passed since the read's first attempt.
  0.5.6 gave up after six tries, about 6 s.
- **The test patience.** The environment variable `DATUMESH_TEST_RATE_PATIENCE_MS`, when set to a whole number of
  milliseconds, replaces the 60 s. It is for the test suite only; unset, the patience is 60 s.
- **`licence accept` says when the register could not be read.** The register reads use the same patience. When a read of a
  dataset's licence hash fails, the line after `register dataset ...` says `  licence hash: the register could not be read
  (<reason>)`, the reason saying "rate limited" for a refused read. A failed clauses read is said the same way. The
  acceptance is still recorded, without a hash, and the exit is 0. A read error is no longer dropped silently.
- **The public types.** `RegisteredDataset` has two new fields, `hash_note` and `clauses_note`, the reasons a read of its
  licence hash or clauses failed.

## 0.5.6 (2026-12-02)

The command's name and version come from the binary that calls the library (CONTRACT-docs-fixes-item4, "Found 1 Dec in the examples run").
Tests first: `tests/local_056_command_info.rs`.

- **`--version` names the binary's version.** The `datumesh` binary used to print datumesh-local's version, because its main was
  the library's. `cli::main_with(CommandInfo { name, version })` and `cli::run_with` take the calling binary's name and version, and
  `--version` (and `version`) print them. `cli::main()` and `cli::run()` are as before: they print the library's version.
- **The MCP server reports the same version.** `McpServer::with_info` (and `serve_stdio_with_info`, `serve_http_with_info`, used by
  the `mcp` command) puts the given name and version in `serverInfo`, both on the legacy `initialize` and in the modern `_meta`.
  `McpServer::new` and the other entry points keep the library's.
- **`datumesh_local::VERSION`** is the library's own version, the package version of datumesh-local.

## 0.5.5 (2026-11-28)

The agent tools (CONTRACT-patch-0.6.1 item 8a.8: NEXT-PATCH-QUEUE items 17 to 27 and the 4 KiB small profile).
Tests first: `tests/l055_agent_tools.rs`; readings in CONTRACT-local-0.5.5.md.

- **get's description points to many dates.** Both profiles' `get` descriptions say that many dates of one series are read
  with `interval`, or with a calc over a slice (a key written as `*`). When a get reads a function at a third date or later,
  the answer adds one line saying so.
- **Interval and slice answers are compact rows.** Each member is its call, value and receipt hash (and `trust` for a slice).
  The keys and the as-of are no longer repeated in every row.
- **Dates in get.** A quoted canonical date (`"2026-10-30"`) and `date(2026, 10, 30)` read the same cell as `2026-10-30`, in
  `get` (the CLI too). `calc` still refuses a quoted date, as the formula's type rule does; a non-canonical date is still refused.
- **Unlicensed answers.** The answer names the `licence accept` command as before, and says that with `remote` the calculation
  runs on the mesh and needs no licence.
- **Failed reads say why.** A missing cell is named with its nearest dates and the `last_before` lookup that reads the nearest
  value. A wrong key value lists the values the key takes. A name the mesh does not hold says so and points to find; a guessed
  name gets the near names in its namespace. An unqualified function in calc gets its full name from find.
- **A label is not read as a call.** Text with parentheses that is neither a call nor a reference is refused as a label (E_LABEL)
  for `get` and `describe`, with the find mesh's top matches; it is not run as a find.
- **A refused long interval says why.** An interval over more than 10 years is refused with the most it takes and the first
  page's arguments, from the same start to ten years on.
- **The small profile is about 4 KiB an answer.** Its find lists 10 results (with the total and descriptions cut to 100
  characters); its slices and intervals give pages of 15 members; its calc gives 8 lineage entries, the formula once and no
  pointer to explain; its get inlines a text of up to 1.5 KiB, once, and otherwise gives the text's address. Its `calc` declares
  `remote`, and its `interval` declares `keys`. The full profile keeps its 64 KiB budget and its 100 members and 20 lineage entries.

## 0.5.4

The client side of CONTRACT-patch-0.6.1 item 4c. Stays on datumesh-http 0.5.5 (no change to its public API).

- **The client follows a job (4c).** When a mesh answers `202 pending` with a `poll` URL, the cell's fetch (`fetch_cell`, a
  foreign stored cell) and the forward to the forward mesh (`forward`) poll that URL through the configured peers, waiting the
  answer's estimate clamped to 1 to 10 s before each poll, until the job answers. The original `/cell` request is not sent
  again while the job is known. On `E_JOB_UNKNOWN` (a mesh restart) the original request is sent once more; a second
  `E_JOB_UNKNOWN` ends the wait with that answer. At the client's own `timeout` (from the first request) the last `202` is
  returned as it came. A poll's answer is checked against the request the job answers, as a cell's is.

## 0.5.3

The guard patch's part A, agent answers (CONTRACT-guard-patch.md, A1 to A5; the user's items 12 to 14, 37 and the usage line).

- **One lineage entry per slice read (item 12).** A calc's `lineage` gives a slice read one entry, `{entry, slice, members,
  members_hash}`: the receipt's slice input, the slice as the mesh's explain gives it, the member count and the members hash. Its
  members are no longer listed. A cell keeps `{call, receipt, publisher, trust}`. A calc's answer also names its own `call` and
  `receipt_hash`.
- **The short answer (item 13).** The text part of `get`, `calc`, `find`, `explain`, `whatif`, `interval`, `verify` and `describe` is a
  short statement of the answer, never the JCS of the structured content. `get` and `calc` give the value and its unit, the as-of,
  the signer (`get`) or the call and receipt's hash, in under 1 KiB. The structured content keeps the envelope. For `get`, the items
  before the last (a reference's label and call, a text blob's checked text, a blob's note) are as they were.
- **Budgets on tool answers (item 14).** A calc's lineage is cut to its first 20 entries, with `lineage_total` and an `explain` pointer
  (`{request, page, limit}`) to the next page. `explain` pages its inputs with `page` (from 1) and `limit` (default 20, at most 40);
  the node gives `inputs_total`, `page` and `limit`. A slice `get` gives 100 members at a time, each with its `call`, `value` and
  `receipt_hash` (not the whole receipt), the total as `summary.count`, and a `next` pointer (`<slice>?page=<n>`, which `get` takes).
- **`notifications/tools/list_changed` (item 37).** `initialize` and `server/discover` advertise `tools.listChanged: true`. When a
  retry of the catalogue summary succeeds on stdio, the server sends the notification once, after the answer to the request that
  retried. The `find` description then carries the held sentence (and, in the small profile, the subjects' labels). A summary fetched
  at start changes nothing.
- **Nested explain (item 14, 25 Nov).** `explain` cuts every nested `inputs` list to 20, at every depth up to 16, with
  `inputs_total` and an `explain` pointer (`{request, page: 2, limit: 20}`) to the rest. Nested inputs are slim: an input
  with inputs gives its call, value and receipt hash; a leaf gives its receipt hash alone (its call and value would not fit
  the 64 KiB budget at limit 40 over the nested fixture). The full envelope is only at the top.
- **Interval members (item 14).** A listed member carries its `call`, `value`, `receipt_hash`, `keys` and `asof`, not the
  whole receipt; the receipt is still verified, and the answer still lists the first 100.
- **`describe` of a catalogue root.** `describe <host>/catalog` (`kind: catalog`, spec-0.7.0 C7) is checked as a catalogue: its host
  and its domains. It was refused as an answer that names no class.
- **The usage line (item 12).** `datumesh --help` lists every command the dispatcher takes: whatif, mcp, licence, trust, root and allow
  were missing.

Fixes before the 0.5.3 release (datumesh-local 0.5.3, the three defects of REPORT-c-codes-and-small-profile.md).

- **A failed answer says its code, and is an error.** A failed `get`, `explain` or `describe` (status 400 or more) sets `isError`,
  and its text is `CODE: detail` as the other tools give it: the code, then every detail the structured content carries (`error`,
  `fault`, `detail`, `reason`, `outcome`) and, for `get`, the resolver's detail (such as "offline: the resolver is offline"). It was
  the status or the echoed id alone. The structured content keeps the envelope and the status.
- **A slice `get` is bound by `slice_fetch_max`.** A `get` of a foreign slice that the store does not hold is counted page by page as
  calc's read is: the first page over the bound is refused with `E_SLICE_FETCH_LIMIT` (the slice, its size so far, the bound and
  `prefetch`), and nothing it fetched is kept. A slice within the bound is kept as before; `prefetch` stays unbounded.
- **A foreign slice's `next` page is read.** `get <slice>?page=<n>` for a foreign slice (and a local one) answers that page, as `next`
  names it. It answered `E_PARSE_URI` before any fetch.

On the guard releases (CONTRACT-guard-patch.md, part G): datumesh-store 0.6.5, datumesh-engine 0.6.2 and datumesh-http 0.5.5 are the
minimums.

- **Recorded time and backdating.** Each stored version carries the time it was recorded; a version whose signed time is not later than
  its cell's latest is refused (`E_BACKDATED`). A read that names an asof answers by recorded time.
- **A read that names an asof stores nothing.** It is evaluated and signed each time; only a read with no asof is stored. Two such reads
  state the same answer and differ in `issued` and `sig`.
- **A slice read keeps a member-set row, not its manifest.** A calc's lineage entry for a slice comes from that row.
- **A bundle carries every slice manifest its receipts read.** A manifest that is not stored is rebuilt as of the asof of the receipt
  that cites it. An export that cannot rebuild one fails, naming the slice; it left the manifest out before.
- **SQLite:** a read waits behind a long write in another process (the store's barrier).

## 0.5.2

Protocol round, Part 1 (CONTRACT-next-patch, items 12, 13, 14 and 18; datumesh-local 0.5.2 with datumesh-engine 0.6.1).

- **Slices fetched on demand (item 12).** A local evaluation that reads a slice of a foreign function the store does not hold
  fetches the members it reads, held as `prefetch` holds them. A whole slice comes in JSON pages, following `next` (production's
  `https://datumesh.com/slice/...` links; the client follows only `https://<host>/` links). A lookup narrowed by its bound
  (`last_before(f(*), x, b)` reads `[x - b..x]`) fetches that range through production's `/x/interval?from&to`, since production
  refuses a ranged `/slice` with `E_PARSE_URI`. Every member is verified. A second evaluation over a whole slice held this way
  fetches nothing.
- **The bound (item 12).** `slice_fetch_max` in `config.json`, default 50,000 members per evaluation, summed over the slices it
  fetches; a new home's file states it. Past it the evaluation answers `E_SLICE_FETCH_LIMIT`, naming the slice, its size so far and
  the bound, with `prefetch` as the way to hold it first. Nothing it fetched is kept, and nothing is computed. Stated in
  `datumesh --help`, the README and the configuration.
- **`datumesh whatif` (item 13).** `whatif <request> --set '<cell>=<value>' [--set ...] [--asof <instant>] [--json]`, printing as the
  MCP tool does (`Scenario (not a fact): ...`, then one `with <cell> = <value>` line per override); `--json` prints the structured
  answer. Exit 0 for a scenario, 3 otherwise, with the tool's code on stderr. The value is typed by the overridden cell's type.
- **`POST /whatif` on `datumesh serve` (item 13).** The body of SPEC 5.9 (`cell`, `asof`, `overrides`, `solve`) is answered as the MCP
  tool answers it: `{"outcome": "scenario", "scenario": {...}}`, or the refusal with its code in `error` (503
  `E_EVAL_UNAVAILABLE` before this version, for a local function over production's inputs).
- **`define --tests` takes slice inputs (item 14).** A case's `inputs` may give a slice as `{"<slice call>": {"members": {}}}` (empty)
  or with a members map of cell calls to plain literals, typed by the function's return type. A plain literal given for a slice,
  a member that is not a cell of it, or any other shape is refused at define, and nothing is defined. `root --export` carries the
  inputs unchanged.
- **The agent tool surface (item 18).** `datumesh mcp --profile small|full` (`full`, the default, is unchanged). `small` lists
  `find`, `get`, `calc` and `interval` with one- or two-sentence descriptions and minimal schemas, and instructions of two sentences
  and the mesh's held sentence: about 380 tokens on the approximation. `tools/mcp_tokens.py` counts each definition's tokens (with
  `ANTHROPIC_API_KEY`, through the count_tokens endpoint; without it, approximately, the method named), and `docs/mcp-tokens.md`
  is its report for both profiles.
- **Prefetch and calc of a short name (fixed).** A home whose `aliases.json` predates `boe/` (made before 0.5.1, when the defaults
  gained it) failed `prefetch 'boe/bank_rate(*)'` with `E_FOREIGN_UNAVAILABLE: not allowed: boe is not in the allowlist`, because
  `boe` was read as a host. The defaults' short names the file lacks are now taken from the defaults in memory; the file is not
  rewritten, and a short name the file has is its own.
- **Fixed.** A `calc` over a slice read named its slice's call (`bank_rate(*)`) where a function's name belongs, and asked production
  for a binding of that name. The client's slice rest is the canonical URI form, as `prefetch` holds it.
- **`datumesh allow add|list|remove <domain>` (item 30).** Manages the CLI's allowlist in `config.json`: only the
  `allowlist` array's text is rewritten, so every comment line is kept, and the file is read back to check it. Add is
  idempotent; removing a domain that is not there says so, exit 0, and changes nothing. A domain that is a URL, a path, has
  an uppercase letter or a trailing dot is refused (exit 2) and the file is not touched. No MCP tool does this.
- **A `peers` origin must be `http://` or `https://` (item 31).** Any other origin is refused when the configuration loads,
  naming the entry, its host and the origin.
- **Local `calc` takes its result type from the body (item 33).** A text, date, instant or boolean result is answered with
  its type and value, not refused with `E_CANON_UNIT`: a non-number's signature `returns` is its type name, as SPEC 7.1
  writes it. Numbers are answered as before, with their unit. (`/x/calc` on the forward mesh is datumesh-http's, not this
  crate's.)
- **The installed `config.json` says the forward mesh is asked too with `--remote` (item 32).** The comment above
  `find_meshes` (`Resolver::find_in` asks `forward_mesh` whenever `remote` is true).
- **What the mesh holds is carried once (item 36).** The held sentence is in the instructions only, in both profiles; it is no
  longer appended to the `find` and `get` descriptions.
- **No silent fallback (item 37).** When the catalogue summary (`GET /find?summary=1`) cannot be fetched, the instructions say so in
  one sentence with the reason: "What this mesh holds could not be fetched (<reason>); find still works." The summary is tried
  again on the next `find`, `get`, `tools/list`, `server/discover` or `initialize` once a minute has passed on the resolver's
  clock; after a success the real text is carried and no further summary request is made. (`notifications/tools/list_changed`
  is not sent yet.)
- **The small profile lists the mesh's subjects (item 38).** One line per catalogue subject in the instructions: its label and the
  publisher of its rank-1 source, from the find mesh's `describe/datumesh.com/catalog`. Without that root the summary still
  stands and the list is left out.
- **`find` answers definitely (item 39).** When nothing is held for a query and every place searched answered, the answer says
  "nothing on this mesh matches; look elsewhere" (CLI JSON `message`, MCP structured content `message`). Each unavailable
  `searched` entry carries `retry`: `true` for a network failure, a timeout or a 5xx; `false` for not allowed, offline, a 4xx and
  a TLS failure. With no match, a mesh that is unavailable means no "nothing matches" message.
- **Fixed.** Replacing the mesh (`reload_aliases`, the endpoint's base URL) gave the new engine no licences in force until they
  changed, so a restricted input a `serve` answer read was refused as not accepted. The new mesh is given them at once.

## 0.5.1

Protocol round, Part 1 (CONTRACT-protocol-part1, datumesh-local 0.5.1; with datumesh-engine 0.6.1's local acceptance, E1).

- **Production defaults (L1).** A new home's `forward_mesh` is `datumesh.com`, and its aliases are `ecb/`, `treasury/`,
  `boe/`, `scripture/` and `earth/` on production, `local/` unchanged. The test mesh stays on the allowlist, so full
  `mesh-test.datumesh.com/...` names still work. An existing home's `config.json` and `aliases.json` are not rewritten; a home
  whose `forward_mesh` is still the test mesh gets one line on stderr from every command, with the file to edit.
- **`describe` (L2)** asks a function's tests at `https://<host>/fn/<full name>?format=json` (with the host), not the name
  without it. A `describe` answer that carries an `order` member (datumesh-http 0.5.3) is checked without it.
- **`verify` (L3)** reports `signed` for a stored or relayed receipt (no inputs), which is checked by its signature; it reports
  `recomputed` only for a computed receipt, whose value step 7 recomputes.
- **Licence acceptance (L4).** `datumesh licence accept <licence>` shows the licence, the register's datasets whose licence
  page it is (their quoted clauses and licence hash, read from the forward mesh's `register/dataset`), and records
  `{licence, accepted_at}` (and the register's `register_licence_hash`, when there is one) in `licences.json`;
  `licence list` shows the licences in force; `licence revoke <licence>` appends a revocation and keeps the history. A
  restricted input whose licence is in force is computed here; the result carries that licence, or
  `LicenseRef-datumesh-local-derivation` over two or more. Without an acceptance the refusal stays `unlicensed`, and names
  the command (`datumesh licence accept '<licence>'`); the MCP text says the user must accept it at the command line. No MCP
  tool accepts a licence. A long-running `mcp` or `serve` picks up an acceptance or revocation made by another process
  (`licences.json` is read again when its mtime changes). `whatif` over such inputs follows the same rule.
- **Never published or exported (L5).** `export`, `root`, `publish --to`, `publish_public`, bundle export and the MCP
  `publish` refuse a result this machine signed under a restricted licence (or the local derivation), with
  `E_LICENCE_NOT_PUBLISHABLE`, naming the licence. Open-licence local results and fetched receipts still export.
- **Positional formula calls (L6).** A positional call in a formula takes the argument order of the function's descriptor
  (`signature.order`, fetched by hash), so `par_yield(10Y, 2026-11-20)` parses where `/cell` takes it.
- **The MCP tool `interval` (L7, D8).** `{function, keys?, from, to}` asks the forward mesh's `x_interval`, resolving aliases,
  and gives the members with their receipts. Over 100 members it gives a summary, the first 100 and the call for the rest.
  The mesh's errors (`E_RANGE_TOO_LARGE`, `not_covered`) are passed through. Each member's receipt is verified against
  the publisher's keys; a member that does not verify makes the tool answer an error naming it.
- A computation the engine refuses for a restricted input licence not accepted (`EngineError::NotAccepted`) is answered
  `unlicensed` with the same message as the gate's refusal, naming `datumesh licence accept '<licence>'`.
- The engine is datumesh-engine 0.6.1 (`EngineBuilder::accepted_licences`, `Engine::set_accepted_licences`,
  `LOCAL_DERIVATION_LICENCE`, `EngineError::NotAccepted`).

## 0.5.0

CONTRACT-round-0.7 R1, R2, R8 (with core 0.3.13, formula 0.6.0, store 0.6.0, engine 0.6.0, http 0.5.0).

- A withdrawn cell is the null version (R1): `get` of it (MCP and CLI) says in words that the answer is not covered, with
  the reason (the withdrawal's `withdrawn` text). The CLI's status line says so too, and exits 3. A label whose lookup cell
  is withdrawn is not covered with the lookup's reason, and has no receipt. The envelope is the mesh's, as it gave it.
- A foreign cell whose latest version is a withdrawal is stored as that version (no value). A read as of an instant the store
  holds no version for is answered with the mesh's answer for it, its receipt checked and held.
- The resolver accepts a `not_covered` envelope whose receipt is a withdrawal (core 0.3.13's `check_answer`), and
  `verify` (the MCP tool and the resolver) reports a withdrawal receipt ok at level `signed`.
- A closed name (R2): `describe` of an unbound name says it is unbound (`E_NAME_UNBOUND`), in words in the MCP text and
  on the CLI's stderr; the mesh's 404 and its body are unchanged. An object id's 404 is not reworded.
- The MCP instructions use the mesh's `held` sentence verbatim (R8: it is a whole sentence), with nothing added before it.
  Without `held`, the text is as before ("This mesh (<host>) holds: ...").

CONTRACT-classes-round C8: the MCP instructions use the mesh's catalogue `held` summary.

- The instructions' sentence "This mesh (<host>) holds: …" and the `find` and `get` descriptions use the
  `held` string of the mesh's `find?summary=1`, verbatim, when it is there (a mesh with no facets, or an
  older mesh, has none). With `held`, nothing is added after it; without it, the text built from the
  classes and functions is as before.

## 0.4.3 (unreleased)

CONTRACT-0.4.9 L1: `describe` of a function lists its tests (MCP and CLI).

- MCP `describe` of a function gives `tests` in the structured content: `count`, `cases_total`,
  `last_run` (`{result, at}`, or null), and `cases` (the first 100: `call`, `expect`, `result`). The
  text content adds "N tests" (or "no tests"), the last run, and one line per case.
- A public function's tests are read from its mesh's function page, `/fn/<name>?format=json` (the
  host's configured peer). The page's 0.4.9 `last_run` members (`pass`, `fail`, `error`, `not_run`)
  are accepted and not shown. A page that cannot be read leaves `tests` null, with `tests_note` giving
  the reason; `describe` itself still answers.
- A local formula lists its own tests (as `define` kept them); each case's result is "not run" and
  `last_run` is null.
- CLI `describe <id>` prints the describe answer on its first line as before, then `tests: N` (or
  `no tests`), `last run <at> <result>`, and one line per case. A function that cannot be read says so.

## 0.4.2 (unreleased)

CONTRACT-build2-part3-calc: the `calc` verb, and a slice `get` that answers (C1 to C5; D27 to D30).

- MCP `calc` and CLI `calc <formula> [--asof <instant>] [--remote]`: a formula over cells, answered
  in one call with `kind: "calculation"`, `value`, `type`, `unit` (when the result has one),
  `formula` (as given), `canonical`, `asof`, `lineage` (`[{call, receipt, publisher, trust}]`, the
  cells read) and `name`. Here, the formula is canonicalised (15.6), its return type and unit are
  inferred from the body, and it is defined as the local function `local/calc_<h>` with no arguments
  (`<h>` the first 16 hex digits of the SHA-256 of the canonical formula). Its cell is evaluated and
  kept by the engine, so an identical calculation is not run again unless an input has a newer
  version. The function is catalogued with the label `calc` and the formula as its description, so
  `find` shows it; `local/` in a formula reads `local.invalid/`. A formula with no inputs is answered
  but neither bound nor catalogued (`name` null). A calculation whose unit is not one atom over one
  atom (or a literal) is refused with `E_CALC_UNIT`, since a signature cannot declare it.
- `remote` (`--remote`): the forward mesh's `x_calc` (read from its mesh document) evaluates the
  formula in a scope; its answer is shown as it is, and nothing is memoised. A mesh without `x_calc`
  is an error naming it (`E_MESH_DOC`).
- Errors carry the formula library's codes (`E_FORMULA_*`); a formula that reads an absent cell is
  `E_FORMULA_ABSENT`. A refused formula binds nothing.
- `get` of a slice (MCP and CLI) answers instead of `E_SLICE_AT_CELL`, for a stored function's slice
  (a foreign one is prefetched first). Up to 100 members are answered as they are. Above 100, the
  answer has `summary` (`count`, `first` and `last` keys, and for numbers `min`, `max` and `mean`),
  the first 100 `members` and `calc`: `{"formula": "mean(<slice>)"}` for numbers, else
  `count(<slice>)`, the exact call that aggregates the slice. The CLI exits 0 for a slice answer.
- The MCP tool `calc` is described as C5 asks (calculate here, not in code; try `find` first; the
  result is memoised on this machine). `get`'s description says a large slice gives a `calc` call.
- The index keeps a `catalogue` table (the label and description of a local calculation).

## 0.4.1 (2026-11-20)

spec-0.6.1: names with a DNS name as a namespace segment after the host
(`datumesh.com/relay/ecb.europa.eu/fx_reference`) are read, resolved, defined against and verified,
through datumesh-core 0.3.10, datumesh-formula 0.5.1 and datumesh-http 0.4.2. `describe` passes the
mesh's `publisher` through. A domain inside a name is a label only: the publisher is always the host.

- `find` results (MCP and CLI) gain `publisher` (the host; for a held name, its own host) and, for a
  relayed function, `source` (its source domain), as separate members (`Found::publisher`,
  `Found::source`).
- A mesh's `describe` answer for a function is checked by core's `check_describe_with` (with
  `publisher`) and passed through; before, a function answer was refused as naming no class.
- A plain name that 2.3 refuses (an uppercase DNS segment, a DNS name as the last segment) is
  `E_CANON_NAME` at `get` and `define`, and nothing is asked of a mesh (was `E_PARSE_URI` at `get`).
- Looking for a class, a name that is not a function name is answered "no class" before the store
  is asked; `get` of any name with a DNS segment failed with `E_NAME_UNBOUND` before.

## 0.4.0 (2026-11-19)

Requires datumesh-http 0.4.0 and datumesh-store 0.5.1. A rooting bundle with tests is built by
http's `bundle::build_with_tests` (local no longer signs the manifest itself; `ed25519-dalek` is
no longer a dependency).

CONTRACT-build2-part3-calculus E6 and CONTRACT-build2-part4-publish P1 (local side): the `whatif`
tool, `define` with tests, and publishing a rooted namespace to a public mesh.

- MCP `whatif` (the spreadsheet what-if, a scenario never signed or stored): `request` (a call),
  `overrides` (`{cell, value}` or `{slice, add, remove}`, values plain literals typed by the cell's
  return type), optional `asof` and `solve` (`vary`, `target`, `equals`, `lo`, `hi`). A cell of a
  local namespace is evaluated here by the shared engine (`Engine::whatif`, nothing written). Any
  other cell is asked of its mesh's `whatif` endpoint (spec-0.6.0 5.9, from its mesh document,
  through the configured peers), and the answer is checked with core's `check_answer`; a failed check
  is `E_ENVELOPE`. The answer's first text item starts with `Scenario (not a fact):`; the structured
  content has `outcome: "scenario"`, `call`, `type`, `value`, `asof`, `overrides` and, with a solve,
  `solved`. It has no receipt and no trust. An error answer is reported with its code (a
  `not_covered` one with its `fault`).
- MCP `define` and CLI `define --tests <json array>`: a formula may come with its tests in the same
  call (`{call, expect, asof?, inputs?}`; `expect` is a plain literal typed by the return type or
  `{"fault": code}`). They are checked before anything is bound (a test of another function, a
  malformed expectation, an input that does not fit its type refuses the whole call). Tests are
  optional locally, and a stored function takes none. The result gains `tests`, the number kept
  with the function. Tests are kept in the resolver's index by function hash.
- MCP `publish_public` and CLI `datumesh publish --to <url> --namespace <ns> --key <file>
  [--export <file>] <name>...`: roots the names under the namespace (in memory, with the catalogue
  and the tests), checks the public rule locally (every formula's tests cover its derived cases, and
  every branch arm is taken; a shortfall is `E_TESTS_MISSING`, listing per function the cases and the
  branch counts, and nothing is sent), then posts the bundle to the mesh's `x_bundles` endpoint, or
  `<url>/bundles`. The mesh's `201` is the result (`imported`, `names`, `functions` with each page);
  its refusals are passed on with their code and detail. `publish <file>` is as before.
- The rooting bundle carries a `tests` section (E5) when the rooted functions have tests; the
  manifest signs it with the names, the receipts and the catalogue. Without tests the bundle is the
  datumesh-http crate's, unchanged.
- The public rule uses formula's coverage observer (`datumesh_formula::coverage`): derived cases are
  the divisors (zero), the number arguments (negative), the extent ends, the cell inputs (absent,
  `E_FORMULA_ABSENT`) and the slice inputs (empty); branch arms are those of the body.
- Depends on datumesh-engine 0.5.0, datumesh-formula 0.5.0, datumesh-store 0.5.0 and datumesh-core
  0.3.9 (released), and on datumesh-http 0.4.0 (not yet released; path-patched in development). New
  direct dependencies: `ureq` (plain HTTP for the two POSTs, as datumesh-http uses it) and
  `ed25519-dalek` (the manifest of a bundle with tests), both optional under `resolver`.

CONTRACT-build2-part2-read R4, R5 (local side): one-step `get` for a plain reference, tool
descriptions and instructions written from the mesh's catalogue, `verify` of a quoted text, and
the catalogue in the rooting export.

- MCP `get` takes a plain reference in its `request` (such as "John 3:16 in Greek"), as well as a
  call or a cell URI. The first find mesh's `/find?q=` resolves it (http 0.4.0's answer):
  - `exact`: the answer is read in the same call. Its first item is the resolution's label and
    canonical call, then the value (a text blob's checked text) and the answer block, which
    gains `resolved: {label, call}`;
  - `ambiguous`: not an error; `{resolution: "ambiguous", candidates}` with the candidates'
    labels and calls, and no value;
  - a range: `isError` with `E_RANGE_REFUSED`, the detail saying ranges are read verse by verse
    or as a slice;
  - `none`: `isError` with `not_covered`, and the find results as `suggestions`.
- A query-string form (`name?key=value`) is refused with `E_PARSE_URI`, as a call that does not
  parse, by `get` in the MCP tool and by `Resolver::get`; it is never sent to `/find`. `?asof=` is
  unchanged.
- `Resolver::get` keeps its signature and its answers for calls and cell URIs; the plain-reference
  resolution is the MCP tool's (`Resolver` gives it to the server only, `Resolver::get` still
  answers a plain reference as before).
- Tool descriptions and the server instructions are written at start from the first find
  mesh's catalogue summary (`GET /find?summary=1`): its classes and functions with labels, cell
  counts and the labels of small dictionaries (at most 50 values per key). They name no cell and
  no reference. When the summary cannot be had, or the mesh holds nothing, the 0.3.3 text is used.
- MCP `verify` takes `call` (a call or a cell URI, whose receipt is verified) as well as
  `receipt`, and `text`: the quoted text is compared with the cell's text blob after NFC on both
  sides. The result gains `text_matches`, and when false `first_difference` (the first code point
  after NFC where they differ, or the shorter's length). A blob that fails its hash is
  `E_BLOB_MISMATCH`.
- The rooting export bundle (`Resolver::root` with `export`) carries the catalogue: one entry
  per rooted function, with its label, a description made from its name, its signature's
  arguments, its examples (the rooted stored cells' calls and values) and an empty dictionary.
  It is built by `datumesh_http::bundle::build_with_catalog`, so the manifest signs it. The
  member is an array of entries, each with its `name`, as http 0.4.0 writes it.
- Depends on datumesh-http 0.4.0, datumesh-store 0.5.0, datumesh-formula 0.4.0 and
  datumesh-core 0.3.9.

## 0.3.3 (2026-11-18)

CONTRACT-1.7a-text L1-L4: MCP `get` returns a text blob's content, checked; the `blob` resource.

- MCP `get`, for a receipt whose value is a blob (`<sha256>:<length>:<media_type>`): a text
  media type of at most 65,536 bytes gives three text items, the text itself (exactly the blob's
  bytes), `{"blob_checked":true,"length","media_type","sha256"}` and the answer block;
  `structuredContent` is the answer block with `text` and `blob_checked`. Other blobs (not text,
  or over the limit) give two items, the `blob` address (`uri`, `url` when there is a host)
  with `blob_checked: false`, and the answer block. A text blob that cannot be had here (offline,
  not held, the mesh unreachable) is as the latter with `blob_unavailable`; the receipt stands.
- The content comes from the local store, else from the answering mesh's `/blob/<sha256>` (the
  forward mesh when forwarded, else the cell's host), and is kept. It is checked: its SHA-256,
  its length, and UTF-8. A mismatch, or the resolver's own fetch failing with `E_BLOB_MISMATCH`,
  is `isError` with `E_BLOB_MISMATCH: <detail>` and no receipt or text.
- `Resolver::blob_of(&reply) -> Option<BlobAnswer>` and `BlobContent`: the blob a reply names,
  with its content (`Text`, `NotText`, `Unavailable`, `Mismatch`).
- `blob://<sha256>` resource (`resources/templates/list` gives `blob`): a held blob, checked
  against its SHA-256; text (UTF-8, up to 64 KiB) with `text/plain; charset=utf-8`, else base64
  with `application/octet-stream`. Not held: -32602; a malformed sha: -32602; stored bytes that do
  not hash to it: -32603 with `E_BLOB_MISMATCH`.
- The `get` description and the instructions say what `get` returns for a text value.

## 0.3.2 (2026-11-16)

CONTRACT-1.7a L1-L5: `find` falls through to the configured meshes.

- Configuration: `find_meshes` (default `["datumesh.com"]`, in `defaults/config.json`): the hosts
  `find` asks when its local names give no answer, and always with `remote`. A host must also be
  on the allowlist to be asked.
- `Resolver::find_in(query, remote) -> FindAnswer { results, searched }`: `results` are `Found`
  (now with `kind`, `description`, and for a class found on a mesh its `methods`); `searched`
  lists `local` and each mesh asked, with its status (`ok`, `cached`, `not allowed`, `offline`, or
  an error code and detail). A failing mesh is recorded there, not raised. `Resolver::find` keeps
  its signature and returns `find_in`'s results.
- An answer of a mesh is kept 24 hours in the index, keyed by the mesh and the lowercased query;
  a failure is not kept. Offline, nothing is asked.
- MCP `find` gives `searched`, and each result `kind` and `description`; a remote class is
  followed by its methods, with call templates from the mesh's arguments.
- CLI `find` prints `searched:` on standard error when there are no results.

## 0.3.1 (2026-11-16)

- `publish` of a file on another file system than the data directory works: the kept lines are
  written beside the input file directly, with no rename across file systems (EXDEV). The bug
  dates from 0.1.0; the 1.8b live rooting check found it.

## 0.3.0 (2026-11-16)

CONTRACT-1.8b items 3, 7 and 8 and difference 1.

- Forwarding and holding (L3): a local name that reads a declared restricted computation without a
  declaration of its own is refused with `unlicensed` (403) here, not forwarded to the mesh.
- Alias map (L6): the file is `{"entries": [{"short", "full", "tx"}, ...]}`; each entry takes
  effect at its `tx`, and a request is resolved at its asof (`?asof=`, else now). `resolved`
  carries `aliases_tx`, the greatest `tx` of the entries that applied. The older shape
  `{<short>: <full>, ..., "tx": T}` is still read. A prefix alias in a formula source (`@ecb/...`)
  is expanded before the definition, so the hash equals that of the full name. A bare name for a
  class outside `datumesh.com/std/` is refused with a local error.
- Serve (L7): the `poll` and `next` links of this machine's host are on the loopback origin
  (`http://127.0.0.1:<port>/...`); `Link: rel="canonical"` stays `https://<host>/...`, and the
  endpoint now sends it on answers about now.
- Rooting (L5): `datumesh root --namespace <ns> --key <file> [--export <file>] <name>...` and
  `Resolver::root(&RootPlan)` republish this machine's names under a rooted namespace, signed by the
  namespace host's key (read in place, mode 0600, never stored). Stored cells are re-signed with
  `tx` = `asof` = `issued` = now; formulas are rewritten to the rooted names; computed cells are
  listed, not copied. Without `--export` it is a dry run that prints the plan as JSON; with it, a
  bundle 1 is written to a new file (mode 0600). New `Error::Rooting`.
- Defaults: the default alias map's `tx` is 2026-01-01.
- Key rotation (L4): `datumesh key rotate` and `Resolver::rotate_key()` make a new key from now;
  the old one is kept as `<key file>.retired-<id>` and listed, with `valid_to`, in
  `retired-keys.json`. The key document lists the current and the retired keys.
- Host (L4): config member `host` (default `local.invalid`, a name under `.invalid`); `local/`
  means `<host>/`, receipts say `computed_by` `<host>#<key id>`.
- Trusted machines (L4): `datumesh trust add|revoke|list` and `Resolver::trust_machine`,
  `revoke_machine`, `trusted_machines`, kept in `trust.json`. A trusted host's receipts verify
  with its effective document (labelled `trusted machine <host>`); a revocation ends them from
  its instant. A replacement document must keep every trusted key. Defining a formula over an
  unrooted host that is neither this machine's nor trusted is refused (`Error::UntrustedInput`).
- `import --trust-key <key id>` trusts the host of the bundle's key document that carries the key
  (refused for this machine's own host); it no longer merges that key into this machine's
  document.
- Clock (L4): the mesh signs with the resolver's clock, so `issued` follows `open_with_clock`.

## 0.2.2 (2026-11-14)

The first published release for spec-0.5.0: 0.2.1, below, with one fix. The tag `v0.2.1` was
pushed, but its release run stopped before publishing: on windows-latest a peer name that does
not resolve gave `E_FOREIGN_UNAVAILABLE` detail `network`, not `dns`. datumesh-http 0.2.2
names only the Linux resolver's wording `dns`; its catch-all `network` is now refined by the
failure text, which knows the Windows resolver's codes (os error 11001-11004). Tags are not
moved, so the fix ships as 0.2.2, and 0.2.1 was never on crates.io.

## 0.2.1 (2026-11-14, tagged, not published)

Additive (the public API adds `Resolver::define_class` and `Resolver::describe`), and the
behaviour of spec-0.5.0 (classes in requests, describe, the loopback mesh document).

- Requests: `get` and `explain` take the method form of a call, `N(keys).m(args)` and
  `N[label]`, through formula 0.3.0's `parse_call`, with unquoted values by position type,
  the asof default (the call's asof, or now) and bare names through the alias map. The
  envelope carries `resolved` when the call resolved something (its canonical call, each
  alias, method, default and lookup resolution, the alias map's `tx` for a bare name). A
  method call and its plain read give the same cell, receipt and envelope apart from
  `resolved`. The stderr line of `get` names the canonical call.
- Classes: a class the store does not hold is fetched from its forward mesh once (the
  bindings resource names it by its class hash, and its describe answer is checked against
  that hash), with its method functions and its lookup cell; a later call is answered from
  the store, offline too. A call that does not parse or bind is answered by the mesh, with
  no network. Alias prefixes (`ecb/`) are expanded on the callee and are not alias
  resolutions.
- describe (16.8): `Resolver::describe(id)` and `datumesh describe <id>` (exit 0 for 200, 3
  for anything else): a class name, a key encoding, an object id, a short id or a cell id.
  Answered from the store where it can, else by the host's describe endpoint, checked with
  core's `check_describe_with` (a failed check is an error). `serve` answers
  `/describe/{id}`, and its mesh document lists it.
- Local classes: `Resolver::define_class` and `define <name> --class <file>` under `local/`
  (owner `local.invalid`); `publish` accepts class lines under `local/`.
- WASM: `parse_call`'s result carries `resolved`; its environment takes `classes`, `now`,
  `lookups` and `aliases_tx`.
- Loopback: the mesh document of the unrooted host is valid on the loopback origin
  (spec-0.5.0 9.6, 2.5); the notes that said it was local-only until spec-0.5.0 are gone.
- Dependencies: datumesh-core 0.3.8, datumesh-formula 0.3.0, datumesh-store 0.4.1,
  datumesh-engine 0.4.2, datumesh-http 0.2.2.

## 0.2.0 (2026-11-13)

Released as 0.2.0, not 0.1.2: the gate's public API changes (`LicenceGate::new(&[String])`, `open()` and `permits(&str, &str) -> bool` replaced), which is breaking for a 0.1.x crate (the user's decision, 2026-11-13).

- The licence gate is the engine's rule (the user's decision L1 C): licence inheritance
  (spec-0.4.3 8.5, datumesh-engine 0.4.1, core's `inherit_licence`) with the publisher's
  declarations from the key document held for the function's namespace host, plus "a
  restricted licence is never signed by an unrooted key". Open and local inputs are computed
  here, the result carrying the inherited licence; a declared restricted input is forwarded
  (brief test 5 unchanged); an undeclared one is answered `unlicensed` (403) here without a
  round trip. Consequence: `strip_niqqud` over the UXLC (an `https://` licence, restricted
  under 8.5) is forwarded, no longer computed here.
- `LicenceGate::permits(function, licence, signer_host, declarations, issued)` returns a
  `GateDecision` (`Compute`, `Forward`, `Refuse(reason)`); `LicenceGate::new()` takes no list.
  Breaking for callers of 0.1.1's `LicenceGate::new(&open)` and `permits(licence, signer)`.
- The open list is no longer a computation gate and is not installed; `open_licences` in an
  existing configuration file is accepted and ignored (deprecated).
- The publisher's key document (its declarations) is fetched and kept on every import of a
  name (get, prefetch, refresh) and before every forward.
- Restricted cells the mesh delivers are still held (the user's decision L2 i): delivery is
  allowed; the licence binds computation.
- datumesh-engine 0.4.1, datumesh-http 0.2.1; receipts signed here carry the inherited
  licence (the configured `licence` only for cells without inputs).

## 0.1.1 (2026-11-05)

- Fixed: on Windows, a host name that does not resolve answered `E_FOREIGN_UNAVAILABLE` with
  `detail` `network` instead of `dns` (the resolver's errors are worded differently there:
  WSAHOST_NOT_FOUND 11001, WSATRY_AGAIN 11002, WSANO_RECOVERY 11003, WSANO_DATA 11004). The
  failure is now named from the error's platform shapes (Linux, macOS, Windows; ureq's own
  `host not found`), timeouts (10060) and refusals (10061) included, and the URL in the
  error no longer counts ([#1](https://github.com/datumesh-com/datumesh-local/issues/1)).

## 0.1.0 (2026-11-04)

The first release (step 1.8a): the Datumesh local resolver.

- `Resolver`: `get` (held cells from the store; foreign stored cells fetched once, checked and
  imported; computed cells evaluated here behind the licence gate, or forwarded), `define`
  (formula, stored, descriptor; the rooting rule of SPEC 2.5), `publish` (under `local/`
  only), `explain`, `find`, `prefetch` (slices by page, functions, cells; blobs on request),
  `refresh` (bindings, slices, `/versions`, forwarded answers, the alias map), `export` and
  `import` (with `--trust-key`), `verify`, offline mode.
- `local.invalid`: the machine key (Ed25519, mode 0600, the machine id), its key document in
  the store, receipts signed `local.invalid#<key id>` and labelled `local, verifies only on
  this machine`.
- `E_FOREIGN_UNAVAILABLE` (spec-0.4.3; HTTP 502, `detail` offline, network, dns, tls, timeout or refused) for a foreign cell not held that cannot be
  fetched, behind one constant; the envelope is datumesh-core 0.3.7's.
- The configuration file with comments, the alias map as a refreshable file snapshot, the
  licence gate's open list.
- `serve`: the mesh's handlers on 127.0.0.1 only, `/cell` through the resolver.
- `cli`: the `datumesh` command (crate `datumesh`).
- Feature `wasm`: `verify` and `parse_call` for `wasm32-unknown-unknown`.
