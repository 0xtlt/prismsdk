use crate::vm::Vm;
use prism_core::{AsyncApp, Background};
use prism_http::{Redirects, Request};
use ring::{digest, signature};
use std::fmt;
use std::sync::Arc;

// Ed25519 signs the exact bytes preceding the signature. The digest binds
// this update to the application's message contract.
const DOMAIN: &[u8] = b"Prism OTA\x00\x01";
const HEADER: usize = DOMAIN.len() + 32 + 8;
const SIGNATURE: usize = 64;
pub(crate) const OVERHEAD: usize = HEADER + SIGNATURE;

/// Upper bound for an entire signed download. Apply it while reading the body.
pub const MAX_PACKAGE: usize = OVERHEAD + 2 * 1024 * 1024;

/// The identity and trust policy compiled into the app for one screen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    /// Application identifier, including the flavor where relevant.
    pub application: &'static str,
    /// Deployment channel, for example `"internal"`.
    pub channel: &'static str,
    /// The logical name of the handler being updated.
    pub screen: &'static str,
    /// Compatibility identifier. Change it when the host contract changes.
    pub runtime: &'static str,
    /// Version of the input and result types understood by the app.
    pub schema: u32,
    /// Revision incorporated in the installed binary. Older fixes are retired.
    pub native_revision: u64,
    /// Pinned Ed25519 verification key supplied by the app.
    pub public_key: [u8; 32],
}

/// A verified module ready to activate. May move from a worker to the UI
/// thread. Only the matching screen can activate it.
pub struct Prepared {
    pub(crate) target: Target,
    pub(crate) revision: u64,
    pub(crate) packet: Vec<u8>,
    pub(crate) vm: Vm,
    pub(crate) generation: Arc<()>,
}

impl Prepared {
    /// Revision covered by the publisher's signature.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// A rejected update or message. No error contains application data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// Fetching the update failed or the server returned an unexpected status.
    Download,
    /// Malformed, truncated or oversize package.
    Package,
    /// The signature does not match the key embedded in the app.
    Signature,
    /// The package is for another application, screen, channel or contract.
    Incompatible,
    /// A superseded revision or a late reply from an old activation.
    Stale,
    /// Unsupported module, imports, memory requirements or exports.
    Module,
    /// The host could not encode this input within its budget.
    Input,
    /// Guest execution failed, exceeded its budget or returned invalid data.
    Execution,
    /// The host rejected the proposed result.
    Rejected,
    /// Invalid or incompatible local checkpoint.
    Checkpoint,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Download => "could not download OTA package",
            Self::Package => "invalid OTA package",
            Self::Signature => "invalid OTA signature",
            Self::Incompatible => "incompatible OTA target",
            Self::Stale => "superseded OTA revision or reply",
            Self::Module => "unsupported OTA module",
            Self::Input => "invalid or oversized OTA input",
            Self::Execution => "OTA execution or decoding failed",
            Self::Rejected => "OTA result rejected by the host",
            Self::Checkpoint => "invalid OTA checkpoint",
        })
    }
}

impl std::error::Error for Error {}

impl Target {
    /// Check an app-configured endpoint on Prism's background pool.
    /// A 200 response carries a signed package, 204 or 304 means no update.
    /// Use a trusted HTTPS URL. Plain HTTP is limited to loopback socket
    /// addresses for local tests. Redirects are disabled and the response
    /// is bounded even if the server doesn't send a content length.
    pub fn check(
        self,
        cx: &AsyncApp,
        url: impl Into<String>,
    ) -> Background<Result<Option<Prepared>, Error>> {
        let url = url.into();
        cx.background(move || {
            if !allowed_endpoint(&url) {
                return Err(Error::Download);
            }
            let response = Request::get(url)
                .max_body(MAX_PACKAGE as u64)
                .redirects(Redirects::None)
                .send_blocking()
                .map_err(|_| Error::Download)?;
            match response.status {
                200 => self.prepare(response.body).map(Some),
                204 | 304 => Ok(None),
                _ => Err(Error::Download),
            }
        })
    }

    // All variable-length fields are length-prefixed. The native revision
    // is a local floor, so a newer compatible fix can span several builds.
    pub(crate) fn scope(&self) -> digest::Digest {
        let mut h = digest::Context::new(&digest::SHA256);
        h.update(DOMAIN);
        h.update(&self.public_key);
        for id in [self.application, self.channel, self.screen, self.runtime] {
            h.update(&(id.len() as u64).to_le_bytes());
            h.update(id.as_bytes());
        }
        h.update(&self.schema.to_le_bytes());
        h.finish()
    }

    /// Build a package offline. `sign` signs exactly the supplied bytes with
    /// the publisher's Ed25519 key. Keep that key outside the installed app.
    /// The signature is checked against this target before returning.
    pub fn package(
        &self,
        revision: u64,
        wasm: &[u8],
        sign: impl FnOnce(&[u8]) -> [u8; SIGNATURE],
    ) -> Result<Vec<u8>, Error> {
        self.policy().package(revision, wasm, sign)
    }

    fn policy(&self) -> Policy {
        Policy {
            scope: self.scope(),
            native_revision: self.native_revision,
            public_key: self.public_key,
            limit: MAX_PACKAGE,
        }
    }

    pub(crate) fn verify(&self, packet: &[u8]) -> Result<u64, Error> {
        self.policy().verify(packet)
    }

    /// Verify the package, then prepare a bounded interpreter. Do this on a
    /// background worker. The live screen is untouched until `Slot::activate`.
    pub fn prepare(&self, packet: Vec<u8>) -> Result<Prepared, Error> {
        let revision = self.verify(&packet)?;
        if revision <= self.native_revision {
            return Err(Error::Stale);
        }
        let vm = Vm::load(&packet[HEADER..packet.len() - SIGNATURE])?;
        Ok(Prepared {
            target: *self,
            revision,
            packet,
            vm,
            generation: Arc::new(()),
        })
    }
}

/// Shared framing. A screen and an application have disjoint scopes and
/// independently enforced size limits.
pub(crate) struct Policy {
    pub scope: digest::Digest,
    pub native_revision: u64,
    pub public_key: [u8; 32],
    pub limit: usize,
}

impl Policy {
    pub(crate) fn package(
        &self,
        revision: u64,
        wasm: &[u8],
        sign: impl FnOnce(&[u8]) -> [u8; SIGNATURE],
    ) -> Result<Vec<u8>, Error> {
        if wasm.is_empty() || wasm.len() > self.limit - OVERHEAD {
            return Err(Error::Package);
        }
        if revision <= self.native_revision {
            return Err(Error::Stale);
        }
        let mut packet = Vec::with_capacity(HEADER + wasm.len() + SIGNATURE);
        packet.extend_from_slice(DOMAIN);
        packet.extend_from_slice(self.scope.as_ref());
        packet.extend_from_slice(&revision.to_le_bytes());
        packet.extend_from_slice(wasm);
        let sig = sign(&packet);
        packet.extend_from_slice(&sig);
        self.verify(&packet)?;
        Ok(packet)
    }

    pub(crate) fn verify(&self, packet: &[u8]) -> Result<u64, Error> {
        if !(HEADER + SIGNATURE + 1..=self.limit).contains(&packet.len())
            || !packet.starts_with(DOMAIN)
        {
            return Err(Error::Package);
        }
        let (message, sig) = packet.split_at(packet.len() - SIGNATURE);
        signature::UnparsedPublicKey::new(&signature::ED25519, self.public_key)
            .verify(message, sig)
            .map_err(|_| Error::Signature)?;
        if &message[DOMAIN.len()..HEADER - 8] != self.scope.as_ref() {
            return Err(Error::Incompatible);
        }
        Ok(u64::from_le_bytes(
            message[HEADER - 8..HEADER].try_into().unwrap(),
        ))
    }

    #[cfg(feature = "app")]
    pub(crate) fn open<'a>(&self, packet: &'a [u8]) -> Result<(u64, &'a [u8]), Error> {
        let revision = self.verify(packet)?;
        if revision <= self.native_revision {
            return Err(Error::Stale);
        }
        Ok((revision, &packet[HEADER..packet.len() - SIGNATURE]))
    }
}

/// A remote HTTPS endpoint, or an explicit loopback socket for local tests.
pub fn allowed_endpoint(url: &str) -> bool {
    url.starts_with("https://")
        || url
            .strip_prefix("http://")
            .and_then(|s| s.split(['/', '?', '#']).next())
            .and_then(|authority| authority.parse::<std::net::SocketAddr>().ok())
            .is_some_and(|addr| addr.ip().is_loopback())
}

#[test]
fn endpoints_require_https_except_for_loopback_tests() {
    assert!(allowed_endpoint("https://updates.example.org/counter"));
    assert!(allowed_endpoint("http://127.0.0.1:3000/counter"));
    assert!(allowed_endpoint("http://[::1]:3000/counter"));
    assert!(!allowed_endpoint("http://updates.example.org/counter"));
    assert!(!allowed_endpoint(
        "http://127.0.0.1:3000@example.org/counter"
    ));
    assert!(!allowed_endpoint("file:///tmp/counter"));
}
