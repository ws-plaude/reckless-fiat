use crate::sources::Currency;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Condvar, Mutex},
    thread::{Builder, Scope, ScopedJoinHandle},
};

type Task<'scope> = Box<dyn FnOnce() + Send + 'scope>;

const SHARED_WORKERS: usize = 2;
pub(crate) const WORKERS: usize = Currency::ALL.len() + SHARED_WORKERS;

#[derive(Clone, Copy)]
enum Worker {
    Dedicated(Currency),
    Shared,
}

struct Queue<'scope> {
    lanes: BTreeMap<Currency, VecDeque<Task<'scope>>>,
    capacity: usize,
    next_shared: usize,
    closed: bool,
}

impl<'scope> Queue<'scope> {
    fn new(capacity: usize) -> Self {
        Self {
            lanes: Currency::ALL
                .into_iter()
                .map(|currency| (currency, VecDeque::with_capacity(capacity)))
                .collect(),
            capacity,
            next_shared: 0,
            closed: false,
        }
    }

    fn push(&mut self, currency: Currency, task: Task<'scope>) -> Result<(), &'static str> {
        if self.closed {
            return Err("fiat worker pool stopped");
        }
        let lane = self
            .lanes
            .get_mut(&currency)
            .ok_or("missing fiat currency queue")?;
        if lane.len() >= self.capacity {
            return Err("fiat currency queue is full");
        }
        lane.push_back(task);
        Ok(())
    }

    fn pop(&mut self, worker: Worker) -> Option<Task<'scope>> {
        match worker {
            Worker::Dedicated(currency) => self.lanes.get_mut(&currency)?.pop_front(),
            Worker::Shared => self.pop_shared(),
        }
    }

    fn pop_shared(&mut self) -> Option<Task<'scope>> {
        for _ in Currency::ALL {
            let currency = Currency::ALL[self.next_shared];
            self.next_shared = (self.next_shared + 1) % Currency::ALL.len();
            if let Some(task) = self.lanes.get_mut(&currency)?.pop_front() {
                return Some(task);
            }
        }
        None
    }
}

impl Worker {
    fn run(self, queue: &Mutex<Queue<'_>>, ready: &Condvar) {
        while let Some(task) = self.next_task(queue, ready) {
            task();
        }
    }

    fn next_task<'scope>(
        self,
        queue: &Mutex<Queue<'scope>>,
        ready: &Condvar,
    ) -> Option<Task<'scope>> {
        let mut queue = queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if let Some(task) = queue.pop(self) {
                return Some(task);
            }
            if queue.closed {
                return None;
            }
            queue = ready
                .wait(queue)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

pub(crate) struct Pool<'scope> {
    queue: Arc<Mutex<Queue<'scope>>>,
    ready: Arc<Condvar>,
    handles: Vec<ScopedJoinHandle<'scope, ()>>,
}

impl<'scope> Pool<'scope> {
    pub(crate) fn new<'env>(
        scope: &'scope Scope<'scope, 'env>,
        capacity: usize,
    ) -> Result<Self, &'static str> {
        let mut pool = Self {
            queue: Arc::new(Mutex::new(Queue::new(capacity))),
            ready: Arc::new(Condvar::new()),
            handles: Vec::with_capacity(WORKERS),
        };
        let workers = Currency::ALL
            .into_iter()
            .map(Worker::Dedicated)
            .chain((0..SHARED_WORKERS).map(|_| Worker::Shared));
        for (index, worker) in workers.enumerate() {
            let queue = pool.queue.clone();
            let ready = pool.ready.clone();
            let handle = Builder::new()
                .name(format!("fiat-fetch-{index}"))
                .spawn_scoped(scope, move || worker.run(&queue, &ready))
                .map_err(|_| "could not start fiat fetch worker")?;
            pool.handles.push(handle);
        }
        Ok(pool)
    }

    pub(crate) fn execute(
        &self,
        currency: Currency,
        task: Task<'scope>,
    ) -> Result<(), &'static str> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(currency, task)?;
        self.ready.notify_all();
        Ok(())
    }

    pub(crate) fn join(&mut self) -> Result<(), &'static str> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .closed = true;
        self.ready.notify_all();
        let mut result = Ok(());
        for handle in self.handles.drain(..) {
            if handle.join().is_err() {
                result = Err("fiat fetch worker panicked");
            }
        }
        result
    }

    #[cfg(test)]
    pub(crate) fn worker_count(&self) -> usize {
        self.handles.len()
    }
}

#[cfg(test)]
mod tests;

impl Drop for Pool<'_> {
    fn drop(&mut self) {
        // Join even during partial construction or unwinding before plugin unload.
        let _ = self.join();
    }
}
