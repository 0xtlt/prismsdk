# Signed app updates (experimental)

Enable updates once for a Prism project. A correction can change several
screens, private methods, event handlers, async tasks, routes and ordinary
Rust modules together. Keep the existing Cargo project and
`Application::run` entry point. The SDK supplies the update protocol.
Application types need no extra traits or annotations.

## Enable the project

Run these commands from the app directory. Pick a private key path outside
the entire Cargo workspace. Use an endpoint reachable before sign-in.

```sh
prism ota init --url https://updates.example.org/latest --key ../release.der
prism build ios
prism build android
```

`init` creates a new Ed25519 key and appends an `[updates]` section to
`Prism.toml`. Commit the public configuration. Back up the private key in
a protected signing environment. Its holder can publish code with access
to the app's data and services. Never put it in assets, source control or
`[env]`. To change a pinned key, ship another native build.

Distribute the enabled native build through your normal release process.
Previously installed builds without the runtime cannot receive updates.
Prism's CLI supplies the configuration at compile time. Plain Cargo builds
and the server-rendered web backend stay on the original code.

## Ship a fix

For example, a sign-in route might reject the server's successful response.
Fix the status check in the policy module, change the button's listener
in the form and edit the next screen. Test the changes as usual. On the
publisher's machine, install the `wasm32-wasip1` Rust target once
(`mise install` in new projects or `rustup target add wasm32-wasip1`).

```sh
prism ota build --revision 1 --key ../release.der
```

The CLI asks Cargo to build the actual application binary, verifies that
the interpreter can start it and prints the path to one signed `.prism`
file. Serve those bytes at the configured HTTPS URL with status 200.
Return 204 when there is no update. With an HTTP `ETag`, Prism can send
`If-None-Match` on later checks and accept 304 without downloading the
same package again. Hosting and rollout are under your
control. Use an explicit loopback socket address for local HTTP tests.

Build from the release branch with the same SDK, bundle identifier, app
version, declared permissions, signing key and `--flavor`. Choose a separate
URL per release and flavor. Increase the revision for each published fix,
including a revert. To retire updates incorporated into a new native build
of the same version, set `[updates] native_revision` to the last included
revision. Set `enabled = false` to disable updates in a new build.

## What happens on a device

1. A fresh installation starts the native app. Prism checks the endpoint
   on a native worker before the user signs in. It verifies the signature,
   target and revision before staging a bounded download in app-private
   storage. The current session continues uninterrupted.
2. On the next cold launch, Prism rechecks the signed bytes. The SDK starts
   the portable app in a Wasmi interpreter. The app keeps its entities,
   closures and tasks between events. The installed backend draws the
   controls and provides the existing platform services.
3. The first successful mount confirms the revision. An interrupted trial,
   invalid module or trapped handler falls back to the last confirmed app
   or the bundled native version. Prism remembers the highest revision
   tried and never replays the triggering event. A restart loses in-memory
   state. An earlier successful network request or storage write cannot
   be undone. Keep persisted data backward compatible.

A missing data directory or an unreadable journal leaves the native app
available. Deleting the app's data also resets the local revision history.
A signed update with a logic error can render successfully. Test the exact
artifact on an installed build before making it available to users.

## What can travel in a package

- Cargo compiles the application's portable dependency tree. Generated
  translations and data included in Rust travel with it. Files referenced
  by native resource paths must already be present in the installation.
- The active update runs application Rust in a single interpreted instance
  per window. Native rendering and `cx.fetch` use the installed backend,
  with concurrent requests on the native worker pool. `cx.background`
  moves the interpreter to a worker while the closure runs. Private types
  and captures stay intact. One window runs one such job at a time and
  queues input until it returns. Use `cx.fetch` for concurrent HTTP.
  Benchmark intensive work and animation on target devices.
- For apps using `prism/db`, the installed release must first have opened
  the named SQLite database with `Db::open`. A changed migration list or
  unknown database causes fallback. `Db::run` supports bound data queries
  through `prism::db::sqlx` (`query`, tuple `query_as`, `query_scalar`,
  `fetch_one`, `fetch_optional`, `fetch_all`, `execute`). The native worker
  enforces statement, function and result limits. Full SQLx, new schemas,
  arbitrary paths, transactions and migrations need a native release.
  Rollback cannot undo committed writes or network side effects.
- The interpreter has a clock and randomness. It has no direct filesystem,
  raw sockets, process environment, OS threads or JIT. Use Prism's platform
  APIs. Native-only crates, FFI, direct filesystem access and APIs missing
  from the installed build require a native release. A compile failure
  stops packaging.
- The signed package limit is 16 MiB. A window gets 64 MiB of linear
  memory and a 4 MiB message limit. Local and cloud keys are read on demand.
  Writes are sent after the guest completes the event. One event can read
  at most 4,096 times and 16 MiB in total. The HTTP bridge bounds responses
  to 768 KiB and buffers streamed responses. A background job gets eight
  synchronous service calls and at most two seconds of sleep. SQL results
  are limited to 4,096 rows and 1 MiB per query. Device permissions and
  linked native capabilities are those of the installed binary.

Review [Apple's software requirements](https://developer.apple.com/app-store/review/guidelines/#software-requirements)
and [Google Play's device and network abuse policy](https://support.google.com/googleplay/android-developer/answer/16559646?hl=en)
for your distribution channel before enabling updates. A signature and
an interpreter give no guarantee of store approval. In particular, Apple
restricts downloaded code that changes app features or functionality.
Keep new features, permissions, native integrations and platform changes
in the regular store release.

## Custom handlers with explicit validation

For control over message validation, scheduling or persistence, enable
`ota` on the app's `prismsdk` dependency and use a `Slot` directly. The
rest of this guide describes that lower-level API. A counter should advance
to the next multiple of its selected step. The installed version always
adds one. The fix needs the count and the step. The text being edited on
the same screen can stay private to the app.

Pick one input and output type per handler. Use ordinary Rust types with
Serde. Here the input is `(count, step)` and the result is `(next, at_limit)`.
The native host validates the result before changing state.

```rust
use prism::ota::{Error, Slot, Target};

type Advance = Slot<(u32, u32), (u32, bool)>;

fn target(public_key: [u8; 32]) -> Target {
    Target {
        application: "dev.prism.counter",
        channel: "internal",
        screen: "counter",
        runtime: "counter-v1",
        schema: 1,
        native_revision: 1,
        public_key,
    }
}

fn advance(logic: &mut Advance, count: u32, step: u32) -> Result<u32, Error> {
    let result = logic.dispatch(&(count, step), |&(n, end)| {
        n >= count && n <= 100 && end == (n == 100)
    })?;
    Ok(match result {
        Some((next, _)) => next,
        None => count.saturating_add(1).min(100), // existing native handler
    })
}
```

Keep `Advance::new(target)` in the entity. Call `advance` from its existing
listener. On error leave the count untouched. A failed call is never
retried automatically. Only the app can change a view, call a device API,
make a payment or write to storage.

Pin the 32-byte Ed25519 public key in the installed app. Separate deployment
channels and use different keys for development and production. Change
`runtime` when the host contract changes and `schema` when the serialized
messages change. Allocate increasing revisions within each target.

## Build and sign a correction

Use a separate Rust library with `crate-type = ["cdylib"]` and a dependency
on `prismsdk-ota` matching the SDK. It needs no UI backend. Export a single
function. A worker can start with fresh memory on every call, so the module
must not rely on globals surviving between messages.

```rust
fn advance((count, step): (u32, u32)) -> (u32, bool) {
    let step = step.clamp(1, 100);
    let next = (count / step).saturating_add(1).saturating_mul(step).min(100);
    (next, next == 100)
}

prism_ota::export!(advance);
```

Build with `cargo build --release --target wasm32-unknown-unknown`.
A trusted publishing tool calls `Target::package` on the result. This example
uses an Ed25519 key pair loaded by a separate release tool using `ring` 0.17.

```rust
fn package(target: prism_ota::Target, wasm: &[u8], key: &ring::signature::Ed25519KeyPair)
    -> Result<Vec<u8>, prism_ota::Error>
{
    target.package(2, wasm, |message| {
        key.sign(message).as_ref().try_into().unwrap()
    })
}
```

Keep the signing key out of the app, source tree and download service.
The signature covers the format, target, revision and complete module.
Test the package with the matching native build before serving it.

## Download and activate

Use a trusted HTTPS endpoint configured by the host. Plain HTTP is limited
to loopback socket addresses for testing. Return the complete
signed package with HTTP 200, or 204 when there is no newer revision. A
304 also leaves the screen unchanged. Redirects fail. A server may use
`highest_revision()` to avoid sending a previously rejected revision.

```rust
# use prism::prelude::*;
# use prism::ota::{Slot, Target};
# struct Counter { logic: Slot<(u32,u32), (u32,bool)> }
# impl Counter {
fn check(&self, cx: &mut Context<Self>, target: Target) {
    let since = self.logic.highest_revision();
    let url = format!("https://updates.example.org/counter?since={since}");
    cx.spawn(async move |entity, cx| {
        match target.check(&cx, url).await {
            Ok(Some(update)) => {
                cx.update_entity(&entity, |screen, _| {
                    if let Err(e) = screen.logic.activate(update) {
                        eprintln!("{e}");
                    }
                });
            }
            Ok(None) => {}
            Err(e) => eprintln!("{e}"),
        }
    }).cancel_on_release();
}
# }
```

The check downloads, authenticates and prepares the module on Prism's
background pool. Activation rechecks the target and revision in case
another check finished first. Schedule it between events or at the next
mount. For a live switch, finish or cancel non-repeatable effects first.

For longer computations, `logic.job(input)` returns a closure for
`cx.background(job)` when an update is active. Each job has isolated
interpreter memory. Return the reply to the entity and call
`logic.finish(reply, validate)`. A late reply from another activation,
even after switching back to the same revision, returns `Error::Stale`.
The app still owns ordering and cancellation within a revision.
See [background work](async.md) for the native pool.

## Recovery and retirement

- Activation starts a trial. The first accepted result confirms it. A trap,
  exhausted execution budget, invalid reply or failed validation restores
  the previous confirmed handler, or native logic if there is none.
  `rollback()` does this explicitly. A host encoding error leaves the active
  version alone.
- For offline recovery, save `checkpoint()` atomically in app-private storage
  after activation **before the first call**, then after confirmation or
  rollback. Serialize writes in order. It contains the last confirmed
  package and highest revision tried. Persist application data separately.
- At launch, read at most `MAX_CHECKPOINT + 1` bytes and call
  `Slot::restore(target, &bytes)` on a worker. It verifies the signature
  again. On a missing or invalid record, start native. The checksum detects
  accidental damage. Protect the record separately if a local rollback or
  deletion must not reset the revision floor.
- When a store build includes the fix, raise `native_revision` to that
  revision. Restoring an older or equal package now selects native logic.
  A higher compatible revision remains eligible.

## Limits of the low-level API

The isolated screen API uses Wasmi to interpret a module of up to 2 MiB with no imports, start function,
JIT or guest threads. Each instance has at most 8 MiB of linear memory.
The input and output each have a 64 KiB JSON limit. The two exports share
a budget of two million fuel units per message. Fuel bounds interpreter
work, and gives no wall-clock or frame-time guarantee. Profile on target
devices and limit concurrent jobs. Keep animation, continuous gestures and
expensive native work in the host.

In the Prism workspace, `mise run test-ota` builds an isolated counter
and a multi-file application. It runs the same native executable through
a login fix over loopback, a faulty update, recovery and an offline launch.
