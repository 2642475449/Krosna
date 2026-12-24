use parking_lot::Mutex;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

// 只缓存诊断指纹，避免长期保留远端错误正文或由不同请求填满内存。
static RECENT: Mutex<Vec<(u64, Instant)>> = Mutex::new(Vec::new());

fn admit(recent: &mut Vec<(u64, Instant)>, key: u64, now: Instant) -> bool {
    recent.retain(|(_, at)| now.duration_since(*at) < Duration::from_secs(60));
    if recent.iter().any(|(seen, _)| *seen == key) {
        return false;
    }
    if recent.len() == 64 {
        recent.remove(0);
    }
    recent.push((key, now));
    true
}

pub(crate) fn warn(message: &str) {
    let mut hash = DefaultHasher::new();
    message.hash(&mut hash);
    if admit(&mut RECENT.lock(), hash.finish(), Instant::now()) {
        eprintln!("{message}");
    }
}

#[test]
fn repeated_messages_expire_independently() {
    let mut recent = Vec::new();
    let start = Instant::now();
    assert!(admit(&mut recent, 1, start));
    assert!(!admit(&mut recent, 1, start + Duration::from_secs(59)));
    assert!(admit(&mut recent, 2, start + Duration::from_secs(59)));
    assert!(admit(&mut recent, 1, start + Duration::from_secs(60)));
    assert!(!admit(&mut recent, 2, start + Duration::from_secs(60)));
}
