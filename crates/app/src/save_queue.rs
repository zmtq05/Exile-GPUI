//! One worker serializes atomic writes. Pending snapshots coalesce per path;
//! an in-flight snapshot finishes before any newer generation for that path.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

use exile_core::state::store::save_atomic_bytes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDone {
    pub path: PathBuf,
    pub generation: u64,
    pub result: Result<(), String>,
}

#[derive(Default)]
struct Pending {
    snapshots: HashMap<PathBuf, (u64, Vec<u8>)>,
    generations: HashMap<PathBuf, u64>,
    stopping: bool,
}

pub struct SaveQueue {
    shared: Arc<(Mutex<Pending>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl SaveQueue {
    /// Pass a sender from `async_channel::unbounded()`: completion delivery must
    /// never block the writer or shutdown. One message is sent per finished write.
    pub fn start(done: async_channel::Sender<SaveDone>) -> SaveQueue {
        let shared = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let (lock, wake) = &*worker_shared;
            loop {
                let (path, (generation, bytes)) = {
                    let mut pending = lock.lock().expect("save queue mutex poisoned");
                    while pending.snapshots.is_empty() && !pending.stopping {
                        pending = wake.wait(pending).expect("save queue mutex poisoned");
                    }
                    let Some(path) = pending.snapshots.keys().next().cloned() else {
                        return;
                    };
                    let snapshot = pending.snapshots.remove(&path).unwrap();
                    (path, snapshot)
                };
                let result = save_atomic_bytes(&path, &bytes).map_err(|error| error.to_string());
                // A closed receiver must not discard pending disk writes.
                let _ = done.send_blocking(SaveDone {
                    path,
                    generation,
                    result,
                });
            }
        });
        SaveQueue {
            shared,
            worker: Some(worker),
        }
    }

    /// Returns this path's monotonically increasing generation, starting at 1.
    pub fn request(&self, path: PathBuf, bytes: Vec<u8>) -> u64 {
        let (lock, wake) = &*self.shared;
        let mut pending = lock.lock().expect("save queue mutex poisoned");
        let generation = pending.generations.entry(path.clone()).or_default();
        *generation = generation.checked_add(1).expect("save generation overflow");
        let generation = *generation;
        pending.snapshots.insert(path, (generation, bytes));
        wake.notify_one();
        generation
    }

    /// Flushes every remaining path's latest snapshot and joins the worker.
    pub fn shutdown(self) {
        // Drop owns the same flush path so accidental early drops cannot detach
        // the worker or lose the final snapshot.
    }
}

impl Drop for SaveQueue {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        lock.lock().expect("save queue mutex poisoned").stopping = true;
        wake.notify_one();
        if let Some(worker) = self.worker.take() {
            worker.join().expect("save queue worker panicked");
        }
    }
}
