//! Table import from PostgreSQL (CONTRACT-table-import.md T1, T6, T8.1, T8.5; the 30 Nov decision: the first release
//! reads PostgreSQL). Written before the command exists: each test fails at its first assertion on the command.
//!
//! These tests need a PostgreSQL server: `DATUMESH_TEST_PG` is a URL with a user that may create schemas, for example
//! `postgres://postgres:titest@ti-test-pg:5432/postgres` (cargo-ti.sh starts a throwaway server, `--rm`, its data on a
//! tmpfs). Without it each test says so on stderr and returns. Each test works in a schema of its own.
//!
//! The command is given the URL **without** the password, and the password in a file of mode 0600
//! (`--password-file`): a password on the command line is refused and never printed (T1).

#![cfg(unix)]

mod common;
#[path = "support/files_host.rs"]
mod files_host;
#[path = "support/table_import.rs"]
mod table_import;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use common::TempDir;
use files_host::publisher_home;
use table_import::*;

struct Pg {
    client: postgres::Client,
    schema: String,
    /// The URL without the password.
    url: String,
    password: String,
}

/// A schema of this test on the server of `DATUMESH_TEST_PG`, or `None` (the test returns).
fn pg(what: &str) -> Option<Pg> {
    let Ok(full) = std::env::var("DATUMESH_TEST_PG") else {
        eprintln!("DATUMESH_TEST_PG is not set: {what} needs a PostgreSQL server (cargo-ti.sh starts one)");
        return None;
    };
    static N: AtomicU64 = AtomicU64::new(0);
    let schema = format!("ti_{}_{}_{}", what.replace('-', "_"), std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let mut client = postgres::Client::connect(&full, postgres::NoTls).expect("connect to DATUMESH_TEST_PG");
    client.batch_execute(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema};")).unwrap();
    // postgres://user:password@host:port/db → postgres://user@host:port/db and the password.
    let rest = full.strip_prefix("postgres://").expect("a postgres:// URL");
    let (userinfo, hostpart) = rest.split_once('@').expect("user:password@host");
    let (user, password) = userinfo.split_once(':').expect("a password in DATUMESH_TEST_PG");
    Some(Pg { client, schema, url: format!("postgres://{user}@{hostpart}"), password: password.to_string() })
}

impl Pg {
    /// The trial's table: `co2_annual(country text, year integer, co2_mt <value_type>)`.
    fn co2(&mut self, value_type: &str) {
        let s = &self.schema;
        self.client
            .batch_execute(&format!(
                "CREATE TABLE {s}.co2_annual (n serial PRIMARY KEY, country text NOT NULL, year integer NOT NULL, co2_mt {value_type});
                 CREATE SEQUENCE {s}.seq;"
            ))
            .unwrap();
        for (country, year, text, _) in ROWS {
            // The value as the CSV writes it, cast by the server: a double for `double precision`, the exact decimal
            // with its trailing zeros for `numeric(12,3)`.
            self.client
                .execute(
                    &format!(
                        "INSERT INTO {s}.co2_annual (country, year, co2_mt) VALUES ($1, $2, $3::text::{value_type})"
                    ),
                    &[country, &year.parse::<i32>().unwrap(), text],
                )
                .unwrap();
        }
    }

    fn query(&self) -> String {
        format!("SELECT country, year, co2_mt FROM {}.co2_annual ORDER BY n", self.schema)
    }

    fn password_file(&self, dir: &Path, mode: u32) -> PathBuf {
        let p = dir.join("pgpass");
        std::fs::write(&p, &self.password).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    fn count(&mut self) -> i64 {
        self.client.query_one(&format!("SELECT count(*) FROM {}.co2_annual", self.schema), &[]).unwrap().get(0)
    }
}

impl Drop for Pg {
    fn drop(&mut self) {
        let _ = self.client.batch_execute(&format!("DROP SCHEMA IF EXISTS {} CASCADE", self.schema));
    }
}

fn pg_args(pg: &Pg, dir: &Path, query: &str) -> Vec<String> {
    let mut args = trial_flags(CO2);
    let pass = pg.password_file(dir, 0o600);
    args.extend(["--query".into(), query.into(), "--password-file".into(), path_str(&pass)]);
    args
}

/// The CSV's lines (the reference every source must equal).
fn csv_lines(dir: &Path) -> Vec<u8> {
    let home = publisher_home(dir);
    let out = dir.join("csv.jsonl");
    let (code, o, e) = import(&home, &path_str(&data("co2.csv")), &with_out(&trial_flags(CO2), &out));
    assert_eq!(code, 0, "csv\nstdout: {o}\nstderr: {e}");
    std::fs::read(out).unwrap()
}

#[test]
fn postgres_double_precision_gives_the_same_lines_as_csv() {
    let Some(mut pg) = pg("double") else { return };
    pg.co2("double precision");
    let dir = TempDir::new("ti-pg-double");
    let reference = csv_lines(dir.path());
    let home = publisher_home(dir.path());
    let out = dir.path().join("pg.jsonl");
    let (code, o, e) = import(&home, &pg.url, &with_out(&pg_args(&pg, dir.path(), &pg.query()), &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    assert!(std::fs::read(&out).unwrap() == reference, "the same lines as the CSV (byte for byte)");
    let r = import_report(&o);
    assert_eq!(count(&r, "written"), ROWS.len());
    assert_eq!(count(&r, "normalised"), 0, "floats: the shortest decimal, not counted");
}

#[test]
fn a_numeric_column_is_its_exact_decimal_without_trailing_zeros() {
    let Some(mut pg) = pg("numeric") else { return };
    pg.co2("numeric(12,3)");
    let dir = TempDir::new("ti-pg-numeric");
    let reference = csv_lines(dir.path());
    let home = publisher_home(dir.path());
    let out = dir.path().join("pg.jsonl");
    let (code, o, e) = import(&home, &pg.url, &with_out(&pg_args(&pg, dir.path(), &pg.query()), &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    assert!(std::fs::read(&out).unwrap() == reference, "the same lines as the CSV (byte for byte)");
    assert_eq!(count(&import_report(&o), "normalised"), CSV_NORMALISED, "442.750, 466.270, 1491.020");
}

#[test]
fn the_connection_is_read_only_and_the_database_refuses_a_write() {
    let Some(mut pg) = pg("readonly") else { return };
    pg.co2("double precision");
    let dir = TempDir::new("ti-pg-ro");
    let home = publisher_home(dir.path());
    let out = dir.path().join("pg.jsonl");
    // A SELECT that writes: refused by the server in a read-only transaction.
    let q =
        format!("SELECT country, year, nextval('{}.seq')::float8 AS co2_mt FROM {}.co2_annual", pg.schema, pg.schema);
    let (code, o, e) = import(&home, &pg.url, &with_out(&pg_args(&pg, dir.path(), &q), &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    assert!(e.contains("read-only transaction"), "the database's refusal is reported: {e}");
    assert!(!out.exists(), "nothing written");
    let next: i64 = pg.client.query_one(&format!("SELECT nextval('{}.seq')", pg.schema), &[]).unwrap().get(0);
    assert_eq!(next, 1, "the sequence did not move");

    // An UPDATE: refused as well, the table unchanged.
    let q = format!("UPDATE {}.co2_annual SET co2_mt = 0 RETURNING country, year, co2_mt", pg.schema);
    let (code, o, e) = import(&home, &pg.url, &with_out(&pg_args(&pg, dir.path(), &q), &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    assert!(!out.exists(), "nothing written");
    let zero: i64 = pg
        .client
        .query_one(&format!("SELECT count(*) FROM {}.co2_annual WHERE co2_mt = 0", pg.schema), &[])
        .unwrap()
        .get(0);
    assert_eq!(zero, 0, "the table is unchanged");
    assert_eq!(pg.count() as usize, ROWS.len());
}

#[test]
fn the_password_is_never_on_the_command_line_and_never_printed() {
    let Some(mut pg) = pg("password") else { return };
    pg.co2("double precision");
    let dir = TempDir::new("ti-pg-password");
    let home = publisher_home(dir.path());
    let out = dir.path().join("pg.jsonl");
    let mut args = trial_flags(CO2);
    args.extend(["--query".into(), pg.query()]);

    // In the URL: refused before connecting, and not echoed.
    let with_password = pg.url.replacen('@', &format!(":{}@", pg.password), 1);
    let (code, o, e) = import(&home, &with_password, &with_out(&args, &out));
    assert_eq!(code, 2, "a usage error\nstdout: {o}\nstderr: {e}");
    assert!(first_line(&e).contains("--password-file"), "says where a password goes: {e}");
    assert!(!e.contains(&pg.password) && !o.contains(&pg.password), "the password is never printed");

    // A password file others can read: refused.
    let loose = pg.password_file(dir.path(), 0o644);
    let mut a = args.clone();
    a.extend(["--password-file".into(), path_str(&loose)]);
    let (code, o, e) = import(&home, &pg.url, &with_out(&a, &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    assert!(e.contains("0600"), "{e}");
    assert!(!e.contains(&pg.password), "the password is never printed");

    // A wrong password: refused by the server, not printed.
    let wrong = dir.path().join("wrong");
    std::fs::write(&wrong, "not-the-password-4711").unwrap();
    std::fs::set_permissions(&wrong, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut a = args.clone();
    a.extend(["--password-file".into(), path_str(&wrong)]);
    let (code, o, e) = import(&home, &pg.url, &with_out(&a, &out));
    assert_eq!(code, 1, "refused\nstdout: {o}\nstderr: {e}");
    assert!(e.contains("E_SOURCE_UNAVAILABLE") && e.contains("refused"), "{e}");
    assert!(!e.contains("not-the-password-4711"), "the password is never printed: {e}");
    assert!(!out.exists());
}

#[test]
fn where_and_limit_are_pushed_down_and_the_mark_follows_the_table() {
    let Some(mut pg) = pg("pushdown") else { return };
    pg.co2("double precision");
    let dir = TempDir::new("ti-pg-pushdown");
    let home = publisher_home(dir.path());
    let out = dir.path().join("pg.jsonl");
    let mut args = pg_args(&pg, dir.path(), &pg.query());
    args.extend(["--where".into(), "country = 'World'".into()]);
    let (code, o, e) = import(&home, &pg.url, &with_out(&args, &out));
    assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
    assert_eq!(count(&import_report(&o), "read"), 5, "the filter ran in the database");
    assert_eq!(cells(&read_lines(&out)).len(), 5);

    let mut args = pg_args(&pg, dir.path(), &pg.query());
    args.push("--dry-run".into());
    let describe = || {
        let (code, o, e) = import(&home, &pg.url, &args);
        assert_eq!(code, 0, "stdout: {o}\nstderr: {e}");
        describe_of(&o)
    };
    let d = describe();
    let push = strings_of(&d, "pushdown");
    assert!(push.contains(&"where".to_string()) && push.contains(&"limit".to_string()), "{push:?}");
    let first = str_of(&d, "mark");
    assert_eq!(str_of(&describe(), "mark"), first, "the same twice");
    pg.client.execute(&format!("UPDATE {}.co2_annual SET co2_mt = 466.3 WHERE n = 3", pg.schema), &[]).unwrap();
    assert_ne!(str_of(&describe(), "mark"), first, "a changed row changes the mark");
}
