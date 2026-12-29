//! Entry points linked from the SDK into the application's normal WASI bin.
use super::{Boot, Changes, Command, MAX_FRAME, Output};
use prism_core::{AppConfig, AppInit, Runtime, RuntimeOptions, Storage, update::Resources};
use std::{cell::RefCell, io::Cursor, rc::Rc};

thread_local! {
    static INIT: RefCell<Option<(AppInit, AppConfig)>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static INPUT: RefCell<(Vec<u8>, usize)> = RefCell::new((vec![0; MAX_FRAME], 0));
    static OUTPUT: RefCell<Vec<u8>> = RefCell::new(vec![0; MAX_FRAME]);
}

pub fn register(init: AppInit, config: AppConfig) {
    INIT.with_borrow_mut(|slot| {
        assert!(slot.replace((init, config)).is_none());
    });
}

// A successful frame commits only keys changed during that frame. A trap
// never flushes a partially written user preference to the host.
#[derive(Clone, Default)]
struct Store {
    cloud: bool,
    changed: Rc<RefCell<Changes>>,
}

impl Store {
    #[allow(unsafe_code)]
    fn read<T: serde::de::DeserializeOwned>(&self, key: Option<&str>) -> T {
        #[link(wasm_import_module = "prism_v1")]
        unsafe extern "C" {
            fn storage(selector: u32, key: *const u8, len: u32, out: *mut u8) -> u32;
        }
        let selector = u32::from(self.cloud) | (u32::from(key.is_none()) << 1);
        let key = key.unwrap_or_default();
        // The command has been decoded into owned fields. Reuse its input
        // buffer for this read, even for the first read during AppInit.
        INPUT.with_borrow_mut(|(buf, _)| {
            // SAFETY: the installed SDK reads the immutable UTF-8 key, writes
            // up to MAX_FRAME bytes, and never retains either pointer.
            let n = unsafe { storage(selector, key.as_ptr(), key.len() as u32, buf.as_mut_ptr()) };
            serde_json::from_slice(&buf[..n as usize]).expect("storage reply")
        })
    }
}

impl Storage for Store {
    fn get(&self, key: &str) -> Option<String> {
        self.changed
            .borrow()
            .get(key)
            .cloned()
            .unwrap_or_else(|| self.read(Some(key)))
    }
    fn keys(&self) -> Vec<String> {
        let mut keys: std::collections::BTreeSet<String> = self.read(None);
        for (key, value) in self.changed.borrow().iter() {
            if value.is_some() {
                keys.insert(key.clone());
            } else {
                keys.remove(key);
            }
        }
        keys.into_iter().collect()
    }
    fn set(&mut self, key: &str, value: &str) {
        self.changed
            .borrow_mut()
            .insert(key.into(), Some(value.into()));
    }
    fn remove(&mut self, key: &str) {
        self.changed.borrow_mut().insert(key.into(), None);
    }
}

struct Window {
    runtime: Runtime,
    resources: Resources,
    local: Store,
    cloud: Store,
}

impl Window {
    fn new(boot: Boot) -> Self {
        assert_eq!(boot.sdk, env!("CARGO_PKG_VERSION"));
        let (init, config) = INIT
            .with_borrow_mut(Option::take)
            .expect("Application::run");
        let local = Store::default();
        let cloud = Store {
            cloud: true,
            ..Default::default()
        };
        let runtime = Runtime::with_update_options(
            init,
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
            boot.after,
        );
        Self {
            runtime,
            resources: Resources::new(config.embedded_assets),
            local,
            cloud,
        }
    }
}

fn run(slot: &mut Option<Window>, command: Command, output: &mut Cursor<&mut [u8]>) {
    let frame = match command {
        Command::AssetDirectory => {
            INIT.with_borrow(|slot| {
                let (_, config) = slot.as_ref().expect("Application::run");
                serde_json::to_writer(output, &config.assets).unwrap();
            });
            return;
        }
        Command::Boot(boot) => {
            assert!(slot.is_none());
            *slot = Some(Window::new(boot));
            // Keep startup writes and outgoing requests in the application
            // until the first successful event. A trap cannot leak either.
            let initial = Output {
                #[cfg(feature = "db")]
                databases: prism_db::update::guest::opened(),
                ..Output::default()
            };
            serde_json::to_writer(output, &initial).unwrap();
            return;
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
            reply,
        } => {
            let window = slot.as_mut().unwrap();
            if let Some(environment) = environment {
                window.runtime.app.set_environment(environment);
            }
            if let Some((id, reply)) = reply {
                prism_http::portable::deliver(id, reply);
            }
            let mut frame = window.runtime.present(event);
            window
                .resources
                .resolve(&mut frame)
                .expect("resource budget");
            frame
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
    INPUT.with_borrow_mut(|(input, size)| {
        *size = len as usize;
        input.as_mut_ptr() as u32
    })
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn prism_app_call_v1() -> u64 {
    let command = INPUT.with_borrow(|(bytes, len)| serde_json::from_slice(&bytes[..*len]).unwrap());
    OUTPUT.with_borrow_mut(|bytes| {
        let mut dst = Cursor::new(bytes.as_mut_slice());
        WINDOW.with_borrow_mut(|slot| run(slot, command, &mut dst));
        (dst.position() << 32) | (bytes.as_ptr() as u32 as u64)
    })
}
