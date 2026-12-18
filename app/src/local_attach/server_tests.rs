use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use warp_terminal::model::BlockId;
use warp_terminal::writeable_pty::LocalInputTarget;

use super::{FrameReader, REVALIDATE_AFTER, Request, Size};

const SIZE: Size = Size { cols: 42, rows: 23 };

fn reader(manager: &Arc<()>, now: Instant) -> FrameReader {
    FrameReader {
        id: 7,
        size: SIZE,
        session: 2.into(),
        model: Weak::new(),
        manager: Arc::downgrade(manager),
        target: LocalInputTarget {
            block: BlockId::new(),
            foreground: 42,
            live: Arc::new(AtomicBool::new(true)),
        },
        validated: now,
    }
}

fn sync(id: u64, size: Size, input: &[u8]) -> Request {
    Request::Sync {
        id,
        size,
        input: input.to_vec(),
    }
}

#[test]
fn local_attach_reuses_reader_only_for_unchanged_read_only_polls() {
    let manager = Arc::new(());
    let now = Instant::now();
    let reader = reader(&manager, now);
    assert!(reader.can_refresh(&sync(7, SIZE, b""), now));
    for request in [
        sync(7, SIZE, b"x"),
        sync(8, SIZE, b""),
        sync(7, Size { cols: 80, ..SIZE }, b""),
        Request::Select(Some(7)),
        Request::Select(None),
        Request::Close,
    ] {
        assert!(!reader.can_refresh(&request, now));
    }
    assert!(!reader.can_refresh(&sync(7, SIZE, b""), now + REVALIDATE_AFTER));
}

#[test]
fn local_attach_revocation_and_manager_shutdown_invalidate_readers_immediately() {
    let manager = Arc::new(());
    let now = Instant::now();
    let old = reader(&manager, now);
    let current = reader(&manager, now);
    let poll = sync(7, SIZE, b"");
    old.target.live.store(false, Ordering::Release);
    assert!(!old.can_refresh(&poll, now));
    assert!(current.can_refresh(&poll, now));
    drop(manager);
    assert!(!current.can_refresh(&poll, now));
}
