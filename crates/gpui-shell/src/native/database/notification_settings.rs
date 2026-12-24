use super::{error, Database, Preferences};
use crate::notifications::{NotificationPrefs, SOUND_OPTIONS};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize)]
struct Settings {
    system: bool,
    sound: bool,
    notifications: NotificationPrefs,
}

impl Database {
    // 旧版通知偏好全局生效。原生版单独保存，避免写回正在运行的旧版数据库。
    pub(crate) fn load_notifications(&self, prefs: &mut Preferences) -> Result<(), String> {
        self.0
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS native_notifications (
            id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)",
            )
            .map_err(error)?;
        let raw: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM native_notifications WHERE id=1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        if let Some(raw) = raw {
            let settings: Settings = serde_json::from_str(&raw).map_err(error)?;
            prefs.system_notification = settings.system;
            prefs.sound_enabled = settings.sound;
            prefs.notifications = settings.notifications;
        } else {
            self.save_notifications(prefs)?;
        }
        Ok(())
    }

    pub(crate) fn save_notifications(&self, prefs: &Preferences) -> Result<(), String> {
        let raw = serde_json::to_string(&Settings {
            system: prefs.system_notification,
            sound: prefs.sound_enabled,
            notifications: prefs.notifications.clone(),
        })
        .map_err(error)?;
        self.0
            .execute(
                "INSERT OR REPLACE INTO native_notifications VALUES(1,?1)",
                [raw],
            )
            .map_err(error)?;
        Ok(())
    }
}

pub(super) fn import_legacy(prefs: &mut Preferences, read: impl Fn(&str) -> Option<Value>) {
    let n = &mut prefs.notifications;
    let old_defaults = NotificationPrefs {
        system_threshold_ms: 0,
        ..Default::default()
    };
    if !prefs.system_notification
        || !prefs.sound_enabled
        || (*n != old_defaults && *n != NotificationPrefs::default())
    {
        return;
    }
    let boolean = |key: &str, default| read(key).and_then(|v| v.as_bool()).unwrap_or(default);
    let millis = |key: &str, default| {
        read(key)
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(default)
    };
    prefs.system_notification = boolean("notification.enabled", true);
    prefs.sound_enabled = boolean("notification.soundEnabled", true);
    n.system_threshold_ms = millis("notification.thresholdMs", n.system_threshold_ms);
    n.terminal_completion_enabled = boolean("terminal.completionNotificationsEnabled", true);
    n.terminal_completion_threshold_ms =
        millis("terminal.completionNotificationThresholdMs", 30_000).clamp(10_000, 600_000);
    if let Some(map) = read("notification.soundMap") {
        for (key, target) in [
            ("taskComplete", &mut n.sound_task_complete),
            ("error", &mut n.sound_error),
            ("waiting", &mut n.sound_waiting),
        ] {
            if let Some(name) = map[key]
                .as_str()
                .filter(|name| SOUND_OPTIONS.contains(name))
            {
                *target = name.to_owned();
            }
        }
    }
    let channels = read("notification.remoteNotifications").unwrap_or_default();
    let feishu = &channels["feishu"];
    if feishu.is_object() {
        n.remote_enabled = feishu["enabled"].as_bool().unwrap_or(false);
        n.remote_threshold_ms = feishu["thresholdMs"].as_u64().unwrap_or(300_000) as usize;
        n.remote_events = serde_json::from_value(feishu["events"].clone()).unwrap_or_default();
    } else {
        n.remote_enabled = boolean("notification.feishu.enabled", false);
        n.remote_threshold_ms = millis("notification.feishu.thresholdMs", 300_000);
        n.remote_events = read("notification.feishu.events")
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_channels_and_keeps_native_choices_across_projects() -> Result<(), String> {
        let db = Database::connect(rusqlite::Connection::open_in_memory().map_err(error)?)?;
        let mut p = Preferences::default();
        import_legacy(&mut p, |key| match key {
            "notification.soundMap" => Some(
                serde_json::json!({"taskComplete":"default","waiting":"waiting","error":"alert"}),
            ),
            "notification.remoteNotifications" => {
                Some(serde_json::json!({"feishu":{"enabled":true,"events":{"error":false}}}))
            }
            "notification.feishu.enabled" => Some(Value::Bool(false)),
            "notification.thresholdMs" => Some(Value::from(0)),
            _ => None,
        });
        assert_eq!(p.notifications.system_threshold_ms, 0);
        assert_eq!(p.notifications.sound_error, "alert");
        assert!(p.notifications.remote_enabled && !p.notifications.remote_events.error);
        assert!(p.notifications.remote_events.permission);
        db.load_notifications(&mut p)?;
        p.notifications.remote_enabled = false;
        db.save_notifications(&p)?;
        let mut other = Preferences::default();
        import_legacy(&mut other, |k| {
            (k == "notification.feishu.enabled").then_some(Value::Bool(true))
        });
        assert!(other.notifications.remote_enabled);
        db.load_notifications(&mut other)?;
        assert_eq!(p.notifications, other.notifications);
        Ok(())
    }
}
