//! Lock acquisitions for the lock-order analysis.
//!
//! `left_then_right` and `right_then_left` take two `static` mutexes in
//! opposite orders: a lock-order inversion. `Account::deposit` and
//! `Account::audit` do the same with two fields. The remaining functions
//! are shapes that must not produce a report.

use std::sync::{Mutex, RwLock};

static LEFT: Mutex<u32> = Mutex::new(0);
static RIGHT: Mutex<u32> = Mutex::new(0);
static TABLE: RwLock<u32> = RwLock::new(0);
static INDEX: RwLock<u32> = RwLock::new(0);
static FIRST: Mutex<u32> = Mutex::new(0);
static SECOND: Mutex<u32> = Mutex::new(0);

pub fn left_then_right() -> u32 {
    let left = LEFT.lock().unwrap();
    let right = RIGHT.lock().unwrap();
    *left + *right
}

pub fn right_then_left() -> u32 {
    let right = RIGHT.lock().unwrap();
    let left = LEFT.lock().unwrap();
    *left + *right
}

pub struct Account {
    balance: Mutex<u64>,
    history: Mutex<Vec<u64>>,
}

impl Account {
    pub fn deposit(&self, amount: u64) {
        let mut balance = self.balance.lock().unwrap();
        let mut history = self.history.lock().unwrap();
        *balance += amount;
        history.push(amount);
    }

    pub fn audit(&self) -> u64 {
        let history = self.history.lock().unwrap();
        let balance = self.balance.lock().unwrap();
        *balance + history.len() as u64
    }
}

/// Two readers in opposite orders exclude nobody.
pub fn table_then_index() -> u32 {
    let table = TABLE.read().unwrap();
    let index = INDEX.read().unwrap();
    *table + *index
}

pub fn index_then_table() -> u32 {
    let index = INDEX.read().unwrap();
    let table = TABLE.read().unwrap();
    *table + *index
}

/// The first guard is dropped before the second lock is taken.
pub fn first_released_then_second() -> u32 {
    let first = FIRST.lock().unwrap();
    let seen = *first;
    drop(first);
    let second = SECOND.lock().unwrap();
    seen + *second
}

/// The opposite order, with an early return while the guard is held.
pub fn second_then_first(skip: bool) -> u32 {
    let second = SECOND.lock().unwrap();
    if skip {
        return *second;
    }
    let first = FIRST.lock().unwrap();
    *first + *second
}

/// A temporary guard is released at the end of its statement.
pub fn bump_left() {
    *LEFT.lock().unwrap() += 1;
}

/// `try_lock` does not wait: it is counted, not reported.
pub fn try_left() -> bool {
    LEFT.try_lock().is_ok()
}

/// A writer, bound through a pattern.
pub fn reset_table() {
    if let Ok(mut table) = TABLE.write() {
        *table = 0;
    }
}

pub struct Door {
    open: bool,
}

impl Door {
    /// A method named `lock` that takes no lock.
    pub fn lock(&mut self) {
        self.open = false;
    }
}

pub fn close(door: &mut Door) {
    door.lock();
}

/// A lock the producer cannot name: it arrives as a parameter.
pub fn through_parameter(lock: &Mutex<u32>) -> u32 {
    let value = lock.lock().unwrap();
    *value
}

async fn pause() {}

/// A guard that is alive across an await.
pub async fn held_across_await() -> u32 {
    let left = LEFT.lock().unwrap();
    pause().await;
    *left
}

/// A guard that is released before the await.
pub async fn released_before_await() -> u32 {
    let seen = {
        let left = LEFT.lock().unwrap();
        *left
    };
    pause().await;
    seen
}
