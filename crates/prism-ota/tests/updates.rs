//! Signed modules can still contain mistakes. Exercise the same verification
//! and execution paths as an update downloaded by a live app.
mod common;

use common::{publisher, sign};
use prism_ota::{Error, MAX_CHECKPOINT, MAX_MESSAGE, MAX_PACKAGE, Slot, Target};

type Screen = Slot<u32, u32>;

// The input at offset 0 is returned unchanged. Vary one part of the ABI
// at a time without requiring a second compiler in the unit test suite.
const ECHO: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "prism_ota_input_v1") (result i32) i32.const 0)
    (func (export "prism_ota_call_v1") (param i32) (result i64)
        local.get 0 i64.extend_i32_u i64.const 32 i64.shl))"#;
const RETURN: &str = "local.get 0 i64.extend_i32_u i64.const 32 i64.shl";

fn wasm() -> Vec<u8> {
    wat::parse_str(ECHO).unwrap()
}

#[test]
fn authenticates_every_byte_and_the_complete_target() {
    let (t, key) = publisher();
    let (other, _) = publisher();
    let packet = sign(t, &key, 2, &wasm());
    assert_eq!(t.prepare(packet.clone()).unwrap().revision(), 2);
    assert!(matches!(
        other.prepare(packet.clone()),
        Err(Error::Signature)
    ));
    for changed in [
        Target {
            application: "other",
            ..t
        },
        Target {
            screen: "other",
            ..t
        },
        Target {
            channel: "production",
            ..t
        },
        Target {
            runtime: "counter-v2",
            ..t
        },
        Target { schema: 2, ..t },
    ] {
        assert!(matches!(
            changed.prepare(packet.clone()),
            Err(Error::Incompatible)
        ));
        let mut slot = Screen::new(changed);
        assert_eq!(
            slot.activate(t.prepare(packet.clone()).unwrap()),
            Err(Error::Incompatible)
        );
    }
    for i in [
        0,
        packet.len() - 65,
        packet.len() - 65 - wasm().len(),
        packet.len() - 1,
    ] {
        let mut corrupt = packet.clone();
        corrupt[i] ^= 1;
        assert!(matches!(
            t.prepare(corrupt),
            Err(Error::Signature | Error::Package)
        ));
    }
    for data in [vec![], packet[..64].to_vec(), vec![0; MAX_PACKAGE + 1]] {
        assert!(matches!(t.prepare(data), Err(Error::Package)));
    }
    assert_eq!(t.package(1, &wasm(), |_| unreachable!()), Err(Error::Stale));
    assert_eq!(t.package(2, &wasm(), |_| [0; 64]), Err(Error::Signature));
}

#[test]
fn rejects_imports_start_functions_large_memories_and_bad_exports_before_activation() {
    let (t, key) = publisher();
    for invalid in [
        ECHO.replacen("(module", r#"(module (import "device" "open" (func))"#, 1),
        ECHO.replacen("(module", "(module (func $boot) (start $boot)", 1),
        ECHO.replace(" 1)", " 129)"),
        ECHO.replace("prism_ota_input_v1", "other"),
        ECHO.replace("(param i32)", "(param i32 i32)"),
        ECHO.replace("memory (export \"memory\")", "memory"),
    ] {
        let bytes = wat::parse_str(&invalid).unwrap();
        assert!(
            matches!(t.prepare(sign(t, &key, 2, &bytes)), Err(Error::Module)),
            "{invalid}"
        );
    }
    assert!(matches!(
        t.prepare(sign(t, &key, 2, b"not a module")),
        Err(Error::Module)
    ));
}

#[test]
fn limits_execution_and_drops_bad_results_without_retrying_the_event() {
    let (t, key) = publisher();
    for body in [
        "unreachable",
        "(loop br 0) unreachable",
        "i32.const 129 memory.grow drop i64.const 4294967296",
        "i64.const 0",               // empty response
        "i64.const 8589934591",      // one byte at u32::MAX
        "i64.const 281479271677952", // 65537 bytes
        "i64.const 4294967330",      // NUL is invalid JSON
    ] {
        let mut slot = Screen::new(t);
        let module = wat::parse_str(ECHO.replace(RETURN, body)).unwrap();
        slot.activate(t.prepare(sign(t, &key, 2, &module)).unwrap())
            .unwrap();
        assert_eq!(
            slot.dispatch(&42, |_| panic!("invalid reply")),
            Err(Error::Execution),
            "{body}"
        );
        assert_eq!(slot.revision(), 1);
        assert_eq!(slot.dispatch(&42, |_| unreachable!()), Ok(None));
    }
}

#[test]
fn a_host_input_error_does_not_quarantine_a_good_update() {
    let (t, key) = publisher();
    let mut slot = Slot::<String, String>::new(t);
    let long = "x".repeat(MAX_MESSAGE);
    assert_eq!(slot.dispatch(&long, |_| unreachable!()), Ok(None));
    slot.activate(t.prepare(sign(t, &key, 2, &wasm())).unwrap())
        .unwrap();
    assert_eq!(slot.dispatch(&long, |_| unreachable!()), Err(Error::Input));
    let text = "Été 🦀".to_string();
    assert_eq!(slot.dispatch(&text, |_| true), Ok(Some(text.clone())));
}

#[test]
fn racing_downloads_and_unconfirmed_trials_cannot_displace_a_good_fallback() {
    let (t, key) = publisher();
    let update = |n| t.prepare(sign(t, &key, n, &wasm())).unwrap();
    let mut slot = Screen::new(t);
    let late = update(2);
    slot.activate(update(3)).unwrap();
    assert_eq!(slot.dispatch(&42, |n| *n == 42), Ok(Some(42)));
    let before_switch = slot.job(7).unwrap();
    assert_eq!(slot.activate(late), Err(Error::Stale));
    assert_eq!(slot.revision(), 3);
    slot.activate(update(4)).unwrap();
    slot.activate(update(5)).unwrap();
    let interrupted = slot.checkpoint();
    let mut cold = Screen::restore(t, &interrupted).unwrap();
    assert_eq!(cold.revision(), 3);
    assert_eq!(cold.highest_revision(), 5);
    assert_eq!(cold.activate(update(5)), Err(Error::Stale));
    assert_eq!(slot.dispatch(&101, |n| *n <= 100), Err(Error::Rejected));
    assert_eq!(slot.revision(), 3);
    assert_eq!(
        slot.finish(before_switch(), |_| unreachable!()),
        Err(Error::Stale)
    );
    assert_eq!(slot.activate(update(5)), Err(Error::Stale));
    assert_eq!(slot.dispatch(&7, |_| true), Ok(Some(7)));
    slot.activate(update(6)).unwrap();
    slot.rollback();
    assert_eq!(slot.revision(), 3);
    slot.rollback();
    assert_eq!(slot.revision(), 1);
    let mut cold = Screen::restore(t, &slot.checkpoint()).unwrap();
    assert_eq!(cold.activate(update(6)), Err(Error::Stale));
}

#[test]
fn worker_errors_roll_back_only_the_activation_that_started_the_job() {
    let (t, key) = publisher();
    let good = sign(t, &key, 2, &wasm());
    let mut a = Screen::new(t);
    let mut b = Screen::new(t);
    assert!(a.job(1).is_none());
    a.activate(t.prepare(good.clone()).unwrap()).unwrap();
    b.activate(t.prepare(good).unwrap()).unwrap();
    let wrong_slot = a.job(1).unwrap()();
    assert_eq!(b.finish(wrong_slot, |_| unreachable!()), Err(Error::Stale));
    assert!(b.is_trial());
    let success = a.job(42).unwrap()();
    assert_eq!(a.finish(success, |n| *n == 42), Ok(42));
    assert!(!a.is_trial());

    let trap = wat::parse_str(ECHO.replace(RETURN, "unreachable")).unwrap();
    a.activate(t.prepare(sign(t, &key, 3, &trap)).unwrap())
        .unwrap();
    let late = a.job(1).unwrap();
    let failure = a.job(1).unwrap()();
    assert_eq!(a.finish(failure, |_| unreachable!()), Err(Error::Execution));
    assert_eq!(a.revision(), 2);
    assert_eq!(a.finish(late(), |_| unreachable!()), Err(Error::Stale));
    assert_eq!(a.revision(), 2);
}

#[test]
fn restore_verifies_the_signature_again_and_retires_fixes_in_the_native_release() {
    let (t, key) = publisher();
    let mut slot = Screen::new(t);
    let packet = sign(t, &key, 2, &wasm());
    slot.activate(t.prepare(packet.clone()).unwrap()).unwrap();
    assert_eq!(slot.dispatch(&9, |_| true), Ok(Some(9)));
    let saved = slot.checkpoint();
    let newer = Target {
        native_revision: 2,
        ..t
    };
    let mut current = Screen::restore(newer, &saved).unwrap();
    assert_eq!(current.dispatch(&9, |_| unreachable!()), Ok(None));
    assert!(matches!(newer.prepare(packet), Err(Error::Stale)));
    let wrong = Target {
        channel: "another",
        ..t
    };
    assert!(matches!(
        Screen::restore(wrong, &saved),
        Err(Error::Checkpoint)
    ));
    for bad in [
        &[][..],
        &saved[..saved.len() - 1],
        &vec![0; MAX_CHECKPOINT + 1],
    ] {
        assert!(matches!(Screen::restore(t, bad), Err(Error::Checkpoint)));
    }

    // A checksum alone cannot authenticate a cached package.
    let mut damaged = saved;
    let end = damaged.len() - 32;
    damaged[end - 1] ^= 1;
    let hash = ring::digest::digest(&ring::digest::SHA256, &damaged[..end]);
    damaged[end..].copy_from_slice(hash.as_ref());
    assert!(matches!(
        Screen::restore(t, &damaged),
        Err(Error::Signature)
    ));
}
