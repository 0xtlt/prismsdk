//! Entry points linked from the SDK into the application's normal WASI bin.
use super::{Boot, Changes, Command, MAX_FRAME, Output, Values};
use prism_core::{AppInit, Runtime, RuntimeOptions, Storage};
use std::{cell::RefCell, io::Cursor, rc::Rc};

thread_local! {
    static INIT: RefCell<Option<AppInit>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = RefCell::new(vec![0; MAX_FRAME]);
}

pub fn register(init: AppInit) {
    INIT.with_borrow_mut(|slot| {
        assert!(slot.replace(init).is_none());
    });
}

// A successful frame commits only keys changed during that frame. A trap
// never flushes a partially written user preference to the host.
#[derive(Clone, Default)]
struct Store {
    values: Rc<RefCell<Values>>,
    changed: Rc<RefCell<Changes>>,
}

impl Store {
    fn new(values: Values) -> Self {
        Self {
            values: Rc::new(RefCell::new(values)),
            ..Self::default()
        }
    }

    fn refresh(&self, changes: Changes) {
        let mut values = self.values.borrow_mut();
        for (key, value) in changes {
            match value {
                Some(value) => {
                    values.insert(key, value);
                }
                None => {
                    values.remove(&key);
                }
            }
        }
    }
}

impl Storage for Store {
    fn get(&self, key: &str) -> Option<String> {
        self.values.borrow().get(key).cloned()
    }
    fn keys(&self) -> Vec<String> {
        self.values.borrow().keys().cloned().collect()
    }
    fn set(&mut self, key: &str, value: &str) {
        self.values.borrow_mut().insert(key.into(), value.into());
        self.changed
            .borrow_mut()
            .insert(key.into(), Some(value.into()));
    }
    fn remove(&mut self, key: &str) {
        self.values.borrow_mut().remove(key);
        self.changed.borrow_mut().insert(key.into(), None);
    }
}

struct Window {
    runtime: Runtime,
    local: Store,
    cloud: Store,
}

impl Window {
    fn new(boot: Boot) -> Self {
        assert_eq!(boot.sdk, env!("CARGO_PKG_VERSION"));
        let init = INIT
            .with_borrow_mut(Option::take)
            .expect("Application::run");
        let local = Store::new(boot.local);
        let cloud = Store::new(boot.cloud);
        let runtime = Runtime::with_options(
            &init,
            RuntimeOptions {
                path: boot.path,
                platform: Some(boot.platform),
                capabilities: boot.capabilities,
                environment: boot.environment,
                viewport: Some(boot.viewport),
                device_info: Some(boot.device_info),
                storage: Some(Box::new(local.clone())),
                cloud_storage: Some(Box::new(cloud.clone())),
                ..Default::default()
            },
        );
        Self {
            runtime,
            local,
            cloud,
        }
    }
}

fn run(slot: &mut Option<Window>, command: Command, output: &mut Cursor<&mut [u8]>) {
    let frame = match command {
        Command::Boot(boot) => {
            assert!(slot.is_none());
            *slot = Some(Window::new(boot));
            Default::default()
        }
        Command::Work => {
            prism_core::update::run_one_job();
            serde_json::to_writer(output, &()).unwrap();
            return;
        }
        Command::Query(query) => {
            let window = slot.as_mut().unwrap();
            serde_json::to_writer(output, &window.runtime.answer(query)).unwrap();
            return;
        }
        Command::Event {
            event,
            environment,
            cloud,
            reply,
        } => {
            let window = slot.as_mut().unwrap();
            if let Some(environment) = environment {
                window.runtime.app.set_environment(environment);
            }
            window.cloud.refresh(cloud);
            if let Some((id, reply)) = reply {
                prism_http::portable::deliver(id, reply);
            }
            window.runtime.present(event)
        }
    };
    let window = slot.as_mut().unwrap();
    let result = Output {
        frame,
        work_pending: prism_core::update::work_pending(),
        #[cfg(feature = "db")]
        databases: prism_db::update::guest::opened(),
        #[cfg(not(feature = "db"))]
        databases: Vec::new(),
        outgoing: prism_http::portable::take(),
        local: window.local.changed.take(),
        cloud: window.cloud.changed.take(),
    };
    serde_json::to_writer(output, &result).unwrap();
}

// SAFETY: these are the SDK's only two versioned exports. No Rust pointers
// into the host are accepted. Both sides check sizes before accessing bytes.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn prism_app_input_v1(len: u32) -> u32 {
    assert!((1..=MAX_FRAME).contains(&(len as usize)));
    INPUT.with_borrow_mut(|input| {
        input.resize(len as usize, 0);
        input.as_mut_ptr() as u32
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn prism_app_call_v1() -> u64 {
    let command = INPUT.with_borrow(|bytes| serde_json::from_slice(bytes).unwrap());
    OUTPUT.with_borrow_mut(|bytes| {
        let mut dst = Cursor::new(bytes.as_mut_slice());
        WINDOW.with_borrow_mut(|slot| run(slot, command, &mut dst));
        (dst.position() << 32) | (bytes.as_ptr() as u32 as u64)
    })
}
