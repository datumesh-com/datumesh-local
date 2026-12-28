//! A mesh for `checks_other_meshes.rs` (included with `#[path]`): signs as the test mesh, over a SQLite store of its own that holds
//! the books of `support/checks_books.rs` under [`MESH_NS`], served on 127.0.0.1. Provisional (SPEC 16.10).
//!
//! * with a limit of the walk: the name of the setting is the source's to choose, so every variable that is asked for and has CHECKS in
//!   its name is answered with it;
//! * as an older mesh: the question for the checks reaches it under a reserved name that it does not know, which it refuses as a
//!   mesh of before does.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use datumesh_http::{Config as MeshConfig, Mesh};
use datumesh_store::{SqliteStore, Store};

use crate::checks_books as books;
use crate::common::{publish_seed, upstream_key, TempDir, HOST, KEY_FROM};
use crate::files_host::dm;

pub const MESH_NS: &str = "mesh-test.datumesh.com/books";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// It says what its checks say.
    Now,
    /// It looks at one cell of a way, and no further.
    Limited,
    /// It refuses the question.
    Older,
}

pub struct Books {
    pub origin: String,
    pub mesh: Mesh,
    store: Arc<dyn Store + Send + Sync>,
    _rt: tokio::runtime::Runtime,
    _dir: TempDir,
}

fn configured(limited: bool) -> MeshConfig {
    let asked = std::cell::Cell::new(false);
    let mut c = MeshConfig::from_vars(|k| match k {
        "DATUMESH_HOST" => Some(HOST.to_string()),
        k if limited && k.contains("CHECKS") => {
            asked.set(true);
            Some("1".to_string())
        }
        _ => None,
    })
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(asked.get() || !limited, "no setting for the walk's limit: no variable with CHECKS in its name");
    c.rate.enabled = false;
    c.cross_mesh = false;
    c.budget = std::time::Duration::from_secs(60);
    c
}

/// Hands the question on under a name this mesh does not know.
async fn refused(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let (mut parts, body) = req.into_parts();
    let uri = parts.uri.to_string();
    if uri.contains("dm_checks") {
        parts.uri = uri.replace("dm_checks", "dm_others").parse().unwrap();
    }
    let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if text.contains("dm_checks") {
        // The same length: the header stays right.
        text = text.replace("dm_checks", "dm_others");
    }
    next.run(axum::extract::Request::from_parts(parts, axum::body::Body::from(text))).await
}

impl Books {
    pub fn start(kind: Kind) -> Books {
        let dir = TempDir::new("checks-mesh");
        let s = SqliteStore::open(dir.path().join("mesh.sqlite")).unwrap();
        datumesh_store::migrate::sqlite::apply(&s).unwrap();
        let store: Arc<dyn Store + Send + Sync> = Arc::new(s);
        let doc = datumesh_http::keydoc::with_key(HOST, None, &upstream_key(), KEY_FROM).unwrap();
        store.put_namespace(HOST, &doc, KEY_FROM).unwrap();
        let class = |name: &str, text: String| format!(r#"{{"class": "{MESH_NS}/{name}", "descriptor": {text}}}"#);
        let first = [class("ledger", books::ledger(MESH_NS, true)), class("vat", books::vat(MESH_NS, true))];
        publish_seed(&*store, &file(&dir, "classes.jsonl", &first));
        let mut then = vec![format!(
            r#"{{"formula": "{MESH_NS}/year", "bound": "2026-01-02T00:00:00.000000Z", "source": {}, "signature": {}}}"#,
            books::q(&books::year(MESH_NS)),
            books::account_sig()
        )];
        then.extend(books::cells(MESH_NS));
        publish_seed(&*store, &file(&dir, "cells.jsonl", &then));
        let mesh = Mesh::builder(configured(kind == Kind::Limited), store.clone())
            .signing_key(upstream_key())
            .licence("CC-BY-4.0")
            .build()
            .unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let mut router = mesh.router();
        if kind == Kind::Older {
            // Around the router, so that the path is changed before it is read.
            let inner = router;
            router = axum::Router::new().fallback_service(inner).layer(axum::middleware::from_fn(refused));
        }
        rt.spawn(async move {
            axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
        });
        Books { origin, mesh, store, _rt: rt, _dir: dir }
    }

    /// Publishes cells of the books, later than all there is.
    pub fn publish(&self, lines: &[String]) {
        let dir = TempDir::new("checks-mesh-more");
        // `publish_seed`'s clock stands at the first day of the key, so the lines say when they are of.
        let at = "2026-02-01T00:00:00.000000Z";
        let lines: Vec<String> = lines
            .iter()
            .map(|l| l.replacen("{\"cell\"", &format!(r#"{{"tx": "{at}", "asof": "{at}", "cell""#), 1))
            .collect();
        publish_seed(&*self.store, &file(&dir, "more.jsonl", &lines));
        self.mesh.clear_memo();
    }

    /// A home whose way to the test mesh is this one.
    pub fn home(&self, dir: &Path) -> PathBuf {
        let home = dir.join("reader");
        crate::common::in_dir_050(&home).unwrap();
        let (code, out, err) = dm(&home, &["peers", "add", HOST, &self.origin]);
        assert_eq!(code, 0, "peers add: {out}\n{err}");
        home
    }
}

fn file(dir: &TempDir, name: &str, lines: &[String]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    path
}
