//! A static file server on loopback that counts the requests open at once (std only): `GET <path>` serves
//! `<folder>/<path>` after a short pause for the files a slice read fetches many of (`/versions/` and `/receipts/`), so
//! requests that a client makes together overlap. `max_open` is the most requests that were ever open at the same time;
//! `paths` is the log of paths asked for.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct CountingServer {
    pub addr: SocketAddr,
    pub log: Arc<Mutex<Vec<String>>>,
    pub max_open: Arc<AtomicUsize>,
}

impl CountingServer {
    pub fn start(folder: &Path, pause: Duration) -> CountingServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let open = Arc::new(AtomicUsize::new(0));
        let max_open = Arc::new(AtomicUsize::new(0));
        let (folder, l, o, m) = (folder.to_path_buf(), log.clone(), open, max_open.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let (folder, l, o, m) = (folder.clone(), l.clone(), o.clone(), m.clone());
                std::thread::spawn(move || serve(stream, &folder, &l, &o, &m, pause));
            }
        });
        CountingServer { addr, log, max_open }
    }

    pub fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn paths(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    pub fn max_open(&self) -> usize {
        self.max_open.load(Ordering::SeqCst)
    }

    pub fn reset_max(&self) {
        self.max_open.store(0, Ordering::SeqCst);
    }
}

fn serve(
    stream: TcpStream,
    folder: &Path,
    log: &Mutex<Vec<String>>,
    open: &AtomicUsize,
    max: &AtomicUsize,
    pause: Duration,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h == "\r\n" || h == "\n" || h.is_empty() {
            break;
        }
    }
    let target = request.split(' ').nth(1).unwrap_or("/").to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();
    log.lock().unwrap().push(path.clone());
    // The request is open from here until its response starts to be written.
    let now = open.fetch_add(1, Ordering::SeqCst) + 1;
    max.fetch_max(now, Ordering::SeqCst);
    if path.starts_with("/versions/") || path.starts_with("/receipts/") {
        std::thread::sleep(pause);
    }
    let rel = path.trim_start_matches('/');
    let file = folder.join(rel);
    let (status, body) = if rel.split('/').any(|s| s == "..") || !file.is_file() {
        (404, b"not found\n".to_vec())
    } else {
        (200, std::fs::read(&file).unwrap_or_default())
    };
    let reason = if status == 200 { "OK" } else { "Not Found" };
    open.fetch_sub(1, Ordering::SeqCst);
    let mut s = stream;
    let _ = write!(
        s,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(&body);
    let _ = s.flush();
    let mut rest = Vec::new();
    let _ = s.set_read_timeout(Some(Duration::from_millis(10)));
    let _ = s.read_to_end(&mut rest);
}
