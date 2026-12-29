use crate::{Error, MAX_PACKAGE, Prepared, Target, vm::Vm};
use ring::digest::{SHA256, digest};
use serde::{Serialize, de::DeserializeOwned};
use std::marker::PhantomData;
use std::sync::Arc;

// A local record, scoped to this contract and key. The checksum detects
// interrupted writes. The publisher's signature authenticates the module.
const PREFIX: usize = 32 + 8;
const CHECKSUM: usize = 32;

/// Upper bound for a saved checkpoint, in bytes.
pub const MAX_CHECKPOINT: usize = PREFIX + MAX_PACKAGE + CHECKSUM;

/// A pending result from [`Slot::job`]. Only its originating activation
/// can accept it through [`Slot::finish`].
pub struct Reply<O> {
    generation: Arc<()>,
    output: Result<O, Error>,
}

/// One optional replacement for a native handler of `I` messages returning `O`.
/// Views, application state and side effects stay in the native entity.
pub struct Slot<I, O> {
    target: Target,
    highest: u64,
    current: Option<Box<Prepared>>,
    previous: Option<Box<Prepared>>,
    trial: bool,
    types: PhantomData<fn(&I) -> O>,
}

impl<I, O> Slot<I, O> {
    /// Start with the compiled handler. No interpreter is created.
    pub fn new(target: Target) -> Self {
        Self {
            target,
            highest: target.native_revision,
            current: None,
            previous: None,
            trial: false,
            types: PhantomData,
        }
    }

    /// The active update's revision, or the bundled revision in native mode.
    pub fn revision(&self) -> u64 {
        self.current
            .as_deref()
            .map_or(self.target.native_revision, Prepared::revision)
    }

    /// Highest revision tried, including a failed trial. Ask the update
    /// server for anything newer than this to avoid downloading it again.
    pub fn highest_revision(&self) -> u64 {
        self.highest
    }

    /// Whether this activation is still waiting for its first valid result.
    pub fn is_trial(&self) -> bool {
        self.trial
    }

    pub(crate) fn has_update(&self) -> bool {
        self.current.is_some()
    }

    /// Switch at an event boundary. A candidate prepared before another
    /// activation must still be newer. Only a previously successful module
    /// can become a fallback.
    pub fn activate(&mut self, update: Prepared) -> Result<(), Error> {
        if update.target != self.target {
            return Err(Error::Incompatible);
        }
        if update.revision <= self.highest {
            return Err(Error::Stale);
        }
        if !self.trial {
            self.previous = self.current.take();
        }
        self.highest = update.revision;
        self.current = Some(Box::new(update));
        self.trial = true;
        Ok(())
    }

    /// Discard this update and return to the last good one or native logic.
    /// The discarded revision remains ineligible for activation.
    pub fn rollback(&mut self) {
        if self.current.is_some() {
            self.current = self.previous.take();
            self.trial = false;
            if let Some(active) = &mut self.current {
                // A -> B -> A cannot revive a job from the first A.
                active.generation = Arc::new(());
            }
        }
    }

    /// Save only a confirmed package and the highest revision tried.
    /// Write the bytes atomically to trusted local storage after activation
    /// (before the first call), confirmation or rollback. The app persists
    /// its own state separately.
    pub fn checkpoint(&self) -> Vec<u8> {
        self.checkpoint_at(self.highest)
    }

    pub(crate) fn checkpoint_at(&self, highest: u64) -> Vec<u8> {
        let confirmed = if self.trial {
            &self.previous
        } else {
            &self.current
        };
        let mut data = Vec::new();
        data.extend_from_slice(self.target.scope().as_ref());
        data.extend_from_slice(&highest.to_le_bytes());
        if let Some(update) = confirmed {
            data.extend_from_slice(&update.packet);
        }
        data.extend_from_slice(digest(&SHA256, &data).as_ref());
        data
    }

    /// Recheck a local checkpoint on a worker before mounting the screen.
    /// A native build that includes the fix supersedes the cached module.
    /// On error, start with [`Self::new`]. Protect the record against local
    /// deletion or rollback if the revision floor must survive either.
    pub fn restore(target: Target, data: &[u8]) -> Result<Self, Error> {
        if !(PREFIX + CHECKSUM..=MAX_CHECKPOINT).contains(&data.len()) {
            return Err(Error::Checkpoint);
        }
        let (body, checksum) = data.split_at(data.len() - CHECKSUM);
        if digest(&SHA256, body).as_ref() != checksum || &body[..32] != target.scope().as_ref() {
            return Err(Error::Checkpoint);
        }
        let highest = u64::from_le_bytes(body[32..PREFIX].try_into().unwrap());
        let mut slot = Self::new(target);
        slot.highest = highest.max(target.native_revision);
        let packet = &body[PREFIX..];
        if !packet.is_empty() {
            match target.prepare(packet.to_vec()) {
                Ok(update) if update.revision <= highest => slot.current = Some(Box::new(update)),
                Ok(_) => return Err(Error::Checkpoint),
                Err(Error::Stale) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(slot)
    }
}

impl<I: Serialize, O: DeserializeOwned> Slot<I, O> {
    /// Try the active handler, then validate the proposed value before
    /// committing any effects. The first accepted result confirms the update.
    ///
    /// - `Ok(None)` calls for the normal native path. No encoding takes place.
    /// - `Ok(Some(result))` can be applied by the app.
    /// - On an execution failure or rejected result, roll back and return
    ///   the error. The failed event is never replayed. An invalid host input
    ///   fails before the module runs and leaves the active version in place.
    pub fn dispatch(
        &mut self,
        input: &I,
        accept: impl FnOnce(&O) -> bool,
    ) -> Result<Option<O>, Error> {
        let Some(active) = &mut self.current else {
            return Ok(None);
        };
        let output = active.vm.dispatch(input);
        self.accept(output, accept).map(Some)
    }

    /// Prepare a closure for `cx.background(job)`, or return `None` for native
    /// execution. Jobs share compiled code and use independent bounded memories.
    /// The closure owns the input so the screen can keep handling events.
    pub fn job(&self, input: I) -> Option<impl FnOnce() -> Reply<O> + Send + 'static>
    where
        I: Send + 'static,
        O: Send + 'static,
    {
        let run = self.worker()?;
        Some(move || run(&input))
    }

    /// Validate a worker reply like [`Self::dispatch`]. Results from a different
    /// slot or activation are discarded without touching the current handler.
    /// The caller still owns ordering and cancellation within one activation.
    pub fn finish(&mut self, reply: Reply<O>, accept: impl FnOnce(&O) -> bool) -> Result<O, Error> {
        self.finish_as(reply, accept)
    }

    // Generated modules have one signature per function. All of them share
    // the same version, validation and rollback boundary.
    pub(crate) fn worker<A: Serialize, R: DeserializeOwned>(
        &self,
    ) -> Option<impl FnOnce(&A) -> Reply<R> + Send + 'static + use<A, R, I, O>> {
        let active = self.current.as_ref()?;
        let module = active.vm.module.clone();
        let generation = active.generation.clone();
        Some(move |input: &A| Reply {
            generation,
            output: Vm::instantiate(module).and_then(|mut vm| vm.dispatch(input)),
        })
    }

    pub(crate) fn finish_as<R>(
        &mut self,
        reply: Reply<R>,
        accept: impl FnOnce(&R) -> bool,
    ) -> Result<R, Error> {
        if !self
            .current
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(&active.generation, &reply.generation))
        {
            return Err(Error::Stale);
        }
        self.accept(reply.output, accept)
    }

    fn accept<R>(
        &mut self,
        output: Result<R, Error>,
        accept: impl FnOnce(&R) -> bool,
    ) -> Result<R, Error> {
        let output = output.and_then(|value| {
            if accept(&value) {
                Ok(value)
            } else {
                Err(Error::Rejected)
            }
        });
        match output {
            Ok(value) => {
                self.trial = false;
                Ok(value)
            }
            Err(error) => {
                if error != Error::Input {
                    self.rollback();
                }
                Err(error)
            }
        }
    }
}
