//! One endpoint of a claimed device. What the other computer asks for goes to
//! it in order, and may be taken back.

use std::{collections::VecDeque, future::poll_fn, task::{Context, Poll}};

use nusb::{Endpoint, descriptors::TransferType, transfer::{Buffer, BulkOrInterrupt, Completion, In, Out, TransferError}};
use tokio::sync::{mpsc, oneshot};
use usbridge_usbip::{DONE, Reply, STALL};

/// The numbers of Linux.
const GONE: i32 = -19;
const TAKEN_BACK: i32 = -104;
const BROKEN: i32 = -71;

pub(crate) enum Job {
    /// `data` goes out, or up to `length` comes in.
    Move { data: Vec<u8>, length: usize, to: oneshot::Sender<Reply> },
    /// Takes back all, and ends a stall.
    Clear(oneshot::Sender<bool>),
    /// Lets go of the endpoint.
    End(oneshot::Sender<()>),
}

/// What can be done with an endpoint.
pub(crate) trait Wire: Send + 'static {
    /// Whether what comes late is still good for who asks next: reports of
    /// input are, pieces of a file are not.
    const KEEPS: bool;
    fn submit(&mut self, data: Vec<u8>, length: usize);
    fn pending(&self) -> usize;
    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Reply>;
    fn cancel(&mut self);
    fn clear(&mut self) -> impl Future<Output = bool> + Send;
}

pub(crate) fn failure(error: TransferError) -> i32 {
    match error {
        TransferError::Stall => STALL,
        TransferError::Disconnected => GONE,
        TransferError::Cancelled => TAKEN_BACK,
        _ => BROKEN,
    }
}

fn reply(done: Completion) -> Reply {
    let status = done.status.map_or_else(failure, |()| DONE);
    Reply { status, data: done.buffer.into_vec(), ..Reply::default() }
}

pub(crate) struct Incoming<T: BulkOrInterrupt>(pub Endpoint<T, In>);
pub(crate) struct Outgoing<T: BulkOrInterrupt>(pub Endpoint<T, Out>);

impl<T: BulkOrInterrupt + 'static> Wire for Incoming<T> {
    const KEEPS: bool = !is_bulk::<T>();

    fn submit(&mut self, _: Vec<u8>, length: usize) {
        let packet = self.0.max_packet_size().max(1);
        self.0.submit(Buffer::new(length.max(1).next_multiple_of(packet)));
    }
    fn pending(&self) -> usize {
        self.0.pending()
    }
    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Reply> {
        self.0.poll_next_complete(context).map(reply)
    }
    fn cancel(&mut self) {
        self.0.cancel_all();
    }
    async fn clear(&mut self) -> bool {
        self.0.clear_halt().await.is_ok()
    }
}

impl<T: BulkOrInterrupt + 'static> Wire for Outgoing<T> {
    const KEEPS: bool = false;

    fn submit(&mut self, data: Vec<u8>, _: usize) {
        self.0.submit(data.into());
    }
    fn pending(&self) -> usize {
        self.0.pending()
    }
    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Reply> {
        // What was sent does not go back.
        self.0.poll_next_complete(context).map(|done| Reply { data: Vec::new(), ..reply(done) })
    }
    fn cancel(&mut self) {
        self.0.cancel_all();
    }
    async fn clear(&mut self) -> bool {
        self.0.clear_halt().await.is_ok()
    }
}

const fn is_bulk<T: BulkOrInterrupt>() -> bool {
    matches!(T::TYPE, TransferType::Bulk)
}

async fn next(wire: &mut impl Wire) -> Reply {
    poll_fn(|context| if wire.pending() == 0 { Poll::Pending } else { wire.poll(context) }).await
}

async fn drain(wire: &mut impl Wire) {
    wire.cancel();
    while wire.pending() > 0 {
        next(wire).await;
    }
}

struct Asked {
    length: usize,
    to: oneshot::Sender<Reply>,
}

impl Asked {
    /// Gives the reply back if nobody waits for it any more.
    fn answer(self, mut reply: Reply) -> Result<(), Reply> {
        if self.to.is_closed() {
            return Err(reply);
        }
        reply.data.truncate(self.length);
        self.to.send(reply)
    }
}

/// Serves an endpoint until nobody can ask any more.
pub(crate) async fn run<W: Wire>(mut wire: W, mut jobs: mpsc::UnboundedReceiver<Job>) {
    let mut asked: VecDeque<Asked> = VecDeque::new();
    let mut late: VecDeque<Reply> = VecDeque::new();
    loop {
        tokio::select! {
            biased;
            reply = next(&mut wire) => {
                let mut left = Some(reply);
                while let Some(reply) = left.take() {
                    let Some(who) = asked.pop_front() else {
                        late.extend(Some(reply).filter(|r| W::KEEPS && r.status == DONE));
                        break;
                    };
                    left = who.answer(reply).err().filter(|_| W::KEEPS);
                }
            }
            job = jobs.recv() => match job {
                None => return,
                Some(Job::End(done)) => {
                    drain(&mut wire).await;
                    drop(wire);
                    let _ = done.send(());
                    return;
                }
                Some(Job::Clear(done)) => {
                    drain(&mut wire).await;
                    asked.clear();
                    late.clear();
                    let _ = done.send(wire.clear().await);
                }
                Some(Job::Move { data, length, to }) => {
                    let who = Asked { length, to };
                    if W::KEEPS {
                        asked.retain(|a| !a.to.is_closed());
                        match late.pop_front() {
                            Some(reply) => late.extend(who.answer(reply).err()),
                            None => {
                                asked.push_back(who);
                                // One that was given up on is still under way.
                                if wire.pending() < asked.len() {
                                    wire.submit(data, length);
                                }
                            }
                        }
                    } else {
                        // They would take what this one is to get.
                        if !asked.is_empty() && asked.iter().all(|a| a.to.is_closed()) {
                            drain(&mut wire).await;
                            asked.clear();
                        }
                        asked.push_back(who);
                        wire.submit(data, length);
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::task::yield_now;

    use super::*;

    #[derive(Default)]
    struct Device {
        submitted: Vec<(Vec<u8>, usize)>,
        ready: VecDeque<Reply>,
        pending: usize,
        cancelled: usize,
        waker: Option<std::task::Waker>,
    }

    #[derive(Clone, Default)]
    struct Fake<const KEEPS: bool>(Arc<Mutex<Device>>);

    impl<const KEEPS: bool> Fake<KEEPS> {
        fn tell(&self, data: &[u8]) {
            let mut device = self.0.lock().unwrap();
            device.ready.push_back(Reply { data: data.into(), ..Reply::default() });
            if let Some(waker) = device.waker.take() {
                waker.wake();
            }
        }
        fn submitted(&self) -> usize {
            self.0.lock().unwrap().submitted.len()
        }
    }

    impl<const KEEPS: bool> Wire for Fake<KEEPS> {
        const KEEPS: bool = KEEPS;
        fn submit(&mut self, data: Vec<u8>, length: usize) {
            let mut device = self.0.lock().unwrap();
            device.submitted.push((data, length));
            device.pending += 1;
        }
        fn pending(&self) -> usize {
            self.0.lock().unwrap().pending
        }
        fn poll(&mut self, context: &mut Context<'_>) -> Poll<Reply> {
            let mut device = self.0.lock().unwrap();
            match device.ready.pop_front() {
                Some(reply) => {
                    device.pending -= 1;
                    Poll::Ready(reply)
                }
                None => {
                    device.waker = Some(context.waker().clone());
                    Poll::Pending
                }
            }
        }
        fn cancel(&mut self) {
            let mut device = self.0.lock().unwrap();
            device.cancelled += 1;
            let missing = device.pending - device.ready.len();
            device.ready.extend((0..missing).map(|_| Reply { status: TAKEN_BACK, ..Reply::default() }));
        }
        async fn clear(&mut self) -> bool {
            true
        }
    }

    fn ask(to: &mpsc::UnboundedSender<Job>, length: usize) -> oneshot::Receiver<Reply> {
        let (sender, answer) = oneshot::channel();
        assert!(to.send(Job::Move { data: Vec::new(), length, to: sender }).is_ok());
        answer
    }

    async fn settle() {
        for _ in 0..10 {
            yield_now().await;
        }
    }

    #[tokio::test]
    async fn no_report_is_lost_with_who_gave_up() {
        let device = Fake::<true>::default();
        let (to, jobs) = mpsc::unbounded_channel();
        tokio::spawn(run(device.clone(), jobs));
        let (first, second) = (ask(&to, 8), ask(&to, 2));
        settle().await;
        drop(first);
        device.tell(b"one");
        assert_eq!(second.await.unwrap().data, b"on", "no more than asked for");
        // The transfer that is left over serves the next.
        let third = ask(&to, 8);
        settle().await;
        assert_eq!(device.submitted(), 2);
        drop(third);
        device.tell(b"two");
        settle().await;
        assert_eq!(ask(&to, 8).await.unwrap().data, b"two");
    }

    #[tokio::test]
    async fn a_file_does_not_get_what_another_wanted() {
        let device = Fake::<false>::default();
        let (to, jobs) = mpsc::unbounded_channel();
        tokio::spawn(run(device.clone(), jobs));
        let (first, second) = (ask(&to, 8), ask(&to, 8));
        settle().await;
        drop(first);
        device.tell(b"one");
        device.tell(b"two");
        assert_eq!(second.await.unwrap().data, b"two");
        drop(ask(&to, 8));
        settle().await;
        let next = ask(&to, 8);
        settle().await;
        assert_eq!(device.0.lock().unwrap().cancelled, 1);
        device.tell(b"new");
        assert_eq!(next.await.unwrap().data, b"new");
    }

    #[tokio::test]
    async fn clearing_and_ending_take_all_back() {
        let device = Fake::<false>::default();
        let (to, jobs) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(device.clone(), jobs));
        let waiting = ask(&to, 8);
        let (done, cleared) = oneshot::channel();
        to.send(Job::Clear(done)).ok().unwrap();
        assert!(cleared.await.unwrap() && waiting.await.is_err());
        let (done, ended) = oneshot::channel();
        to.send(Job::End(done)).ok().unwrap();
        ended.await.unwrap();
        task.await.unwrap();
    }
}
