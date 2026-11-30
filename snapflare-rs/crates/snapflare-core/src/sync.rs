//! The one lock the event loop's thread may wait on: `ShortLock::hold` runs
//! a short closure of field reads and writes under it, so whoever holds it
//! lets go within microseconds. A lock a worker holds for real work stays a
//! plain `Mutex`, which the loop only tries.

use std::sync::{Mutex, PoisonError, TryLockError};

/// A `Mutex` whose only blocking entry is [`ShortLock::hold`].
#[derive(Debug, Default)]
pub struct ShortLock<T>(Mutex<T>);

impl<T> ShortLock<T> {
    pub const fn new(value: T) -> Self { ShortLock(Mutex::new(value)) }

    /// Runs `f` on the value under the lock. A lock left poisoned by a
    /// panicking holder is taken anyway: every holder writes whole fields, so
    /// the value is never half changed.
    #[expect(clippy::disallowed_methods,
             reason = "NOT-BLOCKING: every holder runs only a short closure of field reads and writes, so the wait is that long")]
    pub fn hold<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut value = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut value)
    }

    /// Runs `f` under the lock only when it is free right now; `None` when
    /// another holder has it (the panic hook, which may run on the thread
    /// that holds it, never waits).
    pub fn try_hold<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        match self.0.try_lock() {
            Ok(mut value) => Some(f(&mut value)),
            Err(TryLockError::Poisoned(p)) => Some(f(&mut p.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poisoned_lock_is_still_held() {
        let lock = std::sync::Arc::new(ShortLock::new(1));
        let held = lock.clone();
        let _ = std::thread::spawn(move || held.hold(|_| panic!("poison it"))).join();
        assert_eq!(lock.hold(|v| { *v += 1; *v }), 2);
    }

    #[test]
    fn a_try_inside_a_hold_gives_up_instead_of_waiting() {
        let lock = ShortLock::new(1);
        assert_eq!(lock.hold(|_| lock.try_hold(|v| *v)), None);
        assert_eq!(lock.try_hold(|v| *v), Some(1));
    }
}
