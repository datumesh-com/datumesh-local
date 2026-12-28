//! The `datumesh` command (the binary of crate `datumesh` is [`main`]).
//!
//! ```text
//! datumesh [--home <dir>] [--offline] <command> ...
//!   get <request>... [--checks]        the envelope of each (stdout, one per line); with --checks, what the checks on its way say
//!   define <name> --formula <source> --signature <json>
//!   define <name> --stored --signature <json>
//!   define <name> --descriptor <file>
//!   define <name> --class <file>       a class (16.1), under local/ only
//!   publish <file.jsonl>               define plus put_version, under local/ only
//!   describe <id>                      a class, object, cell or short id (16.8), as the endpoint serves it; a function's tests after it
//!   explain <request> [--depth <n>]    the lineage, as nested envelopes
//!   find <text> [--remote]             names held (and, with --remote, the forward mesh's)
//!   prefetch <slice or function>... [--page <n>] [--blobs]
//!   whatif <request> --set '<cell>=<value>' [--set ...] [--asof <instant>] [--json] [--checks] [<request> ...]
//!                                      a scenario (never a fact): exit 0 for one, 3 otherwise
//!   refresh                            re-pull the latest versions of what is held
//!   warm <file> --day <date>           ask the pack's regular figures, in parts under the limit, and keep them (provisional)
//!   export [--out <file>]              the working set as a bundle (stdout by default)
//!   import <file> [--trust-key <key id>]...
//!   verify <file or ->                 SPEC 10.1 with this machine's keys
//!   units [query] [--json] [--path]    the units of spec-0.7.3 with their meanings (no network)
//!   serve [--listen 127.0.0.1:<port>]  the localhost endpoint (127.0.0.1 only; default port 7733)
//!   mcp [--profile small|full]         MCP over stdio (stdout carries only MCP messages); small is four tools
//!   mcp --http [--port <n>] [--listen <addr>]  MCP over Streamable HTTP on loopback (default port 7734)
//!   key                                the machine id and this machine's key document (public)
//!   licence accept <licence>           accept a restricted licence here (the register's clauses shown first)
//!   licence list                       the licences in force, with their times
//!   licence revoke <licence>           revoke one (its history is kept)
//!   key rotate                         a new key from now; the old one retired (CONTRACT-1.8b L4)
//!   trust add <key document file>      trust another machine's key document (its host)
//!   trust revoke <host>                revoke trust from now
//!   trust list                         the trusted machines
//!   root --namespace <ns> --key <file> [--export <file>] <name>...
//!                                      root this machine's names under <ns>, signed by the key of
//!                                      its host (dry run without --export; CONTRACT-1.8b L5)
//! ```
//!
//! A request is a call (`name(arg: value, ...)`, `N(keys).m(args)`, `N[label]`, short names from the
//! alias map) or a cell URI. `get` writes each envelope exactly as the localhost endpoint serves it on
//! stdout, and a line per answer on stderr: the outcome, where it came from, the signer and its label
//! (`local, verifies only on this machine` for this machine's receipts), and for a call the canonical
//! call it resolved to. Exit status: 0 when every answer carries a receipt, 3 when one does not
//! (`not_covered`, `error`, ...), 2 for a usage error, 1 for a failure. `describe` exits 0 for an
//! answer (200), 3 for any other. `--home` keeps configuration and data in one directory
//! (also `DATUMESH_HOME`); `--offline` (also `DATUMESH_OFFLINE=1`) fetches nothing.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use datumesh_core::json::{self, Value};

use crate::calculus::{OverrideArg, WhatifArgs, WhatifMany};
use crate::checks::{beside, Said};
use crate::mcp::scenario_text;
use crate::{Config, Error, PublicPlan, Resolver, RootPlan, Source};

/// The test mesh: the forward mesh of a home made before 0.5.1 (its configuration is not rewritten).
const TEST_MESH: &str = "mesh-test.datumesh.com";

const USAGE: &str = "usage: datumesh [--home <dir>] [--offline] <get|calc|define|run|publish|check-folder|recheck|describe|explain|find|prefetch|whatif|refresh|warm|export|import|import-table|import-file|verify|serve|mcp|key|licence|trust|root|allow|peers|units> ...
  get <request>... [--checks]   --checks: what the checks on each figure's way say, under it (here, in calc and in whatif)
  calc <formula> [--asof <instant>] [--remote] [--checks]
  units [query] [--json] [--path]   the units of spec-0.7.3 with their meanings
  define <name> (--formula <source> | --stored | --descriptor <file> | --class <file>) [--signature <json>] [--tests <json array>]
  define <name> --python <script.py> --signature <json> --input <name>...   a Python function (a build with the cargo feature `python`)
  run <name>   run a Python function's job now and store its rows
  import-file <path> --function <name> [--key <arg>=<value>]... --media <type> (--own | --relayed-from <name> <url>) [--licence <id>] [--summary <text>]   a file as one stored cell (a blob)
  import-table <file.csv|sqlite:<file>|...> (--own | --relayed-from <name> <url> --retrieved <instant|date|now>) --function <name> --key <arg>=<column>[:<type>]... --value <column> --unit <unit> --to-folder <dir>   the way to publish a table (import-table --help)
  publish <file.jsonl>
  publish --to <mesh url> --namespace <ns> --signing-key <file> [--export <file>] <name>...
  publish --to-folder <dir> --host <domain> [--signing-key <file>] [--own] <file.jsonl>...   (--own, or a source on every cell line)
  check-folder <dir> [--host <domain>]   does every receipt of a folder verify against its key document
  recheck [<function or cell>]... [--sample <n> | --all] [--seed <s>] [--seconds <t>] [--json]   are held figures what the recorded cells give
  describe <id>
  explain <request> [--depth <n>]
  find <text> [--remote]
  prefetch <slice or function>... [--page <n>] [--blobs]
  whatif <request> --set '<cell>=<value>' [--set ...] [--asof <instant>] [--json] [--checks] [<request> ...]
  refresh
  warm <file> --day <date> [--dry-run] [--only <entry>] [--first-part-days <days>]   ask the pack's regular figures (warm-up/1) so that they are kept
  export [--out <file>]
  import <file> [--trust-key <key id>]...
  verify <file or ->
  serve [--listen 127.0.0.1:<port>]
  mcp [--profile small|full] [--http] [--port <n>] [--listen <addr>]
  key [rotate]
  licence <accept <licence>|list|revoke <licence>>
  trust <add <file>|revoke <host>|list>
  root --namespace <ns> --key <file> [--export <file>] <name>...
  allow <add|list|remove> [<domain>]   the allowlist in config.json (comments kept)
  peers <add|list|remove> [<host> [<origin>]]   the peers in config.json: the origin that serves a host's files (peers --help)
  offline (no network needed): units, define, calc, get, warm, describe, explain, export, import, verify, key, publish, check-folder, recheck, licence, trust, allow, peers
  <command> --help (or help <command>) says how a command is used; help formula prints the formula language's reference page.
  (a read fetches the foreign slices it needs, up to slice_fetch_max members per evaluation in config.json,
   default 50000; past it E_SLICE_FETCH_LIMIT, and prefetch holds a slice first;
   cache_mb in config.json (not there until you add it): megabytes of answers kept in memory, default 256, 0 keeps nothing; DATUMESH_CACHE_MB, when
   set, goes before the file, with --home too)";

/// The formula language's reference page (`datumesh help formula`): docs/formula.md as the package carries it.
pub const FORMULA_PAGE: &str = include_str!("../docs/formula.md");

/// What `datumesh <command> --help` and `datumesh help <command>` print, or `None` for a word that is not a command:
/// a command's own text where it has one, else its line of the top-level usage; `formula` is the reference page.
fn help_for(cmd: &str) -> Option<String> {
    match cmd {
        "formula" => return Some(FORMULA_PAGE.to_string()),
        "peers" => return Some(PEERS_USAGE.to_string()),
        "publish" => return Some(PUBLISH_USAGE.to_string()),
        "check-folder" => return Some(CHECK_FOLDER_USAGE.to_string()),
        "recheck" => return Some(RECHECK_USAGE.to_string()),
        "import-table" => return Some(crate::loader::table::IMPORT_USAGE.to_string()),
        _ => {}
    }
    let list = USAGE.lines().next()?;
    let commands = list.split("] <").nth(1)?.split('>').next()?;
    if !commands.split('|').any(|c| c == cmd) {
        return None;
    }
    let mut text = String::new();
    for line in USAGE.lines().skip(1) {
        if let Some(rest) =
            line.strip_prefix("  ").and_then(|l| l.strip_prefix(cmd)).filter(|r| r.is_empty() || r.starts_with(' '))
        {
            text.push_str(&format!("{}datumesh {cmd}{rest}\n", if text.is_empty() { "usage: " } else { "       " }));
        }
    }
    (!text.is_empty()).then_some(text)
}

/// `datumesh publish --help` (stdout, exit 0): the forms of publish.
const PUBLISH_USAGE: &str = "usage: datumesh publish <file.jsonl>
  datumesh publish --to <mesh url> --namespace <ns> --signing-key <file> [--export <file>] <name>...
  datumesh publish --to-folder <dir> --host <domain> [--signing-key <file>] [--own] <file.jsonl>...
  (--key is the old name of --signing-key and still works)
";

/// `datumesh check-folder --help` (stdout, exit 0).
const RECHECK_USAGE: &str = "usage: datumesh recheck [<function or cell>]... [--sample <n> | --all] [--seed <s>] [--seconds <t>] [--json]

Are the worked-out figures this home holds what its recorded cells give?

Each figure looked at is answered twice, as of one instant: as `get` would answer it today, and worked out anew from the
recorded cells and the definitions alone. The second way uses nothing the program has kept, so it finds a figure that is
served wrong for whatever reason. Nothing is written, and nothing is fetched: cells of other meshes are read as held here.

  <function or cell>   only these: a function's name, or a cell as a call
  --sample <n>         look at n figures (100 when neither --sample nor --all is given). First come those in which such faults
                       have been found: a formula with `if` or `otherwise`, a figure kept when something under it changed,
                       one many figures up; a fifth is drawn by lot from the rest
  --all                every figure: this can take long, as each is worked out from the start
  --seed <s>           the seed of the draw; the same seed over the same home gives the same sample
  --seconds <t>        begin no further figures after t seconds (the one begun is finished)
  --json               one line of JSON

A difference names the figure, both values, when it was made, and the lowest figure below it where the difference begins.
A figure made in several questions is worked out in as many, up to ten times the limit of steps.
Figures that cannot be compared are counted with the reason. A figure held from before a change that nobody asked for again is
no difference: asked today, it would be worked out again.

exit: 0 no difference, 1 at least one, 2 the call is wrong or the check could not be done
";

const CHECK_FOLDER_USAGE: &str = "usage: datumesh check-folder <dir> [--host <domain>]
  Checks that every receipt of a folder verifies against its key document, and every descriptor by its hash.
";

/// Whether `d` is a domain the allowlist takes: lowercase labels of letters, digits and hyphens, joined
/// by dots, with no trailing dot (no scheme, path, port, uppercase or other character).
fn valid_domain(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 253
        && !d.ends_with('.')
        && d.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

/// The allowlist's array in `config.json`'s text: its span (`[`..`]`) after the `"allowlist":` member.
fn allowlist_span(text: &str) -> Option<(usize, usize)> {
    let key = text.find("\"allowlist\":")?;
    let open = key + text[key..].find('[')?;
    let close = open + text[open..].find(']')?;
    Some((open, close + 1))
}

/// `datumesh publish --to-folder <dir> --host <domain> [--key <file>] <file.jsonl>...` (CONTRACT-files-publishing
/// F2): the folder of plain files of the host, written or grown (see `files`). The report is one JSON line.
fn publish_to_folder_command(
    config: &Config,
    rest: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32, Failure> {
    // The folder is the word after --to-folder, and never another option (Args::parse would take --host for it).
    if let Some(i) = rest.iter().position(|a| a == "--to-folder") {
        match rest.get(i + 1) {
            Some(v) if !v.starts_with("--") => {}
            _ => return Err(Failure::Usage("publish --to-folder needs a folder path: --to-folder <dir>".into())),
        }
    }
    let a = Args::parse(rest, &["--to-folder", "--host", "--signing-key", "--key"], &["--own"])?;
    let (Some(folder), Some(host)) = (a.value("--to-folder"), a.value("--host")) else {
        return Err(Failure::Usage("publish --to-folder: a folder and --host <domain>".into()));
    };
    if !valid_domain(host) {
        return Err(Failure::Usage(format!("publish --to-folder: --host {host} is not a domain")));
    }
    if a.positional.is_empty() {
        return Err(Failure::Usage("publish --to-folder: one or more publish files".into()));
    }
    let inputs: Vec<PathBuf> = a.positional.iter().map(PathBuf::from).collect();
    let report = crate::files::publish_to_folder(
        config,
        std::path::Path::new(folder),
        host,
        a.value("--signing-key").or(a.value("--key")).map(std::path::Path::new),
        &inputs,
        false,
        a.has("--own"),
        err,
    )?;
    jline(out, report)?;
    Ok(0)
}

/// `datumesh check-folder <dir> [--host <domain>]`: every receipt of a folder on disk verified against its key document,
/// every descriptor by its hash. One JSON line on stdout; the count and each failure on stderr; exit 1 on a failure.
fn check_folder_command(rest: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Failure> {
    let a = Args::parse(rest, &["--host"], &[])?;
    let [dir] = a.positional.as_slice() else {
        return Err(Failure::Usage("check-folder: one folder: check-folder <dir> [--host <domain>]".into()));
    };
    let folder = std::path::Path::new(dir);
    if !folder.is_dir() {
        return Err(Failure::Usage(format!("check-folder: {dir}: not a folder")));
    }
    let host = match a.value("--host") {
        Some(h) if valid_domain(h) => h.to_string(),
        Some(h) => return Err(Failure::Usage(format!("check-folder: --host {h} is not a domain"))),
        None => crate::files::folder_host(folder).map_err(|e| Failure::Usage(format!("check-folder: {e}")))?,
    };
    let check = crate::files::check_folder(folder, &host)?;
    writeln!(err, "{}", check.line(dir)).map_err(io)?;
    for f in &check.failures {
        writeln!(err, "{f}").map_err(io)?;
    }
    let report = Value::Object(vec![
        ("descriptors".into(), Value::String(check.descriptors.to_string())),
        ("folder".into(), Value::String(dir.clone())),
        ("host".into(), Value::String(host)),
        ("receipts".into(), Value::String(check.receipts.to_string())),
        ("verified".into(), Value::String(check.verified.to_string())),
    ]);
    jline(out, report)?;
    Ok(if check.ok() { 0 } else { 1 })
}

/// `datumesh import-table <source> ...` (CONTRACT-table-import.md T1): a table loaded and kept (see `loader::table`).
/// A usage error exits 2 with its message first; a refusal exits 1 with its message on stderr, and writes nothing.
fn import_table_command(
    config: &Config,
    rest: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    clock: Option<&Arc<dyn datumesh_engine::Clock + Send + Sync>>,
) -> Result<i32, Failure> {
    use crate::loader::table::{self, ImportError};
    let outcome = table::parse_args(rest).and_then(|a| table::run(config, &a, out, err, clock));
    match outcome {
        Ok(code) => Ok(code),
        Err(ImportError::Usage(m)) => Err(Failure::Usage(m)),
        Err(ImportError::Refused(m)) => {
            writeln!(err, "{m}").map_err(io)?;
            Ok(1)
        }
    }
}

/// `datumesh allow add|list|remove <domain>` (datumesh-local 0.5.2, item 30): the allowlist in the
/// configuration file. Only the array's text changes, so every comment line is kept.
fn allow_command(config: &Config, rest: &[String], out: &mut dyn Write) -> Result<i32, Failure> {
    let path = config.config_dir.join("config.json");
    let usage = |m: &str| Failure::Usage(format!("allow: {m}"));
    let (sub, domain) = match rest {
        [sub] if sub == "list" => return allow_list(config, out),
        [sub, d] if sub == "add" || sub == "remove" => (sub.as_str(), d.as_str()),
        _ => return Err(usage("add <domain>, list, or remove <domain>")),
    };
    if !valid_domain(domain) {
        return Err(usage(&format!(
            "{domain}: a domain (lowercase letters, digits, hyphens and dots, no scheme, path, port or trailing dot)"
        )));
    }
    let text = std::fs::read_to_string(&path).map_err(io)?;
    let (open, close) = allowlist_span(&text)
        .ok_or_else(|| Failure::Error(Error::Config(format!("{}: no allowlist", path.display()))))?;
    let mut list = config.allowlist.clone();
    let present = list.iter().any(|d| d == domain);
    if sub == "add" {
        if present {
            writeln!(out, "{domain} is already on the allowlist").map_err(io)?;
            return Ok(0);
        }
        list.push(domain.to_string());
    } else {
        if !present {
            writeln!(out, "{domain} is not on the allowlist").map_err(io)?;
            return Ok(0);
        }
        list.retain(|d| d != domain);
    }
    let array = format!("[{}]", list.iter().map(|d| format!("\"{d}\"")).collect::<Vec<_>>().join(", "));
    let updated = format!("{}{}{}", &text[..open], array, &text[close..]);
    // The file is written whole, then read back: the allowlist it gives is the one asked for.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, updated).map_err(io)?;
    std::fs::rename(&tmp, &path).map_err(io)?;
    let check = Config::in_dir(&config.config_dir)?;
    if check.allowlist != list {
        return Err(Failure::Error(Error::Config(format!(
            "{}: the allowlist was not written as asked",
            path.display()
        ))));
    }
    writeln!(
        out,
        "{} {domain} {}",
        if sub == "add" { "added" } else { "removed" },
        if sub == "add" { "to the allowlist" } else { "from the allowlist" }
    )
    .map_err(io)?;
    Ok(0)
}

/// `datumesh peers --help` (stdout, exit 0).
const PEERS_USAGE: &str = "usage: datumesh peers add <host> <origin>
       datumesh peers remove <host>
       datumesh peers list
  The peers of config.json: the origin that serves the plain files of a host, used instead of https://<host>
  (for a folder served over plain http on a private network or loopback). An origin starts with http:// or https://.
  peers add <host> <origin>: adds the entry; for a host already there, the origin is replaced.
  peers remove <host>: takes the entry out. peers list: one line `<host> <origin>` for each entry.
  Only the peers member of config.json changes; its other lines and comments are kept.
";

/// The peers object in `config.json`'s text: its span (`{`..`}`) after the `\"peers\":` member (a comment line is skipped).
fn peers_span(text: &str) -> Option<(usize, usize)> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if !line.trim_start().starts_with("//") {
            if let Some(k) = line.find("\"peers\":") {
                let open = at + k + line[k..].find('{')?;
                let close = open + text[open..].find('}')?;
                return Some((open, close + 1));
            }
        }
        at += line.len();
    }
    None
}

/// `datumesh peers add <host> <origin> | remove <host> | list`: the peers member of `config.json`, and nothing else.
fn peers_command(config: &Config, rest: &[String], out: &mut dyn Write) -> Result<i32, Failure> {
    let path = config.config_dir.join("config.json");
    let usage = |m: &str| Failure::Usage(format!("peers: {m}"));
    let (host, origin) = match rest {
        [sub] if sub == "list" => {
            for (h, o) in &config.peers {
                writeln!(out, "{h} {o}").map_err(io)?;
            }
            return Ok(0);
        }
        [sub, h, o] if sub == "add" => (h.as_str(), Some(o.as_str())),
        [sub, h] if sub == "remove" => (h.as_str(), None),
        _ => return Err(usage("add <host> <origin>, remove <host>, or list")),
    };
    if !valid_domain(host) {
        return Err(usage(&format!(
            "{host}: a domain (lowercase letters, digits, hyphens and dots, no scheme, path, port or trailing dot)"
        )));
    }
    let mut peers = config.peers.clone();
    if let Some(origin) = origin {
        let rest_of = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://"));
        if rest_of.is_none_or(str::is_empty) {
            return Err(Failure::Error(Error::Config(format!(
                "E_PEERS_ORIGIN {origin}: not an origin; it must start with http:// or https:// and name a host, for example http://127.0.0.1:8000"
            ))));
        }
        peers.insert(host.to_string(), origin.to_string());
    } else if peers.remove(host).is_none() {
        writeln!(out, "{host} is not in peers").map_err(io)?;
        return Ok(0);
    }
    let text = std::fs::read_to_string(&path).map_err(io)?;
    let (open, close) = peers_span(&text)
        .ok_or_else(|| Failure::Error(Error::Config(format!("{}: no peers member", path.display()))))?;
    let object =
        format!("{{{}}}", peers.iter().map(|(h, o)| format!("\"{h}\": \"{o}\"")).collect::<Vec<_>>().join(", "));
    let updated = format!("{}{}{}", &text[..open], object, &text[close..]);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, updated).map_err(io)?;
    std::fs::rename(&tmp, &path).map_err(io)?;
    let check = Config::in_dir(&config.config_dir)?;
    if check.peers != peers {
        return Err(Failure::Error(Error::Config(format!("{}: the peers were not written as asked", path.display()))));
    }
    match origin {
        Some(o) => writeln!(out, "added {host} to peers: {o}").map_err(io)?,
        None => writeln!(out, "removed {host} from peers").map_err(io)?,
    }
    Ok(0)
}

/// What there is to say of the meshes that a what-if asked.
fn say_notes(r: &Resolver, err: &mut dyn Write) -> Result<(), Failure> {
    for note in r.take_notes() {
        writeln!(err, "datumesh: {note}").map_err(io)?;
    }
    Ok(())
}

fn allow_list(config: &Config, out: &mut dyn Write) -> Result<i32, Failure> {
    for d in &config.allowlist {
        writeln!(out, "{d}").map_err(io)?;
    }
    Ok(0)
}

/// The name and version a binary gives its command: what `--version` prints and what the MCP
/// server reports as its `serverInfo` (datumesh-local 0.5.6). The `datumesh` binary passes its own
/// crate's name and version through [`main_with`]; the library's own are [`crate::VERSION`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandInfo {
    /// The command's name, as the MCP server reports it.
    pub name: &'static str,
    /// The command's version, as `--version` and the MCP server report it.
    pub version: &'static str,
}

impl CommandInfo {
    /// The library's own: `datumesh` and [`crate::VERSION`].
    pub(crate) fn library() -> CommandInfo {
        CommandInfo { name: "datumesh", version: crate::VERSION }
    }
}

/// Runs the command line (without the program name) with these streams; the exit status. The
/// version it prints is the library's ([`run_with`] takes the binary's).
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    run_with(CommandInfo::library(), args, out, err)
}

/// [`run`] with the calling binary's name and version: `--version` prints them, and so does the MCP
/// server's `serverInfo` in the `mcp` command.
pub fn run_with(info: CommandInfo, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    run_with_clock_info(info, args, out, err, None)
}

/// [`run`] with `clock` for every "now" of the command: the transaction time and asof of what it writes, the instants of
/// the receipts it signs, the start of a binding, the `valid_from` of a key. A test sets the clock; the `datumesh` binary
/// uses the system's ([`run`]).
pub fn run_with_clock(
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    clock: Arc<dyn datumesh_engine::Clock + Send + Sync>,
) -> i32 {
    run_with_clock_info(CommandInfo::library(), args, out, err, Some(clock))
}

fn run_with_clock_info(
    info: CommandInfo,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    clock: Option<Arc<dyn datumesh_engine::Clock + Send + Sync>>,
) -> i32 {
    // Python: lines for the person waiting (the component's one compile) go to this run's error stream, unless this is the
    // binary's own, on the process's stderr (they are then said at once).
    #[cfg(feature = "python")]
    let buffered = !REAL_STDERR.with(std::cell::Cell::get);
    #[cfg(feature = "python")]
    if buffered {
        crate::python::buffer_notices();
    }
    let result = run_inner(info, args, out, err, clock);
    #[cfg(feature = "python")]
    if buffered {
        for line in crate::python::unbuffer_notices() {
            let _ = writeln!(err, "{line}");
        }
    }
    match result {
        Ok(code) => code,
        Err(Failure::Usage(m)) => {
            let _ = writeln!(err, "{m}\nsee: datumesh {}--help", help_target(args));
            2
        }
        // What the author of the formula wrote for the reader, as it is.
        Err(Failure::Error(e @ Error::Stopped(_))) => {
            let _ = writeln!(err, "{e}");
            1
        }
        Err(Failure::Error(e)) => {
            let _ = writeln!(err, "datumesh: {e}");
            if let Some(hint) = crate::units::hint(&e.to_string()) {
                let _ = writeln!(err, "  {hint}");
            }
            1
        }
    }
}

/// The command a bad call names for its help: `"<cmd> "` for a known command, else nothing (the top-level help).
fn help_target(args: &[String]) -> String {
    const COMMANDS: &[&str] = &[
        "get",
        "calc",
        "define",
        "run",
        "publish",
        "check-folder",
        "recheck",
        "describe",
        "explain",
        "find",
        "prefetch",
        "whatif",
        "refresh",
        "warm",
        "export",
        "import",
        "import-table",
        "import-file",
        "verify",
        "serve",
        "mcp",
        "key",
        "licence",
        "trust",
        "root",
        "allow",
        "peers",
        "units",
    ];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--home" => {
                it.next();
            }
            "--offline" => {}
            c if COMMANDS.contains(&c) => return format!("{c} "),
            _ => break,
        }
    }
    String::new()
}

/// The binary's entry: [`run`] with the process's arguments and streams.
pub fn main() -> i32 {
    main_with(CommandInfo::library())
}

/// The binary's entry with its own name and version (see [`CommandInfo`]): [`run_with`] with the
/// process's arguments and streams.
pub fn main_with(info: CommandInfo) -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    #[cfg(feature = "python")]
    REAL_STDERR.with(|r| r.set(true));
    run_with(info, &args, &mut stdout.lock(), &mut stderr.lock())
}

#[cfg(feature = "python")]
thread_local! {
    /// Set by the binary's entry: this thread's error stream is the process's stderr.
    static REAL_STDERR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

enum Failure {
    Usage(String),
    Error(Error),
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failure::Error(e)
    }
}

fn io(e: std::io::Error) -> Failure {
    Failure::Error(Error::Request(e.to_string()))
}

struct Args {
    positional: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Args {
    fn parse(args: &[String], valued: &[&str], bare: &[&str]) -> Result<Args, Failure> {
        let mut positional = Vec::new();
        let mut flags = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if valued.contains(&a.as_str()) {
                let v = it.next().ok_or_else(|| Failure::Usage(format!("{a} takes a value")))?;
                flags.push((a.clone(), Some(v.clone())));
            } else if bare.contains(&a.as_str()) {
                flags.push((a.clone(), None));
            } else if a.starts_with("--") {
                return Err(Failure::Usage(format!("unknown option {a}")));
            } else {
                positional.push(a.clone());
            }
        }
        Ok(Args { positional, flags })
    }
    fn value(&self, k: &str) -> Option<&str> {
        self.flags.iter().rev().find(|(f, _)| f == k).and_then(|(_, v)| v.as_deref())
    }
    fn values(&self, k: &str) -> Vec<String> {
        self.flags.iter().filter(|(f, _)| f == k).filter_map(|(_, v)| v.clone()).collect()
    }
    fn has(&self, k: &str) -> bool {
        self.flags.iter().any(|(f, _)| f == k)
    }
}

fn s(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

/// A trusted machine as the `trust` commands print it.
fn trusted_json(m: &crate::TrustedMachine) -> Value {
    Value::Object(vec![
        ("host".into(), s(m.host.clone())),
        ("revoked_at".into(), m.revoked_at.clone().map_or(Value::Null, s)),
        ("trusted_from".into(), s(m.trusted_from.clone())),
    ])
}

/// What the checks beside a figure say, in words, under its line (16.10): nothing when they were not asked for.
fn say_checks(err: &mut dyn Write, said: Option<&Said>) -> Result<(), Failure> {
    for line in said.into_iter().flat_map(Said::lines) {
        writeln!(err, "{line}").map_err(io)?;
    }
    Ok(())
}

fn jline(out: &mut dyn Write, v: Value) -> Result<(), Failure> {
    out.write_all(&v.to_jcs()).map_err(io)?;
    out.write_all(b"\n").map_err(io)
}

fn run_inner(
    info: CommandInfo,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    clock: Option<Arc<dyn datumesh_engine::Clock + Send + Sync>>,
) -> Result<i32, Failure> {
    let mut i = 0;
    let mut home: Option<PathBuf> = None;
    let mut offline = false;
    while i < args.len() {
        match args[i].as_str() {
            "--home" => {
                home =
                    Some(PathBuf::from(args.get(i + 1).ok_or_else(|| Failure::Usage("--home takes a value".into()))?));
                i += 2;
            }
            "--offline" => {
                offline = true;
                i += 1;
            }
            "-h" | "--help" | "help" => {
                if args[i] == "help" {
                    if let Some(c) = args.get(i + 1) {
                        let Some(text) = help_for(c) else {
                            return Err(Failure::Usage(format!("help: {c} is not a command (the usage lists them)")));
                        };
                        out.write_all(text.as_bytes()).map_err(io)?;
                        return Ok(0);
                    }
                }
                writeln!(out, "{USAGE}").map_err(io)?;
                return Ok(0);
            }
            "--version" | "version" => {
                writeln!(out, "{} {}", info.name, info.version).map_err(io)?;
                return Ok(0);
            }
            _ => break,
        }
    }
    let Some(cmd) = args.get(i) else { return Err(Failure::Usage("no command".into())) };
    let rest = &args[i + 1..];
    if rest.iter().any(|a| a == "--help" || a == "-h") {
        if let Some(text) = help_for(cmd) {
            out.write_all(text.as_bytes()).map_err(io)?;
            return Ok(0);
        }
    }
    let mut config = match home {
        Some(h) => {
            let mut c = Config::in_dir(h)?;
            c.cache_mb_of_environment()?;
            c
        }
        None => Config::load()?,
    };
    if offline {
        config.offline = true;
    }
    // datumesh-local 0.5.1 (L1): an existing home keeps its files; one that still names the test
    // mesh as its forward mesh is told, on every command, how the default moved.
    if config.forward_mesh.as_deref() == Some(TEST_MESH) {
        let path = config.config_dir.join("config.json");
        writeln!(
            err,
            "the default forward mesh is now datumesh.com; your config names {TEST_MESH} (edit {} to change)",
            path.display()
        )
        .map_err(io)?;
    }
    if cmd == "allow" {
        return allow_command(&config, rest, out);
    }
    if cmd == "peers" {
        if rest.iter().any(|a| a == "--help" || a == "-h") {
            out.write_all(PEERS_USAGE.as_bytes()).map_err(io)?;
            return Ok(0);
        }
        return peers_command(&config, rest, out);
    }
    if cmd == "publish" && rest.iter().any(|a| a == "--help" || a == "-h") {
        out.write_all(PUBLISH_USAGE.as_bytes()).map_err(io)?;
        return Ok(0);
    }
    if cmd == "publish" && rest.iter().any(|a| a == "--to-folder") {
        return publish_to_folder_command(&config, rest, out, err);
    }
    if cmd == "check-folder" {
        if rest.iter().any(|a| a == "--help" || a == "-h") {
            out.write_all(CHECK_FOLDER_USAGE.as_bytes()).map_err(io)?;
            return Ok(0);
        }
        return check_folder_command(rest, out, err);
    }
    if cmd == "units" {
        let a = Args::parse(rest, &["--exact"], &["--json", "--path"])?;
        return crate::units::command(
            &config.config_dir,
            &a.positional,
            a.has("--json"),
            a.has("--path"),
            a.value("--exact"),
            out,
            err,
        )
        .map_err(Failure::Error);
    }
    if cmd == "import-table" {
        if rest.iter().any(|a| a == "--help" || a == "-h") {
            out.write_all(crate::loader::table::IMPORT_USAGE.as_bytes()).map_err(io)?;
            return Ok(0);
        }
        return import_table_command(&config, rest, out, err, clock.as_ref());
    }
    if cmd == "import-file" {
        if rest.iter().any(|a| a == "--help" || a == "-h") {
            out.write_all(crate::import_file::USAGE.as_bytes()).map_err(io)?;
            return Ok(0);
        }
        let r = match clock.clone() {
            Some(c) => Resolver::open_with_clock(config, c)?,
            None => Resolver::open(config)?,
        };
        return match crate::import_file::run(&r, rest, out, err) {
            Ok(code) => Ok(code),
            Err(crate::import_file::Failed::Usage(m)) => Err(Failure::Usage(m)),
            Err(crate::import_file::Failed::Refused(m)) => {
                writeln!(err, "{m}").map_err(io)?;
                Ok(1)
            }
        };
    }
    if cmd == "recheck" {
        if rest.iter().any(|a| a == "--help" || a == "-h") {
            out.write_all(RECHECK_USAGE.as_bytes()).map_err(io)?;
            return Ok(0);
        }
        // A home that cannot be opened is no difference: 2, not 1.
        let undone = |e: Error| Failure::Usage(format!("recheck: {e}"));
        let opened = match clock.clone() {
            Some(c) => Resolver::open_with_clock(config, c),
            None => Resolver::open(config),
        };
        let r = opened.map_err(undone)?;
        let (options, words, json) =
            datumesh_http::recheck::parse(rest).map_err(|e| Failure::Usage(format!("recheck: {e}")))?;
        let report = r.recheck(options, &words).map_err(undone)?;
        match json {
            true => jline(out, report.to_value())?,
            false => out.write_all(report.to_text().as_bytes()).map_err(io)?,
        }
        return Ok(report.code());
    }
    // The peers entries, for the get line's name of the origin it read.
    let peers = config.peers.clone();
    // Where the configuration is, for the way to read over plain http (a transport failure's line).
    let config_file = config.config_dir.join("config.json");
    let r = match clock {
        Some(c) => Resolver::open_with_clock(config, c)?,
        None => Resolver::open(config)?,
    };
    match cmd.as_str() {
        "get" => {
            let a = Args::parse(rest, &[], &["--checks"])?;
            if a.positional.is_empty() {
                return Err(Failure::Usage("get: no request".into()));
            }
            let mut code = 0;
            for q in &a.positional {
                let reply = if a.has("--checks") { r.get_with_checks(q)? } else { r.get(q)? };
                if a.has("--checks") {
                    // The checks beside the envelope, which is byte for byte the line without them.
                    out.write_all(b"{").map_err(io)?;
                    if let Some(checks) = reply.checks() {
                        write!(out, "\"checks\":{},", String::from_utf8_lossy(&checks.to_jcs())).map_err(io)?;
                    }
                    out.write_all(b"\"envelope\":").map_err(io)?;
                }
                out.write_all(&reply.body).map_err(io)?;
                out.write_all(if a.has("--checks") { &b"}\n"[..] } else { &b"\n"[..] }).map_err(io)?;
                let receipt = reply.receipt();
                // A slice's answer is its members, not a receipt (C4): it succeeds.
                if receipt.is_none() && reply.outcome().as_deref() != Some(crate::calc::SLICE) {
                    code = 3;
                }
                let source = match &reply.source {
                    Source::Local => "local store".to_string(),
                    Source::Fetched => "fetched".to_string(),
                    Source::Forwarded { mesh } => format!("forwarded to {mesh}"),
                    Source::Unavailable => "not held, not fetched".to_string(),
                    Source::Files { origin } => {
                        let host = origin.strip_prefix("https://").unwrap_or(origin);
                        match peers.get(host) {
                            Some(peer) => format!(
                                "read from the files at {}/ (peers entry for {host}, as published)",
                                peer.trim_end_matches('/')
                            ),
                            None => format!("read from the files at {origin}/ (as published)"),
                        }
                    }
                };
                let mut line = format!("{} ({source})", reply.outcome().unwrap_or_default());
                if let Some(call) = reply.envelope().and_then(|v| {
                    v.get("resolved").and_then(|r| r.get("call")).and_then(Value::as_str).map(str::to_string)
                }) {
                    line.push_str(&format!("; as {call}"));
                }
                if let Some(rc) = receipt {
                    line.push_str(&format!("; signer {}", rc.computed_by()));
                }
                if let Some(l) = &reply.label {
                    line.push_str(&format!(" ({l})"));
                }
                if let Some(d) = &reply.detail {
                    line.push_str(&format!("; {d}"));
                }
                // A failed https read of a host names the way to read its folder over plain http (a peers entry).
                let text = q.as_str();
                let host = text.strip_prefix("cell://").unwrap_or(text).split(['/', '(', '?']).next();
                if let (Source::Unavailable, Some(host), true) = (
                    &reply.source,
                    host.filter(|h| !h.is_empty()),
                    matches!(&reply.detail, Some(d) if d.contains("https://")),
                ) {
                    line.push_str(&format!(
                        "; to read a folder served over plain http, run: datumesh peers add {host} http://127.0.0.1:8000 (it writes the \"peers\" entry of {})",
                        config_file.display()
                    ));
                }
                // A withdrawn cell (or a label through one) is not covered, and the reason says why (CONTRACT-round-0.7 R1).
                let reason = reply.envelope().and_then(|v| v.get("reason").and_then(Value::as_str).map(str::to_string));
                if let (Some(reason), Some("not_covered")) = (reason, reply.outcome().as_deref()) {
                    line.push_str(&format!("; not covered: {reason}"));
                }
                #[cfg(feature = "python")]
                for waiting in crate::python::take_notices() {
                    writeln!(err, "{waiting}").map_err(io)?;
                }
                writeln!(err, "{line}").map_err(io)?;
                say_checks(err, reply.said.as_ref())?;
                if let Some(said) = reply.stopped() {
                    writeln!(err, "{}", Error::Stopped(said)).map_err(io)?;
                }
            }
            Ok(code)
        }
        "calc" => {
            let a = Args::parse(rest, &["--asof"], &["--remote", "--checks"])?;
            let [formula] = a.positional.as_slice() else {
                return Err(Failure::Usage("calc: one formula".into()));
            };
            let (answer, said) = r.calc(formula, a.value("--asof"), a.has("--remote"), a.has("--checks"))?;
            jline(out, beside(answer, said.as_ref()))?;
            say_checks(err, said.as_ref())?;
            Ok(0)
        }
        "define" => {
            let a = Args::parse(
                rest,
                &["--formula", "--signature", "--descriptor", "--class", "--tests", "--python", "--input"],
                &["--stored"],
            )?;
            let [name] = a.positional.as_slice() else {
                return Err(Failure::Usage("define: one name".into()));
            };
            let sig = match a.value("--signature") {
                Some(t) => Some(json::parse(t.as_bytes()).map_err(|e| Failure::Usage(format!("--signature: {e}")))?),
                None => None,
            };
            let tests = match a.value("--tests") {
                Some(t) => Some(json::parse(t.as_bytes()).map_err(|e| Failure::Usage(format!("--tests: {e}")))?),
                None => None,
            };
            // The parent of a class file, when it was given by name: printed back with its hash.
            let mut parent = None;
            let mut days = None;
            let d = if let Some(src) = a.value("--formula") {
                let sig = sig.ok_or_else(|| Failure::Usage("--formula needs --signature".into()))?;
                match &tests {
                    Some(t) => r.define_formula_with_tests(name, src, &sig, t)?,
                    None => r.define_formula(name, src, &sig)?,
                }
            } else if let Some(file) = a.value("--python") {
                #[cfg(not(feature = "python"))]
                {
                    let _ = file;
                    return Err(Failure::Usage(
                        "define --python: this build has no Python runtime; build datumesh-local with the cargo feature `python`"
                            .into(),
                    ));
                }
                #[cfg(feature = "python")]
                {
                    let sig = sig.ok_or_else(|| Failure::Usage("--python needs --signature".into()))?;
                    let source = std::fs::read_to_string(file).map_err(io)?;
                    r.define_python(name, &source, &sig, &a.values("--input"))?
                }
            } else if a.has("--stored") {
                if tests.is_some() {
                    return Err(Failure::Usage(
                        "--stored takes no --tests: a stored function's proof is its source".into(),
                    ));
                }
                r.define_stored(name, &sig.ok_or_else(|| Failure::Usage("--stored needs --signature".into()))?)?
            } else if let Some(f) = a.value("--descriptor") {
                r.define(name, &std::fs::read(f).map_err(io)?)?
            } else if let Some(f) = a.value("--class") {
                let text = std::fs::read(f).map_err(io)?;
                let (d, p) = r.define_class_noting(name, &text)?;
                parent = p;
                days = json::parse(&text).ok().as_ref().and_then(crate::classes::days_of);
                d
            } else {
                return Err(Failure::Usage("define: --formula, --stored, --python, --descriptor or --class".into()));
            };
            let kept = r.tests_of(&d.fn_hash)?.len();
            for w in &d.warnings {
                writeln!(err, "warning: {w}").map_err(io)?;
            }
            let mut members = vec![
                ("bound".into(), Value::Bool(d.bound)),
                ("fn_hash".into(), s(d.fn_hash)),
                ("name".into(), s(d.name)),
                ("tests".into(), json::parse(kept.to_string().as_bytes()).unwrap_or(Value::Null)),
            ];
            if let Some((pname, phash)) = parent {
                members
                    .push(("parent".into(), Value::Object(vec![("hash".into(), s(phash)), ("name".into(), s(pname))])));
            }
            members.extend(days.map(|d| ("applies_from".into(), d)));
            jline(out, Value::Object(members))?;
            Ok(0)
        }
        "run" => {
            let a = Args::parse(rest, &[], &[])?;
            let [name] = a.positional.as_slice() else {
                return Err(Failure::Usage("run: one name".into()));
            };
            #[cfg(not(feature = "python"))]
            {
                let _ = name;
                Err(Failure::Usage(
                    "run: this build has no Python runtime; build datumesh-local with the cargo feature `python`"
                        .into(),
                ))
            }
            #[cfg(feature = "python")]
            {
                use crate::resolver::RunAnswer;
                let answer = r.run_python(name)?;
                for waiting in crate::python::take_notices() {
                    writeln!(err, "{waiting}").map_err(io)?;
                }
                match answer {
                    RunAnswer::NotPython(text) => Err(Failure::Usage(text)),
                    RunAnswer::Written { rows, secs, fuel, asof } => {
                        let when = if asof.starts_with("0001-01-01T00:00:00") {
                            "; they do not depend on the time (the job reads nothing)".to_string()
                        } else {
                            format!(", as of {asof}")
                        };
                        writeln!(out, "run {name}: {rows} rows written in {secs:.2} s, fuel used {fuel}{when}")
                            .map_err(io)?;
                        Ok(0)
                    }
                    RunAnswer::Current { rows, asof } => {
                        let when = if asof.starts_with("0001-01-01T00:00:00") {
                            "; they do not depend on the time (the job reads nothing)".to_string()
                        } else {
                            format!(" as of {asof}")
                        };
                        writeln!(out, "run {name}: {rows} rows are current{when}; nothing to run").map_err(io)?;
                        Ok(0)
                    }
                    RunAnswer::Failed(text) => {
                        writeln!(err, "run {name}: {text}").map_err(io)?;
                        Ok(1)
                    }
                }
            }
        }
        "publish" if rest.iter().any(|a| a == "--to") => {
            let a = Args::parse(rest, &["--to", "--namespace", "--signing-key", "--key", "--export"], &[])?;
            let (Some(to), Some(namespace), Some(key)) =
                (a.value("--to"), a.value("--namespace"), a.value("--signing-key").or(a.value("--key")))
            else {
                return Err(Failure::Usage("publish --to: --namespace and --signing-key".into()));
            };
            if a.positional.is_empty() {
                return Err(Failure::Usage("publish --to: at least one name".into()));
            }
            let plan = PublicPlan {
                to: to.to_string(),
                root: RootPlan {
                    namespace: namespace.to_string(),
                    key_path: PathBuf::from(key),
                    names: a.positional.clone(),
                    export: a.value("--export").map(PathBuf::from),
                },
            };
            jline(out, r.publish_public(&plan)?)?;
            Ok(0)
        }
        "publish" => {
            let a = Args::parse(rest, &[], &[])?;
            let [file] = a.positional.as_slice() else {
                return Err(Failure::Usage("publish: one file".into()));
            };
            // The units and types the file uses: their meanings, the minimum reader, a number in a year's place.
            if let Ok(text) = std::fs::read_to_string(file) {
                let lines: Vec<Value> = text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .filter_map(|l| json::parse(l.as_bytes()).ok())
                    .collect();
                for note in crate::units::publish_notes(&lines) {
                    writeln!(err, "{note}").map_err(io)?;
                }
            }
            let p = r.publish(std::path::Path::new(file))?;
            for w in &p.warnings {
                writeln!(err, "warning: {w}").map_err(io)?;
            }
            jline(
                out,
                Value::Object(vec![
                    ("cells".into(), s(p.cells.to_string())),
                    ("functions".into(), s(p.functions.to_string())),
                    ("versions".into(), s(p.versions.to_string())),
                ]),
            )?;
            Ok(0)
        }
        "describe" => {
            let a = Args::parse(rest, &[], &[])?;
            let [id] = a.positional.as_slice() else {
                return Err(Failure::Usage("describe: one id".into()));
            };
            let (reply, listing) = r.describe_listing(id)?;
            out.write_all(&reply.body).map_err(io)?;
            out.write_all(b"\n").map_err(io)?;
            // A listed name is not unbound: its refusal says where it is read, and why not here (spec-0.7.1 S3).
            if reply.is_listed() {
                writeln!(err, "{}", reply.detail.as_deref().unwrap_or_default()).map_err(io)?;
            } else if let Some(sentence) = r.describe_unbound(id, reply.status) {
                writeln!(err, "{sentence}").map_err(io)?;
            }
            // A Python function's code (its language, sandbox checksum and source), after the answer.
            if let Some(line) = r.python_code_of(id) {
                writeln!(out, "{line}").map_err(io)?;
            }
            // A function's tests, after the answer (CONTRACT-0.4.9 L1): the count, the last run, one line per case.
            for line in listing.iter().flat_map(|l| l.lines(true)) {
                out.write_all(line.as_bytes()).map_err(io)?;
                out.write_all(b"\n").map_err(io)?;
            }
            Ok(if reply.status == 200 { 0 } else { 3 })
        }
        "explain" => {
            let a = Args::parse(rest, &["--depth"], &[])?;
            let [q] = a.positional.as_slice() else {
                return Err(Failure::Usage("explain: one request".into()));
            };
            let depth = match a.value("--depth") {
                Some(d) => Some(d.parse().map_err(|_| Failure::Usage("--depth: a number".into()))?),
                None => None,
            };
            let reply = r.explain(q, depth)?;
            out.write_all(&reply.body).map_err(io)?;
            out.write_all(b"\n").map_err(io)?;
            if reply.is_listed() {
                writeln!(err, "{}", reply.detail.as_deref().unwrap_or_default()).map_err(io)?;
            }
            if let Some(said) = reply.stopped() {
                writeln!(err, "{}", Error::Stopped(said)).map_err(io)?;
            }
            Ok(if reply.status == 200 { 0 } else { 3 })
        }
        "find" => {
            let a = Args::parse(rest, &[], &["--remote"])?;
            let [q] = a.positional.as_slice() else {
                return Err(Failure::Usage("find: one query".into()));
            };
            let answer = r.find_in(q, a.has("--remote"))?;
            let results = answer
                .results
                .iter()
                .map(|f| {
                    let mut m = vec![
                        ("description".into(), s(f.description.clone())),
                        ("fn_hash".into(), s(f.fn_hash.clone())),
                        ("held".into(), Value::Bool(f.held)),
                        ("kind".into(), s(f.kind.clone())),
                        ("name".into(), s(f.name.clone())),
                        ("publisher".into(), s(f.publisher.clone())),
                    ];
                    if let Some(source) = &f.source {
                        m.push(("source".into(), s(source.clone())));
                    }
                    if let (true, Some(mesh)) = (f.listed, &f.mesh) {
                        m.push(("listed".into(), s(format!("listed from {mesh}"))));
                    }
                    Value::Object(m)
                })
                .collect();
            let searched = answer
                .searched
                .iter()
                .map(|x| {
                    let mut m = vec![("where".into(), s(x.place.clone()))];
                    if let Some(status) = &x.status {
                        m.push(("status".into(), s(status.clone())));
                    }
                    if let Some(retry) = x.retry {
                        m.push(("retry".into(), Value::Bool(retry)));
                    }
                    Value::Object(m)
                })
                .collect();
            let mut members = vec![
                ("query".into(), s(q.clone())),
                ("results".into(), Value::Array(results)),
                ("searched".into(), Value::Array(searched)),
            ];
            if answer.nothing_matches() {
                members.push(("message".into(), s(crate::resolver::NOTHING_MATCHES)));
            }
            jline(out, Value::Object(members))?;
            if answer.results.is_empty() {
                let places: Vec<String> = answer
                    .searched
                    .iter()
                    .map(|x| match &x.status {
                        Some(status) => format!("{} ({status})", x.place),
                        None => x.place.clone(),
                    })
                    .collect();
                writeln!(err, "searched: {}", places.join(", ")).map_err(io)?;
            }
            Ok(0)
        }
        "prefetch" => {
            let a = Args::parse(rest, &["--page"], &["--blobs"])?;
            if a.positional.is_empty() {
                return Err(Failure::Usage("prefetch: no slice or function".into()));
            }
            let page = match a.value("--page") {
                Some(n) => Some(n.parse().map_err(|_| Failure::Usage("--page: a number".into()))?),
                None => None,
            };
            for t in &a.positional {
                let p = r.prefetch(t, page, a.has("--blobs"))?;
                let mut said: Vec<(String, Value)> = vec![
                    ("blobs".into(), s(p.blobs.to_string())),
                    ("members".into(), s(p.members.to_string())),
                    ("names".into(), s(p.names.to_string())),
                    ("pages".into(), s(p.pages.to_string())),
                    ("target".into(), s(p.target)),
                    ("versions".into(), s(p.versions.to_string())),
                ];
                if p.omitted > 0 {
                    said.push(("omitted".into(), s(p.omitted.to_string())));
                }
                jline(out, Value::Object(said))?;
            }
            Ok(0)
        }
        "whatif" => {
            let a = Args::parse(rest, &["--set", "--asof"], &["--json", "--checks"])?;
            if a.positional.is_empty() {
                return Err(Failure::Usage("whatif: one request, or several".into()));
            }
            let checks = a.has("--checks");
            let sets = a.values("--set");
            if sets.is_empty() {
                return Err(Failure::Usage("whatif: at least one --set '<cell>=<value>'".into()));
            }
            let mut overrides = Vec::new();
            for t in &sets {
                let (cell, value) = match t.rsplit_once('=') {
                    Some((c, v)) if !c.trim().is_empty() && !v.is_empty() => (c.trim(), v),
                    _ => return Err(Failure::Usage(format!("--set {t}: a cell and a value, '<cell>=<value>'"))),
                };
                overrides.push(OverrideArg::Value { cell: cell.to_string(), value: s(value) });
            }
            let [request] = a.positional.as_slice() else {
                // Several under the same change (provisional): an answer for each, by its request.
                let requests = a.positional.clone();
                let asof = a.value("--asof").map(str::to_string);
                let many = WhatifMany { requests: requests.clone(), overrides, asof, checks };
                let answers = r.whatif_many(&many);
                say_notes(&r, err)?;
                let answers = match answers {
                    Ok(answers) => answers,
                    Err(e) => {
                        let text = e.to_string();
                        writeln!(err, "datumesh: {}: {text}", crate::mcp::tool_code_of(e)).map_err(io)?;
                        return Ok(3);
                    }
                };
                let mut code = 0;
                for (request, answer) in requests.iter().zip(answers) {
                    if answer.is_err() {
                        code = 3;
                    }
                    match answer {
                        Ok((v, said)) if a.has("--json") => {
                            jline(out, beside(crate::mcp::answer_item(request, Ok(v)), said.as_ref()))?
                        }
                        Err(e) if a.has("--json") => jline(out, crate::mcp::answer_item(request, Err(e)))?,
                        Ok((v, said)) => writeln!(out, "{}", scenario_text(&v, said.as_ref())).map_err(io)?,
                        Err(e @ Error::Stopped(_)) => writeln!(err, "{request}: {e}").map_err(io)?,
                        Err(e) => {
                            let text = e.to_string();
                            let tool = crate::mcp::tool_code_of(e);
                            writeln!(err, "datumesh: {request}: {tool}: {text}").map_err(io)?;
                        }
                    }
                }
                return Ok(code);
            };
            let req = WhatifArgs {
                request: request.clone(),
                overrides,
                asof: a.value("--asof").map(str::to_string),
                solve: None,
                checks,
            };
            let answer = r.whatif(&req);
            say_notes(&r, err)?;
            match answer {
                Ok((v, said)) if a.has("--json") => {
                    jline(out, beside(v, said.as_ref()))?;
                    Ok(0)
                }
                Ok((v, said)) => {
                    writeln!(out, "{}", scenario_text(&v, said.as_ref())).map_err(io)?;
                    Ok(0)
                }
                Err(e @ Error::Stopped(_)) => {
                    writeln!(err, "{e}").map_err(io)?;
                    Ok(3)
                }
                Err(e) => {
                    let text = e.to_string();
                    writeln!(err, "datumesh: {}: {text}", crate::mcp::tool_code_of(e)).map_err(io)?;
                    Ok(3)
                }
            }
        }
        "refresh" => {
            Args::parse(rest, &[], &[])?;
            let f = r.refresh()?;
            let failed = f
                .failed
                .iter()
                .map(|(w, d)| Value::Object(vec![("detail".into(), s(d.clone())), ("what".into(), s(w.clone()))]))
                .collect();
            jline(
                out,
                Value::Object(vec![
                    ("cells".into(), s(f.cells.to_string())),
                    ("failed".into(), Value::Array(failed)),
                    ("forwarded".into(), s(f.forwarded.to_string())),
                    ("names".into(), s(f.names.to_string())),
                    ("slices".into(), s(f.slices.to_string())),
                    ("versions".into(), s(f.versions.to_string())),
                ]),
            )?;
            Ok(if f.failed.is_empty() { 0 } else { 3 })
        }
        "warm" => {
            let a = Args::parse(rest, &["--day", "--first-part-days", "--only"], &["--dry-run"])?;
            let [file] = a.positional.as_slice() else {
                return Err(Failure::Usage("warm: one file".into()));
            };
            let day = a.value("--day").ok_or_else(|| {
                Failure::Usage("warm: --day <date> is needed (the file holds no date of today)".into())
            })?;
            let first: usize = match a.value("--first-part-days") {
                Some(n) => n.parse().map_err(|_| Failure::Usage("--first-part-days: a whole number of days".into()))?,
                None => 0,
            };
            let text = std::fs::read_to_string(file).map_err(|e| Failure::Usage(format!("{file}: {e}")))?;
            let plan = r.warm_plan(&text, day, a.value("--only")).map_err(Failure::Usage)?;
            if a.has("--dry-run") {
                for note in &plan.notes {
                    let _ = writeln!(err, "{note}");
                }
                jline(out, plan.to_json())?;
                return Ok(0);
            }
            let report = r.warm_run(&plan, first, &mut |line| {
                let _ = writeln!(err, "{line}");
            });
            jline(out, report.to_json())?;
            Ok(if report.failures.is_empty() && report.hit_step_limit.is_empty() { 0 } else { 1 })
        }
        "export" => {
            let a = Args::parse(rest, &["--out"], &[])?;
            let b = r.export()?;
            match a.value("--out") {
                Some(p) => std::fs::write(p, &b).map_err(io)?,
                None => {
                    out.write_all(&b).map_err(io)?;
                    out.write_all(b"\n").map_err(io)?;
                }
            }
            Ok(0)
        }
        "import" => {
            let a = Args::parse(rest, &["--trust-key"], &[])?;
            let [file] = a.positional.as_slice() else {
                return Err(Failure::Usage("import: one file".into()));
            };
            let bytes = std::fs::read(file).map_err(io)?;
            let im = r.import(&bytes, &a.values("--trust-key"))?;
            let list = |v: &[String]| Value::Array(v.iter().map(|x| s(x.clone())).collect());
            jline(
                out,
                Value::Object(vec![
                    ("bindings".into(), s(im.bindings.to_string())),
                    ("blobs".into(), s(im.blobs.to_string())),
                    ("classes".into(), s(im.classes.to_string())),
                    ("computed".into(), s(im.computed.to_string())),
                    ("descriptors".into(), s(im.descriptors.to_string())),
                    ("failed".into(), list(&im.failed)),
                    ("forwarded".into(), s(im.forwarded.to_string())),
                    ("manifests".into(), s(im.manifests.to_string())),
                    ("quarantined".into(), list(&im.quarantined)),
                    ("receipts".into(), s(im.receipts.to_string())),
                    ("trusted".into(), list(&im.trusted)),
                    ("versions".into(), s(im.versions.to_string())),
                ]),
            )?;
            for q in &im.quarantined {
                writeln!(err, "{q}: {}", crate::UNVERIFIABLE_LABEL).map_err(io)?;
            }
            Ok(0)
        }
        "verify" => {
            let a = Args::parse(rest, &[], &[])?;
            let [file] = a.positional.as_slice() else {
                return Err(Failure::Usage("verify: one file (or -)".into()));
            };
            let bytes = if file == "-" {
                let mut b = Vec::new();
                std::io::Read::read_to_end(&mut std::io::stdin(), &mut b).map_err(io)?;
                b
            } else {
                std::fs::read(file).map_err(io)?
            };
            // An envelope's receipt, or a receipt.
            let receipt = json::parse(&bytes).ok().and_then(|v| v.get("receipt").map(Value::to_jcs)).unwrap_or(bytes);
            let v = r.verify(&receipt);
            let ok = matches!(v.get("ok"), Some(Value::Bool(true)));
            jline(out, v)?;
            Ok(if ok { 0 } else { 3 })
        }
        "serve" => {
            let a = Args::parse(rest, &["--listen"], &[])?;
            let addr: std::net::SocketAddr = a
                .value("--listen")
                .unwrap_or("127.0.0.1:7733")
                .parse()
                .map_err(|_| Failure::Usage("--listen: an address, 127.0.0.1:<port>".into()))?;
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| Failure::Error(Error::Request(e.to_string())))?;
            let r = Arc::new(r);
            rt.block_on(async move {
                let server = crate::serve::Server::bind(r, addr).await?;
                writeln!(err, "datumesh: serving http://{}", server.local_addr()).map_err(io)?;
                err.flush().map_err(io)?;
                server
                    .run(async {
                        let _ = tokio::signal::ctrl_c().await;
                    })
                    .await
                    .map_err(io)
            })?;
            Ok(0)
        }
        "mcp" => {
            let a = Args::parse(rest, &["--port", "--listen", "--profile"], &["--http"])?;
            let profile = match a.value("--profile") {
                None => crate::mcp::Profile::Full,
                Some(p) => crate::mcp::Profile::named(p)
                    .ok_or_else(|| Failure::Usage(format!("--profile {p}: small or full")))?,
            };
            if !a.has("--http") {
                if a.has("--port") || a.has("--listen") {
                    return Err(Failure::Usage("--port and --listen go with --http".into()));
                }
                // Stdout carries the MCP messages and nothing else.
                let stdin = std::io::stdin();
                crate::mcp::serve_stdio_with_info(Arc::new(r), profile, info, stdin.lock(), &mut *out)?;
                return Ok(0);
            }
            let mut port: u16 = match a.value("--port") {
                Some(p) => p.parse().map_err(|_| Failure::Usage("--port: a port number".into()))?,
                None => 7734,
            };
            if let Some(l) = a.value("--listen") {
                let (ip, at) = match l.parse::<std::net::SocketAddr>() {
                    Ok(sa) => (sa.ip(), Some(sa.port())),
                    Err(_) => (
                        l.parse::<std::net::IpAddr>().map_err(|_| Failure::Usage("--listen: an address".into()))?,
                        None,
                    ),
                };
                if !ip.is_loopback() {
                    return Err(Error::Address(format!("{l}: the MCP endpoint listens on loopback only")).into());
                }
                port = at.unwrap_or(port);
            }
            let server = crate::mcp::serve_http_with_info(Arc::new(r), profile, info, port)?;
            for addr in server.local_addrs() {
                writeln!(err, "datumesh mcp: http://{addr}/mcp").map_err(io)?;
            }
            writeln!(err, "datumesh mcp: token file {}", server.token_path().display()).map_err(io)?;
            err.flush().map_err(io)?;
            // Serves until the process is stopped.
            loop {
                std::thread::park();
            }
        }
        "key" => {
            let a = Args::parse(rest, &[], &[])?;
            match a.positional.as_slice() {
                [] => jline(
                    out,
                    Value::Object(vec![
                        ("key_document".into(), json::parse(&r.key_document()).unwrap_or(Value::Null)),
                        ("machine".into(), s(r.key_id())),
                    ]),
                )?,
                [c] if c == "rotate" => {
                    let rot = r.rotate_key()?;
                    jline(
                        out,
                        Value::Object(vec![
                            ("at".into(), s(rot.at)),
                            ("new_key_id".into(), s(rot.new_key_id)),
                            ("old_key_id".into(), s(rot.old_key_id)),
                        ]),
                    )?
                }
                _ => return Err(Failure::Usage("key: no argument, or rotate".into())),
            }
            Ok(0)
        }
        "licence" => {
            let a = Args::parse(rest, &[], &[])?;
            match a.positional.as_slice() {
                [c, licence] if c == "accept" => {
                    // The licence first, then what the register says of it (D4.4), then what is recorded.
                    writeln!(out, "{licence}").map_err(io)?;
                    let acc = r.accept_licence(licence)?;
                    if let Some(note) = &acc.register_note {
                        writeln!(out, "{note}").map_err(io)?;
                    }
                    if acc.datasets.is_empty() && acc.register_note.is_none() {
                        writeln!(out, "no register dataset has {licence} as its licence page (no register entry)")
                            .map_err(io)?;
                    }
                    for d in &acc.datasets {
                        writeln!(out, "register dataset {}/{}", d.source, d.code).map_err(io)?;
                        match (&d.licence_hash, &d.hash_note) {
                            (Some(h), _) => writeln!(out, "  licence hash {h}").map_err(io)?,
                            (None, Some(why)) => {
                                writeln!(out, "  licence hash: the register could not be read ({why})").map_err(io)?
                            }
                            (None, None) => {}
                        }
                        if let Some(why) = &d.clauses_note {
                            writeln!(out, "  clauses: the register could not be read ({why})").map_err(io)?;
                        }
                        if let Some(text) = &d.clauses {
                            writeln!(out, "  clauses:").map_err(io)?;
                            for line in text.lines() {
                                writeln!(out, "    {line}").map_err(io)?;
                            }
                        }
                    }
                    writeln!(out, "recorded: {licence} accepted at {}", acc.accepted_at).map_err(io)?;
                    writeln!(out, "in {}", r.config().config_dir.join(crate::acceptance::LICENCES_FILE).display())
                        .map_err(io)?;
                }
                [c] if c == "list" => {
                    let held = r.licences_in_force()?;
                    for l in &held {
                        writeln!(out, "{}\taccepted {}", l.licence, l.accepted_at).map_err(io)?;
                    }
                    if held.is_empty() {
                        writeln!(out, "no restricted licence accepted").map_err(io)?;
                        writeln!(out, "an open licence needs no acceptance").map_err(io)?;
                    }
                }
                [c, licence] if c == "revoke" => {
                    if r.revoke_licence(licence)? {
                        writeln!(out, "revoked: {licence}").map_err(io)?;
                    } else {
                        writeln!(out, "not accepted: {licence}").map_err(io)?;
                    }
                }
                _ => return Err(Failure::Usage("licence: accept <licence>, list, or revoke <licence>".into())),
            }
            Ok(0)
        }
        "trust" => {
            let a = Args::parse(rest, &[], &[])?;
            match a.positional.as_slice() {
                [c, file] if c == "add" => {
                    let m = r.trust_machine(&std::fs::read(file).map_err(io)?)?;
                    jline(out, trusted_json(&m))?;
                }
                [c, host] if c == "revoke" => {
                    r.revoke_machine(host)?;
                    let m = r.trusted_machines()?.into_iter().find(|m| &m.host == host);
                    jline(out, m.as_ref().map_or(Value::Null, trusted_json))?;
                }
                [c] if c == "list" => {
                    let list = r.trusted_machines()?.iter().map(trusted_json).collect();
                    jline(out, Value::Object(vec![("machines".into(), Value::Array(list))]))?;
                }
                _ => return Err(Failure::Usage("trust: add <file>, revoke <host> or list".into())),
            }
            Ok(0)
        }
        "root" => {
            let a = Args::parse(rest, &["--namespace", "--key", "--export"], &[])?;
            let (Some(namespace), Some(key)) = (a.value("--namespace"), a.value("--key")) else {
                return Err(Failure::Usage("root: --namespace and --key".into()));
            };
            if a.positional.is_empty() {
                return Err(Failure::Usage("root: at least one name".into()));
            }
            let plan = RootPlan {
                namespace: namespace.to_string(),
                key_path: PathBuf::from(key),
                names: a.positional.clone(),
                export: a.value("--export").map(PathBuf::from),
            };
            jline(out, r.root(&plan)?.to_json())?;
            Ok(0)
        }
        other => Err(Failure::Usage(format!("unknown command {other}"))),
    }
}
