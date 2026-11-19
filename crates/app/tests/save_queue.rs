use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use exile_app::save_queue::SaveQueue;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "exile-save-{}-{}",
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

#[test]
fn writes_file() {
    let dir = TempDir::new();
    let path = dir.0.join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(queue.request(path.clone(), b"snapshot".to_vec()), 1);
    let done = rx.recv_blocking().unwrap();
    assert_eq!(done.path, path);
    assert_eq!(done.generation, 1);
    assert_eq!(done.result, Ok(()));
    assert_eq!(fs::read(path).unwrap(), b"snapshot");
    queue.shutdown();
}

#[test]
fn latest_snapshot_wins() {
    let dir = TempDir::new();
    let path = dir.0.join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    for generation in 1..=50 {
        assert_eq!(
            queue.request(path.clone(), vec![generation as u8; generation as usize]),
            generation
        );
    }
    queue.shutdown();
    assert_eq!(fs::read(&path).unwrap(), vec![50; 50]);
    let mut generations = Vec::new();
    while let Ok(done) = rx.recv_blocking() {
        assert_eq!(done.path, path);
        assert_eq!(done.result, Ok(()));
        generations.push(done.generation);
    }
    assert!(!generations.is_empty());
    assert!(generations.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(generations.last(), Some(&50));
}

#[test]
fn shutdown_flushes() {
    let dir = TempDir::new();
    let a = dir.0.join("a.json");
    let b = dir.0.join("b.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(queue.request(a.clone(), b"old".to_vec()), 1);
    assert_eq!(queue.request(b.clone(), b"other".to_vec()), 1);
    assert_eq!(queue.request(a.clone(), b"last".to_vec()), 2);
    queue.shutdown();
    assert_eq!(fs::read(a).unwrap(), b"last");
    assert_eq!(fs::read(b).unwrap(), b"other");
    assert!(rx.is_closed());
}

#[test]
fn failure_is_reported_and_worker_continues() {
    let dir = TempDir::new();
    let blocked = dir.0.join("blocked");
    fs::write(&blocked, b"not a directory").unwrap();
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    let bad_path = blocked.join("slot.json");
    queue.request(bad_path.clone(), vec![1]);
    let done = rx.recv_blocking().unwrap();
    assert_eq!(done.path, bad_path);
    assert!(done.result.is_err());
    let path = dir.0.join("good.json");
    queue.request(path.clone(), vec![2]);
    queue.shutdown();
    assert_eq!(fs::read(path).unwrap(), vec![2]);
}

#[test]
fn dropped_completion_receiver_does_not_prevent_flush() {
    let dir = TempDir::new();
    let path = dir.0.join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    drop(rx);
    let queue = SaveQueue::start(tx);
    queue.request(path.clone(), vec![3]);
    queue.shutdown();
    assert_eq!(fs::read(path).unwrap(), vec![3]);
}

#[test]
fn delete_after_completed_write_removes_slot() {
    let dir = TempDir::new();
    let path = dir.0.join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(queue.request(path.clone(), b"old".to_vec()), 1);
    let first = rx.recv_blocking().unwrap();
    assert_eq!(first.path, path);
    assert_eq!(first.generation, 1);
    assert_eq!(first.result, Ok(()));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    let removed = queue.remove(path.clone());
    queue.shutdown();
    assert!(!path.exists());
    let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(completions.len(), 1);
    assert_eq!(completions.last().unwrap().generation, removed);
    assert!(completions.iter().all(|done| done.result.is_ok()));
}

#[test]
fn delete_then_recreate_keeps_latest_write() {
    let dir = TempDir::new();
    let path = dir.0.join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(queue.request(path.clone(), b"old".to_vec()), 1);
    let first = rx.recv_blocking().unwrap();
    assert_eq!(first.path, path);
    assert_eq!(first.generation, 1);
    assert_eq!(first.result, Ok(()));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(queue.remove(path.clone()), 2);
    assert_eq!(queue.request(path.clone(), b"recreated".to_vec()), 3);
    queue.shutdown();
    assert_eq!(fs::read(&path).unwrap(), b"recreated");
    let mut completions = vec![first];
    completions.extend(std::iter::from_fn(|| rx.try_recv().ok()));
    assert_eq!(completions.last().unwrap().generation, 3);
    assert!(
        completions
            .windows(2)
            .all(|pair| pair[0].generation < pair[1].generation)
    );
    assert!(completions.iter().all(|done| done.result.is_ok()));
}

#[test]
fn deleting_missing_path_succeeds_and_failure_does_not_stop_worker() {
    let dir = TempDir::new();
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    queue.remove(dir.0.join("missing.json"));
    assert_eq!(rx.recv_blocking().unwrap().result, Ok(()));
    queue.remove(dir.0.clone());
    assert!(rx.recv_blocking().unwrap().result.is_err());
    let path = dir.0.join("good.json");
    queue.request(path.clone(), b"latest".to_vec());
    queue.shutdown();
    assert_eq!(fs::read(path).unwrap(), b"latest");
}
