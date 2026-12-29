//! Experimental signed application updates for Prism.
//!
//! The project flow uses `prism ota init` and `prism ota build`. The
//! lower-level screen API accepts isolated, host-validated computations.
//! See the [guide](https://prismsdk.dev/guide/ota.html).

#![warn(missing_docs)]
#![deny(unsafe_code)]

#[cfg(all(feature = "app", any(target_os = "wasi", not(target_arch = "wasm32"))))]
#[doc(hidden)]
pub mod app;

/// Maximum encoded input or output of a single call, in bytes.
pub const MAX_MESSAGE: usize = 64 * 1024;

#[cfg(not(target_arch = "wasm32"))]
mod package;
#[cfg(not(target_arch = "wasm32"))]
mod slot;
#[cfg(not(target_arch = "wasm32"))]
mod vm;
#[cfg(not(target_arch = "wasm32"))]
pub use package::{Error, MAX_PACKAGE, Prepared, Target, allowed_endpoint};
#[cfg(not(target_arch = "wasm32"))]
pub use slot::{MAX_CHECKPOINT, Reply, Slot};

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub use serde_json;

/// Export one Rust function as a screen update in a WebAssembly cdylib.
/// Its input must implement `DeserializeOwned`, its output `Serialize`.
/// Use the same message types on both sides. A module may be discarded
/// between calls, so keep the authoritative state in the app.
///
/// ```ignore
/// fn next(count: u32) -> u32 {
///     count.saturating_add(1).min(100)
/// }
/// prism_ota::export!(next);
/// ```
#[macro_export]
macro_rules! export {
    ($handler:path) => {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            // Fixed buffers remain valid between calls. No Rust pointers
            // from the host or allocator ownership cross the boundary.
            ::std::thread_local! {
                static INPUT: ::std::cell::RefCell<Vec<u8>> =
                    ::std::cell::RefCell::new(vec![0; $crate::MAX_MESSAGE]);
                static OUTPUT: ::std::cell::RefCell<Vec<u8>> =
                    ::std::cell::RefCell::new(vec![0; $crate::MAX_MESSAGE]);
            }

            // SAFETY: the cdylib exports this single, versioned pair of symbols.
            #[unsafe(no_mangle)]
            pub extern "C" fn prism_ota_input_v1() -> u32 {
                INPUT.with_borrow_mut(|bytes| bytes.as_mut_ptr() as u32)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn prism_ota_call_v1(len: u32) -> u64 {
                let input = INPUT.with_borrow(|bytes| {
                    $crate::serde_json::from_slice(&bytes[..len as usize]).unwrap()
                });
                let result = $handler(input);
                OUTPUT.with_borrow_mut(|bytes| {
                    let mut dst = ::std::io::Cursor::new(bytes.as_mut_slice());
                    $crate::serde_json::to_writer(&mut dst, &result).unwrap();
                    (dst.position() << 32) | (bytes.as_ptr() as u32 as u64)
                })
            }
        };
    };
}
