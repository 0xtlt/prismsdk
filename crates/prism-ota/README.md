# prism-ota

Experimental, opt-in over-the-air corrections for one Rust handler at a time.
The installed app owns views, application state, effects and worker threads.
It runs native code until it activates a compatible Ed25519-signed WebAssembly
module. The interpreter exposes no system functions to the module.

Use the `ota` feature of `prismsdk` in the application and `prismsdk-ota`
in the separately built `wasm32-unknown-unknown` update. See the
[guide](https://prismsdk.dev/guide/ota.html) for the trust model, limits,
publishing, rollback and distribution considerations.

Run `mise run test-ota` in the [Prism workspace](https://github.com/0xtlt/prismsdk)
to build a Rust update and exercise a live handoff over loopback.
