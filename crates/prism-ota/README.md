# prism-ota

Experimental, opt-in signed application updates for Prism. Enable the
project once with `prism ota init` and distribute the native build.
Edit your existing Rust modules and use `prism ota build` to compile
and sign one portable app. The installed backend stages verified packages
for the next launch and retains a fallback. It also binds eligible method
calls to the existing native implementation, with a compatibility check
before the new app starts.

See the [guide](https://prismsdk.dev/guide/ota.html) for the trust model,
runtime limits, delivery, recovery and distribution considerations.
The separate [`Slot` API](https://prismsdk.dev/guide/ota-handlers.html)
supports isolated computations with explicit validation.

Run `mise run test-ota` in the [Prism workspace](https://github.com/0xtlt/prismsdk)
to exercise both workflows over loopback.
