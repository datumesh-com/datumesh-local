//! The wasmtime host of the sandbox component: a fresh instance for each evaluation, WASI imitated with fixed clocks
//! (every wall clock reads the evaluation's asof, asked of the engine only when the guest reads it), a fixed random
//! stream, no preopens, sockets or environment, a memory limit and fuel. The guest runs on a thread of its own; its gate
//! calls travel over a channel to the thread that holds the engine's `Inputs`, which answers them (so nothing here
//! needs `unsafe` or a borrowed `Inputs` inside the store).
//!
//! The configuration is the sandbox harness's (datumesh-python-sandbox, tests/host/src/main.rs), which the component's
//! determinism was measured with: NaN canonicalisation on, relaxed SIMD off.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wasmtime::component::{HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{HostMonotonicClock, HostWallClock, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

wasmtime::component::bindgen!({ path: "wit/python", world: "app" });

/// The guest's memory limit.
const MEMORY_LIMIT: usize = 768 << 20;
/// The native stack of the guest's thread (the guest's own stack is wasmtime's default, as in the harness).
const THREAD_STACK: usize = 64 << 20;

/// A gate call or a clock read, from the guest to the thread that serves it.
pub(crate) enum Request {
    Read { name: String, args: String },
    Slice { name: String, args: String },
    Blob { name: String, args: String },
    Asof,
}

/// The answer to a [`Request`].
pub(crate) enum Response {
    Text(String),
    Bytes(Vec<u8>),
    Fail { code: String, detail: String },
}

/// How a run of the guest ended.
pub(crate) enum Finished {
    /// `eval` answered: the table's JSON.
    Table(String),
    /// `eval` returned a failure (the component's own, or a gate failure it did not catch).
    Failure { code: String, detail: String },
    /// A WebAssembly trap (or a failure to instantiate within the limits), with its kind.
    Trap(String),
    /// Fuel ran out.
    OutOfFuel,
}

enum Msg {
    Request(Request),
    Done(Finished, u64),
}

/// The guest's side of the channel pair; one exchange at a time (the guest is single-threaded).
struct Link {
    to_host: Sender<Msg>,
    from_host: Receiver<Response>,
}

#[derive(Clone)]
struct Chan(Arc<Mutex<Link>>);

impl Chan {
    fn ask(&self, r: Request) -> Response {
        let link = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if link.to_host.send(Msg::Request(r)).is_err() {
            return Response::Fail { code: "E_PY_RAISED".into(), detail: "the host is gone".into() };
        }
        link.from_host
            .recv()
            .unwrap_or(Response::Fail { code: "E_PY_RAISED".into(), detail: "the host is gone".into() })
    }
}

struct GateClock(Chan);

impl HostWallClock for GateClock {
    fn resolution(&self) -> Duration {
        Duration::from_nanos(1)
    }
    fn now(&self) -> Duration {
        match self.0.ask(Request::Asof) {
            Response::Text(asof) => asof_duration(&asof),
            _ => Duration::ZERO,
        }
    }
}

struct FixedMono;

impl HostMonotonicClock for FixedMono {
    fn resolution(&self) -> u64 {
        1
    }
    fn now(&self) -> u64 {
        1_000_000_000
    }
}

/// The time since the epoch of an instant `YYYY-MM-DDTHH:MM:SS[.ffffff]Z`.
fn asof_duration(asof: &str) -> Duration {
    let secs = crate::resolver::epoch_secs(asof).unwrap_or(0).max(0) as u64;
    let micros = asof
        .split_once('.')
        .map(|(_, f)| f.trim_end_matches('Z'))
        .and_then(|f| format!("{f:0<6}").get(..6).and_then(|d| d.parse::<u32>().ok()))
        .unwrap_or(0);
    Duration::new(secs, micros * 1000)
}

struct Host {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    chan: Chan,
}

impl WasiView for Host {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
    }
}

fn failure(code: String, detail: String) -> Failure {
    Failure { code, detail }
}

impl Host {
    fn text(&self, r: Request) -> Result<String, Failure> {
        match self.chan.ask(r) {
            Response::Text(t) => Ok(t),
            Response::Fail { code, detail } => Err(failure(code, detail)),
            Response::Bytes(_) => Err(failure("E_PY_RAISED".into(), "the host answered with bytes".into())),
        }
    }
}

impl AppImports for Host {
    fn read(&mut self, name: String, args_json: String) -> Result<String, Failure> {
        self.text(Request::Read { name, args: args_json })
    }
    fn slice(&mut self, name: String, args_json: String) -> Result<String, Failure> {
        self.text(Request::Slice { name, args: args_json })
    }
    fn blob(&mut self, name: String, args_json: String) -> Result<Vec<u8>, Failure> {
        match self.chan.ask(Request::Blob { name, args: args_json }) {
            Response::Bytes(b) => Ok(b),
            Response::Fail { code, detail } => Err(failure(code, detail)),
            Response::Text(_) => Err(failure("E_PY_RAISED".into(), "the host answered with text".into())),
        }
    }
    fn asof(&mut self) -> String {
        match self.chan.ask(Request::Asof) {
            Response::Text(t) => t,
            _ => String::new(),
        }
    }
}

/// The component, compiled once and ready to instantiate.
pub(crate) struct Prepared {
    engine: Engine,
    pre: AppPre<Host>,
}

/// Compiles the component's bytes (already checked against their hash), or loads the compiled form kept in `home`
/// (`datumesh-pycache`); `compiling` is called once when it has to compile.
pub(crate) fn prepare(
    home: &std::path::Path,
    sha: &str,
    wasm: &[u8],
    compiling: &mut dyn FnMut(),
) -> Result<Prepared, String> {
    let mut cfg = Config::new();
    cfg.wasm_component_model(true).consume_fuel(true).cranelift_nan_canonicalization(true).wasm_relaxed_simd(false);
    let engine = Engine::new(&cfg).map_err(|e| format!("wasmtime: {e:#}"))?;
    let component = datumesh_pycache::load(&engine, home, sha, wasm, compiling)?;
    let mut linker: Linker<Host> = Linker::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("wasmtime-wasi: {e:#}"))?;
    App::add_to_linker::<Host, HasSelf<Host>>(&mut linker, |h| h).map_err(|e| format!("linker: {e:#}"))?;
    let pre = linker.instantiate_pre(&component).map_err(|e| format!("linker: {e:#}"))?;
    let pre = AppPre::new(pre).map_err(|e| format!("the component does not fit the runtime world: {e:#}"))?;
    Ok(Prepared { engine, pre })
}

impl Prepared {
    /// Runs `eval(body, "columns", {"outputs": outputs})` on a fresh instance with `fuel` instructions, serving the
    /// guest's gate calls with `serve` on this thread. Returns how it ended and the fuel it used.
    pub(crate) fn run(
        &self,
        body: &str,
        outputs: &[String],
        fuel: u64,
        serve: &mut dyn FnMut(Request) -> Response,
    ) -> (Finished, u64) {
        let (to_host, from_guest) = channel::<Msg>();
        let (to_guest, from_host) = channel::<Response>();
        let chan = Chan(Arc::new(Mutex::new(Link { to_host: to_host.clone(), from_host })));
        let call = {
            let list = outputs.iter().map(|o| datumesh_core::json::Value::String(o.clone())).collect();
            datumesh_core::json::Value::Object(vec![("outputs".into(), datumesh_core::json::Value::Array(list))])
                .to_jcs()
        };
        let call = String::from_utf8_lossy(&call).into_owned();
        std::thread::scope(|scope| {
            let guest = std::thread::Builder::new().stack_size(THREAD_STACK).spawn_scoped(scope, move || {
                let (finished, used) = self.guest(chan, body, &call, fuel);
                let _ = to_host.send(Msg::Done(finished, used));
            });
            if let Err(e) = guest {
                return (Finished::Trap(format!("the guest's thread did not start: {e}")), 0);
            }
            loop {
                match from_guest.recv() {
                    Ok(Msg::Request(r)) => {
                        let _ = to_guest.send(serve(r));
                    }
                    Ok(Msg::Done(f, used)) => return (f, used),
                    Err(_) => return (Finished::Trap("the guest ended without an answer".into()), 0),
                }
            }
        })
    }

    fn guest(&self, chan: Chan, body: &str, call: &str, fuel: u64) -> (Finished, u64) {
        let mut b = WasiCtxBuilder::new();
        b.wall_clock(GateClock(chan.clone()));
        b.monotonic_clock(FixedMono);
        b.secure_random(wasmtime_wasi::Deterministic::new(vec![0x5a; 4096]));
        b.insecure_random(wasmtime_wasi::Deterministic::new(vec![0xa5; 4096]));
        b.insecure_random_seed(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
        let host = Host {
            wasi: b.build(),
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build(),
            chan,
        };
        let mut store = Store::new(&self.engine, host);
        store.limiter(|h| &mut h.limits);
        if let Err(e) = store.set_fuel(fuel) {
            return (Finished::Trap(format!("fuel: {e:#}")), 0);
        }
        let used = |store: &Store<Host>| fuel.saturating_sub(store.get_fuel().unwrap_or(0));
        let app = match self.pre.instantiate(&mut store) {
            Ok(a) => a,
            Err(e) => return (classify(&e), used(&store)),
        };
        let out = match app.call_eval(&mut store, body, "columns", call) {
            Ok(Ok(table)) => Finished::Table(table),
            Ok(Err(f)) => Finished::Failure { code: f.code, detail: f.detail },
            Err(e) => classify(&e),
        };
        let spent = used(&store);
        (out, spent)
    }
}

fn classify(e: &wasmtime::Error) -> Finished {
    match e.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::OutOfFuel) => Finished::OutOfFuel,
        Some(t) => Finished::Trap(format!("{t:?}")),
        None => Finished::Trap(format!("{e:#}")),
    }
}
