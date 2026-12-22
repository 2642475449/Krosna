//! 与旧版 attentionPersistence 一致，只保存可跨进程恢复的完成、失败提醒。
use super::{error, Database};
use crate::hook_ingest::CliActivity;
use rusqlite::params;
use std::collections::HashMap;

const DAY: i64 = 86_400_000;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    pub failed: bool,
    pub at: i64,
}
impl Notice {
    pub fn next(previous: Option<Self>, activity: CliActivity, at: i64) -> Option<Self> {
        match activity {
            CliActivity::Error => Some(Self { failed: true, at }),
            CliActivity::Completed { unread: true, .. } => Some(Self { failed: false, at }),
            CliActivity::Running | CliActivity::Starting => previous.filter(|n| n.failed),
            _ => None,
        }
    }

    pub fn activity(self) -> CliActivity {
        if self.failed {
            CliActivity::Error
        } else {
            CliActivity::Completed {
                unread: true,
                seen_until_ms: None,
            }
        }
    }
}

impl Database {
    pub(super) fn init_attention(&self, now: i64) -> Result<(), String> {
        self.0
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS native_attention(
            project TEXT NOT NULL, uuid TEXT NOT NULL, failed INTEGER, at INTEGER NOT NULL,
            PRIMARY KEY(project,uuid))",
            )
            .map_err(error)?;
        self.0.execute("DELETE FROM native_attention WHERE at > ?1 OR at < ?2 OR (failed IS NULL AND at < ?3)",
            params![now,now-7*DAY,now-DAY]).map_err(error)?;
        Ok(())
    }

    pub(crate) fn load_attention(
        &self,
        project: &str,
        now: i64,
    ) -> Result<HashMap<String, Notice>, String> {
        let mut stmt = self
            .0
            .prepare(
                "SELECT uuid,failed,at FROM native_attention
          WHERE project=?1 AND failed IS NOT NULL AND at BETWEEN ?2 AND ?3",
            )
            .map_err(error)?;
        let rows = stmt
            .query_map(params![project, now - 7 * DAY, now], |r| {
                Ok((
                    r.get(0)?,
                    Notice {
                        failed: r.get(1)?,
                        at: r.get(2)?,
                    },
                ))
            })
            .map_err(error)?;
        rows.collect::<Result<_, _>>().map_err(error)
    }

    pub(crate) fn save_attention(
        &self,
        project: &str,
        uuid: &str,
        notice: Option<Notice>,
        at: i64,
    ) -> Result<(), String> {
        self.0
            .execute(
                "INSERT INTO native_attention(project,uuid,failed,at) VALUES(?1,?2,?3,?4)
          ON CONFLICT(project,uuid) DO UPDATE SET failed=excluded.failed,at=excluded.at
          WHERE excluded.at>=native_attention.at",
                params![project, uuid, notice.map(|n| n.failed), at],
            )
            .map_err(error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn durable_attention_is_scoped_and_expires() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("attention.sqlite");
        let open = || Database::connect(rusqlite::Connection::open(&path).map_err(error)?);
        let db = open()?;
        let now = crate::hook_ingest_core::now_ms() - 100;
        let failure = Notice::next(None, CliActivity::Error, now);
        assert_eq!(
            Notice::next(failure, CliActivity::Running, now + 1),
            failure
        );
        assert_eq!(
            Notice::next(failure, CliActivity::WaitingInput, now + 2),
            None
        );
        let done = Notice::next(
            failure,
            CliActivity::Completed {
                unread: true,
                seen_until_ms: None,
            },
            now + 3,
        );
        assert_eq!(Notice::next(done, CliActivity::Running, now + 4), None);
        db.save_attention("a", "1", failure, now)?;
        db.save_attention("a", "2", done, now + 3)?;
        drop(db);
        let db = open()?;
        assert!(db.load_attention("b", now + 4)?.is_empty());
        assert_eq!(db.load_attention("a", now + 4)?.len(), 2);
        db.save_attention("a", "2", None, now + 4)?;
        db.save_attention("a", "2", done, now + 3)?;
        assert_eq!(db.load_attention("a", now + 5)?.len(), 1);
        assert!(db.load_attention("a", now + 8 * DAY)?.is_empty());
        Ok(())
    }
}
