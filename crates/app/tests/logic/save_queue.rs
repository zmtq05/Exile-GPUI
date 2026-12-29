use std::fs;

use exile_app::save_queue::{SaveQueue, SaveTarget};

#[test]
fn writes_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(
        queue.write(SaveTarget::AppState, path.clone(), b"snapshot".to_vec()),
        1
    );
    let done = rx.recv_blocking().unwrap();
    assert_eq!(done.path, path);
    assert_eq!(done.generation, 1);
    assert_eq!(done.result, Ok(()));
    assert_eq!(fs::read(path).unwrap(), b"snapshot");
    queue.shutdown();
}

#[test]
fn latest_snapshot_wins() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    for generation in 1..=50 {
        assert_eq!(
            queue.write(
                SaveTarget::AppState,
                path.clone(),
                vec![generation as u8; generation as usize]
            ),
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
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.json");
    let b = dir.path().join("b.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(
        queue.write(SaveTarget::AppState, a.clone(), b"old".to_vec()),
        1
    );
    assert_eq!(
        queue.write(SaveTarget::AppState, b.clone(), b"other".to_vec()),
        1
    );
    assert_eq!(
        queue.write(SaveTarget::AppState, a.clone(), b"last".to_vec()),
        2
    );
    queue.shutdown();
    assert_eq!(fs::read(a).unwrap(), b"last");
    assert_eq!(fs::read(b).unwrap(), b"other");
    assert!(rx.is_closed());
}

#[test]
fn failure_is_reported_and_worker_continues() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("blocked");
    fs::write(&blocked, b"not a directory").unwrap();
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    let bad_path = blocked.join("slot.json");
    queue.write(SaveTarget::AppState, bad_path.clone(), vec![1]);
    let done = rx.recv_blocking().unwrap();
    assert_eq!(done.path, bad_path);
    assert_eq!(done.result, Err("파일 저장 실패".into()));
    let path = dir.path().join("good.json");
    queue.write(SaveTarget::AppState, path.clone(), vec![2]);
    queue.shutdown();
    assert_eq!(fs::read(path).unwrap(), vec![2]);
}

#[test]
fn dropped_completion_receiver_does_not_prevent_flush() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    drop(rx);
    let queue = SaveQueue::start(tx);
    queue.write(SaveTarget::AppState, path.clone(), vec![3]);
    queue.shutdown();
    assert_eq!(fs::read(path).unwrap(), vec![3]);
}

#[test]
fn delete_after_completed_write_removes_slot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(
        queue.write(SaveTarget::AppState, path.clone(), b"old".to_vec()),
        1
    );
    let first = rx.recv_blocking().unwrap();
    assert_eq!(first.path, path);
    assert_eq!(first.generation, 1);
    assert_eq!(first.result, Ok(()));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    let removed = queue.remove(SaveTarget::AppState, path.clone());
    queue.shutdown();
    assert!(!path.exists());
    let completions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(completions.len(), 1);
    assert_eq!(completions.last().unwrap().generation, removed);
    assert!(completions.iter().all(|done| done.result.is_ok()));
}

#[test]
fn delete_then_recreate_keeps_latest_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    assert_eq!(
        queue.write(SaveTarget::AppState, path.clone(), b"old".to_vec()),
        1
    );
    let first = rx.recv_blocking().unwrap();
    assert_eq!(first.path, path);
    assert_eq!(first.generation, 1);
    assert_eq!(first.result, Ok(()));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(queue.remove(SaveTarget::AppState, path.clone()), 2);
    assert_eq!(
        queue.write(SaveTarget::AppState, path.clone(), b"recreated".to_vec()),
        3
    );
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
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = async_channel::unbounded();
    let queue = SaveQueue::start(tx);
    queue.remove(SaveTarget::AppState, dir.path().join("missing.json"));
    assert_eq!(rx.recv_blocking().unwrap().result, Ok(()));
    queue.remove(SaveTarget::AppState, dir.path().to_path_buf());
    assert_eq!(
        rx.recv_blocking().unwrap().result,
        Err("파일 삭제 실패".into())
    );
    let path = dir.path().join("good.json");
    queue.write(SaveTarget::AppState, path.clone(), b"latest".to_vec());
    queue.shutdown();
    assert_eq!(fs::read(path).unwrap(), b"latest");
}

#[test]
fn failed_slot_delete_is_retried_on_shutdown_unless_a_newer_write_supersedes_it() {
    use std::os::windows::fs::OpenOptionsExt;

    for recreate in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot-2.json");
        fs::write(&path, b"old").unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        let removed = queue.remove(SaveTarget::AppState, path.clone());
        let failed = rx.recv_blocking().unwrap();
        assert_eq!(failed.path, path);
        assert_eq!(failed.generation, removed);
        assert!(failed.result.is_err());
        drop(locked);

        let expected = if recreate {
            queue.write(SaveTarget::AppState, path.clone(), b"recreated".to_vec())
        } else {
            removed
        };
        queue.shutdown();

        let done = rx.try_recv().unwrap();
        assert_eq!(done.path, path);
        assert_eq!(done.generation, expected);
        assert_eq!(done.result, Ok(()));
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
        if recreate {
            assert_eq!(fs::read(path).unwrap(), b"recreated");
        } else {
            assert!(!path.exists());
        }
    }
}
