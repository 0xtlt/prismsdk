# Signed screen updates (experimental)

An over-the-air (OTA) update can correct one Rust handler while its screen
stays mounted. For example, a counter should advance to the next multiple
of the selected step. The installed version always adds one. The fix needs
the count and the step. The text being edited on the same screen can stay
private to the app.

Enable `ota` on the app's `prismsdk` dependency. Existing apps have to ship
a build that opts in first. With the feature off there is no interpreter
dependency. With it on, each `Slot` starts native, without allocating an
interpreter, performing I/O or encoding messages.

## Keep state and effects in the app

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
over loopback. It also checks parallel work, rollback, offline recovery and
retirement by a newer native build.
