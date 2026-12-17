use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub enum TaskState<T> {
    Pending,
    Ready(T),
    Cancelled,
    Failed(String),
}

struct SharedTask<T> {
    state: Mutex<TaskState<T>>,
    cv: Condvar,
    cancelled: AtomicBool,
}

pub struct JoinHandle<T> {
    id: TaskId,
    shared: Arc<SharedTask<T>>,
}

impl<T> Clone for JoinHandle<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T: Clone> JoinHandle<T> {
    pub fn id(&self) -> TaskId {
        self.id
    }

    pub fn cancel(&self) {
        self.shared.cancelled.store(true, Ordering::SeqCst);
        let mut guard = self.shared.state.lock().unwrap();
        if matches!(*guard, TaskState::Pending) {
            *guard = TaskState::Cancelled;
            self.shared.cv.notify_all();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::SeqCst)
    }

    pub fn is_done(&self) -> bool {
        let guard = self.shared.state.lock().unwrap();
        !matches!(*guard, TaskState::Pending)
    }

    pub fn await_result(&self) -> Result<T, String> {
        let mut guard = self.shared.state.lock().unwrap();
        while matches!(*guard, TaskState::Pending) {
            guard = self.shared.cv.wait(guard).unwrap();
        }
        match &*guard {
            TaskState::Ready(v) => Ok(v.clone()),
            TaskState::Cancelled => Err("Task was cancelled".to_string()),
            TaskState::Failed(err) => Err(err.clone()),
            TaskState::Pending => unreachable!(),
        }
    }
}

pub struct Executor {
    next_id: AtomicU64,
}

impl Default for Executor {
    fn default() -> Self {
        Self::new()
    }
}

impl Executor {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
        }
    }

    pub fn spawn<F, T>(&self, f: F) -> JoinHandle<T>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + Clone + 'static,
    {
        let id = TaskId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let shared = Arc::new(SharedTask {
            state: Mutex::new(TaskState::Pending),
            cv: Condvar::new(),
            cancelled: AtomicBool::new(false),
        });
        let worker_shared = Arc::clone(&shared);

        thread::spawn(move || {
            if worker_shared.cancelled.load(Ordering::SeqCst) {
                return;
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let mut guard = worker_shared.state.lock().unwrap();
            if matches!(*guard, TaskState::Pending) {
                *guard = match outcome {
                    Ok(Ok(val)) => TaskState::Ready(val),
                    Ok(Err(err)) => TaskState::Failed(err),
                    Err(_) => TaskState::Failed("Task panicked".to_string()),
                };
            }
            worker_shared.cv.notify_all();
        });

        JoinHandle { id, shared }
    }

    pub fn block_on<F, T>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + Clone + 'static,
    {
        self.spawn(f).await_result()
    }
}

/// Structured concurrency scope: ensures all spawned child tasks complete or are
/// cancelled before the scope exits, propagating the first failure.
pub struct TaskScope {
    executor: Executor,
    handles: Mutex<Vec<Box<dyn ScopeTask + Send>>>,
}

trait ScopeTask {
    fn cancel_task(&self);
    fn join_task(&self) -> Result<(), String>;
}

impl<T: Clone + Send + 'static> ScopeTask for JoinHandle<T> {
    fn cancel_task(&self) {
        self.cancel();
    }
    fn join_task(&self) -> Result<(), String> {
        self.await_result().map(|_| ())
    }
}

impl Default for TaskScope {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskScope {
    pub fn new() -> Self {
        Self {
            executor: Executor::new(),
            handles: Mutex::new(Vec::new()),
        }
    }

    pub fn spawn<F, T>(&self, f: F) -> JoinHandle<T>
    where
        F: FnOnce() -> Result<T, String> + Send + 'static,
        T: Send + Clone + 'static,
    {
        let handle = self.executor.spawn(f);
        self.handles.lock().unwrap().push(Box::new(handle.clone()));
        handle
    }

    pub fn cancel_all(&self) {
        let guard = self.handles.lock().unwrap();
        for h in guard.iter() {
            h.cancel_task();
        }
    }

    pub fn join_all(&self) -> Result<(), String> {
        let guard = self.handles.lock().unwrap();
        let mut first_err: Option<String> = None;
        for h in guard.iter() {
            if let Err(e) = h.join_task() {
                if first_err.is_none() {
                    first_err = Some(e);
                    for other in guard.iter() {
                        other.cancel_task();
                    }
                }
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl Drop for TaskScope {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_executor_spawn_and_await() {
        let exec = Executor::new();
        let h1 = exec.spawn(|| Ok(20));
        let h2 = exec.spawn(|| Ok(22));
        assert_eq!(h1.await_result().unwrap() + h2.await_result().unwrap(), 42);
    }

    #[test]
    fn test_structured_task_scope_success_and_cancellation() {
        let scope = TaskScope::new();
        let sum = Arc::new(Mutex::new(0));
        for i in 1..=4 {
            let s = Arc::clone(&sum);
            scope.spawn(move || {
                *s.lock().unwrap() += i;
                Ok(())
            });
        }
        scope.join_all().unwrap();
        assert_eq!(*sum.lock().unwrap(), 10);

        let err_scope = TaskScope::new();
        let h_fail = err_scope.spawn(|| Err::<(), String>("boom".to_string()));
        let _ = h_fail.await_result();
        let res = err_scope.join_all();
        assert_eq!(res, Err("boom".to_string()));
    }
}
