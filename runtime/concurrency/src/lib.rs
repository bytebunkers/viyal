use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

struct ChannelInner<T> {
    queue: VecDeque<T>,
    closed: bool,
    capacity: Option<usize>,
}

pub struct Sender<T> {
    inner: Arc<(Mutex<ChannelInner<T>>, Condvar, Condvar)>,
}

pub struct Receiver<T> {
    inner: Arc<(Mutex<ChannelInner<T>>, Condvar, Condvar)>,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T> Clone for Receiver<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let inner = Arc::new((
        Mutex::new(ChannelInner {
            queue: VecDeque::new(),
            closed: false,
            capacity: None,
        }),
        Condvar::new(),
        Condvar::new(),
    ));
    (
        Sender {
            inner: Arc::clone(&inner),
        },
        Receiver { inner },
    )
}

pub fn bounded<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    let inner = Arc::new((
        Mutex::new(ChannelInner {
            queue: VecDeque::with_capacity(capacity),
            closed: false,
            capacity: Some(capacity.max(1)),
        }),
        Condvar::new(),
        Condvar::new(),
    ));
    (
        Sender {
            inner: Arc::clone(&inner),
        },
        Receiver { inner },
    )
}

impl<T> Sender<T> {
    pub fn send(&self, value: T) -> Result<(), String> {
        let (lock, not_empty, not_full) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        while !guard.closed {
            if let Some(cap) = guard.capacity {
                if guard.queue.len() >= cap {
                    guard = not_full.wait(guard).unwrap();
                    continue;
                }
            }
            guard.queue.push_back(value);
            not_empty.notify_one();
            return Ok(());
        }
        Err("Cannot send on closed channel".to_string())
    }

    pub fn close(&self) {
        let (lock, not_empty, not_full) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        guard.closed = true;
        not_empty.notify_all();
        not_full.notify_all();
    }
}

impl<T> Receiver<T> {
    pub fn recv(&self) -> Option<T> {
        let (lock, not_empty, not_full) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        loop {
            if let Some(val) = guard.queue.pop_front() {
                not_full.notify_one();
                return Some(val);
            }
            if guard.closed {
                return None;
            }
            guard = not_empty.wait(guard).unwrap();
        }
    }

    pub fn try_recv(&self) -> Option<T> {
        let (lock, _, not_full) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        let val = guard.queue.pop_front();
        if val.is_some() {
            not_full.notify_one();
        }
        val
    }
}

pub struct WaitGroup {
    count: Arc<(Mutex<usize>, Condvar)>,
}

impl Default for WaitGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for WaitGroup {
    fn clone(&self) -> Self {
        Self {
            count: Arc::clone(&self.count),
        }
    }
}

impl WaitGroup {
    pub fn new() -> Self {
        Self {
            count: Arc::new((Mutex::new(0), Condvar::new())),
        }
    }

    pub fn add(&self, delta: usize) {
        let (lock, _) = &*self.count;
        let mut c = lock.lock().unwrap();
        *c += delta;
    }

    pub fn done(&self) {
        let (lock, cv) = &*self.count;
        let mut c = lock.lock().unwrap();
        if *c > 0 {
            *c -= 1;
        }
        if *c == 0 {
            cv.notify_all();
        }
    }

    pub fn wait(&self) {
        let (lock, cv) = &*self.count;
        let mut c = lock.lock().unwrap();
        while *c > 0 {
            c = cv.wait(c).unwrap();
        }
    }
}

#[derive(Clone)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
    epoch: Arc<AtomicUsize>,
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancellationToken {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            epoch: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn test_channel_and_waitgroup() {
        let (tx, rx) = channel::<i64>();
        let wg = WaitGroup::new();
        wg.add(1);
        let wg_worker = wg.clone();
        thread::spawn(move || {
            tx.send(10).unwrap();
            tx.send(32).unwrap();
            tx.close();
            wg_worker.done();
        });
        wg.wait();
        let a = rx.recv().unwrap();
        let b = rx.recv().unwrap();
        assert_eq!(a + b, 42);
        assert_eq!(rx.recv(), None);
    }
}
