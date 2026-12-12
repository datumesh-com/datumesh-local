//! Listed names at the client (CONTRACT-spec-0.7.1 S3, from REHEARSAL-listing-0.6.0.md step 8; SPEC.md 5.5
//! `E_LISTED_ELSEWHERE`, 16.8 "Listed names" and "Unknown members", D126, D127).
//!
//! A mesh may list a function of another mesh: it holds its description, not its cells. Its find results and
//! function answers of that name carry `listed: true`, `mesh` (`https://<host of the name>`), `publisher` and
//! `last_seen`, and a read of the name there is `not_covered` with `E_LISTED_ELSEWHERE`, `mesh` and `name`. A client
//! that knows `listed` presents such a result as held elsewhere, naming the mesh, and reads the name from that mesh,
//! never from the one that listed it. The world is `support/listed.rs`: a listing mesh (`mesh-test.datumesh.com`,
//! the forward and find mesh) that lists `source.example.org/bank_rate`, held and signed by the source mesh
//! (`source.example.org`), which the home does not allow until `datumesh allow add source.example.org`.
//!
//! # What these tests fix (the implementer follows them)
//!
//! * **find** marks a listed result with the words `listed from <mesh>`, `<mesh>` being the result's `mesh` as the
//!   mesh gave it (`listed from https://source.example.org`), never the loopback origin `peers` maps it to; a result
//!   that is not listed has no such words:
//!   * the CLI's `find` result object for the name carries the words in one of its string members;
//!   * the MCP `find` tool's text line for the name carries them, in both profiles; in the full profile the result's
//!     structured entry also has `mesh` (`https://source.example.org`).
//! * **describe, get, explain and prefetch of a listed name whose host is not allowed** answer with the mesh's code,
//!   never `E_FOREIGN_UNAVAILABLE` and never `detail: offline` (the machine is online; the host is not allowed):
//!   * `get`, `describe` and `explain` write the listing mesh's envelope on stdout (`outcome` `not_covered`, `error`
//!     `E_LISTED_ELSEWHERE`, `mesh` `https://source.example.org`, `name` `source.example.org/bank_rate`, and no
//!     `detail`, which a `not_covered` envelope does not have) and exit 3, as for any answer without a receipt;
//!     `prefetch` fails (exit not 0) naming the code and the mesh;
//!   * the output (stdout and stderr together) says the host is not allowed (the words `not allowed` and the host)
//!     and gives the command `datumesh allow add source.example.org`; `describe` does not call the name unbound;
//!   * nothing is asked of the source host (it is not allowed); how the client learns that the name is listed is the
//!     implementer's choice among the listing mesh's answers above (its describe, its `/cell`, `/slice` or versions
//!     answer), without a `find` run first;
//!   * the MCP `get` and `describe` tools answer the same: the code, the mesh, the name, `not allowed` and the command,
//!     and never `offline`.
//! * **describe, get and prefetch of a listed name whose host is allowed** read it from the source mesh (its signed
//!   receipts, its describe), and ask the listing mesh for none of its cells or slices. These pass before S3 (guards):
//!   the client already reads a name from the host of the name, through `peers`.
//! * **`calc --remote` and the MCP `calc` tool** keep `mesh` and `name` of an `E_LISTED_ELSEWHERE` answer: the CLI's
//!   stderr names both; the MCP error result's structured content has `error` `E_LISTED_ELSEWHERE`, `mesh` and `name`
//!   as members.
//! * **Unknown members** of a function answer and of a class answer are ignored, not refused (the answer is shown,
//!   exit 0); a member this specification defines for another kind (`class_hash` in a function answer) is still
//!   refused with `E_DESCRIBE` (a guard). Unknown members of a find result are ignored (a guard: they already are).
//! * A foreign name that is **not listed**, on a host that is not allowed, answers as before (`E_FOREIGN_UNAVAILABLE`,
//!   a guard): S3 changes only listed names.

mod common;
#[path = "support/listed.rs"]
mod listed;
#[path = "support/tools.rs"]
mod tools;

use std::sync::Arc;

use common::*;
use datumesh_core::json::Value;
use datumesh_local::mcp::{McpServer, Profile};
use datumesh_local::{Config, Resolver};
use listed::*;
use tools::{everything, is_error, items, jcs, structured, tool};

/// An MCP server of the world's home, in `profile`.
fn mcp(w: &World, profile: Profile) -> McpServer {
    let r = Resolver::open(Config::in_dir(w.home.path()).unwrap()).unwrap();
    McpServer::with_profile(Arc::new(r), profile)
}

/// The words a listed find result carries.
fn marker() -> String {
    format!("listed from {SOURCE_MESH}")
}

/// Asserts the answer of a read of the listed name with its host not allowed (`get`, `describe`, `explain`).
fn assert_listed_refusal(w: &World, what: &str, (code, out, err): (i32, String, String)) {
    let said = format!("{out}\n{err}");
    assert_eq!(code, 3, "{what}: an answer without a receipt exits 3:\n{said}");
    let env = first_json(&out);
    assert_eq!(s(&env, "outcome"), "not_covered", "{what}: the mesh's answer:\n{said}");
    assert_eq!(s(&env, "error"), "E_LISTED_ELSEWHERE", "{what}: the mesh's code:\n{said}");
    assert_eq!(s(&env, "mesh"), SOURCE_MESH, "{what}: where the name is read:\n{said}");
    assert_eq!(s(&env, "name"), LISTED, "{what}: the name:\n{said}");
    assert!(env.get("detail").is_none(), "{what}: a not_covered envelope has no detail:\n{said}");
    assert_says_not_allowed(what, &said);
    assert!(
        w.source.front.log().is_empty(),
        "{what}: nothing is asked of a host not allowed: {:?}",
        w.source.front.log()
    );
}

/// Asserts that `said` says the source host is not allowed, with the command, and never `offline`.
fn assert_says_not_allowed(what: &str, said: &str) {
    assert!(said.to_lowercase().contains("not allowed"), "{what}: says the host is not allowed:\n{said}");
    assert!(said.contains(SOURCE), "{what}: names the host:\n{said}");
    assert!(said.contains(ALLOW_ADD), "{what}: gives the command `{ALLOW_ADD}`:\n{said}");
    assert!(!said.contains("offline"), "{what}: never `offline` (the machine is online):\n{said}");
    assert!(!said.contains("E_FOREIGN_UNAVAILABLE"), "{what}: not E_FOREIGN_UNAVAILABLE:\n{said}");
}

/// The result object of `name` in a CLI `find` answer.
fn cli_result(answer: &Value, name: &str) -> Value {
    let Some(Value::Array(rs)) = answer.get("results") else { panic!("results in {}", jcs(answer)) };
    rs.iter().find(|r| s(r, "name") == name).cloned().unwrap_or_else(|| panic!("{name} in {}", jcs(answer)))
}

/// The text line of `name` in an MCP `find` answer.
fn mcp_line(v: &Value, name: &str) -> String {
    let text = items(v).join("\n");
    text.lines()
        .find(|l| l.contains(&format!("- {name} ")))
        .unwrap_or_else(|| panic!("a line for {name} in:\n{text}"))
        .to_string()
}

/// The structured entry of `name` in an MCP `find` answer.
fn mcp_entry(v: &Value, name: &str) -> Value {
    let Some(Value::Array(rs)) = structured(v).get("results") else { panic!("results in {}", jcs(structured(v))) };
    rs.iter().find(|r| s(r, "name") == name).cloned().unwrap_or_else(|| panic!("{name} in {}", jcs(structured(v))))
}

// ---------------------------------------------------------------------------------------------------------------------
// find marks a listed result

#[test]
fn cli_find_marks_a_listed_result_listed_from_its_mesh() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["find", "bank rate"]);
    assert_eq!(code, 0, "{out}\n{err}");
    let answer = first_json(&out);
    let listed = cli_result(&answer, LISTED);
    assert!(jcs(&listed).contains(&marker()), "the listed result says `{}`: {}", marker(), jcs(&listed));
    assert!(!out.contains(&w.source.front.origin), "the mesh as the mesh named it, not the peers origin: {out}");
    assert_eq!(listed.get("held"), Some(&Value::Bool(false)), "{}", jcs(&listed));
    let held = cli_result(&answer, HELD);
    assert!(!jcs(&held).contains("listed from"), "a name the mesh holds is not marked: {}", jcs(&held));
}

#[test]
fn mcp_find_marks_a_listed_result_in_its_line_and_entry() {
    let w = world();
    let srv = mcp(&w, Profile::Full);
    let v = tool(&srv, "find", r#"{"query":"bank rate"}"#);
    assert!(!is_error(&v), "{}", jcs(&v));
    let line = mcp_line(&v, LISTED);
    assert!(line.contains(&marker()), "the listed result's line says `{}`: {line}", marker());
    assert!(!mcp_line(&v, HELD).contains("listed from"), "{}", mcp_line(&v, HELD));
    let entry = mcp_entry(&v, LISTED);
    assert_eq!(s(&entry, "mesh"), SOURCE_MESH, "the entry names the mesh: {}", jcs(&entry));
    assert!(mcp_entry(&v, HELD).get("mesh").is_none(), "{}", jcs(&mcp_entry(&v, HELD)));
    assert!(!everything(&v).contains(&w.source.front.origin), "never the peers origin: {}", everything(&v));
}

#[test]
fn mcp_find_in_the_small_profile_marks_a_listed_result_in_its_line() {
    let w = world();
    let srv = mcp(&w, Profile::Small);
    let v = tool(&srv, "find", r#"{"query":"bank rate"}"#);
    assert!(!is_error(&v), "{}", jcs(&v));
    let line = mcp_line(&v, LISTED);
    assert!(line.contains(&marker()), "the listed result's line says `{}`: {line}", marker());
    assert!(!mcp_line(&v, HELD).contains("listed from"), "{}", mcp_line(&v, HELD));
}

/// A guard (passes before S3): the find result's members local does not know (`listed`, `mesh`, `last_seen`,
/// `address`, `match`, `score`, `served_by`, ...) are ignored, and the result is kept with its publisher.
#[test]
fn find_ignores_the_members_of_a_result_it_does_not_know() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["find", "bank rate"]);
    assert_eq!(code, 0, "{out}\n{err}");
    let answer = first_json(&out);
    assert_eq!(s(&cli_result(&answer, LISTED), "publisher"), SOURCE);
    assert_eq!(s(&cli_result(&answer, LISTED), "kind"), "function");
    assert_eq!(s(&cli_result(&answer, HELD), "publisher"), HOST);
}

// ---------------------------------------------------------------------------------------------------------------------
// A listed name whose host is not allowed: the mesh's code, the host not allowed, the command

#[test]
fn get_of_a_listed_name_not_allowed_answers_the_meshs_code_and_the_allow_command() {
    let w = world();
    assert_listed_refusal(&w, "get", dm(w.home.path(), &["get", LISTED_CALL]));
    assert!(!w.listing.asked_about_listed(&["/"]).is_empty(), "the listing mesh was asked: {:?}", w.listing.log());
}

#[test]
fn describe_of_a_listed_name_not_allowed_answers_the_meshs_code_and_the_allow_command() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["describe", LISTED]);
    assert!(!err.contains("E_NAME_UNBOUND") && !err.contains("unbound"), "a listed name is not unbound: {err}");
    assert_listed_refusal(&w, "describe", (code, out, err));
}

#[test]
fn explain_of_a_listed_name_not_allowed_answers_the_meshs_code_and_the_allow_command() {
    let w = world();
    assert_listed_refusal(&w, "explain", dm(w.home.path(), &["explain", LISTED_CALL]));
}

#[test]
fn prefetch_of_a_listed_name_not_allowed_names_the_meshs_code_and_the_allow_command() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["prefetch", LISTED_SLICE]);
    let said = format!("{out}\n{err}");
    assert_ne!(code, 0, "nothing was prefetched:\n{said}");
    assert!(said.contains("E_LISTED_ELSEWHERE"), "the mesh's code:\n{said}");
    assert!(said.contains(SOURCE_MESH), "where the name is read:\n{said}");
    assert_says_not_allowed("prefetch", &said);
    assert!(w.source.front.log().is_empty(), "nothing is asked of a host not allowed: {:?}", w.source.front.log());
}

#[test]
fn mcp_get_and_describe_of_a_listed_name_not_allowed_say_so_with_the_command() {
    let w = world();
    let srv = mcp(&w, Profile::Full);
    for (what, v) in [
        ("get", tool(&srv, "get", &format!(r#"{{"request":{}}}"#, q(LISTED_CALL)))),
        ("describe", tool(&srv, "describe", &format!(r#"{{"id":{}}}"#, q(LISTED)))),
    ] {
        let all = everything(&v);
        assert!(all.contains("E_LISTED_ELSEWHERE"), "{what}: the mesh's code:\n{all}");
        assert!(all.contains(SOURCE_MESH), "{what}: where the name is read:\n{all}");
        assert!(all.contains(LISTED), "{what}: the name:\n{all}");
        assert_says_not_allowed(what, &all);
    }
    assert!(w.source.front.log().is_empty(), "nothing is asked of a host not allowed: {:?}", w.source.front.log());
}

/// The path a user takes: the answer's command, then the read from the source.
#[test]
fn the_allow_command_the_answer_gives_lets_the_name_be_read_from_its_mesh() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["get", LISTED_CALL]);
    assert_listed_refusal(&w, "get", (code, out, err));
    let command: Vec<&str> = ALLOW_ADD.split(' ').skip(1).collect();
    let (code, out, err) = dm(w.home.path(), &command);
    assert_eq!(code, 0, "{out}\n{err}");
    let before = w.listing.asked_about_listed(&["/cell/", "/slice/", "/versions"]).len();
    let (code, out, err) = dm(w.home.path(), &["get", LISTED_CALL]);
    assert_eq!(code, 0, "read from its mesh once allowed:\n{out}\n{err}");
    let r = first_json(&out).get("receipt").cloned().unwrap_or_else(|| panic!("a receipt: {out}"));
    assert_eq!(s(&r, "value"), LISTED_VALUE, "{out}");
    assert_eq!(r.get("cell").map(|c| s(c, "ns")), Some(SOURCE.to_string()), "{out}");
    assert!(!w.source.front.log().is_empty(), "the source mesh was asked");
    assert_eq!(
        w.listing.asked_about_listed(&["/cell/", "/slice/", "/versions"]).len(),
        before,
        "never read from the mesh that lists it: {:?}",
        w.listing.log()
    );
}

/// A guard (passes before S3): a foreign name that is not listed, on a host not allowed, answers as before.
#[test]
fn a_name_not_listed_on_a_host_not_allowed_answers_as_before() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["get", "other.example.org/level(date: 2026-11-05)"]);
    assert_eq!(code, 3, "{out}\n{err}");
    let env = first_json(&out);
    assert_eq!(s(&env, "error"), "E_FOREIGN_UNAVAILABLE", "{out}\n{err}");
    assert!(!format!("{out}{err}").contains("E_LISTED_ELSEWHERE"), "{out}\n{err}");
}

// ---------------------------------------------------------------------------------------------------------------------
// A listed name whose host is allowed: read from its mesh (guards)

#[test]
fn get_of_a_listed_name_allowed_reads_it_from_its_mesh() {
    let w = world_allowed();
    let (code, out, err) = dm(w.home.path(), &["get", LISTED_CALL]);
    assert_eq!(code, 0, "{out}\n{err}");
    let r = first_json(&out).get("receipt").cloned().unwrap_or_else(|| panic!("a receipt: {out}"));
    assert_eq!(s(&r, "value"), LISTED_VALUE, "{out}");
    assert_eq!(r.get("cell").map(|c| s(c, "ns")), Some(SOURCE.to_string()), "{out}");
    assert!(w.listing.asked_about_listed(&["/cell/", "/slice/", "/versions"]).is_empty(), "{:?}", w.listing.log());
}

#[test]
fn describe_of_a_listed_name_allowed_reads_it_from_its_mesh() {
    let w = world_allowed();
    let (code, out, err) = dm(w.home.path(), &["describe", LISTED]);
    assert_eq!(code, 0, "{out}\n{err}");
    let d = first_json(&out);
    assert_eq!(s(&d, "kind"), "function", "{out}");
    assert_eq!(s(&d, "fn"), LISTED, "{out}");
    assert_eq!(s(&d, "fn_hash"), w.source.fn_hash(), "{out}");
    assert!(d.get("listed").is_none(), "the source's own answer, not the listing's: {out}");
    assert!(w.source.front.log().iter().any(|l| l.contains("/describe/")), "{:?}", w.source.front.log());
}

#[test]
fn prefetch_of_a_listed_slice_allowed_reads_it_from_its_mesh() {
    let w = world_allowed();
    let (code, out, err) = dm(w.home.path(), &["prefetch", LISTED_SLICE]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(s(&first_json(&out), "members"), CELLS.len().to_string(), "{out}");
    assert!(w.listing.asked_about_listed(&["/cell/", "/slice/", "/versions"]).is_empty(), "{:?}", w.listing.log());
}

// ---------------------------------------------------------------------------------------------------------------------
// calc --remote and the MCP calc tool keep the mesh

#[test]
fn cli_calc_remote_keeps_the_mesh_and_the_name_of_e_listed_elsewhere() {
    let w = world();
    let (code, out, err) = dm(w.home.path(), &["calc", &format!("{LISTED_CALL} * 2"), "--remote"]);
    let said = format!("{out}\n{err}");
    assert_ne!(code, 0, "{said}");
    assert!(err.contains("E_LISTED_ELSEWHERE"), "{said}");
    assert!(err.contains(SOURCE_MESH), "the mesh is kept:\n{said}");
    assert!(err.contains(LISTED), "the name is kept:\n{said}");
}

#[test]
fn mcp_calc_remote_keeps_the_mesh_and_the_name_as_members() {
    let w = world();
    let srv = mcp(&w, Profile::Full);
    let v = tool(&srv, "calc", &format!(r#"{{"formula":{},"remote":true}}"#, q(&format!("{LISTED_CALL} * 2"))));
    assert!(is_error(&v), "{}", jcs(&v));
    let sc = structured(&v);
    assert_eq!(s(sc, "error"), "E_LISTED_ELSEWHERE", "{}", jcs(sc));
    assert_eq!(s(sc, "mesh"), SOURCE_MESH, "the mesh is kept: {}", jcs(sc));
    assert_eq!(s(sc, "name"), LISTED, "the name is kept: {}", jcs(sc));
    assert!(items(&v).join("\n").contains(SOURCE_MESH), "the text names the mesh: {:?}", items(&v));
}

// ---------------------------------------------------------------------------------------------------------------------
// Unknown members of describe answers are ignored

const UNKNOWN: &str = r#"{"served_by":{"region":"eu"},"score":"0.93","x_rank":3}"#;

#[test]
fn describe_ignores_the_members_of_a_function_answer_it_does_not_know() {
    let w = world_allowed();
    w.source.front.add_to_describe(UNKNOWN);
    let (code, out, err) = dm(w.home.path(), &["describe", LISTED]);
    assert_eq!(code, 0, "unknown members are ignored, not refused:\n{out}\n{err}");
    let d = first_json(&out);
    assert_eq!(s(&d, "kind"), "function", "{out}");
    assert_eq!(s(&d, "fn"), LISTED, "{out}");
    assert!(!err.contains("E_DESCRIBE"), "{err}");
}

/// A guard (passes before S3): a member defined for another kind is not unknown, and is still refused.
#[test]
fn describe_still_refuses_a_member_of_another_kind_in_a_function_answer() {
    let w = world_allowed();
    w.source.front.add_to_describe(&format!(r#"{{"class_hash":"{}"}}"#, "ab".repeat(32)));
    let (code, out, err) = dm(w.home.path(), &["describe", LISTED]);
    assert_ne!(code, 0, "`class_hash` in a function answer is refused:\n{out}\n{err}");
    assert!(format!("{out}{err}").contains("E_DESCRIBE"), "{out}\n{err}");
}

#[test]
fn describe_ignores_the_members_of_a_class_answer_it_does_not_know() {
    let up = upstream_classes();
    let mesh = front(up.mesh.router(), None);
    mesh.add_to_describe(UNKNOWN);
    let home = TempDir::new("listed-class");
    write_config(home.path(), &["datumesh.com", HOST], &mesh.origin, "http://127.0.0.1:9");
    let (code, out, err) = dm(home.path(), &["describe", PAIR_CLASS]);
    assert_eq!(code, 0, "unknown members are ignored, not refused:\n{out}\n{err}");
    let d = first_json(&out);
    assert_eq!(s(&d, "kind"), "class", "{out}");
    assert_eq!(s(&d, "class"), PAIR_CLASS, "{out}");
    assert!(mesh.log().iter().any(|l| l.contains("/describe/")), "{:?}", mesh.log());
}
