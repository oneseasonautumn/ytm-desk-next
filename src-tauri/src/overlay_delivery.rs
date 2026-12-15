//! Overlay updates are complete snapshots, not commands. Keep the newest one
//! while the pipe is busy; the writer computes its delta against the last write.
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub(super) struct Sender<T> {
    next: Arc<Mutex<Option<T>>>,
    wake: mpsc::SyncSender<()>,
}

pub(super) struct Receiver<T> {
    next: Arc<Mutex<Option<T>>>,
    wake: mpsc::Receiver<()>,
}

pub(super) fn latest<T>() -> (Sender<T>, Receiver<T>) {
    let next = Arc::new(Mutex::new(None));
    let (wake, rx) = mpsc::sync_channel(1);
    (
        Sender {
            next: next.clone(),
            wake,
        },
        Receiver { next, wake: rx },
    )
}

impl<T> Sender<T> {
    pub(super) fn send(&self, data: T) -> Result<(), &'static str> {
        *self.next.lock().map_err(|_| "snapshot unavailable")? = Some(data);
        match self.wake.try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(())) => Ok(()),
            Err(mpsc::TrySendError::Disconnected(())) => Err("renderer disconnected"),
        }
    }
}

impl<T> Receiver<T> {
    pub(super) fn recv(&self) -> Option<T> {
        loop {
            self.wake.recv().ok()?;
            if let Some(data) = self.next.lock().ok()?.take() {
                return Some(data);
            }
        }
    }
}

// Only expect proof of a paint when new data is sent. Paused lyrics do not
// need a timer or a continuous stream of acknowledgements.
#[derive(Default)]
pub(super) struct Probe {
    id: u32,
    pending: Option<Instant>,
    last: Option<Instant>,
}

impl Probe {
    pub(super) fn reset(&mut self) {
        self.pending = None;
        self.last = None;
    }

    pub(super) fn request(&mut self, now: Instant) -> u32 {
        if self.pending.is_none() {
            if self
                .last
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
            {
                return 0;
            }
            self.id = self.id.wrapping_add(1).max(1);
            self.pending = Some(now);
            self.last = Some(now);
        }
        // Repeat the same request when the queue coalesces frames.
        self.id
    }

    pub(super) fn overdue(&mut self, now: Instant, acknowledged: u32) -> bool {
        if acknowledged == self.id {
            self.pending = None;
        }
        self.pending
            .is_some_and(|at| now.duration_since(at) >= Duration::from_secs(6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_keeps_final_snapshot_even_if_pipe_is_busy() {
        let (tx, rx) = latest();
        for i in 0..10000 {
            tx.send(i).unwrap();
        }
        assert_eq!(rx.recv(), Some(9999));
        drop(rx);
        assert!(tx.send(1).is_err());
    }

    #[test]
    fn concurrent_updates_do_not_lose_the_final_state() {
        let (tx, rx) = latest();
        let reader = std::thread::spawn(move || {
            let mut last = None;
            while let Some(i) = rx.recv() {
                assert!(last.is_none_or(|old| old < i));
                last = Some(i);
            }
            last
        });
        for i in 0..10000 {
            tx.send(i).unwrap();
        }
        drop(tx);
        assert_eq!(reader.join().unwrap(), Some(9999));
    }

    #[test]
    fn missing_paint_times_out_despite_further_updates() {
        let mut probe = Probe::default();
        let t = Instant::now();
        let id = probe.request(t);
        assert_eq!(probe.request(t + Duration::from_secs(5)), id);
        assert!(probe.overdue(t + Duration::from_secs(6), 0));
        probe.reset();
        let new = probe.request(t + Duration::from_secs(7));
        assert_ne!(id, new);
        assert!(probe.overdue(t + Duration::from_secs(14), id));
    }

    #[test]
    fn paused_or_hidden_does_not_need_repeated_paints() {
        let mut probe = Probe::default();
        let t = Instant::now();
        let id = probe.request(t);
        assert!(!probe.overdue(t, id));
        assert_eq!(probe.request(t), 0);
        assert!(!probe.overdue(t + Duration::from_secs(600), id));
        probe.request(t + Duration::from_secs(601));
        probe.reset();
        assert!(!probe.overdue(t + Duration::from_secs(900), id));
    }
}
