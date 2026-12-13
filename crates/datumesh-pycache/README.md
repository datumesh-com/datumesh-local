# datumesh-pycache

A cache of the compiled Python sandbox component, for `datumesh-local` (feature `python`). Not published; the name is provisional.

Compiling the component for this machine takes about a minute. This crate keeps the result of `Component::serialize` in
the home, so a later process loads it at once:

* the compiled file is `<home>/components/<component sha>.<wasmtime version>.cwasm`;
* its SHA-256 is recorded in a sidecar file, `<home>/components-sums/<component sha>.<wasmtime version>.cwasm.sha256`
  (not in `components/`, which holds the components and their compiled forms only);
* both are written atomically: a temporary file in the same directory, then a rename;
* the compiled file is loaded only after its SHA-256 matches the recorded one; on a mismatch, a missing sidecar, or any
  load error the component is compiled again and the files are replaced;
* if the home cannot be written, the component is still compiled and run, without a cache.

The compiled file is kept in your own home and checked against the sha256 recorded when it was written. That catches a file that is damaged, cut short, or left by another version. It does not protect against someone who can already write to your home: such a person could change the recorded sum as well, or change the program itself. Nothing in a local cache could stop that.

This crate holds the only `unsafe` call of the Python runtime: `wasmtime::component::Component::deserialize_file`.
`datumesh-local` itself keeps `#![forbid(unsafe_code)]`.
