//! Internal boundary between the native backend and a portable Prism Runtime.
//!
//! The application, its closures, futures and entities all stay on one side.
//! Only values a platform backend already handles cross the boundary.

#![allow(missing_docs)]

use crate::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
mod assets;
pub use assets::{Resources, supports_asset};

#[cfg(target_os = "wasi")]
pub fn work_pending() -> bool {
    crate::task::pool::pending()
}
#[cfg(target_os = "wasi")]
pub fn run_one_job() {
    crate::task::pool::run()
}

#[derive(Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum Event {
    Render,
    Poll,
    Headless,
    Ui(UiEvent),
    Link(String),
    Viewport(f32, f32),
    Metrics(f32, f32, Edges, f32),
    Chrome(bool, Option<WindowControls>),
    DeviceInfo(DeviceInfo),
    Capabilities(Capabilities),
    Lifecycle(Lifecycle),
    NativeFrames(bool),
    Frame(Duration, Duration),
    Cloud(Vec<String>),
    DeviceReply(u64, Result<DeviceValue, DeviceError>),
    DeviceEvent(u64, DeviceEvent),
    Notification(NotificationResponse, Option<String>),
    PushRegistered(Result<PushSubscription, DeviceError>),
    PushReceived(PushMessage, bool),
    ActivityToken(ActivityPushToken),
    CarConnected(bool),
    CarBack(usize),
    CarSelect(u64),
    BackgroundPush(PushMessage),
    BackgroundTask(String),
    WidgetAction(WidgetAction),
    RefreshWidget(String),
    Cancel(u64),
}

#[derive(Serialize, Deserialize)]
pub enum Query {
    Named(String),
    Group(NodeId),
    Fields(NodeId),
    Across(NodeId),
    Key(Option<NodeId>, String, Option<CaretEdges>),
    KeyEvent(Option<NodeId>, KeyEvent),
    Task(u64),
}

#[derive(Default, Serialize, Deserialize)]
pub struct Answer {
    pub id: Option<u64>,
    pub fields: Vec<NodeId>,
    pub yes: bool,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Frame {
    pub patches: Vec<Patch>,
    pub requests: Vec<PlatformRequest>,
    pub timer: Option<Duration>,
    pub wants_frames: bool,
    pub has_tasks: bool,
    pub wants_background_time: bool,
    pub renders: usize,
    pub task: Option<u64>,
}

impl Runtime {
    // A replacement window continues after all ids given to the OS. Late
    // callbacks from a retired revision must not target its successor.
    #[cfg(target_os = "wasi")]
    pub fn with_update_options(init: AppInit, options: RuntimeOptions, after: u64) -> Self {
        let init: AppInit = Arc::new(move |app| {
            app.device.next_id = after;
            init(app);
        });
        let mut runtime = Self::with_options(&init, options);
        runtime.reconciler.next_id = after;
        runtime
    }

    #[doc(hidden)]
    pub fn answer(&mut self, query: Query) -> Answer {
        let mut answer = Answer::default();
        match query {
            Query::Named(name) => answer.id = self.node_named(&name),
            Query::Group(field) => answer.id = self.selection_group(field),
            Query::Fields(group) => answer.fields = self.selection_group_fields(group),
            Query::Across(field) => answer.yes = self.takes_text_across(field),
            Query::Key(id, key, edges) => answer.yes = self.consumes_key(id, &key, edges),
            Query::KeyEvent(id, event) => answer.yes = self.consumes_key_event(id, &event),
            Query::Task(id) => answer.yes = self.is_task_running(id),
        }
        answer
    }

    #[doc(hidden)]
    pub fn present(&mut self, event: Event) -> Frame {
        let mut task = None;
        let patches = match event {
            Event::Render => self.render(),
            Event::Poll => self.poll(),
            Event::Ui(event) => self.dispatch(event),
            Event::Link(path) => self.open_link(&path),
            Event::Viewport(w, h) => self.set_viewport(w, h),
            Event::Metrics(w, h, safe, scale) => self.set_window_metrics(w, h, safe, scale),
            Event::Chrome(fullscreen, controls) => self.set_window_chrome(fullscreen, controls),
            Event::DeviceInfo(info) => self.set_device_info(info),
            Event::Capabilities(caps) => self.set_capabilities(caps),
            Event::Lifecycle(phase) => self.set_lifecycle(phase),
            Event::Frame(age, interval) => {
                let now = Instant::now();
                let timestamp = now.checked_sub(age).unwrap_or(now);
                self.frame(timestamp, timestamp + interval)
            }
            Event::Cloud(keys) => self.cloud_changed(&keys),
            Event::DeviceReply(id, result) => self.device_reply(id, result),
            Event::DeviceEvent(id, event) => self.device_event(id, event),
            Event::Notification(response, link) => self.notification_response(response, link),
            Event::PushRegistered(result) => self.push_registered(result),
            Event::PushReceived(push, display) => self.push_received(push, display),
            Event::ActivityToken(token) => self.activity_push_token(token),
            Event::CarConnected(connected) => self.car_connected(connected),
            Event::CarBack(depth) => self.car_back(depth),
            Event::CarSelect(id) => self.car_select(id),
            other => {
                match other {
                    Event::NativeFrames(native) => self.set_native_frames(native),
                    Event::Headless => self.poll_headless(),
                    Event::BackgroundPush(push) => task = self.run_background_push(push),
                    Event::BackgroundTask(id) => task = self.run_background_task(&id),
                    Event::WidgetAction(action) => task = Some(self.run_widget_action(action)),
                    Event::RefreshWidget(kind) => task = self.refresh_widget(&kind),
                    Event::Cancel(id) => self.cancel_task(id),
                    _ => unreachable!(),
                }
                Vec::new()
            }
        };
        Frame {
            patches,
            requests: self.take_requests(),
            timer: if self.app.executor.has_ready() {
                Some(Duration::ZERO)
            } else {
                self.next_timer()
                    .map(|t| t.saturating_duration_since(Instant::now()))
            },
            wants_frames: self.wants_frames(),
            has_tasks: self.has_tasks(),
            wants_background_time: self.wants_background_time(),
            renders: self.last_render_count(),
            task,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub trait Driver {
    fn step(&mut self, app: &mut App, event: Event) -> Option<Frame>;
    fn query(&self, query: Query) -> Answer;
    fn recover(&mut self, app: &mut App) -> Vec<Patch>;
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Session {
    pub driver: Box<dyn Driver>,
    pub frame: Frame,
    pub deadline: Option<Instant>,
    streams: std::collections::BTreeSet<u64>,
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    pub fn update_id_floor(&self) -> u64 {
        self.device.next_id
    }

    pub fn update_storage(&self, cloud: bool) -> &dyn Storage {
        if cloud {
            &*self.cloud.store
        } else {
            &*self.storage
        }
    }

    #[doc(hidden)]
    pub fn install_driver(&mut self, driver: Box<dyn Driver>) {
        self.update = Some(Box::new(Session {
            driver,
            frame: Frame::default(),
            deadline: None,
            streams: Default::default(),
        }));
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Runtime {
    pub(crate) fn forward(&mut self, event: Event) -> Frame {
        let mut session = self.app.update.take().expect("installed driver");
        let silent = matches!(
            event,
            Event::NativeFrames(_)
                | Event::Headless
                | Event::Cancel(_)
                | Event::BackgroundPush(_)
                | Event::BackgroundTask(_)
                | Event::WidgetAction(_)
                | Event::RefreshWidget(_)
        );
        task::poll_tasks(&mut self.app);
        let mut result = if let Some(mut frame) = session.driver.step(&mut self.app, event) {
            for patch in &frame.patches {
                if let Patch::Create { id, .. } = patch {
                    self.reconciler.next_id = self.reconciler.next_id.max(*id);
                }
            }
            for request in &frame.requests {
                if let PlatformRequest::Device { id, call } = request {
                    self.app.device.next_id = self.app.device.next_id.max(*id);
                    match call {
                        DeviceCall::WatchLocation(_)
                        | DeviceCall::WatchMotion(_)
                        | DeviceCall::WatchEntitlements => {
                            session.streams.insert(*id);
                        }
                        DeviceCall::StopWatch => {
                            session.streams.remove(id);
                        }
                        _ => {}
                    }
                }
            }
            session.deadline = frame.timer.and_then(|d| Instant::now().checked_add(d));
            let result = Frame {
                patches: std::mem::take(&mut frame.patches),
                task: frame.task,
                ..Frame::default()
            };
            session.frame.requests.append(&mut frame.requests);
            frame.requests = std::mem::take(&mut session.frame.requests);
            session.frame = frame;
            self.app.update = Some(session);
            // Only drain host completions *before* a step. Polling here
            // could consume the last wake and leave a completed HTTP
            // reply in the driver's inbox until the next user action.
            result
        } else {
            // A failing event may already have initiated a side effect. Never
            // replay it against the native application.
            self.app.device.next_id = self.app.device.next_id.max(self.reconciler.next_id);
            self.app
                .surfaces
                .requests
                .extend(
                    session
                        .streams
                        .into_iter()
                        .map(|id| PlatformRequest::Device {
                            id,
                            call: DeviceCall::StopWatch,
                        }),
                );
            let mut patches = std::mem::take(&mut self.deferred_patches);
            patches.extend(session.driver.recover(&mut self.app));
            patches.extend(self.render());
            Frame {
                patches,
                ..Frame::default()
            }
        };
        // Methods like set_native_frames don't return patches. Preserve any
        // queued UI work or recovery paint for the next visible commit.
        if silent {
            self.deferred_patches.append(&mut result.patches);
        } else {
            result.patches = self.with_deferred(result.patches);
        }
        result
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_reply_ready_during_the_last_render_reaches_the_app_without_another_click() {
    struct Immediate(std::rc::Rc<std::cell::Cell<bool>>);
    impl Driver for Immediate {
        fn step(&mut self, app: &mut App, event: Event) -> Option<Frame> {
            let mut frame = Frame::default();
            match event {
                Event::Render => {
                    let ready = self.0.clone();
                    app.spawn(async move |_| ready.set(true));
                }
                Event::Poll if self.0.replace(false) => {
                    frame.patches.push(Patch::SetText {
                        id: 1,
                        text: "Bienvenue".into(),
                    });
                }
                _ => {}
            }
            Some(frame)
        }
        fn query(&self, _: Query) -> Answer {
            Answer::default()
        }
        fn recover(&mut self, _: &mut App) -> Vec<Patch> {
            unreachable!()
        }
    }
    let init: AppInit = std::sync::Arc::new(|app| {
        app.install_driver(Box::new(Immediate(Default::default())));
    });
    let mut runtime = Runtime::new(&init);
    let patches = runtime.render_settled(Duration::from_secs(2));
    assert!(matches!(patches.as_slice(), [Patch::SetText { text, .. }] if text == "Bienvenue"));
    assert!(runtime.poll().is_empty());
}

// The host enables this port only when running a queued job on its worker.
// Memory belongs to this instance. Never pass an application/host pointer.
#[cfg(target_os = "wasi")]
pub fn worker_call<T: serde::de::DeserializeOwned>(
    kind: u32,
    request: &impl Serialize,
) -> Option<T> {
    #[link(wasm_import_module = "prism_v1")]
    unsafe extern "C" {
        fn worker(kind: u32, input: *const u8, len: u32, output: *mut u8, capacity: u32) -> u32;
    }
    const MAX: usize = 4 * 1024 * 1024;
    let input = serde_json::to_vec(request).ok()?;
    if input.len() > MAX {
        return None;
    }
    let mut output = vec![0; MAX];
    // SAFETY: the installed SDK reads the immutable input and writes at
    // most capacity bytes to the other allocation during this call. Neither
    // pointer is retained. The host checks both ranges in linear memory.
    let len = unsafe {
        worker(
            kind,
            input.as_ptr(),
            input.len() as u32,
            output.as_mut_ptr(),
            MAX as u32,
        )
    };
    serde_json::from_slice(output.get(..len as usize)?).ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn silent_failure_stops_streams_and_paints_the_fallback_with_fresh_ids() {
    struct Native;
    impl Render for Native {
        fn render(&mut self, _: &mut Context<Self>) -> impl IntoElement {
            text("Original app")
        }
    }
    struct Trial;
    impl Driver for Trial {
        fn step(&mut self, _: &mut App, event: Event) -> Option<Frame> {
            match event {
                Event::Render => Some(Frame {
                    patches: vec![
                        Patch::Create {
                            id: 42,
                            kind: NodeKind::Text,
                        },
                        Patch::SetRoot { id: 42 },
                    ],
                    requests: vec![PlatformRequest::Device {
                        id: 9,
                        call: DeviceCall::WatchLocation(Accuracy::Balanced),
                    }],
                    ..Default::default()
                }),
                Event::NativeFrames(true) => None,
                _ => unreachable!(),
            }
        }
        fn query(&self, _: Query) -> Answer {
            Answer::default()
        }
        fn recover(&mut self, app: &mut App) -> Vec<Patch> {
            let root = app.new_entity(|_| Native);
            app.set_root(root);
            app.watch_location(Accuracy::Balanced, |_, _| {});
            vec![Patch::Destroy { id: 42 }]
        }
    }
    let init: AppInit = Arc::new(|app| app.install_driver(Box::new(Trial)));
    let mut runtime = Runtime::new(&init);
    runtime.render();
    runtime.take_requests();
    runtime.set_native_frames(true);
    assert!(runtime.next_timer().is_some_and(|t| t <= Instant::now()));
    let changes = runtime.poll();
    assert!(matches!(changes.first(), Some(Patch::Destroy { id: 42 })));
    assert!(
        changes
            .iter()
            .any(|p| matches!(p, Patch::SetRoot { id } if *id > 42))
    );
    assert!(
        changes
            .iter()
            .any(|p| matches!(p, Patch::SetText { text, .. } if text == "Original app"))
    );
    let requests = runtime.take_requests();
    assert!(matches!(requests.as_slice(), [
        PlatformRequest::Device { id: 9, call: DeviceCall::StopWatch },
        PlatformRequest::Device { id, call: DeviceCall::WatchLocation(_) },
    ] if *id > 9));
    assert!(runtime.poll().is_empty());
}
