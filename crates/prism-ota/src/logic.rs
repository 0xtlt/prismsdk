//! Runtime for a generated, stateless module. Only the signer and the
//! installed application can select code. The module gets values, no host API.

use crate::{Error, MAX_CHECKPOINT, Slot, Target};
use prism_core::App;
use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

struct State {
    slot: Slot<(), ()>,
    path: Option<PathBuf>,
    // While persisting the trial floor the last confirmed module can
    // still serve calls, and even roll back. Never save a lower floor.
    pending: u64,
}

/// One instance per generated native module, shared by windows and workers.
#[derive(Default)]
pub struct Logic {
    started: AtomicBool,
    active: AtomicBool,
    state: OnceLock<Mutex<State>>,
    writer: Mutex<()>,
}

impl Logic {
    /// Create a module with a native implementation and no interpreter.
    pub const fn new() -> Self {
        Self {
            started: AtomicBool::new(false),
            active: AtomicBool::new(false),
            state: OnceLock::new(),
            writer: Mutex::new(()),
        }
    }

    /// Restore the last good revision and check once at app launch.
    pub fn start(&'static self, app: &mut App, target: Target, url: &'static str) {
        // Packaging can run an app on the build host to query its metadata.
        if std::env::var_os("PRISM_DESCRIBE").is_some() || self.started.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let path = app.data_dir().map(|dir| {
            let hash = target.scope();
            let id: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
            dir.join("prism-ota").join(id)
        });
        app.spawn(async move |cx| {
            let state = cx.background(move || State::load(target, path)).await;
            let restored = state.slot.revision() > target.native_revision;
            let highest = state.slot.highest_revision();
            let state = self.state.get_or_init(|| Mutex::new(state));
            if restored {
                self.active.store(true, Ordering::Release);
                cx.update(App::refresh);
            }
            let update = match target.check_after(&cx, url, highest).await {
                Ok(Some(update)) => update,
                Ok(None) | Err(Error::Stale) => return,
                Err(error) => {
                    eprintln!("prism: {error}");
                    return;
                }
            };
            // Write the floor before a trial can run, even if the process
            // dies on its first call. Disk I/O never holds the slot lock.
            state.lock().unwrap().pending = update.revision();
            if let Err(error) = cx.background(move || self.save()).await {
                eprintln!("prism: could not save OTA trial: {error}");
                return;
            }
            let activated = {
                let mut state = state.lock().unwrap();
                let ok = state.slot.activate(update).is_ok();
                if ok {
                    self.active.store(true, Ordering::Release);
                }
                ok
            };
            if activated {
                cx.update(App::refresh);
            }
        });
    }

    /// Only pure functions use this path. An unavailable or failed update
    /// lets the original Rust body run with its arguments still owned.
    pub fn call<I: Serialize, O: DeserializeOwned>(&'static self, input: &I) -> Option<O> {
        // The native path does not lock, allocate, serialize or enter a VM.
        if !self.active.load(Ordering::Acquire) {
            return None;
        }
        let state = self.state.get()?;
        let run = state.lock().unwrap().slot.worker()?;
        // Never hold the mutex across a call. Parallel workers share only
        // compiled code and cannot see one another's arguments or globals.
        let reply = run(input);
        let mut state = state.lock().unwrap();
        let slot = &mut state.slot;
        let before = (slot.revision(), slot.is_trial());
        let result = slot.finish_as(reply, |_| true);
        let changed = before != (slot.revision(), slot.is_trial());
        if changed && !slot.has_update() {
            self.active.store(false, Ordering::Release);
        }
        drop(state);
        if changed {
            prism_core::run_in_background(move || {
                if let Err(error) = self.save() {
                    eprintln!("prism: could not save OTA checkpoint: {error}");
                }
            });
        }
        if let Err(error) = result {
            eprintln!("prism: {error}");
        }
        result.ok()
    }

    // Take the snapshot *after* serializing writers. An older queued job
    // cannot overwrite a newer rollback, even when the pool runs it last.
    fn save(&self) -> io::Result<()> {
        let _writer = self.writer.lock().unwrap();
        let state = self.state.get().unwrap().lock().unwrap();
        let Some(path) = state.path.clone() else {
            return Ok(());
        };
        let data = state
            .slot
            .checkpoint_at(state.pending.max(state.slot.highest_revision()));
        drop(state);
        write_checkpoint(&path, &data)
    }
}

impl State {
    fn load(target: Target, path: Option<PathBuf>) -> Self {
        let slot = path
            .as_deref()
            .and_then(|path| {
                let mut data = Vec::new();
                fs::File::open(path)
                    .ok()?
                    .take(MAX_CHECKPOINT as u64 + 1)
                    .read_to_end(&mut data)
                    .ok()?;
                Slot::restore(target, &data).ok()
            })
            .unwrap_or_else(|| Slot::new(target));
        Self {
            slot,
            path,
            pending: 0,
        }
    }
}

fn write_checkpoint(path: &Path, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
