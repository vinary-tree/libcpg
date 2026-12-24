use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll};

/// Bit `n` is set once the guard numbered `n` has been dropped.
pub static DROPPED: AtomicU32 = AtomicU32::new(0);

pub struct Guard(pub u32);

impl Drop for Guard {
    fn drop(&mut self) {
        DROPPED.fetch_or(1 << self.0, Ordering::SeqCst);
    }
}

/// A future that is pending the first time it is polled.
pub struct Pause(bool);

impl Pause {
    pub fn new() -> Self {
        Pause(false)
    }
}

impl Future for Pause {
    type Output = u32;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<u32> {
        if self.0 {
            Poll::Ready(1)
        } else {
            self.0 = true;
            context.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

pub async fn checkpoint(text: Guard, count: u32) -> u32 {
    let guard = Guard(1);
    let scratch = Guard(2);
    drop(scratch);
    let first = Pause::new().await;
    let size = text.0 + first + count;
    drop(guard);
    let second = Pause::new().await;
    size + second + text.0
}

pub async fn generic<T: Clone>(value: T) -> T {
    let copy = value.clone();
    Pause::new().await;
    copy
}

pub async fn plain(count: u32) -> u32 {
    let doubled = count * 2;
    Pause::new().await + doubled
}
