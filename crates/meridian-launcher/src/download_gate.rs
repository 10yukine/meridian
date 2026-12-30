//! A download worker gate. Pausing closes admission; a paused indication is
//! only published once every admitted operation has finished or been dropped.
//! Nothing here holds a mutex across I/O or makes an async worker sleep.

use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    Pausing,
    Paused,
    Cancelled,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    Paused,
    Cancelled,
    Complete,
}
struct Inner {
    state: State,
    active: usize,
}
pub(crate) struct DownloadGate(Mutex<Inner>);
pub(crate) struct Permit<'a>(&'a DownloadGate);

impl Default for DownloadGate {
    fn default() -> Self {
        Self(Mutex::new(Inner {
            state: State::Running,
            active: 0,
        }))
    }
}
impl DownloadGate {
    pub(crate) fn state(&self) -> State {
        self.0.lock().unwrap().state
    }

    pub(crate) fn admit(&self) -> Result<Permit<'_>, Wait> {
        let mut inner = self.0.lock().unwrap();
        match inner.state {
            State::Running => {
                inner.active += 1;
                Ok(Permit(self))
            }
            State::Pausing | State::Paused => Err(Wait::Paused),
            State::Cancelled => Err(Wait::Cancelled),
            State::Complete => Err(Wait::Complete),
        }
    }

    pub(crate) fn pause(&self) -> bool {
        let mut inner = self.0.lock().unwrap();
        if inner.state != State::Running {
            return false;
        }
        inner.state = if inner.active == 0 {
            State::Paused
        } else {
            State::Pausing
        };
        true
    }

    pub(crate) fn resume(&self) -> bool {
        let mut inner = self.0.lock().unwrap();
        if !matches!(inner.state, State::Paused | State::Pausing) {
            return false;
        }
        inner.state = State::Running;
        true
    }

    pub(crate) fn cancel(&self) {
        let mut inner = self.0.lock().unwrap();
        if inner.state != State::Complete {
            inner.state = State::Cancelled;
        }
    }

    /// Stage transition and pause race under the same lock. If pause won,
    /// the caller must wait for resume instead of entering Verify.
    pub(crate) fn complete(&self) -> bool {
        let mut inner = self.0.lock().unwrap();
        if inner.state != State::Running || inner.active != 0 {
            return false;
        }
        inner.state = State::Complete;
        true
    }
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut inner = self.0.0.lock().unwrap();
        inner.active -= 1;
        if inner.active == 0 && inner.state == State::Pausing {
            inner.state = State::Paused;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn pause_acknowledges_only_after_both_writers_quiesce() {
        let gate = DownloadGate::default();
        let first = gate.admit().unwrap();
        let second = gate.admit().unwrap();
        assert!(gate.pause());
        assert_eq!(gate.state(), State::Pausing);
        assert_eq!(gate.admit().err(), Some(Wait::Paused));
        drop(first);
        assert_eq!(gate.state(), State::Pausing);
        drop(second);
        assert_eq!(gate.state(), State::Paused);
        assert!(gate.resume());
        assert!(gate.admit().is_ok());
    }

    #[test]
    fn cancellation_wins_over_pause_and_resume() {
        let gate = DownloadGate::default();
        let pending = gate.admit().unwrap();
        gate.pause();
        gate.cancel();
        drop(pending);
        assert_eq!(gate.state(), State::Cancelled);
        assert_eq!(gate.admit().err(), Some(Wait::Cancelled));
        assert!(!gate.resume());
        assert!(!gate.complete());
    }

    #[test]
    fn a_paused_transfer_cannot_advance_to_verify() {
        let gate = DownloadGate::default();
        assert!(gate.pause());
        assert!(!gate.complete());
        assert!(gate.resume());
        assert!(gate.complete());
        assert!(!gate.pause());
        assert_eq!(gate.admit().err(), Some(Wait::Complete));
    }

    #[test]
    fn a_new_install_does_not_inherit_cancel_or_pause() {
        let old = DownloadGate::default();
        let new = DownloadGate::default();
        old.pause();
        old.cancel();
        assert!(new.admit().is_ok());
        assert_eq!(new.state(), State::Running);
    }

    #[test]
    fn admission_stays_closed_to_parallel_workers_when_paused() {
        let gate = Arc::new(DownloadGate::default());
        let barrier = Arc::new(Barrier::new(5));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let (gate, barrier) = (&gate, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    assert_eq!(gate.admit().err(), Some(Wait::Paused));
                    barrier.wait();
                    barrier.wait();
                    assert!(gate.admit().is_ok());
                });
            }
            assert!(gate.pause());
            barrier.wait();
            barrier.wait();
            assert!(gate.resume());
            barrier.wait();
        });
    }
}
