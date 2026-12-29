use super::cache::Cache;
use super::interpreter::Instance;
use super::{Boot, Changes, Command, MAX_FRAME, Output, Reply, Values};
use crate::{Error, allowed_endpoint, package::Policy};
use prism_core::update::{Answer, Driver, Event, Frame, Query};
use prism_core::{App, AppInit, Environment, NodeId, Patch, Storage};
use prism_http::{Fetch, Request};
use ring::digest;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub(super) const MAX_APP: usize = 16 * 1024 * 1024;
const MAX_REQUESTS: usize = 32;
const MAX_BODY: u64 = 768 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub url: String,
    pub application: String,
    pub channel: String,
    pub runtime: String,
    pub native_revision: u64,
    pub public_key: [u8; 32],
}

impl Config {
    pub(super) fn policy(&self) -> Policy {
        let mut hash = digest::Context::new(&digest::SHA256);
        hash.update(b"Prism application\x00\x01");
        hash.update(&self.public_key);
        for id in [
            &*self.application,
            &self.channel,
            &self.runtime,
            env!("CARGO_PKG_VERSION"),
        ] {
            hash.update(&(id.len() as u64).to_le_bytes());
            hash.update(id.as_bytes());
        }
        Policy {
            scope: hash.finish(),
            limit: MAX_APP,
            native_revision: self.native_revision,
            public_key: self.public_key,
        }
    }

    pub fn package(
        &self,
        revision: u64,
        wasm: &[u8],
        sign: impl FnOnce(&[u8]) -> [u8; 64],
    ) -> Result<Vec<u8>, Error> {
        let policy = self.policy();
        let packet = policy.package(revision, wasm, sign)?;
        let (_, wasm) = policy.open(&packet)?;
        // Smoke-test the actual entry point and the first paint. No network,
        // device or disk effects of the application are dispatched here.
        let mut vm = Instance::load(wasm)?;
        vm.send::<Output>(Command::Boot(boot(&mut App::new())?))?;
        let first = vm.send::<Output>(Command::Event {
            event: Event::Render,
            environment: None,
            cloud: Changes::default(),
            reply: None,
        })?;
        if !first
            .frame
            .patches
            .iter()
            .any(|p| matches!(p, Patch::SetRoot { .. }))
        {
            return Err(Error::Rejected);
        }
        Ok(packet)
    }
}

// Build tools also call the initializer for metadata. Application::run
// wraps only after handling PRISM_DESCRIBE and only in a native build.
pub fn wrap(native: AppInit) -> AppInit {
    let Some(json) = option_env!("PRISM_OTA_CONFIG") else {
        return native;
    };
    let Ok(config) = serde_json::from_str::<Config>(json) else {
        return native;
    };
    Arc::new(move |app| {
        let Some(data) = app.data_dir() else {
            return native(app);
        };
        let cache = Cache::new(data, config.clone());
        let candidates = cache.candidates().unwrap_or_default();
        activate(app, &cache, native.clone(), candidates.into());
        // Check before authentication. Download, signature verification
        // and atomic persistence happen off the UI thread.
        app.spawn(async move |cx| {
            let _ = cx.background(move || cache.check()).await;
        });
    })
}

fn boot(app: &mut App) -> Result<Boot, Error> {
    Ok(Boot {
        sdk: env!("CARGO_PKG_VERSION").into(),
        path: app.initial_path().into(),
        platform: app.platform(),
        capabilities: app.capabilities(),
        viewport: app.window_size(),
        environment: app.environment().clone(),
        device_info: app.device_info(),
        local: snapshot(app.storage())?,
        cloud: snapshot(app.cloud_storage())?,
    })
}

fn activate(app: &mut App, cache: &Cache, native: AppInit, mut candidates: VecDeque<u64>) {
    while let Some(revision) = candidates.pop_front() {
        let loaded = cache
            .load(revision)
            .and_then(|bytes| Instance::load(&bytes))
            .and_then(|mut vm| {
                let result = vm.send::<Output>(Command::Boot(boot(app)?))?;
                check_databases(app, &result.databases)?;
                #[cfg(feature = "db")]
                vm.set_database_root(app.shared_data_dir());
                Ok((vm, result))
            });
        match loaded {
            Ok((vm, initial)) => {
                app.install_driver(Box::new(Controller {
                    vm: Rc::new(RefCell::new(Some(vm))),
                    events: VecDeque::new(),
                    work_pending: false,
                    initial: Some(initial),
                    environment: app.environment().clone(),
                    native,
                    cache: cache.clone(),
                    revision,
                    candidates,
                    confirmed: false,
                    failed: Rc::default(),
                    mounted: BTreeSet::new(),
                    pending: BTreeSet::new(),
                    replies: Rc::default(),
                }));
                return;
            }
            Err(error) => {
                eprintln!("prism: could not start app update {revision} ({error})");
                let _ = cache.reject(revision);
            }
        }
    }
    native(app);
}

fn check_databases(_app: &App, databases: &[String]) -> Result<(), Error> {
    if databases.is_empty() {
        return Ok(());
    }
    #[cfg(feature = "db")]
    if databases.len() <= 64
        && _app.shared_data_dir().is_some_and(|root| {
            databases
                .iter()
                .all(|db| prism_db::update::approved(root, db))
        })
    {
        return Ok(());
    }
    Err(Error::Rejected)
}

fn snapshot(storage: &mut dyn Storage) -> Result<Values, Error> {
    let mut budget = MAX_FRAME;
    let mut values = Values::new();
    for key in storage.keys() {
        if let Some(value) = storage.get(&key) {
            budget = budget
                .checked_sub(key.len() + value.len() + 6)
                .ok_or(Error::Input)?;
            values.insert(key, value);
        }
    }
    Ok(values)
}

fn commit(storage: &mut dyn Storage, changes: Changes) {
    for (key, value) in changes {
        if let Some(value) = value {
            storage.set(&key, &value);
        } else {
            storage.remove(&key);
        }
    }
}

pub(super) fn bounded_request(
    mut request: Request,
    local: bool,
) -> Result<Request, prism_http::Error> {
    if !allowed_endpoint(&request.url) || !(local || request.url.starts_with("https://")) {
        return Err(prism_http::Error(
            "unsupported app update destination".into(),
        ));
    }
    request.max_body = Some(request.max_body.unwrap_or(MAX_BODY).min(MAX_BODY));
    request.timeout = request.timeout.min(Duration::from_secs(60));
    Ok(if local {
        request
    } else {
        request.public_only()
    })
}

struct Controller {
    vm: Rc<RefCell<Option<Instance>>>,
    events: VecDeque<Event>,
    work_pending: bool,
    initial: Option<Output>,
    environment: Environment,
    native: AppInit,
    cache: Cache,
    revision: u64,
    candidates: VecDeque<u64>,
    confirmed: bool,
    failed: Rc<Cell<bool>>,
    mounted: BTreeSet<NodeId>,
    pending: BTreeSet<u64>,
    replies: Rc<RefCell<VecDeque<Reply>>>,
}

impl Controller {
    fn request(&mut self, app: &mut App, id: u64, request: Request) {
        let replies = self.replies.clone();
        let local = self.cache.config.url.starts_with("http://");
        app.spawn(async move |cx| {
            let result = match bounded_request(request, local) {
                Ok(request) => cx.fetch(request).await,
                Err(error) => Err(error),
            };
            replies.borrow_mut().push_back((id, result));
        });
    }

    fn start_work(&mut self, app: &mut App) {
        let slot = self.vm.clone();
        let failed = self.failed.clone();
        let mut vm = slot.take().expect("idle application");
        let local = self.cache.config.url.starts_with("http://");
        app.spawn(async move |cx| {
            let result = cx
                .background(move || {
                    vm.run_job(local)?;
                    Ok::<_, Error>(vm)
                })
                .await;
            match result {
                Ok(vm) => {
                    slot.replace(Some(vm));
                }
                Err(_) => failed.set(true),
            }
        });
    }

    fn send(&mut self, app: &mut App, event: Event, reply: Option<Reply>) -> Result<Frame, Error> {
        let environment =
            (app.environment() != &self.environment).then(|| app.environment().clone());
        if let Some(env) = &environment {
            self.environment = env.clone();
        }
        let cloud = match &event {
            Event::Cloud(keys) => keys
                .iter()
                .map(|k| (k.clone(), app.cloud_storage().get(k)))
                .collect(),
            _ => Changes::default(),
        };
        let mut output = self
            .vm
            .borrow_mut()
            .as_mut()
            .ok_or(Error::Execution)?
            .send::<Output>(Command::Event {
                event,
                environment,
                cloud,
                reply,
            })?;
        check_databases(app, &output.databases)?;
        if let Some(mut initial) = self.initial.take() {
            initial.local.append(&mut output.local);
            initial.cloud.append(&mut output.cloud);
            initial.outgoing.append(&mut output.outgoing);
            output.local = initial.local;
            output.cloud = initial.cloud;
            output.outgoing = initial.outgoing;
        }
        if self.pending.len() + output.outgoing.len() > MAX_REQUESTS
            || !output
                .outgoing
                .iter()
                .all(|(id, _)| self.pending.insert(*id))
        {
            return Err(Error::Rejected);
        }
        let mut rooted = false;
        for patch in &output.frame.patches {
            match patch {
                Patch::Create { id, .. } => {
                    if !self.mounted.insert(*id) || self.mounted.len() > 65_536 {
                        return Err(Error::Rejected);
                    }
                }
                Patch::SetRoot { id } => {
                    if !self.mounted.contains(id) {
                        return Err(Error::Rejected);
                    }
                    rooted = true;
                }
                Patch::Destroy { id } => {
                    self.mounted.remove(id);
                }
                _ => {}
            }
        }
        if !self.confirmed && rooted {
            self.cache.confirm(self.revision)?;
            self.confirmed = true;
        }
        commit(app.storage(), output.local);
        commit(app.cloud_storage(), output.cloud);
        for (id, request) in output.outgoing {
            self.request(app, id, request);
        }
        self.work_pending = output.work_pending;
        Ok(output.frame)
    }

    fn process(&mut self, app: &mut App, event: Event) -> Result<Frame, Error> {
        if self.failed.get() {
            return Err(Error::Execution);
        }
        if self.vm.borrow().is_none() {
            // Keep the OS event loop free while arbitrary application work
            // owns this window's heap. The next poll drains input in order.
            match event {
                Event::Poll | Event::Headless | Event::Frame(..) => {}
                _ if self.events.len() >= 256 => return Err(Error::Rejected),
                _ => self.events.push_back(event),
            }
            return Ok(Frame {
                has_tasks: true,
                ..Default::default()
            });
        }
        let mut patches = vec![];
        let mut requests = vec![];
        while let Some(queued) = self.events.pop_front() {
            let mut frame = self.send(app, queued, None)?;
            patches.append(&mut frame.patches);
            requests.append(&mut frame.requests);
        }
        while let Some(reply) = { self.replies.borrow_mut().pop_front() } {
            if self.pending.remove(&reply.0) {
                let mut frame = self.send(app, Event::Poll, Some(reply))?;
                patches.append(&mut frame.patches);
                requests.append(&mut frame.requests);
            }
        }
        let mut frame = self.send(app, event, None)?;
        patches.append(&mut frame.patches);
        requests.append(&mut frame.requests);
        frame.patches = patches;
        frame.requests = requests;
        if self.work_pending {
            self.start_work(app);
            frame.has_tasks = true;
        }
        Ok(frame)
    }
}

impl Driver for Controller {
    fn step(&mut self, app: &mut App, event: Event) -> Option<Frame> {
        self.process(app, event)
            .map_err(|error| {
                eprintln!("prism: retiring app update {} ({error})", self.revision);
            })
            .ok()
    }

    fn query(&self, query: Query) -> Answer {
        let mut slot = self.vm.borrow_mut();
        let Some(vm) = slot.as_mut() else {
            return Answer {
                yes: matches!(query, Query::Task(_)),
                ..Default::default()
            };
        };
        vm.send(Command::Query(query)).unwrap_or_else(|_| {
            self.failed.set(true);
            Answer::default()
        })
    }

    fn recover(&mut self, app: &mut App) -> Vec<Patch> {
        let _ = self.cache.reject(self.revision);
        activate(
            app,
            &self.cache,
            self.native.clone(),
            std::mem::take(&mut self.candidates),
        );
        self.mounted
            .iter()
            .rev()
            .map(|&id| Patch::Destroy { id })
            .collect()
    }
}
