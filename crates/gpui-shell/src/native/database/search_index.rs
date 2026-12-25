use super::{error, Database};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) const DEFAULT_SEARCH_INDEX_QUOTA_BYTES: u64 = 5 * 1024 * 1024 * 1024;
const PROJECT_PREFERENCES_KEY: &str = "searchIndex.projectPreferences";
const STORAGE_KEY: &str = "searchIndex.storage";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchIndexStorageSettings {
    #[serde(default)]
    pub cache_root: Option<String>,
    #[serde(default = "default_quota_bytes")]
    pub quota_bytes: u64,
}

fn default_quota_bytes() -> u64 {
    DEFAULT_SEARCH_INDEX_QUOTA_BYTES
}

impl Default for SearchIndexStorageSettings {
    fn default() -> Self {
        Self {
            cache_root: None,
            quota_bytes: default_quota_bytes(),
        }
    }
}

impl Database {
    fn ensure_search_index_table(&self) -> Result<(), String> {
        self.0
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS native_search_index_kv (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                )",
            )
            .map_err(error)
    }

    fn read_search_index_value<T: for<'de> Deserialize<'de>>(
        &self,
        key: &str,
    ) -> Result<Option<T>, String> {
        self.ensure_search_index_table()?;
        let raw: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM native_search_index_kv WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        match raw {
            Some(text) => serde_json::from_str(&text).map(Some).map_err(error),
            None => Ok(None),
        }
    }

    fn write_search_index_value<T: Serialize>(&self, key: &str, value: &T) -> Result<(), String> {
        self.ensure_search_index_table()?;
        let raw = serde_json::to_string(value).map_err(error)?;
        self.0
            .execute(
                "INSERT OR REPLACE INTO native_search_index_kv(key, value) VALUES (?1, ?2)",
                params![key, raw],
            )
            .map(|_| ())
            .map_err(error)
    }

    pub(crate) fn load_search_index_storage(&self) -> Result<SearchIndexStorageSettings, String> {
        Ok(self
            .read_search_index_value(STORAGE_KEY)?
            .unwrap_or_default())
    }

    pub(crate) fn save_search_index_storage(
        &self,
        settings: &SearchIndexStorageSettings,
    ) -> Result<(), String> {
        self.write_search_index_value(STORAGE_KEY, settings)
    }

    pub(crate) fn load_project_search_index_enabled(
        &self,
        project_key: &str,
    ) -> Result<bool, String> {
        let preferences: BTreeMap<String, bool> = self
            .read_search_index_value(PROJECT_PREFERENCES_KEY)?
            .unwrap_or_default();
        Ok(preferences.get(project_key).copied().unwrap_or(false))
    }

    pub(crate) fn save_project_search_index_enabled(
        &self,
        project_key: &str,
        enabled: bool,
    ) -> Result<(), String> {
        let mut preferences: BTreeMap<String, bool> = self
            .read_search_index_value(PROJECT_PREFERENCES_KEY)?
            .unwrap_or_default();
        preferences.insert(project_key.to_owned(), enabled);
        self.write_search_index_value(PROJECT_PREFERENCES_KEY, &preferences)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn search_index_settings_and_project_preferences_roundtrip() {
        let db = Database::connect(Connection::open_in_memory().expect("db")).expect("connect");
        let defaults = db.load_search_index_storage().expect("defaults");
        assert!(defaults.cache_root.is_none());
        assert_eq!(defaults.quota_bytes, DEFAULT_SEARCH_INDEX_QUOTA_BYTES);

        let custom = SearchIndexStorageSettings {
            cache_root: Some(r"D:\Krosna Search Index".into()),
            quota_bytes: 2 * 1024 * 1024 * 1024,
        };
        db.save_search_index_storage(&custom).expect("save storage");
        assert_eq!(db.load_search_index_storage().expect("reload"), custom);

        assert!(!db
            .load_project_search_index_enabled("e:/repo")
            .expect("default disabled"));
        db.save_project_search_index_enabled("e:/repo", true)
            .expect("enable");
        db.save_project_search_index_enabled("e:/other", false)
            .expect("disable");
        assert!(db
            .load_project_search_index_enabled("e:/repo")
            .expect("enabled"));
        assert!(!db
            .load_project_search_index_enabled("e:/other")
            .expect("disabled"));
    }
}
