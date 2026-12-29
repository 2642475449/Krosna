use super::*;
fn fixture(text: &[u8]) -> (tempfile::TempPath, Document) {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(text).unwrap();
    // A live writer can prevent atomic replacement on Windows. Test locking separately.
    let file = file.into_temp_path();
    let doc = Document::open(&file).unwrap();
    (file, doc)
}
#[test]
fn edit_undo_redo_save_preserves_utf8_and_crlf() {
    let (file, mut d) = fixture("中文\r\nfn main() {}\r\n".as_bytes());
    assert!(d.crlf);
    let original = d.tree.total().chars;
    assert_eq!(original, "中文\r\nfn main() {}\r\n".chars().count() as u64);
    assert_eq!(d.line_count(), 3);
    assert_eq!(d.line_start(1).unwrap(), 8);
    d.replace(0..6, "代码🦀").unwrap();
    assert!(d.dirty());
    assert_eq!(d.tree.total().chars, original + 1);
    let modified = d.read(0, 100).unwrap();
    assert_eq!(
        String::from_utf8(modified.clone()).unwrap(),
        "代码🦀\r\nfn main() {}\r\n"
    );
    d.save().unwrap();
    assert!(!d.dirty());
    assert_eq!(fs::read(&file).unwrap(), modified);
    d.undo().unwrap();
    assert_eq!(d.tree.total().chars, original);
    assert!(d.dirty());
    assert_eq!(
        d.read(0, 100).unwrap(),
        "中文\r\nfn main() {}\r\n".as_bytes()
    );
    d.redo().unwrap();
    assert_eq!(d.tree.total().chars, original + 1);
    assert!(!d.dirty());
    assert_eq!(d.read(0, 100).unwrap(), modified);
    assert!(d.replace(1..2, "x").is_err());
}
#[test]
fn chunk_boundaries_and_long_lines() {
    let mut text = "x".repeat(CHUNK - 1);
    text.push_str("🦀\r\nend");
    let (_f, mut d) = fixture(text.as_bytes());
    assert_eq!(d.find("x🦀", 0).unwrap(), Some((CHUNK - 2) as u64));
    assert_eq!(d.line_start(1).unwrap(), (CHUNK + 5) as u64);
    assert_eq!(d.line_of((CHUNK + 6) as u64).unwrap(), 1);
    d.replace(CHUNK as u64 - 1..CHUNK as u64 + 3, "\nhello\n")
        .unwrap();
    assert_eq!(d.line_count(), 4);
    d.undo().unwrap();
    assert_eq!(d.read(0, text.len() + 1).unwrap(), text.as_bytes());
}
#[test]
fn randomized_edits_match_string_and_undo() {
    let (_f, mut d) = fixture(b"a\nb\nc\n");
    let mut reference = "a\nb\nc\n".to_string();
    let mut history = vec![reference.clone()];
    let mut seed = 27u64;
    for _ in 0..700 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let bounds: Vec<_> = reference
            .char_indices()
            .map(|(i, _)| i)
            .chain([reference.len()])
            .collect();
        let a = bounds[seed as usize % bounds.len()];
        let b = bounds[(seed >> 32) as usize % bounds.len()];
        let (a, b) = (a.min(b), a.max(b));
        let insert = ["中", "\n", "abc", "🦀"][seed as usize % 4];
        reference.replace_range(a..b, insert);
        d.replace(a as u64..b as u64, insert).unwrap();
        assert_eq!(
            d.read(0, reference.len() + 1).unwrap(),
            reference.as_bytes()
        );
        let starts: Vec<_> = std::iter::once(0)
            .chain(
                reference
                    .bytes()
                    .enumerate()
                    .filter_map(|(i, b)| (b == b'\n').then_some(i + 1)),
            )
            .collect();
        assert_eq!(d.line_count(), starts.len() as u64);
        for (i, at) in starts.iter().enumerate() {
            assert_eq!(d.line_start(i as u64).unwrap(), *at as u64);
        }
        history.push(reference.clone());
    }
    for text in history.iter().rev().skip(1) {
        d.undo().unwrap();
        assert_eq!(d.read(0, text.len() + 1).unwrap(), text.as_bytes());
    }
}
#[test]
fn external_change_blocks_save() {
    let (file, mut d) = fixture(b"old");
    d.replace(0..3, "new").unwrap();
    fs::write(&file, b"external modification").unwrap();
    assert!(d.save().is_err());
    assert_eq!(fs::read(&file).unwrap(), b"external modification");
    assert!(d.dirty());
}
#[test]
fn empty_file_and_final_line() {
    let (_f, mut d) = fixture(b"");
    assert_eq!(d.line_count(), 1);
    d.replace(0..0, "\n").unwrap();
    assert_eq!(d.line_start(1).unwrap(), 1);
    d.replace(0..1, "").unwrap();
    assert!(d.is_empty());
    d.undo().unwrap();
    assert_eq!(d.read(0, 9).unwrap(), b"\n");
}

#[test]
fn bom_mixed_newlines_and_utf16_mapping_survive_repeated_saves() {
    let (file, mut d) = fixture("\u{feff}中🦀e\u{301}\r\nx\n".as_bytes());
    assert_eq!(d.position_utf16(7).unwrap(), (0, 3));
    assert_eq!(d.offset_utf16(0, 2).unwrap(), 3);
    assert_eq!(d.offset_utf16(0, 3).unwrap(), 7);
    assert_eq!(d.offset_utf16(0, u64::MAX).unwrap(), 10);
    assert_eq!(d.offset_utf16(1, 999).unwrap(), 13);
    assert_eq!(d.offset_utf16(2, 0).unwrap(), 14);
    assert_eq!(d.next_char(10).unwrap(), 12);
    assert_eq!(d.previous_char(12).unwrap(), 10);
    assert_eq!(d.next_char(u64::MAX).unwrap(), d.len());
    assert_eq!(d.read_text(0, 6).unwrap(), "中");
    assert!(d.read_text(1, 2).is_err());
    assert!(d.replace(1..3, "").is_err());
    d.replace(12..13, "新").unwrap();
    d.save().unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "\u{feff}中🦀e\u{301}\r\n新\n"
    );
    d.undo().unwrap();
    d.save().unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "\u{feff}中🦀e\u{301}\r\nx\n"
    );
    assert!(!d.dirty());
}

#[test]
fn same_stamp_external_change_is_not_overwritten() {
    let (file, mut d) = fixture(b"abc");
    d.replace(1..3, "xx").unwrap();
    fs::write(&file, b"abc").unwrap();
    let f = fs::OpenOptions::new().write(true).open(&file).unwrap();
    (&f).write_all(b"ext").unwrap();
    f.set_modified(d.stamp.modified.unwrap()).unwrap();
    drop(f);
    assert!(d.check_stamp().is_ok());
    assert!(d.save().is_err());
    assert_eq!(fs::read(&file).unwrap(), b"ext");
    assert_eq!(d.read(0, 3).unwrap(), b"axx");
    assert!(d.dirty());
}

#[cfg(windows)]
#[test]
fn locked_destination_keeps_edits_until_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let (file, mut d) = fixture(b"old");
    d.replace(0..3, "new").unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    assert!(d.save().is_err());
    assert!(d.dirty());
    assert_eq!(fs::read(&file).unwrap(), b"old");
    drop(lock);
    d.save().unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"new");
    assert!(!d.dirty());
}

pub(crate) fn code_sample(size: usize) -> String {
    use std::fmt::Write;
    let mut code = String::with_capacity(size + 128);
    for i in 0.. {
        writeln!(
            code,
            "const answer{i} = computeSomething(input, settings); // line {i}"
        )
        .unwrap();
        if code.len() >= size {
            break;
        }
    }
    code.truncate(size);
    code
}

#[test]
fn search_crosses_stream_boundary_and_supports_cancellation() {
    let mut text = code_sample(STREAM - 2);
    text.push_str("🦀\r\nend");
    let (file, mut d) = fixture(text.as_bytes());
    let at = (STREAM - 2) as u64;
    assert_eq!(d.find("🦀\r\nend", 0).unwrap(), Some(at));
    assert_eq!(d.rfind("🦀\r\nend", d.len()).unwrap(), Some(at));
    assert_eq!(d.position_utf16(at + 6).unwrap().1, 0);
    assert_eq!(
        d.find_cancellable("absent", 0, || true).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(
        matches!(Document::open_cancellable(&file,||true),Err(e) if e.kind()==io::ErrorKind::Interrupted)
    );
    d.replace(at..at + 4, "新").unwrap();
    assert_eq!(d.rfind("新\r\n", d.len()).unwrap(), Some(at));
    assert_eq!(d.find("新\r\n", at + 1).unwrap(), None);
}

#[test]
fn malformed_or_binary_text_is_rejected() {
    for bytes in [b"ab\0".as_slice(), b"\xf0\x9f", b"\xffa"] {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(bytes).unwrap();
        assert!(Document::open(file.path()).is_err());
    }
    let (_file, mut d) = fixture(b"ok");
    assert!(d.replace(0..0, "\0").is_err());
    assert!(!d.dirty());
}

#[test]
fn continuous_input_merges_pieces_while_rows_and_history_stay_independent() {
    let (_file, mut d) = fixture(b"ab");
    let mut inserted = String::new();
    for i in 0..1000 {
        let at = 1 + inserted.len() as u64;
        let ch = if i % 2 == 0 { "🦀" } else { "\n" };
        d.replace(at..at, ch).unwrap();
        inserted.push_str(ch);
    }
    assert!(d.index_bytes() < 1024);
    for _ in 0..1000 {
        d.undo().unwrap();
    }
    assert_eq!(d.read(0, 8).unwrap(), b"ab");
    for _ in 0..1000 {
        d.redo().unwrap();
    }
    d.tree.validate();
    assert_eq!(d.read_text(0, 10000).unwrap(), format!("a{inserted}b"));
    assert_eq!(d.position_utf16(d.len()).unwrap(), (500, 1));
    d.undo().unwrap();
    d.replace(0..0, "new branch").unwrap();
    assert_eq!(d.redo().unwrap(), None);
}

#[test]
fn dispersed_edits_rebalance_and_undo_without_copying_unmodified_text() {
    let original = code_sample(5 * CHUNK);
    let (_file, mut d) = fixture(original.as_bytes());
    let mut reference = original.clone();
    for i in 0..1500usize {
        let at = (i * 7919) % reference.len();
        let end = (at + i % 5).min(reference.len());
        reference.replace_range(at..end, "a\nb");
        d.replace(at as u64..end as u64, "a\nb").unwrap();
        if i % 100 == 0 {
            d.tree.validate();
        }
    }
    d.tree.validate();
    assert_eq!(d.read_text(0, usize::MAX).unwrap(), reference);
    for _ in 0..1500 {
        d.undo().unwrap();
    }
    d.tree.validate();
    assert_eq!(d.read_text(0, usize::MAX).unwrap(), original);
    assert!(!d.dirty());
}

#[test]
#[ignore = "manual disk and latency measurements, run in release mode"]
fn benchmark_document() {
    use std::hint::black_box;
    use std::time::Instant;
    let mib: usize = std::env::var("KROSNA_BENCH_MIB")
        .unwrap_or_else(|_| "16".into())
        .parse()
        .unwrap();
    let mut source = NamedTempFile::new().unwrap();
    let sample = code_sample(STREAM - 16);
    for i in 0..mib {
        write!(source, "{i:015}\n{sample}").unwrap();
    }
    let file = source.into_temp_path();
    let mut timings = Vec::new();
    for pass in 1..=2 {
        let now = Instant::now();
        let mut d = Document::open(&file).unwrap();
        let opened = now.elapsed();
        let now = Instant::now();
        for i in 0..1000 {
            black_box(d.line_start(i * 7919 % d.line_count()).unwrap());
        }
        let lookup = now.elapsed() / 1000;
        let index = d.index_bytes();
        for i in 0..10000 {
            let at = i * 7919 % d.len();
            let now = Instant::now();
            d.replace(at..at, "!").unwrap();
            timings.push(now.elapsed());
        }
        timings.sort_unstable();
        eprintln!("pass={pass}, MiB={mib}, open={opened:?}, indexBytes={index}, lineStartAvg={lookup:?}, insertP95={:?}, finalIndexBytes={}",timings[9499],d.index_bytes());
        timings.clear();
        for _ in 0..10000 {
            d.undo().unwrap();
        }
        assert!(!d.dirty());
        d.tree.validate();
    }
}

#[test]
fn recovery_replays_edits_undo_and_redo_then_clears_saved_or_discarded_draft() -> io::Result<()> {
    use RecoveryStatus::*;
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = fixture(b"abc");
    assert_eq!(doc.enable_recovery_in(dir.path())?, Clean);
    assert!(Document::open(&path)?
        .enable_recovery_in(dir.path())
        .is_err());
    doc.replace(0..1, "中")?;
    doc.replace(3..4, "🦀")?;
    doc.undo()?;
    doc.redo()?;
    doc.replace(0..0, "test")?;
    doc.undo()?;
    drop(doc);
    assert_eq!(fs::read(&path)?, b"abc");
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Pending);
    assert!(doc.replace(0..1, "miss").is_err());
    doc.restore_recovery()?;
    assert_eq!(doc.read_text(0, 100)?, "中🦀c");
    assert!(doc.dirty());
    assert!(doc.redo()?.is_some());
    doc.save()?;
    drop(doc);
    assert_eq!(fs::read_to_string(&path)?, "test中🦀c");
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Clean);
    doc.replace(0..4, "abandoned")?;
    doc.discard_recovery()?;
    drop(doc);
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Clean);
    Ok(())
}

#[test]
fn recovery_can_undo_across_save_and_does_not_overwrite_disk_conflicts() -> io::Result<()> {
    use RecoveryStatus::*;
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = fixture(b"initial");
    doc.enable_recovery_in(dir.path())?;
    doc.replace(0..7, "saved")?;
    doc.save()?;
    doc.undo()?;
    drop(doc);
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Pending);
    doc.restore_recovery()?;
    assert_eq!(doc.read_text(0, 100)?, "initial");
    assert_eq!(fs::read(&path)?, b"saved");
    fs::write(&path, b"other")?;
    assert!(doc.save().is_err());
    drop(doc);
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Conflict);
    assert!(doc.restore_recovery().is_err());
    assert!(doc.replace(0..1, "!").is_err());
    assert_eq!(fs::read(&path)?, b"other");
    doc.discard_recovery()?;
    doc.replace(0..1, "O")?;
    drop(doc);
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Pending);
    doc.restore_recovery()?;
    assert_eq!(doc.read_text(0, 100)?, "Other");
    Ok(())
}

#[test]
fn recovery_reload_transfers_lock_and_updates_the_base() -> io::Result<()> {
    use RecoveryStatus::*;
    let dir = tempfile::tempdir()?;
    let (path, mut first) = fixture(b"before");
    assert_eq!(first.enable_recovery_in(dir.path())?, Clean);
    first.replace(0..0, "!")?;
    let mut next = Document::open(&path)?;
    assert!(first.transfer_recovery_to(&mut next).is_err());
    first.undo()?;
    fs::write(&path, b"disk")?;
    let mut next = Document::open(&path)?;
    first.transfer_recovery_to(&mut next)?;
    assert!(Document::open(&path)?
        .enable_recovery_in(dir.path())
        .is_err());
    next.replace(0..4, "draft")?;
    drop(next);
    let mut reopened = Document::open(&path)?;
    assert_eq!(reopened.enable_recovery_in(dir.path())?, Pending);
    reopened.restore_recovery()?;
    assert_eq!(reopened.read_text(0, 100)?, "draft");
    Ok(())
}

#[test]
fn recovery_preserves_complete_records_and_rejects_corruption_transactionally() -> io::Result<()> {
    use RecoveryStatus::*;
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = fixture(b"z");
    doc.enable_recovery_in(dir.path())?;
    doc.replace(0..0, "a")?;
    doc.replace(1..1, "b")?;
    drop(doc);
    let draft = fs::read_dir(dir.path())?.next().unwrap()?.path();
    let original = fs::read(&draft)?;
    let mut corrupt = original.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    fs::write(&draft, &corrupt)?;
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Pending);
    assert!(doc.restore_recovery().is_err());
    assert_eq!(doc.read_text(0, 100)?, "z");
    assert!(!doc.dirty());
    drop(doc);
    assert_eq!(fs::read(&draft)?, corrupt);
    fs::write(&draft, &original[..original.len() - 3])?;
    let mut doc = Document::open(&path)?;
    assert_eq!(doc.enable_recovery_in(dir.path())?, Pending);
    doc.restore_recovery()?;
    assert_eq!(doc.read_text(0, 100)?, "az");
    doc.replace(1..1, "c")?;
    drop(doc);
    let mut doc = Document::open(&path)?;
    doc.enable_recovery_in(dir.path())?;
    doc.restore_recovery()?;
    assert_eq!(doc.read_text(0, 100)?, "acz");
    Ok(())
}
