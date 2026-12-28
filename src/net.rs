//! Plain HTTP for the two calls the http client does not make: a `whatif` to a mesh's endpoint
//! (CONTRACT-build2-part3-calculus E6) and the publish of a bundle to a public mesh
//! (CONTRACT-build2-part4-publish P1), both JSON. The agent is set up as the http client's: no
//! redirects, status codes are answers, and the timeout is the configured one.

use std::time::Duration;

/// The most bytes an answer may have here.
const LIMIT: u64 = 16 * 1024 * 1024;

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent(concat!("datumesh-local/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// `GET url`: the status and the body.
pub(crate) fn get(url: &str, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    get_retry(url, timeout).map(|(status, body, _)| (status, body))
}

/// `GET url`: the status, the body, and the `Retry-After` in seconds when the answer gives one (datumesh-local 0.5.7).
pub(crate) fn get_retry(url: &str, timeout: Duration) -> Result<(u16, Vec<u8>, Option<u64>), String> {
    let mut resp = agent(timeout).get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let status = resp.status().as_u16();
    let after =
        resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let body = resp.body_mut().with_config().limit(LIMIT).read_to_vec().map_err(|e| format!("{url}: {e}"))?;
    Ok((status, body, after))
}

/// `POST url` with a JSON `body`: the status and the body.
pub(crate) fn post(url: &str, body: &[u8], timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    post_for(url, body, timeout, "").map(|(status, body, _)| (status, body))
}

/// `POST url` with a JSON `body`: the status, the body, and the answer's header `name` when it has one.
pub(crate) fn post_for(
    url: &str,
    body: &[u8],
    timeout: Duration,
    name: &str,
) -> Result<(u16, Vec<u8>, Option<String>), String> {
    let mut resp = agent(timeout)
        .post(url)
        .header("content-type", "application/json")
        .send(body)
        .map_err(|e| format!("{url}: {e}"))?;
    let status = resp.status().as_u16();
    let header = resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let answer = resp.body_mut().with_config().limit(LIMIT).read_to_vec().map_err(|e| format!("{url}: {e}"))?;
    Ok((status, answer, header))
}
