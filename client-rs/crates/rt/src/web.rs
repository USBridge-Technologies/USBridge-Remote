use std::{fmt, pin::Pin, task::{Context, Poll}, time::Duration};

use futures_util::future::{Either, abortable, select};
pub use futures_util::future::AbortHandle;
use send_wrapper::SendWrapper;
use tokio::sync::oneshot;
use wasm_bindgen::{JsCast, closure::Closure, prelude::wasm_bindgen};
pub use web_time::Instant;

#[wasm_bindgen]
extern "C" {
    // Of the window or of a worker, whichever this runs in.
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(call: &js_sys::Function, ms: i32) -> i32;
    #[wasm_bindgen(js_name = clearTimeout)]
    fn clear_timeout(id: i32);
}

/// There is one thread, so nothing ever leaves it.
pub fn local<F: Future>(work: F) -> SendWrapper<F> {
    SendWrapper::new(work)
}

/// The browser runs every task.
#[derive(Debug, Clone, Default)]
pub struct Handle;

impl Handle {
    pub fn spawn<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> JoinHandle<T> {
        spawn(work)
    }

    pub fn spawn_blocking<T: 'static>(&self, work: impl FnOnce() -> T + 'static) -> JoinHandle<T> {
        spawn_blocking(work)
    }
}

/// The task was ended before it was done.
#[derive(Debug)]
pub struct JoinError;

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the task was ended")
    }
}

impl std::error::Error for JoinError {}

/// Goes on when this is dropped, like one of tokio's.
pub struct JoinHandle<T> {
    done: oneshot::Receiver<T>,
    abort: AbortHandle,
}

impl<T> JoinHandle<T> {
    pub fn abort(&self) {
        self.abort.abort();
    }

    pub fn abort_handle(&self) -> AbortHandle {
        self.abort.clone()
    }
}

impl<T> Future for JoinHandle<T> {
    type Output = Result<T, JoinError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.done).poll(context).map_err(|_| JoinError)
    }
}

pub fn spawn<T: 'static>(work: impl Future<Output = T> + 'static) -> JoinHandle<T> {
    let (tell, done) = oneshot::channel();
    let (work, abort) = abortable(work);
    wasm_bindgen_futures::spawn_local(async move {
        if let Ok(result) = work.await {
            let _ = tell.send(result);
        }
    });
    JoinHandle { done, abort }
}

/// Not aside, but after what is running now: nothing that waits may be given
/// to it.
pub fn spawn_blocking<T: 'static>(work: impl FnOnce() -> T + 'static) -> JoinHandle<T> {
    spawn(async move { work() })
}

struct Timer {
    id: i32,
    done: oneshot::Receiver<()>,
    _call: Closure<dyn FnMut()>,
}

impl Drop for Timer {
    fn drop(&mut self) {
        clear_timeout(self.id);
    }
}

pub struct Sleep(SendWrapper<Timer>);

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.0.done).poll(context).map(drop)
    }
}

pub fn sleep(time: Duration) -> Sleep {
    let (tell, done) = oneshot::channel();
    let mut tell = Some(tell);
    let call = Closure::new(move || {
        if let Some(tell) = tell.take() {
            let _ = tell.send(());
        }
    });
    // Rounded up, or it would be too early by less than a millisecond.
    let ms = time.as_micros().div_ceil(1000).try_into().unwrap_or(i32::MAX);
    let id = set_timeout(call.as_ref().unchecked_ref(), ms);
    Sleep(SendWrapper::new(Timer { id, done, _call: call }))
}

pub fn sleep_until(at: Instant) -> Sleep {
    sleep(at.saturating_duration_since(Instant::now()))
}

/// It took too long.
#[derive(Debug)]
pub struct Elapsed;

impl fmt::Display for Elapsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("timed out")
    }
}

impl std::error::Error for Elapsed {}

pub async fn timeout<F: Future>(time: Duration, work: F) -> Result<F::Output, Elapsed> {
    match select(Box::pin(work), sleep(time)).await {
        Either::Left((result, _)) => Ok(result),
        Either::Right(_) => Err(Elapsed),
    }
}

pub struct Interval {
    every: Duration,
    next: Instant,
}

impl Interval {
    /// The first is at once.
    pub async fn tick(&mut self) -> Instant {
        sleep_until(self.next).await;
        let now = Instant::now();
        self.next = (self.next + self.every).max(now);
        now
    }
}

pub fn interval(every: Duration) -> Interval {
    Interval { every, next: Instant::now() }
}
