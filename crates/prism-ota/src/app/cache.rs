//! The launch journal is the only mutable pointer to an application image.
//! Removing pending before executing it makes a process death during first
//! paint fall back on the next launch, without ever lowering the watermark.
use super::host::{Config, MAX_APP};
use crate::{Error, allowed_endpoint};
use prism_http::{Redirects, Request};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct Cache {
    dir: PathBuf,
    pub config: Config,
}

#[derive(Default, Serialize, Deserialize)]
struct Journal {
    highest: u64,
    pending: Option<u64>,
    current: Option<u64>,
    previous: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
}

// Never persist or replay arbitrary header contents. Accept a single HTTP
// entity tag, including weak validators returned by static file servers.
fn validator(tag: &str) -> Option<&str> {
    let value = tag.strip_prefix("W/").unwrap_or(tag);
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    (tag.len() <= 512
        && inner
            .bytes()
            .all(|b| b == b'!' || (b'#'..=b'~').contains(&b)))
    .then_some(tag)
}

struct Locked<'a> {
    cache: &'a Cache,
    _lock: File,
    journal: Journal,
}

fn read(file: File, max: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Checkpoint)?;
    if bytes.len() > max {
        return Err(Error::Package);
    }
    Ok(bytes)
}

impl Cache {
    pub fn new(data: &Path, config: Config) -> Self {
        let scope = config.policy().scope;
        let name: String = scope.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Self {
            dir: data.join(".prism-updates").join(name),
            config,
        }
    }

    fn lock(&self) -> Result<Locked<'_>, Error> {
        fs::create_dir_all(&self.dir).map_err(|_| Error::Checkpoint)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join("lock"))
            .map_err(|_| Error::Checkpoint)?;
        file.try_lock().map_err(|_| Error::Checkpoint)?;
        let journal = match File::open(self.dir.join("state")) {
            Ok(f) => serde_json::from_slice(&read(f, 4096)?).map_err(|_| Error::Checkpoint)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Journal::default(),
            Err(_) => return Err(Error::Checkpoint),
        };
        Ok(Locked {
            cache: self,
            _lock: file,
            journal,
        })
    }

    fn image(&self, revision: u64) -> PathBuf {
        self.dir.join(format!("{revision}.prism"))
    }

    pub fn check(&self) -> Result<(), Error> {
        if !allowed_endpoint(&self.config.url) {
            return Err(Error::Download);
        }
        let mut request = Request::get(&self.config.url)
            .redirects(Redirects::None)
            .max_body(MAX_APP as u64);
        // The lock is released before doing any network I/O.
        if let Ok(locked) = self.lock()
            && let Some(tag) = locked.journal.etag.as_deref().and_then(validator)
        {
            request = request.header("If-None-Match", tag);
        }
        let response = request.send_blocking().map_err(|_| Error::Download)?;
        match response.status {
            200 => self.stage_response(&response.body, response.header("etag")),
            204 | 304 => Ok(()),
            _ => Err(Error::Download),
        }
    }

    #[cfg(test)]
    fn stage(&self, packet: &[u8]) -> Result<(), Error> {
        self.stage_response(packet, None)
    }

    fn stage_response(&self, packet: &[u8], etag: Option<&str>) -> Result<(), Error> {
        let (revision, _) = self.config.policy().open(packet)?;
        let mut locked = self.lock()?;
        if revision <= locked.journal.highest {
            return Err(Error::Stale);
        }
        locked.replace(&self.image(revision), packet)?;
        let obsolete = locked.journal.pending.replace(revision);
        locked.journal.highest = revision;
        // A bad signature or interrupted download never suppresses retries.
        locked.journal.etag = etag.and_then(validator).map(str::to_owned);
        locked.commit()?;
        if let Some(old) = obsolete {
            let _ = fs::remove_file(self.image(old));
        }
        Ok(())
    }

    pub fn candidates(&self) -> Result<Vec<u64>, Error> {
        let mut locked = self.lock()?;
        let trial = locked.journal.pending.take();
        if trial.is_some() {
            locked.commit()?;
        }
        let state = &locked.journal;
        Ok([trial, state.current, state.previous]
            .into_iter()
            .flatten()
            .filter(|rev| *rev > self.config.native_revision && *rev <= state.highest)
            .collect())
    }

    pub fn load(&self, revision: u64) -> Result<Vec<u8>, Error> {
        let file = File::open(self.image(revision)).map_err(|_| Error::Checkpoint)?;
        let packet = read(file, MAX_APP)?;
        let (signed, module) = self.config.policy().open(&packet)?;
        if signed != revision {
            return Err(Error::Incompatible);
        }
        Ok(module.to_vec())
    }

    pub fn confirm(&self, revision: u64) -> Result<(), Error> {
        let mut locked = self.lock()?;
        let state = &mut locked.journal;
        if state.current.is_some_and(|r| r >= revision) {
            return Ok(());
        }
        if state.highest < revision {
            return Err(Error::Stale);
        }
        state.previous = state.current.replace(revision);
        locked.commit()?;
        // A process death during a trial can leave an image without a
        // journal reference. Only prune older images after a successful
        // replacement. Another window may already be trying a newer one.
        self.prune(revision, &locked.journal);
        Ok(())
    }

    fn prune(&self, confirmed: u64, state: &Journal) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(old) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".prism"))
                .and_then(|n| n.parse::<u64>().ok())
                && old < confirmed
                && ![state.current, state.previous, state.pending].contains(&Some(old))
                && entry.path() == self.image(old)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    pub fn reject(&self, revision: u64) -> Result<(), Error> {
        let mut locked = self.lock()?;
        let state = &mut locked.journal;
        if state.current == Some(revision) {
            state.current = state.previous.take();
        } else if state.previous == Some(revision) {
            state.previous = None;
        }
        locked.commit()?;
        let _ = fs::remove_file(self.image(revision));
        Ok(())
    }
}

impl Locked<'_> {
    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), Error> {
        let tmp = self.cache.dir.join("write.tmp");
        let mut file = File::create(&tmp).map_err(|_| Error::Checkpoint)?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| Error::Checkpoint)?;
        drop(file);
        fs::rename(tmp, path).map_err(|_| Error::Checkpoint)
    }

    fn commit(&self) -> Result<(), Error> {
        let bytes = serde_json::to_vec(&self.journal).map_err(|_| Error::Checkpoint)?;
        self.replace(&self.cache.dir.join("state"), &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn publisher() -> (Config, Ed25519KeyPair) {
        let der = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(der.as_ref()).unwrap();
        (
            Config {
                url: "https://updates.example.org/latest".into(),
                channel: "release".into(),
                application: "dev.prism.login".into(),
                runtime: "1.0:".into(),
                native_revision: 0,
                public_key: key.public_key().as_ref().try_into().unwrap(),
            },
            key,
        )
    }

    fn sign(config: &Config, key: &Ed25519KeyPair, revision: u64) -> Vec<u8> {
        config
            .policy()
            .package(revision, b"app", |msg| {
                key.sign(msg).as_ref().try_into().unwrap()
            })
            .unwrap()
    }

    #[test]
    fn a_module_without_an_app_is_rejected_before_using_the_signing_key() {
        let (config, _) = publisher();
        let module = wat::parse_str("(module)").unwrap();
        let failure = super::super::check_app(&module).unwrap_err();
        assert_eq!(
            config.package(1, &module, |_| panic!("unexpected signing request")),
            Err(failure)
        );
    }

    #[test]
    fn only_a_confirmed_launch_can_be_a_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let (config, key) = publisher();
        let cache = Cache::new(dir.path(), config.clone());
        let signed = |n| sign(&config, &key, n);
        cache.stage(&signed(1)).unwrap();
        assert_eq!(cache.candidates().unwrap(), [1]);
        // Simulate process death before first paint.
        assert!(cache.candidates().unwrap().is_empty());
        assert_eq!(cache.stage(&signed(1)), Err(Error::Stale));
        cache.stage(&signed(2)).unwrap();
        assert_eq!(cache.candidates().unwrap(), [2]);
        cache.confirm(2).unwrap();
        cache.stage(&signed(4)).unwrap();
        assert_eq!(cache.stage(&signed(3)), Err(Error::Stale));
        assert_eq!(cache.candidates().unwrap(), [4, 2]);
        assert_eq!(cache.candidates().unwrap(), [2]);
        cache.stage(&signed(5)).unwrap();
        assert_eq!(cache.candidates().unwrap(), [5, 2]);
        cache.confirm(5).unwrap();
        assert_eq!(cache.candidates().unwrap(), [5, 2]);
        assert!(!cache.image(1).exists() && !cache.image(4).exists());
        cache.reject(5).unwrap();
        assert_eq!(cache.candidates().unwrap(), [2]);
        assert_eq!(cache.stage(&signed(5)), Err(Error::Stale));
        assert_eq!(cache.load(2).unwrap(), b"app");
        let retired = Cache::new(
            dir.path(),
            Config {
                native_revision: 2,
                ..config.clone()
            },
        );
        assert!(retired.candidates().unwrap().is_empty());
        assert_eq!(retired.load(2), Err(Error::Stale));
        retired.stage(&signed(6)).unwrap();
        assert_eq!(retired.candidates().unwrap(), [6]);
    }

    #[test]
    fn validators_only_follow_authenticated_images() {
        let dir = tempfile::tempdir().unwrap();
        let (config, key) = publisher();
        let cache = Cache::new(dir.path(), config.clone());
        let tag = Some("W/\"first\"");
        cache.stage_response(&sign(&config, &key, 1), tag).unwrap();
        let mut bad = sign(&config, &key, 2);
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(
            cache.stage_response(&bad, Some("\"second\"")),
            Err(Error::Signature)
        );
        assert_eq!(cache.lock().unwrap().journal.etag.as_deref(), tag);
        let next = sign(&config, &key, 2);
        cache
            .stage_response(&next, Some("\"invalid\r\nheader\""))
            .unwrap();
        assert_eq!(cache.lock().unwrap().journal.etag, None);
        for invalid in ["*", "abc", "\"\"\r\n", "\"first\", \"second\""] {
            assert_eq!(validator(invalid), None);
        }
    }

    #[test]
    fn identify_signed_application_before_consuming_a_revision() {
        let dir = tempfile::tempdir().unwrap();
        let (config, key) = publisher();
        let cache = Cache::new(dir.path(), config.clone());
        for other in [
            Config {
                runtime: "1.1:".into(),
                ..config.clone()
            },
            Config {
                application: "dev.prism.another".into(),
                ..config.clone()
            },
            Config {
                channel: "staging".into(),
                ..config.clone()
            },
        ] {
            assert_eq!(
                cache.stage(&sign(&other, &key, 99)),
                Err(Error::Incompatible)
            );
        }
        let (other, other_key) = publisher();
        assert_eq!(
            cache.stage(&sign(&other, &other_key, 99)),
            Err(Error::Signature)
        );
        let packet = sign(&config, &key, 1);
        cache.stage(&packet).unwrap();
        fs::write(cache.image(1), sign(&config, &key, 2)).unwrap();
        assert_eq!(cache.load(1), Err(Error::Incompatible));
        let mut damaged = packet;
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(cache.image(1), damaged).unwrap();
        assert_eq!(cache.load(1), Err(Error::Signature));
        fs::write(cache.dir.join("state"), b"{").unwrap();
        assert_eq!(cache.candidates(), Err(Error::Checkpoint));
    }
}
