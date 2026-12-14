//! The resolver's own index, a SQLite file next to the store (`index.sqlite` in the data
//! directory): what this machine holds and why, which the store's trait does not enumerate.
//! The store stays the record of every receipt, descriptor, binding and version; the index
//! only names them.
//!
//! | Table | Rows |
//! |---|---|
//! | `names` | function names held (fetched or defined here), by host |
//! | `cells` | stored cells held, by cell id: the host, the cell URI's rest without `asof`, and the slice that brought it, if any |
//! | `slices` | slices prefetched: the slice URI's rest, the host, the members last seen |
//! | `forwarded` | answers of the forward mesh, by the request's cell URI rest: the envelope as received |
//! | `answered` | receipts this machine signed and answered with (for export) |
//! | `quarantine` | imported receipts signed by another machine's local key, not trusted |
//! | `objects` | objects this machine described by key encoding (16.8), by object id: a short id answers from them |
//! | `finds` | answers of a mesh's find endpoint (CONTRACT-1.7a L2), by mesh and lowercased query: the endpoint's URL, the body as received and when |
//! | `function_tests` | the tests of a defined function (CONTRACT-build2-part3 E5), by function hash and position: the test as its JSON, and when it was defined |
//! | `catalogue` | the catalogue entries of this machine's own calculations (`calc`, D28): the label and the description `find` shows, by name |

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use crate::Error;

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
CREATE TABLE IF NOT EXISTS names (name TEXT PRIMARY KEY, host TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS cells (cell_id TEXT PRIMARY KEY, host TEXT NOT NULL, rest TEXT NOT NULL, slice TEXT, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS slices (rest TEXT PRIMARY KEY, host TEXT NOT NULL, members INTEGER NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS forwarded (rest TEXT PRIMARY KEY, mesh TEXT NOT NULL, status INTEGER NOT NULL, body BLOB NOT NULL, cell_id TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS answered (receipt TEXT PRIMARY KEY, cell_id TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS quarantine (receipt TEXT PRIMARY KEY, key_id TEXT NOT NULL, bytes BLOB NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS objects (object_id TEXT PRIMARY KEY, encoding TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS finds (mesh TEXT NOT NULL, query TEXT NOT NULL, url TEXT NOT NULL, body BLOB NOT NULL, at TEXT NOT NULL, PRIMARY KEY (mesh, query));
CREATE TABLE IF NOT EXISTS function_tests (fn_hash TEXT NOT NULL, seq INTEGER NOT NULL, test BLOB NOT NULL, at TEXT NOT NULL, PRIMARY KEY (fn_hash, seq));
CREATE TABLE IF NOT EXISTS catalogue (name TEXT PRIMARY KEY, label TEXT NOT NULL, description TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS files_member_pages (pid INTEGER PRIMARY KEY, host TEXT NOT NULL, name TEXT NOT NULL, fn_hash TEXT NOT NULL, page INTEGER NOT NULL, next TEXT NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS files_member_pages_at ON files_member_pages (host, name, fn_hash, page);
CREATE TABLE IF NOT EXISTS files_member_rows (n INTEGER PRIMARY KEY, pid INTEGER NOT NULL, first_arg TEXT NOT NULL, cell_id TEXT NOT NULL, args TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS files_member_rows_first ON files_member_rows (pid, first_arg);
CREATE TABLE IF NOT EXISTS as_of_only (cell_id TEXT PRIMARY KEY, at TEXT NOT NULL);
";

/// A forwarded answer as cached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forwarded {
    /// The request's cell URI rest.
    pub rest: String,
    /// The mesh that answered.
    pub mesh: String,
    /// Its HTTP status.
    pub status: u16,
    /// The envelope, as received.
    pub body: Vec<u8>,
    /// The cell id.
    pub cell_id: String,
}

/// A held stored cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldCell {
    /// The cell id.
    pub cell_id: String,
    /// Its host.
    pub host: String,
    /// The cell URI's rest, without `asof`.
    pub rest: String,
    /// The slice (its URI rest) that brought it, if any.
    pub slice: Option<String>,
}

/// A find answer as cached: the endpoint's URL (without the query), the body and when it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FindCached {
    pub(crate) url: String,
    pub(crate) body: Vec<u8>,
    pub(crate) at: String,
}

/// The index (see the module documentation).
pub struct Index {
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index").finish_non_exhaustive()
    }
}

fn e(err: rusqlite::Error) -> Error {
    Error::Store(format!("index: {err}"))
}

impl Index {
    /// The index in `path`, created when absent.
    pub fn open(path: &Path) -> Result<Index, Error> {
        let conn = Connection::open(path).map_err(e)?;
        conn.busy_timeout(std::time::Duration::from_secs(30)).map_err(e)?;
        conn.execute_batch(SCHEMA).map_err(e)?;
        Ok(Index { conn: Mutex::new(conn) })
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, Error> {
        let c = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        f(&c).map_err(e)
    }

    /// Records the catalogue entry of a local calculation: its label and description, by name.
    pub(crate) fn hold_catalogue(&self, name: &str, label: &str, description: &str, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT INTO catalogue (name, label, description, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (name) DO UPDATE SET label = excluded.label, description = excluded.description, at = excluded.at",
                params![name, label, description, at],
            )
            .map(|_| ())
        })
    }

    /// The catalogue entry (label and description) of `name`, when one was recorded.
    pub(crate) fn catalogue(&self, name: &str) -> Result<Option<(String, String)>, Error> {
        self.with(|c| {
            c.query_row("SELECT label, description FROM catalogue WHERE name = ?1", params![name], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })
    }

    /// Whether a slice (its URI rest) was prefetched here: its members are then held.
    pub(crate) fn slice_held(&self, rest: &str) -> Result<bool, Error> {
        self.with(|c| {
            c.query_row("SELECT 1 FROM slices WHERE rest = ?1", params![rest], |_| Ok(true))
                .optional()
                .map(|v| v.is_some())
        })
    }

    /// Records an object described by its key encoding, by its object id.
    pub(crate) fn hold_object(&self, object_id: &str, encoding: &str, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO objects (object_id, encoding, at) VALUES (?1, ?2, ?3)",
                params![object_id, encoding, at],
            )
            .map(|_| ())
        })
    }

    /// The key encodings of the described objects whose object id starts with `prefix` (an object
    /// id, or a short id).
    pub(crate) fn objects_with(&self, prefix: &str) -> Result<Vec<String>, Error> {
        self.with(|c| {
            let mut s = c.prepare(
                "SELECT DISTINCT encoding FROM objects WHERE substr(object_id, 1, length(?1)) = ?1 ORDER BY encoding",
            )?;
            let rows = s.query_map(params![prefix], |r| r.get(0))?;
            rows.collect()
        })
    }

    /// Records a held name.
    pub fn hold_name(&self, name: &str, host: &str, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute("INSERT OR IGNORE INTO names (name, host, at) VALUES (?1, ?2, ?3)", params![name, host, at])
                .map(|_| ())
        })
    }

    /// The held names and their hosts.
    pub fn names(&self) -> Result<Vec<(String, String)>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT name, host FROM names ORDER BY name")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    /// Records a held stored cell (the slice kept when one brought it before).
    pub fn hold_cell(&self, cell: &HeldCell, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT INTO cells (cell_id, host, rest, slice, at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (cell_id) DO UPDATE SET slice = COALESCE(cells.slice, excluded.slice)",
                params![cell.cell_id, cell.host, cell.rest, cell.slice, at],
            )
            .map(|_| ())
        })
    }

    /// Records held stored cells as [`Index::hold_cell`] does, all in one transaction (one commit, at `at`).
    pub(crate) fn hold_cells(&self, cells: &[HeldCell], at: &str) -> Result<(), Error> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            {
                let mut st = tx.prepare_cached(
                    "INSERT INTO cells (cell_id, host, rest, slice, at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (cell_id) DO UPDATE SET slice = COALESCE(cells.slice, excluded.slice)",
                )?;
                for cell in cells {
                    st.execute(params![cell.cell_id, cell.host, cell.rest, cell.slice, at])?;
                }
            }
            tx.commit()
        })
    }

    /// Marks a cell whose stored latest version came from a read as of an instant: that version may not be the cell's
    /// latest (a later one is not held), so a read of the latest fetches it again. Cleared by a read of the latest.
    pub fn mark_as_of(&self, cell_id: &str, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute("INSERT OR REPLACE INTO as_of_only (cell_id, at) VALUES (?1, ?2)", params![cell_id, at])
                .map(|_| ())
        })
    }

    /// Clears the mark of [`Index::mark_as_of`]: the cell's latest was read as the latest.
    pub fn clear_as_of(&self, cell_id: &str) -> Result<(), Error> {
        self.with(|c| c.execute("DELETE FROM as_of_only WHERE cell_id = ?1", params![cell_id]).map(|_| ()))
    }

    /// Whether a cell's stored latest came from a read as of an instant (see [`Index::mark_as_of`]).
    pub fn as_of_only(&self, cell_id: &str) -> Result<bool, Error> {
        self.with(|c| {
            c.query_row("SELECT 1 FROM as_of_only WHERE cell_id = ?1", params![cell_id], |_| Ok(()))
                .optional()
                .map(|o| o.is_some())
        })
    }

    /// Whether a cell is held.
    pub fn holds_cell(&self, cell_id: &str) -> Result<bool, Error> {
        self.with(|c| {
            c.query_row("SELECT 1 FROM cells WHERE cell_id = ?1", params![cell_id], |_| Ok(()))
                .optional()
                .map(|o| o.is_some())
        })
    }

    /// The held cells.
    pub fn cells(&self) -> Result<Vec<HeldCell>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT cell_id, host, rest, slice FROM cells ORDER BY cell_id")?;
            let rows = s.query_map([], |r| {
                Ok(HeldCell { cell_id: r.get(0)?, host: r.get(1)?, rest: r.get(2)?, slice: r.get(3)? })
            })?;
            rows.collect()
        })
    }

    /// Records a prefetched slice.
    pub fn hold_slice(&self, rest: &str, host: &str, members: usize, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT INTO slices (rest, host, members, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (rest) DO UPDATE SET members = excluded.members, at = excluded.at",
                params![rest, host, members as i64, at],
            )
            .map(|_| ())
        })
    }

    /// The prefetched slices: rest and host.
    pub fn slices(&self) -> Result<Vec<(String, String)>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT rest, host FROM slices ORDER BY rest")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    /// Caches a forwarded answer.
    pub fn put_forwarded(&self, f: &Forwarded, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT INTO forwarded (rest, mesh, status, body, cell_id, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (rest) DO UPDATE SET mesh = excluded.mesh, status = excluded.status,
                   body = excluded.body, cell_id = excluded.cell_id, at = excluded.at",
                params![f.rest, f.mesh, f.status as i64, f.body, f.cell_id, at],
            )
            .map(|_| ())
        })
    }

    /// A cached forwarded answer for the request `rest`.
    pub fn forwarded(&self, rest: &str) -> Result<Option<Forwarded>, Error> {
        self.with(|c| {
            c.query_row("SELECT rest, mesh, status, body, cell_id FROM forwarded WHERE rest = ?1", params![rest], |r| {
                Ok(Forwarded {
                    rest: r.get(0)?,
                    mesh: r.get(1)?,
                    status: r.get::<_, i64>(2)? as u16,
                    body: r.get(3)?,
                    cell_id: r.get(4)?,
                })
            })
            .optional()
        })
    }

    /// Every cached forwarded answer.
    pub fn all_forwarded(&self) -> Result<Vec<Forwarded>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT rest, mesh, status, body, cell_id FROM forwarded ORDER BY rest")?;
            let rows = s.query_map([], |r| {
                Ok(Forwarded {
                    rest: r.get(0)?,
                    mesh: r.get(1)?,
                    status: r.get::<_, i64>(2)? as u16,
                    body: r.get(3)?,
                    cell_id: r.get(4)?,
                })
            })?;
            rows.collect()
        })
    }

    /// Records a receipt this machine answered with.
    pub fn answered(&self, receipt: &str, cell_id: &str, at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO answered (receipt, cell_id, at) VALUES (?1, ?2, ?3)",
                params![receipt, cell_id, at],
            )
            .map(|_| ())
        })
    }

    /// The receipts answered with: hash and cell id.
    pub fn all_answered(&self) -> Result<Vec<(String, String)>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT receipt, cell_id FROM answered ORDER BY receipt")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    /// Quarantines an imported receipt signed by an untrusted local key.
    pub fn quarantine(&self, receipt: &str, key_id: &str, bytes: &[u8], at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO quarantine (receipt, key_id, bytes, at) VALUES (?1, ?2, ?3, ?4)",
                params![receipt, key_id, bytes, at],
            )
            .map(|_| ())
        })
    }

    /// The quarantined receipts: hash, key id and bytes.
    pub fn quarantined(&self) -> Result<Vec<(String, String, Vec<u8>)>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT receipt, key_id, bytes FROM quarantine ORDER BY receipt")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })
    }

    /// Removes a receipt from the quarantine (it was trusted and stored).
    pub fn release(&self, receipt: &str) -> Result<(), Error> {
        self.with(|c| c.execute("DELETE FROM quarantine WHERE receipt = ?1", params![receipt]).map(|_| ()))
    }

    /// The cached find answer of `mesh` for `query` (the key is the lowercased query).
    pub(crate) fn find_cached(&self, mesh: &str, query: &str) -> Result<Option<FindCached>, Error> {
        self.with(|c| {
            c.query_row("SELECT url, body, at FROM finds WHERE mesh = ?1 AND query = ?2", params![mesh, query], |r| {
                Ok(FindCached { url: r.get(0)?, body: r.get(1)?, at: r.get(2)? })
            })
            .optional()
        })
    }

    /// Caches the find answer of `mesh` for `query` (the key is the lowercased query).
    pub(crate) fn put_find(&self, mesh: &str, query: &str, url: &str, body: &[u8], at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO finds (mesh, query, url, body, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![mesh, query, url, body, at],
            )
            .map(|_| ())
        })
    }
    /// Replaces the tests of the function `fn_hash` with `tests` (JSON, in order), defined at `at`.
    /// An empty list removes them.
    pub(crate) fn put_tests(&self, fn_hash: &str, tests: &[Vec<u8>], at: &str) -> Result<(), Error> {
        self.with(|c| {
            c.execute("DELETE FROM function_tests WHERE fn_hash = ?1", params![fn_hash])?;
            for (seq, t) in tests.iter().enumerate() {
                c.execute(
                    "INSERT INTO function_tests (fn_hash, seq, test, at) VALUES (?1, ?2, ?3, ?4)",
                    params![fn_hash, seq as i64, t, at],
                )?;
            }
            Ok(())
        })
    }

    /// The tests of the function `fn_hash`, in order, as their JSON.
    pub(crate) fn tests(&self, fn_hash: &str) -> Result<Vec<Vec<u8>>, Error> {
        self.with(|c| {
            let mut s = c.prepare("SELECT test FROM function_tests WHERE fn_hash = ?1 ORDER BY seq")?;
            let rows = s.query_map(params![fn_hash], |r| r.get::<_, Vec<u8>>(0))?;
            rows.collect()
        })
    }

    /// The `next` of the full member page `page` of `name` on `host` under `fn_hash`, when the page is indexed.
    pub(crate) fn files_page_next(
        &self,
        host: &str,
        name: &str,
        fn_hash: &str,
        page: usize,
    ) -> Result<Option<String>, Error> {
        self.with(|c| {
            c.query_row(
                "SELECT next FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash = ?3 AND page = ?4",
                params![host, name, fn_hash, page as i64],
                |r| r.get(0),
            )
            .optional()
        })
    }

    /// The members (cell id, arguments as JSON) of an indexed page, in the page's order.
    pub(crate) fn files_page_members(
        &self,
        host: &str,
        name: &str,
        fn_hash: &str,
        page: usize,
    ) -> Result<Vec<(String, String)>, Error> {
        self.with(|c| {
            let mut s = c.prepare(
                "SELECT r.cell_id, r.args FROM files_member_pages p JOIN files_member_rows r ON r.pid = p.pid WHERE p.host = ?1 AND p.name = ?2 AND p.fn_hash = ?3 AND p.page = ?4 ORDER BY r.n",
            )?;
            let rows = s.query_map(params![host, name, fn_hash, page as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    /// Indexes a full member page: its `next` and its members `(cell id, first argument, arguments)`. Entries of `name`
    /// under another `fn_hash` (before a rebind) are dropped.
    pub(crate) fn put_files_page(
        &self,
        host: &str,
        name: &str,
        fn_hash: &str,
        page: usize,
        next: &str,
        members: &[(String, String, String)],
    ) -> Result<(), Error> {
        self.with(|c| {
            let t = c.unchecked_transaction()?;
            // Entries under another `fn_hash` exist only after a rebind: dropped when the small pages table shows any.
            let rebound = t
                .query_row(
                    "SELECT 1 FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash <> ?3 LIMIT 1",
                    params![host, name, fn_hash],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if rebound {
                t.execute(
                    "DELETE FROM files_member_rows WHERE pid IN (SELECT pid FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash <> ?3)",
                    params![host, name, fn_hash],
                )?;
                t.execute(
                    "DELETE FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash <> ?3",
                    params![host, name, fn_hash],
                )?;
            }
            t.execute(
                "DELETE FROM files_member_rows WHERE pid IN (SELECT pid FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash = ?3 AND page = ?4)",
                params![host, name, fn_hash, page as i64],
            )?;
            t.execute(
                "DELETE FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash = ?3 AND page = ?4",
                params![host, name, fn_hash, page as i64],
            )?;
            t.execute(
                "INSERT INTO files_member_pages (host, name, fn_hash, page, next) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![host, name, fn_hash, page as i64, next],
            )?;
            let pid: i64 = t.query_row(
                "SELECT pid FROM files_member_pages WHERE host = ?1 AND name = ?2 AND fn_hash = ?3 AND page = ?4",
                params![host, name, fn_hash, page as i64],
                |r| r.get(0),
            )?;
            {
                let mut ins = t.prepare_cached(
                    "INSERT INTO files_member_rows (pid, first_arg, cell_id, args) VALUES (?1, ?2, ?3, ?4)",
                )?;
                for (cell_id, first, args) in members {
                    ins.execute(params![pid, first, cell_id, args])?;
                }
            }
            t.commit()
        })
    }

    /// One member's arguments (JSON) of the function under `fn_hash` in the indexed pages, and the distinct first arguments
    /// (JSON of the value) of all its indexed members.
    pub(crate) fn files_first_args(
        &self,
        host: &str,
        name: &str,
        fn_hash: &str,
    ) -> Result<(Option<String>, Vec<String>), Error> {
        self.with(|c| {
            let sample = c
                .query_row(
                    "SELECT r.args FROM files_member_pages p JOIN files_member_rows r ON r.pid = p.pid WHERE p.host = ?1 AND p.name = ?2 AND p.fn_hash = ?3 LIMIT 1",
                    params![host, name, fn_hash],
                    |r| r.get(0),
                )
                .optional()?;
            let mut s = c.prepare(
                "SELECT DISTINCT r.first_arg FROM files_member_pages p JOIN files_member_rows r ON r.pid = p.pid WHERE p.host = ?1 AND p.name = ?2 AND p.fn_hash = ?3",
            )?;
            let rows = s.query_map(params![host, name, fn_hash], |r| r.get::<_, String>(0))?;
            Ok((sample, rows.collect::<rusqlite::Result<Vec<_>>>()?))
        })
    }

    /// The members (cell id, arguments as JSON) of an indexed page whose first argument is one of `firsts`, in the page's
    /// order, by the index on the first argument.
    pub(crate) fn files_page_members_first(
        &self,
        host: &str,
        name: &str,
        fn_hash: &str,
        page: usize,
        firsts: &[String],
    ) -> Result<Vec<(String, String)>, Error> {
        self.with(|c| {
            let mut s = c.prepare(
                "SELECT r.n, r.cell_id, r.args FROM files_member_pages p JOIN files_member_rows r ON r.pid = p.pid WHERE p.host = ?1 AND p.name = ?2 AND p.fn_hash = ?3 AND r.first_arg = ?4 AND p.page = ?5",
            )?;
            let mut all: Vec<(i64, String, String)> = Vec::new();
            for f in firsts {
                let rows = s.query_map(params![host, name, fn_hash, f, page as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
                for row in rows {
                    all.push(row?);
                }
            }
            all.sort();
            Ok(all.into_iter().map(|(_, id, args)| (id, args)).collect())
        })
    }
}
