//! Run with `mise run test-ota` to include the Rust cdylib.
mod common;

use common::{publisher, sign};
use prism_core::UiEvent;
use prism_core::prelude::*;
use prism_ota::{Error, MAX_PACKAGE, Slot, Target};
use prism_testing::{Harness, mount};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

type Handler = Slot<(u32, u32), (u32, bool)>;
const TIMEOUT: Duration = Duration::from_secs(10);

struct Counter {
    logic: Handler,
    count: u32,
    draft: String,
    check: Option<Result<bool, Error>>,
}

impl Render for Counter {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .child(text(self.count.to_string()).id("count"))
            .child(text_input().id("draft").value(self.draft.clone()).on_input(
                cx.listener(|this, event: &InputEvent, _| this.draft = event.value.clone()),
            ))
            .child(button("Advance").on_click(cx.listener(|this, _, _| {
                let input = (this.count, 5);
                match this
                    .logic
                    .dispatch(&input, |&(n, end)| n <= 100 && end == (n == 100))
                {
                    Ok(None) => this.count += 1,
                    Ok(Some((next, _))) => this.count = next,
                    Err(_) => {} // Last committed value, no duplicate click.
                }
            })))
    }
}

// Hold the HTTP response open while the test edits the mounted screen.
// Nothing leaves the loopback interface.
fn checking(target: Target) -> (Harness, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/counter", listener.local_addr().unwrap());
    let h = Harness::new(move |app| {
        let root = app.new_entity(|cx| {
            let url = url.clone();
            cx.spawn(async move |entity, cx| {
                let result = target.check(&cx, url).await;
                cx.update_entity(&entity, |this: &mut Counter, _| {
                    this.check = Some(match result {
                        Ok(Some(packet)) => this.logic.activate(packet).map(|()| true),
                        Ok(None) => Ok(false),
                        Err(error) => Err(error),
                    });
                });
            })
            .cancel_on_release();
            Counter {
                logic: Handler::new(target),
                count: 1,
                draft: String::new(),
                check: None,
            }
        });
        mount(app, root);
    });
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        for line in BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        tx.send(stream).unwrap();
    });
    (h, rx.recv_timeout(TIMEOUT).unwrap())
}

fn settle(h: &mut Harness) {
    let patches = h.rt.render_settled(TIMEOUT);
    h.apply(patches);
}

fn screen(h: &Harness) -> &Counter {
    h.root::<Counter>().read(&h.rt.app)
}

#[test]
fn no_update_errors_redirects_and_oversized_downloads_leave_the_screen_native() {
    let (t, _) = publisher();
    for (status, size, expected) in [
        (204, 0, Ok(false)),
        (304, 0, Ok(false)),
        (503, 0, Err(Error::Download)),
        (302, 0, Err(Error::Download)),
        (200, 0, Err(Error::Package)),
        (200, MAX_PACKAGE + 1, Err(Error::Download)),
    ] {
        let (mut h, mut stream) = checking(t);
        write!(stream, "HTTP/1.1 {status} Test\r\nLocation: /other\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n").unwrap();
        drop(stream);
        settle(&mut h);
        assert_eq!(screen(&h).check, Some(expected), "status {status}");
        h.click("Advance");
        assert_eq!(screen(&h).count, 2);
    }
}

#[test]
#[ignore = "mise run test-ota builds the Rust update first"]
fn signed_rust_screen_handoff() {
    prism_core::set_background_threads(4);
    let module = std::fs::read(std::env::var_os("PRISM_TEST_OTA_WASM").unwrap()).unwrap();
    let (t, key) = publisher();
    let packet = sign(t, &key, 2, &module);
    let (mut h, mut stream) = checking(t);
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        packet.len()
    )
    .unwrap();
    stream.write_all(&packet[..1024]).unwrap();

    let field = h.by_name("draft");
    h.click("Advance");
    h.dispatch(UiEvent::Input(field, "Été 🦀".into()));
    assert_eq!(screen(&h).count, 2);
    assert_eq!(screen(&h).check, None);
    stream.write_all(&packet[1024..]).unwrap();
    drop(stream);
    settle(&mut h);

    assert_eq!(screen(&h).check, Some(Ok(true)));
    assert!(screen(&h).logic.is_trial());
    assert_eq!(h.by_name("draft"), field);
    assert_eq!(h.host.get(field).text, "Été 🦀");
    h.click("Advance");
    assert_eq!(h.host.get(h.by_name("count")).text, "5");
    assert!(!screen(&h).logic.is_trial());
    assert_eq!(h.by_name("draft"), field);

    // Four concurrent copies of the *updated* logic. Admit each worker
    // before submitting the next so the pool can grow from one idle thread.
    let mut gates = Vec::new();
    let mut threads = std::collections::HashSet::new();
    let (done, results) = mpsc::channel();
    for n in 1..=4 {
        let job = screen(&h).logic.job((n * 5, 5)).unwrap();
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        gates.push(release);
        let done = done.clone();
        h.rt.app.spawn(async move |cx| {
            let reply = cx
                .background(move || {
                    entered.send(std::thread::current().id()).unwrap();
                    gate.recv_timeout(TIMEOUT).unwrap();
                    job()
                })
                .await;
            done.send((n, reply)).unwrap();
        });
        h.render();
        threads.insert(waiting.recv_timeout(TIMEOUT).unwrap());
    }
    assert_eq!(threads.len(), 4);
    h.dispatch(UiEvent::Input(field, "still typing".into()));
    for gate in gates {
        gate.send(()).unwrap();
    }
    settle(&mut h);
    drop(done);
    let replies: Vec<_> = results.try_iter().collect();
    assert_eq!(replies.len(), 4);
    h.update::<Counter>(|counter| {
        for (n, reply) in replies {
            assert_eq!(
                counter.logic.finish(reply, |_| true),
                Ok(((n + 1) * 5, false))
            );
        }
    });

    // A real trap in the trial guest. Roll back without replaying the click.
    let trap = wat::parse_str(
        r#"(module (memory (export "memory") 1)
        (func (export "prism_ota_input_v1") (result i32) i32.const 0)
        (func (export "prism_ota_call_v1") (param i32) (result i64) unreachable))"#,
    )
    .unwrap();
    let broken = sign(t, &key, 3, &trap);
    h.update::<Counter>(|c| {
        c.logic
            .activate(t.prepare(broken.clone()).unwrap())
            .unwrap()
    });
    h.click("Advance");
    assert_eq!(screen(&h).count, 5);
    assert_eq!(screen(&h).logic.revision(), 2);
    assert_eq!(h.host.get(field).text, "still typing");
    let mut offline = Handler::restore(t, &screen(&h).logic.checkpoint()).unwrap();
    assert_eq!(
        offline.activate(t.prepare(broken).unwrap()),
        Err(Error::Stale)
    );
    assert_eq!(offline.dispatch(&(5, 5), |_| true), Ok(Some((10, false))));
    let release = Target {
        native_revision: 2,
        ..t
    };
    let mut native = Handler::restore(release, &offline.checkpoint()).unwrap();
    assert_eq!(native.dispatch(&(5, 5), |_| unreachable!()), Ok(None));
}
