//! The installed app performs TLS and I/O on its own worker pool. Futures,
//! closures and their captured state never leave the portable application.
use super::{Background, Error, Request, Response};
use std::cell::RefCell;
use std::collections::BTreeMap;

type Reply = Result<Response, Error>;
type Callback = Box<dyn FnOnce(Reply)>;

#[derive(Default)]
struct Queue {
    next: u64,
    outgoing: Vec<(u64, Request)>,
    pending: BTreeMap<u64, Callback>,
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::default();
}

pub(super) fn fetch<T: 'static>(
    request: Request,
    map: impl FnOnce(Reply) -> T + 'static,
) -> Background<T> {
    let (future, finish) = Background::from_host();
    QUEUE.with_borrow_mut(|q| {
        q.next += 1;
        q.outgoing.push((q.next, request));
        q.pending
            .insert(q.next, Box::new(move |result| finish(map(result))));
    });
    future
}

pub fn take() -> Vec<(u64, Request)> {
    QUEUE.with_borrow_mut(|q| std::mem::take(&mut q.outgoing))
}

pub fn deliver(id: u64, reply: Reply) {
    if let Some(finish) = QUEUE.with_borrow_mut(|q| q.pending.remove(&id)) {
        finish(reply);
    }
}

// Requests are already bounded at the installed host. Keep the stream
// callbacks and their captures local to the application, as for fetch().
pub(super) fn stream(
    result: Reply,
    mut on_chunk: impl FnMut(&[u8], super::Progress) -> bool,
) -> Result<super::ResponseHead, Error> {
    let Response {
        status,
        headers,
        body,
    } = result?;
    let total = Some(body.len() as u64);
    let mut received = 0;
    for chunk in body.chunks(64 * 1024) {
        received += chunk.len() as u64;
        if !on_chunk(chunk, super::Progress { received, total }) {
            return Err(Error("stopped".into()));
        }
    }
    Ok(super::ResponseHead { status, headers })
}
