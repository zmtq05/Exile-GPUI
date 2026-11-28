//! One worker serializes atomic writes and removals. Pending operations coalesce
//! per path; an in-flight operation finishes before its latest successor.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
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

enum Operation {
    Write(Vec<u8>),
    Remove,
}

#[derive(Default)]
struct Pending {
    operations: HashMap<PathBuf, (u64, Operation)>,
    generations: HashMap<PathBuf, u64>,
    stopping: bool,
}

/// Foreground completion barrier: path/generation and slot lifetime must all match.
#[derive(Default)]
pub struct SaveTracker {
    latest: HashMap<PathBuf, (u64, u8, u64)>,
}

impl SaveTracker {
    pub fn record(&mut self, path: PathBuf, generation: u64, slot: u8, epoch: u64) {
        self.latest.insert(path, (generation, slot, epoch));
    }

    pub fn accepts(&self, done: &SaveDone, epoch: impl FnOnce(u8) -> Option<u64>) -> bool {
        self.latest
            .get(&done.path)
            .is_some_and(|&(generation, slot, expected_epoch)| {
                generation == done.generation && epoch(slot) == Some(expected_epoch)
            })
    }
}

pub struct SaveQueue {
    shared: Arc<(Mutex<Pending>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl SaveQueue {
    /// Pass a sender from `async_channel::unbounded()`: completion delivery must
    /// never block the worker or shutdown. One message is sent per finished operation.
    pub fn start(done: async_channel::Sender<SaveDone>) -> SaveQueue {
        Self::start_with_writer(done, |path, bytes| {
            save_atomic_bytes(path, bytes).map_err(|error| error.to_string())
        })
    }

    // Keep the real queue/worker ordering while unit tests gate the disk commit.
    fn start_with_writer(
        done: async_channel::Sender<SaveDone>,
        mut write: impl FnMut(&Path, &[u8]) -> Result<(), String> + Send + 'static,
    ) -> SaveQueue {
        let shared = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let (lock, wake) = &*worker_shared;
            loop {
                let (path, (generation, operation)) = {
                    let mut pending = lock.lock().expect("save queue mutex poisoned");
                    while pending.operations.is_empty() && !pending.stopping {
                        pending = wake.wait(pending).expect("save queue mutex poisoned");
                    }
                    let Some(path) = pending.operations.keys().next().cloned() else {
                        return;
                    };
                    let snapshot = pending.operations.remove(&path).unwrap();
                    (path, snapshot)
                };
                let result = match operation {
                    Operation::Write(bytes) => write(&path, &bytes),
                    Operation::Remove => match fs::remove_file(&path) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(error) => Err(error.to_string()),
                    },
                };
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
        self.enqueue(path, Operation::Write(bytes))
    }

    /// A remove supersedes a pending write and follows any in-flight operation.
    pub fn remove(&self, path: PathBuf) -> u64 {
        self.enqueue(path, Operation::Remove)
    }

    fn enqueue(&self, path: PathBuf, operation: Operation) -> u64 {
        let (lock, wake) = &*self.shared;
        let mut pending = lock.lock().expect("save queue mutex poisoned");
        let generation = pending.generations.entry(path.clone()).or_default();
        *generation = generation.checked_add(1).expect("save generation overflow");
        let generation = *generation;
        pending.operations.insert(path, (generation, operation));
        wake.notify_one();
        generation
    }

    /// Flushes every remaining path's latest operation and joins the worker.
    pub fn shutdown(self) {
        // Drop owns the same flush path so accidental early drops cannot detach
        // the worker or lose the final snapshot.
    }
}

impl Drop for SaveQueue {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stopping = true;
        wake.notify_one();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            log::error!("save queue worker panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "exile-save-barrier-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct PausedQueue {
        queue: SaveQueue,
        entered: mpsc::Receiver<()>,
        release: Option<mpsc::Sender<()>>,
    }

    impl PausedQueue {
        fn start(done: async_channel::Sender<SaveDone>) -> Self {
            let (entered_tx, entered) = mpsc::channel();
            let (release, release_rx) = mpsc::channel();
            let mut first = true;
            let queue = SaveQueue::start_with_writer(done, move |path, bytes| {
                if first {
                    first = false;
                    entered_tx.send(()).unwrap();
                    // Hold the dequeued write before its real atomic disk commit.
                    // Closing the sender also releases this wait during unwinding.
                    let _ = release_rx.recv();
                }
                save_atomic_bytes(path, bytes).map_err(|error| error.to_string())
            });
            Self {
                queue,
                entered,
                release: Some(release),
            }
        }

        fn wait_for_write(&self) {
            self.entered
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("worker must dequeue the first write");
        }
    }

    impl Drop for PausedQueue {
        fn drop(&mut self) {
            // Release before SaveQueue's automatic field drop joins its worker.
            self.release.take();
        }
    }

    #[test]
    fn delete_after_inflight_write_does_not_resurrect_slot() {
        let dir = TempDir::new();
        let path = dir.0.join("slot.json");
        fs::write(&path, b"existing").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        assert_eq!(paused.queue.request(path.clone(), b"old".to_vec()), 1);
        paused.wait_for_write();
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        assert_eq!(paused.queue.remove(path.clone()), 2);
        assert!(rx.try_recv().is_err(), "the old write is not complete");
        drop(paused);
        let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert_eq!(
            completions,
            [
                SaveDone {
                    path: path.clone(),
                    generation: 1,
                    result: Ok(()),
                },
                SaveDone {
                    path: path.clone(),
                    generation: 2,
                    result: Ok(()),
                },
            ]
        );
        assert!(!path.exists());
    }

    #[test]
    fn delete_then_recreate_after_inflight_write_keeps_latest_bytes() {
        let dir = TempDir::new();
        let path = dir.0.join("slot.json");
        fs::write(&path, b"existing").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let paused = PausedQueue::start(tx);
        assert_eq!(paused.queue.request(path.clone(), b"old".to_vec()), 1);
        paused.wait_for_write();
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        assert_eq!(paused.queue.remove(path.clone()), 2);
        assert_eq!(paused.queue.request(path.clone(), b"recreated".to_vec()), 3);
        assert!(rx.try_recv().is_err(), "the old write is not complete");
        drop(paused);
        let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        // The in-flight write cannot coalesce away; the pending remove can.
        assert_eq!(
            completions,
            [
                SaveDone {
                    path: path.clone(),
                    generation: 1,
                    result: Ok(()),
                },
                SaveDone {
                    path: path.clone(),
                    generation: 3,
                    result: Ok(()),
                },
            ]
        );
        assert_eq!(fs::read(path).unwrap(), b"recreated");
    }
}
