# Signed app updates (experimental)

Enable updates once for a Prism project. A correction can change several
screens, private methods, event handlers, async tasks, routes and ordinary
Rust modules together. Keep the existing Cargo project and
`Application::run` entry point. The SDK supplies the update protocol.
Application types need no extra traits or annotations.

To try it before setup, run `prism ota check` in the app directory. This
optional check compiles the app, includes its assets and attempts the first
render in the interpreter. If startup calls an installed method, the CLI
reports that first render needs a device. The check works in CI without
a signing key and leaves `Prism.toml` untouched. Install the `wasm32-wasip1` Rust target
once on machines that check or package fixes (`mise install` in new
projects or `rustup target add wasm32-wasip1`).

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
in the form and edit the next screen. Test the changes as usual.

```sh
prism ota build --revision 1 --key ../release.der
```

The CLI asks Cargo to build the actual application binary, checks the
portable entry point and prints the path to one signed `.prism`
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

## Calling installed Rust methods

An update can change a caller while keeping work that needs the OS in
the installed app. Suppose the shipped version calls `counter.advance(1)`.
The method in another module creates an OS thread.

```rust
struct Counter { count: u32 }

impl Counter {
    fn advance(&mut self, step: u32) -> u32 {
        let current = self.count;
        self.count = std::thread::spawn(move || current + step).join().unwrap();
        self.count
    }
}
```

Change the button label and call `counter.advance(7)` in the update. Keep
`advance` unchanged. The updated caller sends the count and step to the
installed method and receives the return value and the new count. The
thread runs native Rust. The caller waits for the method to finish, just
as it does in the original app. Keep expensive work off the UI thread.

The CLI detects eligible methods when building the native app and when
packaging a fix. It generates Rust under Cargo's target directory and
uses a workspace compiler wrapper for the application's own sources.
There is no new file to maintain or attribute to put on a method.

- Detection covers direct uses of thread operations such as
  `std::thread::spawn`, `scope` and `Builder`, CPU-specific intrinsics and
  dependencies declared for recognized native Cargo targets, including
  `cfg(not(target_arch = "wasm32"))`. A dependency declared unconditionally
  must still compile for WASI. Detection uses Rust syntax and common import
  aliases. Macro-generated items, arbitrary FFI and indirect calls cannot
  always be inferred.
- The boundary supports ordinary synchronous functions, inherent methods
  and methods in concrete trait implementations. A call to
  `Login::submit(&mut form, step)` still uses the installed trait method
  even if `Form` has an inherent method named `submit` too. A detected
  native operation in a generic implementation stops the portable build
  with a diagnostic. Transferable values include numbers, strings,
  borrowed text and slices, vectors, options, results and plain
  receiver fields.
  Simple structs declared in the same module can be arguments, receivers
  and results, including `Result<Profile, String>`. The CLI transfers their
  fields without adding traits to application types. Native handles,
  entity references and arbitrary closures cannot cross this boundary.
  A portable async handler can call a supported synchronous method.
- Each method import identifies its source location, signature, receiver
  fields and implementation. Moving or editing that implementation can
  require a native release. A helper called by native code also runs its
  installed version. The identifier cannot detect every change to a helper,
  a linked library or a build setting. Build fixes from the release branch.
- The CLI checks required methods against the local native build record
  under the OTA output directory when available. It prefers a distribution
  build over a development run. A clean publishing machine can lack this
  record. The device always verifies its own linked methods before starting
  the update. A missing or mismatched method triggers fallback.

Treat every registered operation, even a private method, as callable by
a signed update. Review the methods printed during the native build and
validate their inputs. Native code runs with the app's permissions and
is outside the interpreter's execution budget. Calls are synchronous
and limited to 32 per event or background job and 256 KiB in each
direction per call. Native side effects persist through rollback.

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
The first render check doesn't exercise later handlers or device services.
A signed update with a logic error can render successfully. Test the exact
artifact on an installed build before making it available to users.

## What can travel in a package

- Cargo targets `wasm32-wasip1`. The app's modules, portable dependencies,
  generated translations and data included in Rust travel together. Use
  `cx.platform()` to select behavior for the device at runtime. A Rust
  `#[cfg(target_os = "ios")]` block only compiles in the native iOS build.
- The CLI includes pictures and runtime font files from the app's
  `Application::assets` directory, including subdirectories. Keep it
  inside the app folder. Supported extensions are PNG, JPG, JPEG, GIF,
  WebP, AVIF, HEIC, BMP, TTF, OTF, WOFF and WOFF2. Decoding depends on the
  device. Hidden files and symlinks are skipped. Use `--code-only` to
  leave that directory out and keep the installed files. Assets compiled
  into Rust still travel with the app and take precedence. Other native
  resources must already be installed.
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

## Test before release

1. Install the enabled native build and reproduce the original bug.
2. Serve the signed fix and keep using that build until the download finishes.
   Close it completely. Start it again without reinstalling.
3. Exercise the corrected flow and cold-start again offline. Test a failed
   revision in a separate channel and verify that the previous app returns.

In the Prism workspace, `mise run test-ota` automates a multi-file login
repair against an installed executable and a loopback server. It covers
private and trait methods that launch threads, a target-specific dependency,
a native CPU vector type, an image added after installation, signatures,
incompatible methods and schemas, stale revisions and recovery.

For isolated computations with an explicit input and output contract,
see the separate [custom handler API](ota-handlers.md). Project-level
updates require no handler registrations.
