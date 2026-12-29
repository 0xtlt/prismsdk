# prism-ota

Experimental, opt-in over-the-air corrections for a module of Rust functions.
The installed app owns views, application state, effects and worker threads.
It runs native code until it activates a compatible Ed25519-signed WebAssembly
module. The interpreter exposes no system functions to the module.

Start with `prism ota init` in an app from `prism new`. Edit the functions in
`src/logic.rs` and use `prism ota build` to compile and sign a correction.
For explicit message handling use the `ota` feature and `Slot`. See the
[guide](https://prismsdk.dev/guide/ota.html) for the trust model, limits,
publishing, rollback and distribution considerations.

Run `mise run test-ota` in the [Prism workspace](https://github.com/0xtlt/prismsdk)
to build a Rust update and exercise a live handoff over loopback.
