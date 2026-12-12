//! The world of the listed-names tests (CONTRACT-spec-0.7.1 S3; SPEC.md 5.5 `E_LISTED_ELSEWHERE`, 16.8 listed names
//! and unknown members, D126, D127), on loopback:
//!
//! * **The source mesh**, `source.example.org`: a real datumesh-http mesh of that host with a key of its own
//!   ([`SOURCE_SEED`]), holding the stored function `source.example.org/bank_rate(date)` (percent) and three cells
//!   ([`CELLS`]), every receipt signed by it. It is the mesh that holds the listed name.
//! * **The listing mesh**, `mesh-test.datumesh.com` (the test mesh of `common`, the home's forward mesh and, here, its
//!   one find mesh): the real test mesh with the answers of a mesh that lists `source.example.org/bank_rate` (as
//!   datumesh-http 0.6's listing does, in the spec-0.7.1 shapes):
//!   * `GET /find` (not `summary=1`): two results, the listed name (`listed: true`, `mesh`, `publisher`, `last_seen`,
//!     and the members a mesh adds: `address`, `label`, `call`, `match`, `score`, `descriptor`, and an unknown
//!     `served_by`) and a name it holds (`mesh-test.datumesh.com/ecb/fx_rate`, no listed members);
//!   * `GET /describe/<id>` naming the listed name: the function answer of a listed name (16.8: `kind`, `fn`,
//!     `fn_hash`, `args`, `returns`, `description`, `publisher`, `listed`, `mesh`, `last_seen`, and `address`, a member
//!     no answer defines);
//!   * `GET /cell/…`, `/slice/…` and `/versions…` naming the listed name: 404
//!     `{"error":"E_LISTED_ELSEWHERE","mesh":"https://source.example.org","name":"source.example.org/bank_rate","outcome":"not_covered"}`;
//!   * `POST /x/calc` whose formula names the listed name: the same 404 body (a call, 5.5); any other formula a 500;
//!   * its mesh document lists `x_calc` (`https://mesh-test.datumesh.com/x/calc`, reached through `peers`).
//!
//!   Everything else is the test mesh's own answer.
//! * **The home**: the 0.5.0 home of `common` (forward mesh `mesh-test.datumesh.com`) with `find_meshes`
//!   `["mesh-test.datumesh.com"]`, the allowlist `["datumesh.com", "mesh-test.datumesh.com"]` (so
//!   `source.example.org` is **not allowed** until `datumesh allow add source.example.org`), and `peers` mapping
//!   `mesh-test.datumesh.com` to the listing mesh and `source.example.org` to the source mesh. The listed answers name
//!   the mesh as `https://source.example.org` (D126), never the loopback origin: the home's `peers` map that origin.
//!
//! Every request each mesh is asked is logged (method, path and query, percent-decoded). A [`Front`] can also add
//! members to the 200 answers of `/describe/…` (unknown members, or a member of another kind).

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use datumesh_core::json::{self, Value};
use datumesh_core::SigningKey;
use datumesh_http::publish::publish_stored_with;
use datumesh_http::{Config as MeshConfig, Mesh};
use datumesh_store::{SqliteStore, Store};

use crate::common::{in_dir_050, seed_options, upstream, TempDir, Upstream, END, HOST, KEY_FROM};

/// The host of the mesh that holds the listed name.
pub const SOURCE: &str = "source.example.org";
/// Its origin as a listed answer names it (`mesh`, D126).
pub const SOURCE_MESH: &str = "https://source.example.org";
/// The listed name.
pub const LISTED: &str = "source.example.org/bank_rate";
/// A cell of it.
pub const LISTED_CALL: &str = "source.example.org/bank_rate(date: 2026-11-05)";
/// Its slice.
pub const LISTED_SLICE: &str = "source.example.org/bank_rate(date: *)";
/// The value of [`LISTED_CALL`] at the source mesh.
pub const LISTED_VALUE: &str = "4";
/// The day the listing mesh last reached the source (`last_seen`).
pub const LAST_SEEN: &str = "2026-11-28";
/// The source mesh's key seed.
pub const SOURCE_SEED: [u8; 32] = [9u8; 32];
/// The name the listing mesh holds and lists among the find results (not listed).
pub const HELD: &str = "mesh-test.datumesh.com/ecb/fx_rate";
/// The cells of the listed name at the source mesh: (date, value).
pub const CELLS: [(&str, &str); 3] = [("2026-11-04", "4.25"), ("2026-11-05", "4"), ("2026-11-06", "3.75")];
/// The `allow add` command the answers give for the source host.
pub const ALLOW_ADD: &str = "datumesh allow add source.example.org";
/// The body of a read of the listed name at the listing mesh (5.5).
pub const REFUSAL: &str = r#"{"error":"E_LISTED_ELSEWHERE","mesh":"https://source.example.org","name":"source.example.org/bank_rate","outcome":"not_covered"}"#;

pub fn q(s: &str) -> String {
    String::from_utf8(Value::String(s.to_string()).to_jcs()).unwrap()
}

pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------------------------------------------------
// A front: a mesh's router with the listing answers, the describe members and the log

/// What the listing mesh answers about the listed name.
#[derive(Clone)]
pub struct ListingAnswers {
    pub find: String,
    pub describe: String,
}

pub struct FrontState {
    log: Mutex<Vec<String>>,
    /// Members added to every 200 answer of `/describe/…`.
    extra: Mutex<Vec<(String, Value)>>,
    listing: Option<ListingAnswers>,
}

/// A mesh's router served on loopback behind [`handle`].
pub struct Front {
    pub origin: String,
    state: Arc<FrontState>,
    _rt: tokio::runtime::Runtime,
}

impl Front {
    /// Every request so far (`<METHOD> <path>[?<query>]`, percent-decoded), in order.
    pub fn log(&self) -> Vec<String> {
        self.state.log.lock().unwrap().clone()
    }

    /// The requests so far whose path or query names the listed name and whose path starts with one of `prefixes`.
    pub fn asked_about_listed(&self, prefixes: &[&str]) -> Vec<String> {
        self.log()
            .into_iter()
            .filter(|l| l.contains(LISTED))
            .filter(|l| {
                let path = l.split_once(' ').map(|(_, p)| p).unwrap_or("");
                prefixes.iter().any(|p| path.starts_with(p))
            })
            .collect()
    }

    /// Adds `members` (a JSON object's text) to every later 200 answer of `/describe/…`.
    pub fn add_to_describe(&self, members: &str) {
        let Value::Object(m) = json::parse(members.as_bytes()).unwrap() else { panic!("an object: {members}") };
        *self.state.extra.lock().unwrap() = m;
    }
}

fn json_response(status: u16, body: impl Into<String>) -> Response {
    axum::http::Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.into()))
        .unwrap()
}

/// The answer `res` with its JSON object body changed by `change` (any other body: as it was).
async fn rewritten(res: Response, change: impl FnOnce(&mut Vec<(String, Value)>)) -> Response {
    let status = res.status().as_u16();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    match json::parse(&bytes) {
        Ok(Value::Object(mut m)) => {
            change(&mut m);
            json_response(status, String::from_utf8(Value::Object(m).to_jcs()).unwrap())
        }
        _ => axum::http::Response::builder().status(status).body(axum::body::Body::from(bytes)).unwrap(),
    }
}

async fn handle(State(st): State<Arc<FrontState>>, req: Request, next: Next) -> Response {
    let method = req.method().as_str().to_string();
    let path = pct_decode(req.uri().path());
    let query = req.uri().query().unwrap_or("").to_string();
    let decoded_query = pct_decode(&query);
    let line = if query.is_empty() { format!("{method} {path}") } else { format!("{method} {path}?{decoded_query}") };
    st.log.lock().unwrap().push(line);
    if let Some(l) = &st.listing {
        let about = path.contains(LISTED) || decoded_query.contains(LISTED);
        if method == "POST" && path == "/x/calc" {
            let body = axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap();
            return if String::from_utf8_lossy(&body).contains(LISTED) {
                json_response(404, REFUSAL)
            } else {
                json_response(500, r#"{"error":"E_EVAL_UNAVAILABLE","outcome":"error"}"#)
            };
        }
        if method == "GET" {
            if path == "/find" && !query.split('&').any(|p| p.starts_with("summary=")) {
                return json_response(200, l.find.clone());
            }
            if about && path.starts_with("/describe/") {
                return json_response(200, l.describe.clone());
            }
            if about && (path.starts_with("/cell/") || path.starts_with("/slice/") || path.starts_with("/versions")) {
                return json_response(404, REFUSAL);
            }
            if path == "/.well-known/datumesh-mesh.json" {
                let res = next.run(req).await;
                return rewritten(res, |m| {
                    for (k, v) in m.iter_mut() {
                        if k == "endpoints" {
                            if let Value::Object(e) = v {
                                e.retain(|(k, _)| k != "x_calc");
                                e.push(("x_calc".into(), Value::String(format!("https://{HOST}/x/calc"))));
                            }
                        }
                    }
                })
                .await;
            }
        }
    }
    let describe = method == "GET" && path.starts_with("/describe/");
    let res = next.run(req).await;
    let extra = st.extra.lock().unwrap().clone();
    if describe && res.status() == axum::http::StatusCode::OK && !extra.is_empty() {
        return rewritten(res, |m| {
            for (k, v) in extra {
                if !m.iter().any(|(have, _)| *have == k) {
                    m.push((k, v));
                }
            }
        })
        .await;
    }
    res
}

/// Serves `router` on loopback behind [`handle`]; with `listing`, as the listing mesh.
pub fn front(router: axum::Router, listing: Option<ListingAnswers>) -> Front {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(FrontState { log: Mutex::new(Vec::new()), extra: Mutex::new(Vec::new()), listing });
    let app = router.layer(axum::middleware::from_fn_with_state(state.clone(), handle));
    rt.spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    Front { origin: format!("http://{addr}"), state, _rt: rt }
}

// ---------------------------------------------------------------------------------------------------------------------
// The source mesh

pub fn source_key() -> SigningKey {
    SigningKey::from_seed(&SOURCE_SEED)
}

/// The publish lines of the source mesh: the function and its cells.
pub fn source_lines() -> Vec<String> {
    let mut lines = vec![format!(
        r#"{{"bound": "2026-09-01T00:00:00.000000Z", "function": "{LISTED}", "signature": {{"args": {{"date": {{"type": "date", "valid": true}}}}, "order": ["date"], "returns": {{"type": "number", "unit": "percent"}}}}}}"#
    )];
    for (date, value) in CELLS {
        lines.push(format!(
            r#"{{"asof": "{date}T12:00:00.000000Z", "cell": {{"args": {{"date": {{"type": "date", "value": "{date}"}}}}, "fn": "{LISTED}"}}, "licence": "CC-BY-4.0", "summary": "Synthetic test data: a rate on {date} at the source mesh of the listed-names tests. Licence CC-BY-4.0.", "tx": "{date}T12:00:00.000000Z", "value": {{"type": "number", "value": "{value}"}}}}"#
        ));
    }
    lines
}

pub struct SourceMesh {
    pub front: Front,
    pub store: Arc<dyn Store + Send + Sync>,
    _dir: TempDir,
}

impl SourceMesh {
    /// The function hash the source binds the listed name to.
    pub fn fn_hash(&self) -> String {
        self.store.resolve_binding(LISTED, END).unwrap().expect("the listed name is bound at its source").fn_hash
    }

    /// Its descriptor, as JSON.
    pub fn descriptor(&self) -> Value {
        let bytes = self.store.descriptor(&self.fn_hash()).expect("the source holds the descriptor");
        json::parse(&bytes).unwrap()
    }
}

/// The source mesh, served on loopback.
pub fn source_mesh() -> SourceMesh {
    let dir = TempDir::new("listed-source");
    let store = SqliteStore::open(dir.path().join("source.sqlite")).unwrap();
    datumesh_store::migrate::sqlite::apply(&store).unwrap();
    let store: Arc<dyn Store + Send + Sync> = Arc::new(store);
    let doc = datumesh_http::keydoc::with_key(SOURCE, None, &source_key(), KEY_FROM).unwrap();
    store.put_namespace(SOURCE, &doc, KEY_FROM).unwrap();
    let path = dir.path().join("source.jsonl");
    std::fs::write(&path, source_lines().join("\n") + "\n").unwrap();
    publish_stored_with(&*store, &source_key(), SOURCE, &[SOURCE.to_string()], &path, &seed_options())
        .unwrap_or_else(|e| panic!("the source mesh refused its lines: {e:?}"));
    let mut config = MeshConfig::new(SOURCE);
    config.rate.enabled = false;
    config.cross_mesh = false;
    let mesh = Mesh::builder(config, store.clone()).signing_key(source_key()).licence("CC-BY-4.0").build().unwrap();
    SourceMesh { front: front(mesh.router(), None), store, _dir: dir }
}

// ---------------------------------------------------------------------------------------------------------------------
// The listing mesh's answers

/// The find answer of the listing mesh: the listed name first, then a name it holds.
pub fn find_body(source: &SourceMesh, up: &Upstream) -> String {
    let held_hash = up.store.resolve_binding(HELD, END).unwrap().expect("fx_rate is bound").fn_hash;
    let listed = format!(
        r#"{{"address":"{SOURCE_MESH}/fn/{LISTED}","call":"{LISTED}(date: <date>)","description":"The policy rate (synthetic, for the listed-names tests)","descriptor":{},"fn_hash":"{}","kind":"function","label":"Bank Rate","last_seen":"{LAST_SEEN}","listed":true,"match":"words","mesh":"{SOURCE_MESH}","name":"{LISTED}","publisher":"{SOURCE}","score":0.91,"served_by":{{"region":"eu"}}}}"#,
        String::from_utf8(source.descriptor().to_jcs()).unwrap(),
        source.fn_hash(),
    );
    let held = format!(
        r#"{{"call":"{HELD}(base: <string>, quote: <string>, date: <date>)","description":"A reference rate (synthetic test data)","fn_hash":"{held_hash}","kind":"function","label":"EUR reference rate","match":"words","name":"{HELD}","publisher":"{HOST}","score":0.52,"since":"2026-09-01T00:00:00.000000Z"}}"#
    );
    format!(r#"{{"query":"bank rate","resolution":{{"status":"none"}},"results":[{listed},{held}],"vector":false}}"#)
}

/// The describe answer of the listed name at the listing mesh (16.8, a listed function answer).
pub fn describe_body(source: &SourceMesh) -> String {
    format!(
        r#"{{"address":"{SOURCE_MESH}/fn/{LISTED}","args":{{"date":{{"type":"date","valid":true}}}},"description":"The policy rate (synthetic, for the listed-names tests)","fn":"{LISTED}","fn_hash":"{}","kind":"function","last_seen":"{LAST_SEEN}","listed":true,"mesh":"{SOURCE_MESH}","publisher":"{SOURCE}","returns":{{"type":"number","unit":"percent"}}}}"#,
        source.fn_hash()
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// The world

pub struct World {
    pub source: SourceMesh,
    pub listing: Front,
    pub up: Upstream,
    pub home: TempDir,
}

/// Writes the home's configuration: the 0.5.0 home with `allowlist`, the listing mesh as forward and find mesh, and
/// `peers` for both meshes.
pub fn write_config(home: &Path, allowlist: &[&str], listing_origin: &str, source_origin: &str) {
    in_dir_050(home).unwrap();
    let list = allowlist.iter().map(|d| q(d)).collect::<Vec<_>>().join(", ");
    let text = format!(
        "{{\n  \"allowlist\": [{list}],\n  \"forward_mesh\": \"{HOST}\",\n  \"find_meshes\": [\"{HOST}\"],\n  \"offline\": false,\n  \"licence\": \"CC-BY-4.0\",\n  \"peers\": {{\"{HOST}\": \"{listing_origin}\", \"{SOURCE}\": \"{source_origin}\"}},\n  \"timeout_seconds\": 10,\n  \"store\": null,\n  \"key_file\": null,\n  \"aliases_file\": null\n}}\n"
    );
    std::fs::write(home.join("config.json"), text).unwrap();
}

/// The world with `allowlist` (the default lacks the source host).
pub fn world_with(allowlist: &[&str]) -> World {
    let source = source_mesh();
    let up = upstream();
    let answers = ListingAnswers { find: find_body(&source, &up), describe: describe_body(&source) };
    let listing = front(up.mesh.router(), Some(answers));
    let home = TempDir::new("listed-home");
    write_config(home.path(), allowlist, &listing.origin, &source.front.origin);
    World { source, listing, up, home }
}

/// The world with the default allowlist: `source.example.org` is not allowed.
pub fn world() -> World {
    world_with(&["datumesh.com", HOST])
}

/// The world with `source.example.org` allowed.
pub fn world_allowed() -> World {
    world_with(&["datumesh.com", HOST, SOURCE])
}

/// Runs `datumesh --home <home> <args>` in process: (exit status, stdout, stderr).
pub fn dm(home: &Path, args: &[&str]) -> (i32, String, String) {
    let mut all = vec!["--home".to_string(), home.to_string_lossy().into_owned()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = datumesh_local::cli::run(&all, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// The JSON of the first line of `out`.
pub fn first_json(out: &str) -> Value {
    let line = out.lines().next().unwrap_or_else(|| panic!("a JSON line on stdout: {out:?}"));
    json::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{e}: {line}"))
}
