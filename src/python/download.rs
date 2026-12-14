//! Fetching the sandbox when it is not in the cache: one GET of a GitHub release asset of datumesh-python-sandbox,
//! streamed to a temporary file beside the cache, checked against the function's `sandbox_checksum`, and renamed into
//! `<home>/components/<sha256>.wasm`. The repository's address is compiled in: nothing from a descriptor, the
//! configuration or a peer can change it.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Where the release assets of the sandbox are (the tag of one is `sha256-<hex>`, its asset `sandbox.wasm`).
const BASE: &str = "https://github.com/datumesh-com/datumesh-python-sandbox/releases/download";

/// The most bytes a sandbox may have (the real one has 80 MB).
const LIMIT: u64 = 1 << 30;

/// The whole body of the download may take this long (the configured timeout bounds connecting and the first answer).
const BODY_TIME: Duration = Duration::from_secs(900);

/// The URL of the sandbox `hex`, under `base`.
fn url_under(base: &str, hex: &str) -> String {
    format!("{base}/sha256-{hex}/sandbox.wasm")
}

/// The URL the sandbox `hex` is fetched from. A build with the cargo feature `test-switches` reads
/// `DATUMESH_TEST_SANDBOX_BASE=<home dir>=<base url>`, which replaces the base for that home only.
pub(crate) fn url_for(home: &Path, hex: &str) -> String {
    #[cfg(feature = "test-switches")]
    if let Some(v) = std::env::var_os("DATUMESH_TEST_SANDBOX_BASE") {
        if let Some((h, base)) = v.to_string_lossy().split_once('=') {
            if Path::new(h) == home {
                return url_under(base.trim_end_matches('/'), hex);
            }
        }
    }
    let _ = home;
    url_under(BASE, hex)
}

/// A failure of the download: its code and the whole detail.
pub(crate) struct Failed {
    pub code: &'static str,
    pub detail: String,
}

fn failed(code: &'static str, detail: String) -> Failed {
    Failed { code, detail }
}

/// Downloads sandbox `hex` to `dest` (`<home>/components/<hex>.wasm`): says once that it does, streams to a temporary file
/// in the same directory, checks the sha256 and renames the file into place. Nothing is kept on a failure.
pub(crate) fn fetch(home: &Path, hex: &str, dest: &Path, timeout: Duration, say: &dyn Fn(&str)) -> Result<(), Failed> {
    let url = url_for(home, hex);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(5)
        .http_status_as_error(false)
        .timeout_connect(Some(timeout))
        .timeout_resolve(Some(timeout))
        .timeout_recv_response(Some(timeout))
        .timeout_recv_body(Some(BODY_TIME))
        .user_agent(concat!("datumesh-local/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut resp = agent.get(&url).call().map_err(|e| {
        failed("E_PY_SANDBOX_DOWNLOAD", format!("the sandbox sha256:{hex} could not be downloaded from {url}: {e}"))
    })?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(failed(
            "E_PY_SANDBOX_DOWNLOAD",
            format!("the sandbox sha256:{hex} could not be downloaded from {url}: the server answered {status}"),
        ));
    }
    let size =
        resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let size_text = match size {
        Some(n) => format!("{} MB", (n as f64 / 1e6).round() as u64),
        None => "size unknown".to_string(),
    };
    say(&format!(
        "python: downloading the sandbox ({size_text}) from {url}; it is checked against the function's sandbox_checksum, sha256:{hex}"
    ));
    let dir = dest.parent().unwrap_or(Path::new("."));
    let io = |what: &str, e: std::io::Error| {
        failed("E_PY_SANDBOX_DOWNLOAD", format!("the sandbox sha256:{hex}: {what} in {}: {e}", dir.display()))
    };
    std::fs::create_dir_all(dir).map_err(|e| io("cannot create the cache directory", e))?;
    let tmp = dir.join(format!(".{hex}.wasm.part-{}", std::process::id()));
    let result = stream(&mut resp, &tmp, &url, hex, &io);
    match result {
        Ok(()) => std::fs::rename(&tmp, dest).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io("cannot keep the file", e)
        }),
        Err(f) => {
            let _ = std::fs::remove_file(&tmp);
            Err(f)
        }
    }
}

/// The body into `tmp` and its hash; a different hash is `E_PY_SANDBOX_CHECKSUM`.
fn stream(
    resp: &mut ureq::http::Response<ureq::Body>,
    tmp: &Path,
    url: &str,
    hex: &str,
    io: &dyn Fn(&str, std::io::Error) -> Failed,
) -> Result<(), Failed> {
    let mut file = std::fs::File::create(tmp).map_err(|e| io("cannot write a temporary file", e))?;
    let mut reader = resp.body_mut().with_config().limit(LIMIT).reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            failed("E_PY_SANDBOX_DOWNLOAD", format!("the sandbox sha256:{hex}: the download from {url} broke off: {e}"))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| io("cannot write a temporary file", e))?;
    }
    file.flush().map_err(|e| io("cannot write a temporary file", e))?;
    drop(file);
    let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != hex {
        return Err(failed(
            "E_PY_SANDBOX_CHECKSUM",
            format!(
                "the file served at {url} is sha256:{got}, not the function's sandbox_checksum sha256:{hex}; it was not kept"
            ),
        ));
    }
    Ok(())
}
