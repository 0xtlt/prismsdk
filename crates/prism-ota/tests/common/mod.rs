use prism_ota::Target;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

pub fn publisher() -> (Target, Ed25519KeyPair) {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let target = Target {
        application: "dev.prism.counter",
        channel: "internal",
        screen: "counter",
        runtime: "counter-v1",
        schema: 1,
        native_revision: 1,
        public_key: key.public_key().as_ref().try_into().unwrap(),
    };
    (target, key)
}

pub fn sign(target: Target, key: &Ed25519KeyPair, revision: u64, wasm: &[u8]) -> Vec<u8> {
    target
        .package(revision, wasm, |m| key.sign(m).as_ref().try_into().unwrap())
        .unwrap()
}
