//! Internal protocol between Prism's installed backend and a portable app.
//!
//! The application runs its ordinary binary entry point once. The SDK keeps
//! that Runtime alive for this window. No user type needs to be serializable.

#[cfg(target_os = "wasi")]
mod guest;
#[cfg(target_os = "wasi")]
pub use guest::register;
#[cfg(not(target_arch = "wasm32"))]
mod cache;
#[cfg(not(target_arch = "wasm32"))]
mod host;
#[cfg(not(target_arch = "wasm32"))]
mod interpreter;
#[cfg(not(target_arch = "wasm32"))]
pub use host::{Config, wrap};

use prism_core::update::{Event, Frame, Query};
use prism_core::{Capabilities, DeviceInfo, Environment, Platform};
use prism_http::{Error as HttpError, Request, Response};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Each call is bounded independently of the size of the application's code.
const MAX_FRAME: usize = 4 * 1024 * 1024;
type Values = BTreeMap<String, String>;
type Changes = BTreeMap<String, Option<String>>;
type Reply = (u64, Result<Response, HttpError>);

#[derive(Serialize, Deserialize)]
struct Boot {
    sdk: String,
    path: String,
    platform: Platform,
    capabilities: Capabilities,
    viewport: (f32, f32),
    device_info: DeviceInfo,
    environment: Environment,
    local: Values,
    cloud: Values,
}

#[derive(Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
enum Command {
    Boot(Boot),
    Event {
        event: Event,
        environment: Option<Environment>,
        cloud: Changes,
        reply: Option<Reply>,
    },
    Query(Query),
    Work,
}

#[derive(Default, Serialize, Deserialize)]
struct Output {
    frame: Frame,
    work_pending: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    databases: Vec<String>,
    outgoing: Vec<(u64, Request)>,
    local: Changes,
    cloud: Changes,
}
