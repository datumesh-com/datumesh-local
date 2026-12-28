//! datumesh-local: a what-if that ANOTHER mesh works out, when that mesh follows the older rule (row 15 of 28 December 2026;
//! BRIEF-row-15-what-if.md, 4 and "Forms settled"; provisional; SPEC 5.9, 9.6). Written from the brief before the source, not
//! compiled or run here.
//!
//! A mesh whose document has the top-level member `"whatif_rule": "as_if_recorded"` follows the rule; without it, or with another value, the
//! older one, by which a changed row may be missing from some lists. The program then says so, once for each mesh and process: the
//! tool in its text, the command on standard error, never in the JSON. It says nothing of a scenario that it works out itself.
//!
//! "Once for each process": every case runs in a process of its own (this test's program again, as `long_process.rs` does).
//! The mesh is the test mesh with its document altered and a canned answer at `/whatif`.

#![cfg(unix)]

mod common;
#[path = "support/prod_mesh.rs"]
mod prod_mesh;
#[path = "support/tools.rs"]
mod tools;

use std::net::SocketAddr;
use std::sync::Arc;

use common::{s, upstream, TempDir, Upstream, HOST};
use datumesh_core::json::{self, Value};
use datumesh_core::{check_answer, Cell, Keys, Request};
use datumesh_local::mcp::McpServer;
use datumesh_local::{Config, Resolver};
use prod_mesh::{cli, old_home};
use tools::{everything, is_error, items, q, structured, tool, RATE_X_SIG, RATE_X_SRC};

const WARNING: &str =
    "mesh-test.datumesh.com follows an older rule for what-ifs: a changed row may be missing from some of its totals.";
const ARGS: &str = r#"base: "EUR", quote: "USD", date: 2026-10-30"#;
const CHILD: &str = "WHATIF_OLDER_MESH_CHILD";

fn rate() -> String {
    format!("{HOST}/ecb/fx_rate({ARGS})")
}

/// A computed function of the test mesh, which that mesh works out (`whatif.rs` asks it too).
fn target() -> String {
    format!("{HOST}/ecb/fx_cross_undeclared({ARGS})")
}

fn cell(up: &Upstream, function: &str) -> Value {
    let name = format!("{HOST}/ecb/{function}");
    let hash = up.store.resolve_binding(&name, "9999-12-31T23:59:59.999999Z").unwrap().expect("bound").fn_hash;
    let text = format!(
        r#"{{"args":{{"base":{{"type":"string","value":"EUR"}},"date":{{"type":"date","value":"2026-10-30"}},"quote":{{"type":"string","value":"USD"}}}},"fn":"{function}","fn_hash":"{hash}","ns":"{HOST}/ecb"}}"#
    );
    json::parse(text.as_bytes()).unwrap()
}

/// The answer of `/whatif` for the target with the rate at 1.2, one that core accepts.
fn canned(up: &Upstream) -> String {
    let target = cell(up, "fx_cross_undeclared");
    let overrides =
        format!(r#"[{{"cell":{},"value":{{"type":"number","value":"1.2"}}}}]"#, tools::jcs(&cell(up, "fx_rate")));
    let body = format!(
        r#"{{"outcome":"scenario","scenario":{{"asof":"2026-11-15T12:00:00.000000Z","cell":{},"overrides":{overrides},"type":"number","value":"1.1337"}}}}"#,
        tools::jcs(&target)
    );
    let id = Cell::from_json(&target.to_jcs()).unwrap().id();
    let request =
        Request::new(&id, None).unwrap().with_whatif(&json::parse(overrides.as_bytes()).unwrap(), None).unwrap();
    check_answer(200, body.as_bytes(), &Keys::new(), &request).unwrap_or_else(|e| panic!("{e}: {body}"));
    body
}

/// The test mesh behind a document whose member `whatif_rule` is `rule`, and whose `/whatif` gives the canned answer.
struct Mesh {
    origin: String,
    _up: Upstream,
    _rt: tokio::runtime::Runtime,
}

impl Mesh {
    fn start(rule: Option<&str>) -> Mesh {
        let up = upstream();
        let Value::Object(mut doc) = json::parse(&up.mesh.mesh_document()).unwrap() else { panic!("a mesh document") };
        doc.retain(|(k, _)| k != "whatif_rule");
        doc.extend(rule.map(|r| ("whatif_rule".to_string(), Value::String(r.to_string()))));
        let (doc, answer) = (Value::Object(doc).to_jcs(), canned(&up));
        let json_of = |body: Vec<u8>| {
            axum::http::Response::builder()
                .status(200)
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body))
                .unwrap()
        };
        let app = axum::Router::new()
            .route(
                "/.well-known/datumesh-mesh.json",
                axum::routing::get(move || {
                    let r = json_of(doc.clone());
                    async move { r }
                }),
            )
            .route(
                "/whatif",
                axum::routing::post(move || {
                    let r = json_of(answer.clone().into_bytes());
                    async move { r }
                }),
            )
            .fallback_service(up.mesh.router());
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        rt.spawn(async move {
            axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
        });
        Mesh { origin, _up: up, _rt: rt }
    }

    fn home(&self) -> TempDir {
        old_home(&[(HOST, &self.origin)])
    }
}

fn server(dir: &TempDir) -> McpServer {
    McpServer::new(Arc::new(Resolver::open(Config::in_dir(dir.path()).unwrap()).unwrap()))
}

/// The tool's text for `request` with the rate at `v`; the warning is never in the structured part.
fn asked(srv: &McpServer, request: &str, v: &str, want: &str) -> String {
    let args = format!(r#"{{"request":{},"overrides":[{{"cell":{},"value":{}}}]}}"#, q(request), q(&rate()), q(v));
    let v = tool(srv, "whatif", &args);
    assert!(!is_error(&v), "{request}: {}", everything(&v));
    assert_eq!(s(structured(&v), "value"), want, "{request}");
    assert!(!tools::jcs(structured(&v)).contains("older rule"), "{}", tools::jcs(structured(&v)));
    items(&v).join("\n")
}

/// Runs `case` in a process of its own: this program again with this test alone. Gives what the process wrote.
fn alone(name: &str, case: impl FnOnce()) -> Option<String> {
    if std::env::var_os(CHILD).is_some() {
        case();
        return None;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{name}, in a process of its own\n{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{name}: the case ran: {stdout}");
    Some(stderr.into_owned())
}

/// Nothing of what is worked out here; once of what the older mesh works out; not again, by another resolver either.
#[test]
fn the_tool_says_once_that_the_mesh_follows_an_older_rule() {
    let err = alone("the_tool_says_once_that_the_mesh_follows_an_older_rule", || {
        let mesh = Mesh::start(None);
        let dir = mesh.home();
        let (code, out, err) =
            cli(&dir, &["define", "local/rate_x", "--formula", RATE_X_SRC, "--signature", RATE_X_SIG]);
        assert_eq!(code, 0, "{out}\n{err}");
        let srv = server(&dir);
        let text = asked(&srv, "local/rate_x(date: 2026-10-30)", "1.5", "3");
        assert!(!text.contains("older rule"), "worked out here: {text}");
        let text = asked(&srv, &target(), "1.2", "1.1337");
        assert_eq!(text.matches(WARNING).count(), 1, "{text}");
        assert!(!asked(&srv, &target(), "1.2", "1.1337").contains("older rule"), "once");
        let other = mesh.home();
        assert!(!asked(&server(&other), &target(), "1.2", "1.1337").contains("older rule"), "once in the process");
    });
    if let Some(err) = err {
        assert_eq!(err.matches(WARNING).count(), 1, "on standard error as well, once: {err}");
    }
}

/// The command: on standard error, once for two questions, and its JSON is as it was.
#[test]
fn the_command_says_it_on_standard_error() {
    alone("the_command_says_it_on_standard_error", || {
        let mesh = Mesh::start(Some("one_list"));
        let dir = mesh.home();
        let (set, target) = (format!("{}=1.2", rate()), target());
        let ask = || cli(&dir, &["whatif", &target, "--set", &set, "--json"]);
        let (code, out, err) = ask();
        assert_eq!(code, 0, "{out}\n{err}");
        assert_eq!(err.matches(WARNING).count(), 1, "another value reads as the older rule: {err}");
        assert!(!out.contains("older rule"), "{out}");
        assert_eq!(s(&json::parse(out.trim_end().as_bytes()).unwrap(), "value"), "1.1337");
        let (code, _, err) = ask();
        assert_eq!((code, err.contains("older rule")), (0, false), "once in a process: {err}");
    });
}

/// A mesh that says that it follows the rule: nothing to say.
#[test]
fn nothing_is_said_of_a_mesh_that_follows_the_rule() {
    alone("nothing_is_said_of_a_mesh_that_follows_the_rule", || {
        let mesh = Mesh::start(Some("as_if_recorded"));
        let dir = mesh.home();
        let text = asked(&server(&dir), &target(), "1.2", "1.1337");
        assert!(!text.contains("older rule"), "{text}");
        let (code, out, err) = cli(&dir, &["whatif", &target(), "--set", &format!("{}=1.2", rate())]);
        assert_eq!(code, 0, "{out}\n{err}");
        assert!(!format!("{out}{err}").contains("older rule"), "{out}\n{err}");
    });
}
