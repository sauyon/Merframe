//! Keeping hold of things found in game memory from one read to the next. Finding something,
//! like a HUD script's table, means walking the Lua state or scanning the heap, far too slow
//! to do on every read, and what was found goes stale when the game rebuilds it, as it does
//! between missions. So a watcher keeps where it found something, reads from there, and looks
//! again on a schedule: [`Due`] says when, and [`Background`] runs a search too slow for the
//! reading thread on a thread of its own.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use tracing::debug;

/// When something was last looked for, to look for it again once enough time has passed.
#[derive(Debug, Default, Clone, Copy)]
pub struct Due(Option<Instant>);

impl Due {
    /// Whether `every` has passed since this last said so, or it never has; if so, the wait
    /// starts over from now.
    pub fn take(&mut self, every: Duration) -> bool {
        let due = self.0.is_none_or(|at| at.elapsed() >= every);
        if due {
            self.0 = Some(Instant::now());
        }
        due
    }
}

/// A search run on a thread of its own, started again while it finds nothing: after `every`,
/// doubling each time it misses up to `max`, so a search that can't succeed yet, as for a HUD
/// in a menu without one, doesn't run all the time, and one that can is soon tried again.
#[derive(Debug)]
pub struct Background<T> {
    name: &'static str,
    every: Duration,
    max: Duration,
    due: Due,
    running: Option<mpsc::Receiver<Option<T>>>,
    /// Searches in a row that found nothing.
    misses: u32,
}

impl<T: Send + 'static> Background<T> {
    /// `name` names the thread searches run on.
    pub fn new(name: &'static str, every: Duration, max: Duration) -> Self {
        Self {
            name,
            every,
            max,
            due: Due::default(),
            running: None,
            misses: 0,
        }
    }

    /// What the last search found, once it has finished: `Some(None)` when it found nothing,
    /// `None` while it is still running, if it died without an answer, or none has run since
    /// this last returned one.
    pub fn finished(&mut self) -> Option<Option<T>> {
        let found = match self.running.as_ref()?.try_recv() {
            Ok(found) => found,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                return None;
            }
        };
        self.running = None;
        self.misses = if found.is_some() { 0 } else { self.misses + 1 };
        Some(found)
    }

    /// Starts `search` on its own thread, unless a search is running or the last started too
    /// recently.
    pub fn start(&mut self, search: impl FnOnce() -> Option<T> + Send + 'static) {
        let every = self
            .every
            .saturating_mul(1 << self.misses.min(3))
            .min(self.max);
        if self.running.is_some() || !self.due.take(every) {
            return;
        }
        let (sender, running) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name(self.name.into())
            .spawn(move || {
                let _ = sender.send(search());
            });
        match spawned {
            Ok(_) => self.running = Some(running),
            Err(error) => debug!(%error, name = self.name, "Search not started"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_at_first_then_only_after_the_wait() {
        let mut due = Due::default();
        assert!(due.take(Duration::from_secs(60)));
        assert!(!due.take(Duration::from_secs(60)));
        assert!(due.take(Duration::ZERO));
    }

    fn wait<T: Send + 'static>(search: &mut Background<T>) -> Option<T> {
        let started = Instant::now();
        loop {
            if let Some(found) = search.finished() {
                return found;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "search never finished"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn background_search_reports_once_and_waits_before_another() {
        let mut search = Background::new("test search", Duration::from_secs(60), Duration::MAX);
        assert_eq!(search.finished(), None);
        search.start(|| Some(7));
        assert_eq!(wait(&mut search), Some(7));
        assert_eq!(search.finished(), None);
        // Too soon after the last: nothing starts.
        search.start(|| Some(8));
        assert_eq!(search.finished(), None);
    }

    #[test]
    fn misses_are_counted_and_a_find_resets_them() {
        let mut search = Background::new("test search", Duration::ZERO, Duration::ZERO);
        search.start(|| None::<u8>);
        assert_eq!(wait(&mut search), None);
        assert_eq!(search.misses, 1);
        search.start(|| Some(1));
        assert_eq!(wait(&mut search), Some(1));
        assert_eq!(search.misses, 0);
    }
}
