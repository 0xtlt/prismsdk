# Signed screen updates (experimental)

An over-the-air (OTA) update can change the result of a Rust calculation
while a screen stays mounted. The application still owns the screen, its
state and every side effect. An installed app needs **one native release
with updates enabled** before it can receive a correction.

## Start with one Rust file

Projects from `prism new` already call `logic::advance` in `src/logic.rs`.
Updates are off by default. From the project directory, choose an HTTPS
endpoint you control and a new signing key file outside the workspace.

```sh
prism ota init --url https://updates.example.org/latest --key ../release.der
prism build ios
```

`init` adds `[updates]` to `Prism.toml`, with the endpoint, public key and
`enabled = true`. Back up the private key separately. Only the publisher
needs it. Build the first native version with the Prism CLI and distribute
it through your usual channel. Direct Cargo builds and web builds keep
the ordinary Rust implementation.

To correct the counter, edit the body of `advance` in that same file. Leave
the function signature and all callers in place. For example, to count by
five, use `count.saturating_add(5)`. Run your tests, then build the update.

```sh
prism ota build --revision 1 --key ../release.der
```

Prism generates the WebAssembly library, builds it with the
`wasm32-unknown-unknown` target, signs the result and checks that the
interpreter can load it. The command prints a local `.prism` path. Test the
file with the installed build, then serve it at the configured URL with
HTTP 200. Return 204 when there is no update. Hosting stays under your
control. Use an increasing revision for each new correction.

On launch, Prism restores the last confirmed update and checks the endpoint
on its background pool. The UI can use native logic immediately. A result
already shown stays in app state until the screen recomputes it. The first
call after activation uses the correction. Keep the endpoint accessible
before sign-in if a fix might affect the sign-in screen.

## Bring an existing module

For example, the sign-in screen might show “Retry” when the user cancels.
The native provider can pass just the cancellation status to `src/login.rs`.
A corrected file could look like this.

```rust
pub enum Notice { Cancelled, Retry }

pub fn notice(cancelled: bool) -> Notice {
    if cancelled { Notice::Cancelled } else { Notice::Retry }
}

pub fn retry_delay(attempt: u32, limit: u32) -> u32 {
    attempt.saturating_mul(2).min(limit)
}
```

Replace `mod login;` with `prism::logic!(login);` and call
`login::start_updates(cx);` once at the beginning of the `Application::run`
closure. Keep `prism_build::link_app()` in `build.rs`. Use `--module login`
with `prism ota init` instead of the default `logic`. Calls such as
`login::notice(cancelled)` stay the same. Prism generates the binding for
every public function in the selected file. Private helpers travel with it.

- Use a single self-contained file of pure functions. The CLI accepts
  named inputs and an explicit, owned result. Use booleans, fixed-width
  integers up to 64 bits, `char`, `String`, tuples, `Option`, `Result`,
  `Box`, `Vec` and plain structs or enums declared there. Inputs can also
  use `&str`, `&[T]` or `&T`. Prism derives the codecs. Keep the file
  independent of external crates and platform APIs.
  The compiler checks types. The author still has to keep functions pure.
- Keep passwords, tokens, authorization, network requests and navigation
  effects in the native app. Prefer a small enum the host can act on.
  Decoding a valid enum guarantees its shape. Check business constraints
  separately before taking an action.
- The package is scoped to the project's base bundle ID, flavor, public key,
  module, app version and a digest of function signatures and data types.
  Use the same `--flavor` for native and update builds. Build a fix from
  the released version. Changes to signatures, parameter names or message
  types can require another native build. Adding a platform API always does.
  To retire a fix in the same app version, set `[updates] native_revision`
  to the last revision incorporated in the binary.
- A native call with no active update only checks a flag. Updated calls run
  on the caller's thread and share compiled code across threads. Each gets
  fresh, isolated memory. A failed calculation uses the native body for
  that call and rolls the module back for subsequent calls. Signed code can
  still produce a valid but incorrect answer. Test before rollout.
- Prism saves the trial revision before activation and queues a checkpoint
  after confirmation or rollback in the app's data directory. An interrupted
  trial keeps the previous confirmed code. Without a data directory the
  update lasts only for the process. See [recovery](#recovery-and-retirement)
  and [limits](#limits-and-distribution).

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

## Limits and distribution

Wasmi interprets a module of up to 2 MiB with no imports, start function,
JIT or guest threads. Each instance has at most 8 MiB of linear memory.
The input and output each have a 64 KiB JSON limit. The two exports share
a budget of two million fuel units per message. Fuel bounds interpreter
work, and gives no wall-clock or frame-time guarantee. Profile on target
devices and limit concurrent jobs. Keep animation, continuous gestures and
expensive native work in the host.

This experiment provides no hosted update service, automatic rollout,
platform permission changes or native binary replacement. Distribution
rules still apply to signed and interpreted code. Review
[Apple's software requirements](https://developer.apple.com/app-store/review/guidelines/#software-requirements)
and [Google Play's device and network abuse policy](https://support.google.com/googleplay/android-developer/answer/16559646?hl=en)
before enabling it in a distributed app.

In this repository, `mise run test-ota` builds the Rust example, signs it
with a disposable key and exercises the handoff on a mirrored Prism screen
over loopback. It also builds a login module with the CLI and runs the same
native executable against damaged, incompatible, working and faulty updates,
then restarts it offline.
