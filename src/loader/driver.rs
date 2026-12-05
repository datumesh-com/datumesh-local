//! The drivers of a table source (CONTRACT-table-import.md T1, T4, T9.7): a CSV, TSV or JSON lines file, a SQLite
//! database opened read-only, or a PostgreSQL server in a read-only transaction. Each driver streams its rows to a
//! callback and keeps none; a source that cannot be read answers with the detail word of `E_SOURCE_UNAVAILABLE`
//! (`unreadable`, `refused`, `schema`, `failed`).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use datumesh_core::json::{self, Value};

/// One raw value of a source row, before the description maps it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Raw {
    /// An empty field, a JSON null, a SQL NULL.
    Null,
    /// Text as the source writes it: a CSV field, a JSON string or number (its literal text), a SQL text, numeric or
    /// boolean value (`true` or `false`).
    Text(String),
    /// A SQL integer.
    Int(i64),
    /// A SQL floating point value (SQLite REAL, PostgreSQL `double precision`).
    Real(f64),
}

/// A source failure: the detail word of `E_SOURCE_UNAVAILABLE` and what happened (`db`: the database's own refusal,
/// reported in its words).
#[derive(Debug)]
pub(crate) struct Unavailable {
    pub(crate) detail: &'static str,
    pub(crate) message: String,
}

impl Unavailable {
    fn new(detail: &'static str, message: impl Into<String>) -> Unavailable {
        Unavailable { detail, message: message.into() }
    }
}

/// A row callback's answer: keep reading, or stop here.
pub(crate) type Keep = Result<bool, Unavailable>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Csv,
    Tsv,
    Jsonl,
}

/// Where a table's rows come from.
pub(crate) enum Driver {
    File { path: PathBuf, kind: FileKind },
    Sqlite { path: PathBuf, query: String },
    Postgres { url: String, password: Option<String>, query: String },
}

/// The pushdown a driver can do (CONTRACT-table-import.md T9.6).
pub(crate) fn pushdown(d: &Driver) -> &'static [&'static str] {
    match d {
        Driver::File { .. } => &["limit"],
        Driver::Sqlite { .. } | Driver::Postgres { .. } => &["limit", "where"],
    }
}

/// The source's id, as `describe` shows it.
pub(crate) fn id(d: &Driver) -> String {
    match d {
        Driver::File { path, .. } => {
            format!("file:{}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
        }
        Driver::Sqlite { .. } => "sql:sqlite".into(),
        Driver::Postgres { .. } => "sql:postgres".into(),
    }
}

/// The SQL the database runs for a query under a filter and a limit: the query itself when neither is given, else the
/// query as a subquery with them.
fn wrapped(query: &str, filter: Option<&str>, limit: Option<u64>) -> String {
    let q = query.trim().trim_end_matches(';').trim_end();
    if filter.is_none() && limit.is_none() {
        return q.to_string();
    }
    let mut s = format!("SELECT * FROM ({q}) AS datumesh_src");
    if let Some(f) = filter {
        s.push_str(&format!(" WHERE ({f})"));
    }
    if let Some(n) = limit {
        s.push_str(&format!(" LIMIT {n}"));
    }
    s
}

/// Splits one CSV or TSV record into its fields (RFC 4180 quoting for CSV; TSV has none).
fn split_record(line: &str, kind: FileKind) -> Vec<Raw> {
    let raw = |s: String| if s.is_empty() { Raw::Null } else { Raw::Text(s) };
    if kind == FileKind::Tsv {
        return line.split('\t').map(|f| raw(f.to_string())).collect();
    }
    let mut out = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
            quoted = true;
        } else if c == ',' {
            out.push(if quoted { Raw::Text(std::mem::take(&mut field)) } else { raw(std::mem::take(&mut field)) });
            quoted = false;
        } else {
            field.push(c);
        }
    }
    out.push(if quoted { Raw::Text(field) } else { raw(field) });
    out
}

/// The quotes of a line: an odd count means a quoted field goes on to the next line.
fn open_quote(line: &str) -> bool {
    line.bytes().filter(|&b| b == b'"').count() % 2 == 1
}

/// Reads the records of a file, joining the lines of a quoted CSV field. Calls `f` with the line number of each
/// record's first line and its text (without the line break); blank records are not passed on.
fn each_record(path: &Path, kind: FileKind, f: &mut dyn FnMut(u64, &str) -> Keep) -> Result<(), Unavailable> {
    let file =
        std::fs::File::open(path).map_err(|e| Unavailable::new("unreadable", format!("{}: {e}", path.display())))?;
    let mut reader = BufReader::new(file);
    let mut line_no = 0u64;
    let mut buf = String::new();
    loop {
        let start = line_no + 1;
        let mut record = String::new();
        let mut any = false;
        loop {
            buf.clear();
            let n = reader
                .read_line(&mut buf)
                .map_err(|e| Unavailable::new("unreadable", format!("{}: {e}", path.display())))?;
            if n == 0 {
                break;
            }
            any = true;
            line_no += 1;
            record.push_str(buf.trim_end_matches(['\n', '\r']));
            if kind == FileKind::Csv && open_quote(&record) {
                record.push('\n');
                continue;
            }
            break;
        }
        if !any {
            return Ok(());
        }
        if !record.trim().is_empty() && !f(start, &record)? {
            return Ok(());
        }
    }
}

fn utf8_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

impl Driver {
    /// The column names of the source: the header of a file, the first object's keys of a JSON lines file, the
    /// result's columns of a query (described, not run).
    pub(crate) fn columns(&self) -> Result<Vec<String>, Unavailable> {
        match self {
            Driver::File { path, kind: FileKind::Jsonl } => {
                let mut cols = Vec::new();
                each_record(path, FileKind::Jsonl, &mut |_, line| {
                    if let Ok(Value::Object(m)) = json::parse(line.as_bytes()) {
                        cols = m.into_iter().map(|(k, _)| k).collect();
                    }
                    Ok(false)
                })?;
                Ok(cols)
            }
            Driver::File { path, kind } => {
                let mut cols = Vec::new();
                each_record(path, *kind, &mut |_, line| {
                    let line = if cols.is_empty() { utf8_bom(line) } else { line };
                    cols = split_record(line, *kind)
                        .into_iter()
                        .map(|r| match r {
                            Raw::Text(s) => s,
                            _ => String::new(),
                        })
                        .collect();
                    Ok(false)
                })?;
                Ok(cols)
            }
            Driver::Sqlite { path, query } => {
                let conn = open_sqlite(path)?;
                let stmt = conn.prepare(query).map_err(|e| Unavailable::new("failed", e.to_string()))?;
                Ok(stmt.column_names().into_iter().map(str::to_string).collect())
            }
            Driver::Postgres { .. } => {
                let mut client = connect_pg(self)?;
                let Driver::Postgres { query, .. } = self else { unreachable!() };
                let stmt = client.prepare(query).map_err(pg_failed)?;
                Ok(stmt.columns().iter().map(|c| c.name().to_string()).collect())
            }
        }
    }

    /// Streams the rows, in the source's order: at most `limit`, under `filter` (SQL only). `f` gets each row's number
    /// (the file's line, or the 1-based position) and its values in the order of [`Driver::columns`]. Returns the rows
    /// read.
    pub(crate) fn for_each(
        &self,
        filter: Option<&str>,
        limit: Option<u64>,
        f: &mut dyn FnMut(u64, &[Raw]) -> Keep,
    ) -> Result<u64, Unavailable> {
        let mut read = 0u64;
        let cap = limit.unwrap_or(u64::MAX);
        if cap == 0 {
            return Ok(0);
        }
        match self {
            Driver::File { path, kind: FileKind::Jsonl } => {
                let names = self.columns()?;
                each_record(path, FileKind::Jsonl, &mut |line_no, line| {
                    let v = json::parse(line.as_bytes())
                        .map_err(|e| Unavailable::new("failed", format!("line {line_no}: {e}")))?;
                    let Value::Object(m) = v else {
                        return Err(Unavailable::new("failed", format!("line {line_no}: not an object")));
                    };
                    let raw: Vec<Raw> = names
                        .iter()
                        .map(|c| match m.iter().find(|(k, _)| k == c).map(|(_, v)| v) {
                            None | Some(Value::Null) => Raw::Null,
                            Some(Value::Bool(b)) => Raw::Text(b.to_string()),
                            Some(Value::String(s)) => Raw::Text(s.clone()),
                            Some(v @ Value::Number(_)) => Raw::Text(v.as_number_text().unwrap_or("").to_string()),
                            Some(other) => Raw::Text(String::from_utf8_lossy(&other.to_jcs()).into_owned()),
                        })
                        .collect();
                    read += 1;
                    let more = f(line_no, &raw)?;
                    Ok(more && read < cap)
                })?;
                Ok(read)
            }
            Driver::File { path, kind } => {
                let mut first = true;
                each_record(path, *kind, &mut |line_no, line| {
                    if first {
                        first = false;
                        return Ok(true);
                    }
                    let line = if line_no == 1 { utf8_bom(line) } else { line };
                    let raw = split_record(line, *kind);
                    read += 1;
                    let more = f(line_no, &raw)?;
                    Ok(more && read < cap)
                })?;
                Ok(read)
            }
            Driver::Sqlite { path, query } => {
                let conn = open_sqlite(path)?;
                let sql = wrapped(query, filter, limit);
                let mut stmt = conn.prepare(&sql).map_err(|e| Unavailable::new("failed", e.to_string()))?;
                let n = stmt.column_count();
                let mut rows = stmt.query([]).map_err(|e| Unavailable::new("failed", e.to_string()))?;
                while let Some(row) = rows.next().map_err(|e| Unavailable::new("failed", e.to_string()))? {
                    let mut raw = Vec::with_capacity(n);
                    for i in 0..n {
                        use rusqlite::types::ValueRef;
                        let v = match row.get_ref(i).map_err(|e| Unavailable::new("failed", e.to_string()))? {
                            ValueRef::Null => Raw::Null,
                            ValueRef::Integer(x) => Raw::Int(x),
                            ValueRef::Real(x) => Raw::Real(x),
                            ValueRef::Text(t) => Raw::Text(String::from_utf8_lossy(t).into_owned()),
                            ValueRef::Blob(_) => {
                                return Err(Unavailable::new("schema", "a blob column: not a table value"))
                            }
                        };
                        raw.push(v);
                    }
                    read += 1;
                    if !f(read, &raw)? || read >= cap {
                        break;
                    }
                }
                Ok(read)
            }
            Driver::Postgres { query, .. } => {
                let mut client = connect_pg(self)?;
                let sql = wrapped(query, filter, limit);
                let stmt = client.prepare(&sql).map_err(pg_failed)?;
                let types: Vec<postgres::types::Type> = stmt.columns().iter().map(|c| c.type_().clone()).collect();
                let no: [&(dyn postgres::types::ToSql + Sync); 0] = [];
                use postgres::fallible_iterator::FallibleIterator;
                let mut rows = client.query_raw(&stmt, no).map_err(pg_failed)?;
                while let Some(row) = rows.next().map_err(pg_failed)? {
                    let mut raw = Vec::with_capacity(types.len());
                    for (i, t) in types.iter().enumerate() {
                        raw.push(pg_value(&row, i, t)?);
                    }
                    read += 1;
                    if !f(read, &raw)? || read >= cap {
                        break;
                    }
                }
                Ok(read)
            }
        }
    }
}

fn open_sqlite(path: &Path) -> Result<rusqlite::Connection, Unavailable> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    rusqlite::Connection::open_with_flags(path, flags)
        .map_err(|e| Unavailable::new("unreadable", format!("{}: {e}", path.display())))
}

/// A PostgreSQL failure: the server's own refusal (`db`, reported in its words), else `failed`.
fn pg_failed(e: postgres::Error) -> Unavailable {
    match e.as_db_error() {
        Some(db) => Unavailable::new("db", db.message().to_string()),
        None => Unavailable::new("failed", e.to_string()),
    }
}

/// Connects to the PostgreSQL server of a driver: the password from its file, the sessions read-only by default.
fn connect_pg(d: &Driver) -> Result<postgres::Client, Unavailable> {
    let Driver::Postgres { url, password, .. } = d else { unreachable!("a PostgreSQL driver") };
    let mut config: postgres::Config =
        url.parse().map_err(|e| Unavailable::new("refused", format!("the database URL: {e}")))?;
    if let Some(p) = password {
        config.password(p);
    }
    config.options("-c default_transaction_read_only=on");
    config.connect_timeout(std::time::Duration::from_secs(10));
    config.connect(postgres::NoTls).map_err(|e| Unavailable::new("refused", e.to_string()))
}

/// The value of column `i` of a PostgreSQL row, as raw text or a number.
fn pg_value(row: &postgres::Row, i: usize, t: &postgres::types::Type) -> Result<Raw, Unavailable> {
    use postgres::types::Type;
    let bad = |e: postgres::Error| Unavailable::new("failed", e.to_string());
    let v = match *t {
        Type::INT2 => row.try_get::<_, Option<i16>>(i).map_err(bad)?.map(|x| Raw::Int(i64::from(x))),
        Type::INT4 => row.try_get::<_, Option<i32>>(i).map_err(bad)?.map(|x| Raw::Int(i64::from(x))),
        Type::INT8 => row.try_get::<_, Option<i64>>(i).map_err(bad)?.map(Raw::Int),
        Type::FLOAT4 => row.try_get::<_, Option<f32>>(i).map_err(bad)?.map(|x| Raw::Real(f64::from(x))),
        Type::FLOAT8 => row.try_get::<_, Option<f64>>(i).map_err(bad)?.map(Raw::Real),
        Type::BOOL => row.try_get::<_, Option<bool>>(i).map_err(bad)?.map(|x| Raw::Text(x.to_string())),
        Type::NUMERIC => row.try_get::<_, Option<PgNumeric>>(i).map_err(bad)?.map(|x| Raw::Text(x.0)),
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => {
            row.try_get::<_, Option<String>>(i).map_err(bad)?.map(Raw::Text)
        }
        ref other => {
            return Err(Unavailable::new(
                "schema",
                format!("column {} of type {other}: not a table value", row.columns()[i].name()),
            ))
        }
    };
    Ok(v.unwrap_or(Raw::Null))
}

/// A PostgreSQL `numeric`, read from its binary form as its exact decimal text (trailing zeros of the scale kept, so
/// that the canonical form can count them).
struct PgNumeric(String);

impl<'a> postgres::types::FromSql<'a> for PgNumeric {
    fn from_sql(
        _ty: &postgres::types::Type,
        raw: &'a [u8],
    ) -> Result<PgNumeric, Box<dyn std::error::Error + Sync + Send>> {
        let short = || -> Box<dyn std::error::Error + Sync + Send> { "a short numeric".into() };
        let word = |i: usize| -> Result<i16, Box<dyn std::error::Error + Sync + Send>> {
            raw.get(2 * i..2 * i + 2).map(|b| i16::from_be_bytes([b[0], b[1]])).ok_or_else(short)
        };
        let ndigits = usize::try_from(word(0)?).map_err(|_| short())?;
        let weight = i64::from(word(1)?);
        let sign = u16::from_be_bytes([raw.get(4).copied().ok_or_else(short)?, raw.get(5).copied().ok_or_else(short)?]);
        let dscale = usize::try_from(word(3)?).map_err(|_| short())?;
        if sign == 0xC000 {
            return Err("NaN is not a table value".into());
        }
        let digits: Vec<u32> = (0..ndigits).map(|i| word(4 + i).map(|d| d as u32)).collect::<Result<_, _>>()?;
        // Base-10000 digit i has the power 10000^(weight - i).
        let at = |i: i64| -> u32 {
            if i >= 0 && (i as usize) < digits.len() {
                digits[i as usize]
            } else {
                0
            }
        };
        let mut int = String::new();
        for p in (0..=weight.max(-1)).rev() {
            int.push_str(&format!("{:04}", at(weight - p)));
        }
        let int = int.trim_start_matches('0');
        let int = if int.is_empty() { "0".to_string() } else { int.to_string() };
        let mut frac = String::new();
        let mut p: i64 = -1;
        while weight - p < digits.len() as i64 {
            frac.push_str(&format!("{:04}", at(weight - p)));
            p -= 1;
        }
        frac.truncate(dscale);
        while frac.len() < dscale {
            frac.push('0');
        }
        let neg = sign == 0x4000;
        let mut s = String::new();
        if neg {
            s.push('-');
        }
        s.push_str(&int);
        if dscale > 0 {
            s.push('.');
            s.push_str(&frac);
        }
        Ok(PgNumeric(s))
    }

    fn accepts(ty: &postgres::types::Type) -> bool {
        *ty == postgres::types::Type::NUMERIC
    }
}

/// The mark of a source (CONTRACT-table-import.md T9.6): a file's `sha256:<hex>` of its bytes; a query's SHA-256 over
/// the digests of its rows (equal when nothing changed, different after a change).
pub(crate) fn mark(d: &Driver) -> Result<String, Unavailable> {
    if let Driver::File { path, .. } = d {
        let bytes =
            std::fs::read(path).map_err(|e| Unavailable::new("unreadable", format!("{}: {e}", path.display())))?;
        return Ok(format!("sha256:{}", datumesh_core::sha256_hex(&bytes)));
    }
    let mut digests: Vec<u8> = Vec::new();
    let names = |r: &Raw| match r {
        Raw::Null => "\u{1}".to_string(),
        Raw::Text(s) => format!("t{s}"),
        Raw::Int(i) => format!("i{i}"),
        Raw::Real(x) => format!("r{x:?}"),
    };
    d.for_each(None, None, &mut |_, row| {
        let text: Vec<u8> = row.iter().map(names).collect::<Vec<_>>().join("\u{1f}").into_bytes();
        digests.extend_from_slice(&datumesh_core::sha256(&text));
        Ok(true)
    })?;
    Ok(format!("sha256:{}", datumesh_core::sha256_hex(&digests)))
}
