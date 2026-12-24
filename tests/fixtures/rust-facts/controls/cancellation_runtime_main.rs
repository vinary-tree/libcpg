//! Cancels the fixture's future at each await and prints what was dropped.
mod fixture;

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll, Waker};

/// Polls `future` `polls` times, each of which must suspend, then drops
/// it, and returns the guards dropped by that cancellation as a bit mask.
fn dropped_by_cancelling<F: Future>(future: F, polls: usize) -> u32 {
    fixture::DROPPED.store(0, Ordering::SeqCst);
    let before;
    {
        let mut future = pin!(future);
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..polls {
            assert!(matches!(future.as_mut().poll(&mut context), Poll::Pending));
        }
        before = fixture::DROPPED.load(Ordering::SeqCst);
    }
    fixture::DROPPED.load(Ordering::SeqCst) & !before
}

fn main() {
    let first = dropped_by_cancelling(fixture::checkpoint(fixture::Guard(0), 7), 1);
    let second = dropped_by_cancelling(fixture::checkpoint(fixture::Guard(0), 7), 2);
    let plain = dropped_by_cancelling(fixture::plain(3), 1);
    println!("{first:03b} {second:03b} {plain:03b}");
}
