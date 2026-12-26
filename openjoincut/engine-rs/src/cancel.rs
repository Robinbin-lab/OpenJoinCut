//! Per-run cancellation, pause barrier and monotonic work clock.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct Gate {
    active: usize,
    parked: usize,
    frozen: Option<Instant>,
    excluded: Duration,
}

#[derive(Debug)]
struct Run {
    cancelled: AtomicBool,
    requested: AtomicBool,
    gate: Mutex<Gate>,
    wake: Condvar,
    start: Instant,
}

#[derive(Debug, Clone)]
pub struct CancelToken(Arc<Run>);

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) struct Work<'a>(&'a CancelToken);
impl Drop for Work<'_> {
    fn drop(&mut self) {
        let mut g = self.0.lock();
        g.active -= 1;
        self.0.freeze_if_ready(&mut g);
    }
}

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(Run {
            cancelled: false.into(),
            requested: false.into(),
            gate: Mutex::default(),
            wake: Condvar::new(),
            start: Instant::now(),
        }))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.0.gate.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn cancel(&self) {
        let mut g = self.lock();
        self.0.cancelled.store(true, Ordering::SeqCst);
        self.release(&mut g);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }
    pub fn reset(&self) {
        self.0.cancelled.store(false, Ordering::SeqCst);
    }
    fn release(&self, g: &mut Gate) {
        if let Some(at) = g.frozen.take() {
            g.excluded += at.elapsed();
        }
        self.0.requested.store(false, Ordering::SeqCst);
        self.0.wake.notify_all();
    }
    fn freeze_if_ready(&self, g: &mut Gate) {
        if self.pause_requested() && g.active == g.parked {
            g.frozen.get_or_insert_with(Instant::now);
        }
    }
    pub fn request_pause(&self, pause: bool) -> bool {
        let mut g = self.lock();
        if self.is_cancelled() {
            return false;
        }
        if pause {
            self.0.requested.store(true, Ordering::SeqCst);
            self.freeze_if_ready(&mut g);
        } else {
            self.release(&mut g);
        }
        true
    }
    pub fn pause_requested(&self) -> bool {
        self.0.requested.load(Ordering::SeqCst)
    }
    pub fn is_paused(&self) -> bool {
        self.lock().frozen.is_some()
    }
    pub fn active_time(&self) -> Duration {
        let g = self.lock();
        g.frozen
            .unwrap_or_else(Instant::now)
            .duration_since(self.0.start)
            .saturating_sub(g.excluded)
    }
    // Never wait while holding a queue, destination or journal lock.
    pub(crate) fn enter(&self) -> Option<Work<'_>> {
        let mut g = self
            .0
            .wake
            .wait_while(self.lock(), |_| self.pause_requested())
            .unwrap_or_else(|p| p.into_inner());
        if self.is_cancelled() {
            return None;
        }
        g.active += 1;
        Some(Work(self))
    }
    pub(crate) fn checkpoint(&self) {
        if !self.pause_requested() {
            return;
        }
        let mut g = self.lock();
        if !self.pause_requested() {
            return;
        }
        g.parked += 1;
        self.freeze_if_ready(&mut g);
        g = self
            .0
            .wake
            .wait_while(g, |_| self.pause_requested())
            .unwrap_or_else(|p| p.into_inner());
        g.parked -= 1;
    }

    // Only the owner of this unreaped child can signal it. A terminal wait
    // consumes its status; never reuse the PID or wait on it again.
    #[cfg(target_os = "macos")]
    pub(crate) fn suspend_child(
        &self,
        child: &mut std::process::Child,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        use std::{io, os::unix::process::ExitStatusExt};
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let pid = child.id() as libc::pid_t;
        if pid <= 1 {
            return Err(io::Error::other("无效的编码进程"));
        }
        let signal = |sig| {
            if unsafe { libc::kill(pid, sig) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        };
        let fail = |child: &mut std::process::Child, err: io::Error| {
            let _ = child.kill();
            let _ = child.wait();
            Err(err)
        };
        if let Err(e) = signal(libc::SIGSTOP) {
            return match child.try_wait()? {
                Some(status) => Ok(Some(status)),
                None => fail(child, e),
            };
        }
        let start = Instant::now();
        loop {
            let mut status = 0;
            let result =
                unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED | libc::WNOHANG) };
            if result == pid {
                if !libc::WIFSTOPPED(status) {
                    return Ok(Some(std::process::ExitStatus::from_raw(status)));
                }
                self.checkpoint();
                if self.is_cancelled() {
                    child.kill()?;
                } else if let Err(e) = signal(libc::SIGCONT) {
                    return fail(child, e);
                }
                return Ok(None);
            }
            if result < 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() == Some(libc::ECHILD) {
                    return Err(e);
                }
                if e.kind() != io::ErrorKind::Interrupted {
                    return fail(child, e);
                }
            }
            if self.is_cancelled() {
                child.kill()?;
                return Ok(None);
            }
            if start.elapsed() > Duration::from_secs(3) {
                return fail(
                    child,
                    io::Error::new(io::ErrorKind::TimedOut, "编码进程暂停超时"),
                );
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_not_cancelled() {
        assert!(!CancelToken::new().is_cancelled());
    }

    #[test]
    fn cancel_is_visible_across_clones() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled(), "clone 应共享同一状态");
    }

    #[test]
    fn reset_clears_flag() {
        let t = CancelToken::new();
        t.cancel();
        t.reset();
        assert!(!t.is_cancelled());
    }

    #[test]
    fn propagates_across_threads() {
        let t = CancelToken::new();
        let t2 = t.clone();
        let h = std::thread::spawn(move || {
            while !t2.is_cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            true
        });
        t.cancel();
        assert!(h.join().unwrap());
    }
}

#[cfg(test)]
mod pause_tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn pause_waits_for_save_and_freezes_work_clock() {
        let run = CancelToken::new();
        let save = run.enter().unwrap();
        let encode = run.enter().unwrap();
        assert!(run.request_pause(true));
        drop(save);
        assert!(!run.is_paused());
        drop(encode);
        assert!(run.is_paused());
        let frozen = run.active_time();
        thread::sleep(Duration::from_millis(25));
        assert_eq!(run.active_time(), frozen);
        assert!(run.request_pause(false));
        assert!(run.enter().is_some());
        assert!(!run.is_paused());
    }

    #[test]
    fn cancel_releases_parked_workers_and_prevents_pending_admission() {
        let run = CancelToken::new();
        thread::scope(|s| {
            let (tx, rx) = mpsc::channel();
            let owners: Vec<_> = (0..4).map(|_| run.enter().unwrap()).collect();
            run.request_pause(true);
            for work in owners {
                let tx = tx.clone();
                s.spawn(move || {
                    work.0.checkpoint();
                    tx.send(work.0.is_cancelled()).unwrap();
                });
            }
            s.spawn(|| assert!(run.enter().is_none()));
            let start = Instant::now();
            while !run.is_paused() && start.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(2));
            }
            let parked = run.is_paused();
            run.cancel();
            assert!(parked);
            assert!(!run.request_pause(false));
            for _ in 0..4 {
                assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
            }
        });
    }
}
