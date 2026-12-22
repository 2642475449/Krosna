use super::*;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) struct Usage {
    db: PathBuf,
    db_bytes: u64,
    cache: PathBuf,
    count: usize,
    bytes: u64,
}

fn managed(name: &str) -> bool {
    name.split_once('.').is_some_and(|(id, ext)| {
        id.len() == 64
            && id.bytes().all(|c| c.is_ascii_hexdigit())
            && matches!(ext, "png" | "jpg" | "gif" | "webp")
    })
}

fn cache_stats(root: &Path, days: Option<u64>, db: &Path) -> io::Result<(usize, u64)> {
    if !root.try_exists()? {
        return Ok((0, 0));
    }
    for dir in [root, root.parent().ok_or(io::ErrorKind::InvalidInput)?] {
        if !fs::symlink_metadata(dir)?.is_dir() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let mut totals = (0, 0);
    // 不主动创建旧版数据库。写锁期间复核会话引用，避免统计后又被引用。
    let mut conn = if days.is_some() && db.try_exists()? {
        Some(
            rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(io::Error::other)?,
        )
    } else {
        None
    };
    if let Some(c) = &conn {
        c.pragma_update(None, "foreign_keys", true)
            .map_err(io::Error::other)?;
    }
    let tx = conn
        .as_mut()
        .map(|c| c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate))
        .transpose()
        .map_err(io::Error::other)?;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !managed(&name) {
            continue;
        }
        let meta = fs::symlink_metadata(entry.path())?;
        if !meta.is_file() {
            continue;
        }
        if let Some(days) = days {
            let age = Duration::from_secs(days * 86400);
            let expired = days == 0 || meta.modified()?.elapsed().is_ok_and(|time| time >= age);
            let safe = if let Some(tx) = &tx {
                let cutoff = chrono::Utc::now().timestamp_millis() - age.as_millis() as i64;
                tx.query_row("SELECT EXISTS(SELECT 1 FROM terminal_image_objects WHERE file_name=?1 AND legacy=0 AND unreferenced_at_ms<=?2) AND NOT EXISTS(SELECT 1 FROM terminal_image_references WHERE file_name=?1 AND released_at_ms IS NULL)", rusqlite::params![name,cutoff],|r|r.get::<_,bool>(0)).map_err(io::Error::other)?
            } else {
                true
            };
            if expired && safe {
                fs::remove_file(entry.path())?;
                if let Some(tx) = &tx {
                    tx.execute(
                        "DELETE FROM terminal_image_objects WHERE file_name=?1",
                        [&name],
                    )
                    .map_err(io::Error::other)?;
                }
                continue;
            }
        }
        totals.0 += 1;
        totals.1 += meta.len();
    }
    if let Some(tx) = tx {
        tx.commit().map_err(io::Error::other)?;
    }
    Ok(totals)
}

pub(super) fn usage(days: Option<u64>) -> io::Result<Usage> {
    let db = dirs_next::data_local_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join("com.krosna.gpui.native/workspace.sqlite3");
    let legacy = dirs_next::cache_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join("com.krosna.desktop/terminal-paste-images");
    let refs = dirs_next::data_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join("com.krosna.desktop/krosna.db");
    let (previous, previous_bytes) = cache_stats(&legacy, days, &refs)?;
    let cache = crate::database::clipboard::directory()?;
    let (count, bytes) = cache_stats(&cache, days, &crate::database::clipboard::index(&cache))?;
    let (count, bytes) = (count + previous, bytes + previous_bytes);
    let cache = if cache.exists() { cache } else { legacy };
    Ok(Usage {
        db_bytes: fs::metadata(&db)?.len(),
        db,
        cache,
        count,
        bytes,
    })
}

impl Workbench {
    pub(super) fn privacy_view(&self, page: Div, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let l = &self.labels["prefs"]["fileAdmin"];
        let Some(u) = &self.tools.files_admin.usage else {
            return page;
        };
        let path = u.db.clone();
        let cache = u.cache.clone();
        let mut controls = row().flex_wrap();
        for (key, days) in [("week", 7), ("clear", 0)] {
            let pending = self.tools.files_admin.cleanup == Some(days);
            controls = controls.child(
                button(
                    t,
                    key,
                    label(&l[if pending { "confirm" } else { key }]),
                    pending,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if pending {
                        this.run_file_admin(FileAction::Clean(days), cx)
                    } else {
                        this.tools.files_admin.cleanup = Some(days);
                        cx.notify()
                    }
                })),
            );
        }
        if self.tools.files_admin.cleanup.is_some() {
            controls = controls.child(
                button(t, "cancel-clean", label(&l["cancel"]), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.tools.files_admin.cleanup = None;
                        cx.notify()
                    },
                )),
            );
        }
        page.child(item(
            t,
            format!("{} · {} B", self.t("localWorkspace"), u.db_bytes),
            path.display().to_string(),
            button(t, "show-db", self.t("reveal"), false)
                .on_click(move |_, _, cx| cx.reveal_path(&path)),
        ))
        .child(item(
            t,
            format!("{} · {} / {} B", label(&l["cache"]), u.count, u.bytes),
            cache.display().to_string(),
            button(t, "show-cache", self.t("reveal"), false)
                .on_click(move |_, _, cx| cx.reveal_path(&cache)),
        ))
        .child(label(&l["retention"]))
        .child(controls)
        .child(label(&l["privacy"]))
    }
}

#[test]
fn cache_only_removes_expired_managed_files() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("unused");
    fs::write(root.join(format!("{}.png", "a".repeat(64))), b"abc")?;
    fs::write(root.join("other.png"), b"abc")?;
    assert_eq!(cache_stats(root, None, &db)?, (1, 3));
    assert_eq!(cache_stats(root, Some(7), &db)?, (1, 3));
    assert_eq!(cache_stats(root, Some(0), &db)?, (0, 0));
    assert!(root.join("other.png").exists());
    Ok(())
}

#[test]
fn cleanup_protects_referenced_images() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("refs.db");
    let name = format!("{}.png", "b".repeat(64));
    fs::write(root.join(&name), b"abc")?;
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch("CREATE TABLE terminal_image_objects(file_name TEXT PRIMARY KEY,legacy INTEGER,unreferenced_at_ms INTEGER);
       CREATE TABLE terminal_image_references(file_name TEXT REFERENCES terminal_image_objects(file_name) ON DELETE CASCADE,released_at_ms INTEGER);")?;
    conn.execute("INSERT INTO terminal_image_objects VALUES(?1,0,1)", [&name])?;
    conn.execute(
        "INSERT INTO terminal_image_references VALUES(?1,NULL)",
        [&name],
    )?;
    assert_eq!(cache_stats(root, Some(0), &db)?, (1, 3));
    conn.execute("UPDATE terminal_image_references SET released_at_ms=1", [])?;
    assert_eq!(cache_stats(root, Some(0), &db)?, (0, 0));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM terminal_image_objects", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn native_screenshot_survives_cleanup_until_last_session_deleted() -> Result<(),Box<dyn std::error::Error>> {
    use crate::database::clipboard::{index, release, save};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = save(root,"first",b"sample","png")?;
    assert_eq!(save(root,"second",b"sample","png")?,file);
    release(root,&["first".into()])?;
    assert_eq!(cache_stats(root,Some(0),&index(root))?,(1,6));
    assert!(file.is_file());
    release(root,&["second".into()])?;
    assert_eq!(cache_stats(root,Some(0),&index(root))?,(0,0));
    Ok(())
}
