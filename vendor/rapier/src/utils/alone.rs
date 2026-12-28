//! SimpleEngine: a whole step on the calling thread.
//!
//! A small world used to run inside a pool of one thread: waking that thread, then finding its
//! caches cold, cost more than many of the steps themselves. The step now runs where it is called,
//! and everything that would split its work asks [`threads`] first.

use core::cell::Cell;

std::thread_local! {
    static ALONE: Cell<bool> = const { Cell::new(false) };
}

/// Runs `work` without handing anything to another thread.
pub fn on_this_thread<R>(work: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ALONE.set(self.0);
        }
    }
    let _restore = Restore(ALONE.replace(true));
    work()
}

/// The number of threads the current work can be split across.
pub(crate) fn threads() -> usize {
    if ALONE.get() {
        1
    } else {
        rayon::current_num_threads()
    }
}

/// The fewest items worth a task of their own: every one of them on a single thread.
pub(crate) fn min_len(usual: usize) -> usize {
    if ALONE.get() { usize::MAX } else { usual }
}
