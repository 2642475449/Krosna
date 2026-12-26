use super::{error, CloseBehavior, Database, Project, LOCALES, THEMES};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct General {
    pub palette: usize,
    pub language: usize,
    pub follow_system: bool,
    pub close: CloseBehavior,
}

impl General {
    pub fn from_project(p: &Project) -> Self {
        Self {
            palette: p.palette,
            language: p.language,
            follow_system: p.preferences.follow_system,
            close: p.preferences.close_behavior,
        }
    }
    pub fn apply(self, p: &mut Project) {
        p.palette = self.palette;
        p.language = self.language;
        p.preferences.follow_system = self.follow_system;
        p.preferences.close_behavior = self.close;
        p.preferences.confirm_close = self.close == CloseBehavior::Ask;
    }
}

impl Database {
    pub(crate) fn general(&self) -> Result<Option<General>, String> {
        let raw: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM native_windows WHERE project='general'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        raw.map(|s| {
            let mut value = serde_json::from_str::<General>(&s).map_err(error)?;
            if value.palette >= THEMES.len() {
                value.palette = 2;
            }
            if value.language >= LOCALES.len() {
                value.language = 1;
            }
            Ok(value)
        })
        .transpose()
    }
    pub(crate) fn save_general(&self, value: General) -> Result<(), String> {
        self.save_window_value("general", &serde_json::to_string(&value).map_err(error)?)
    }
    // 只在第一次迁移时读取项目旧值，之后工作区快照不能覆盖全局偏好。
    pub(crate) fn apply_general(&self, p: &mut Project) -> Result<(), String> {
        if let Some(value) = self.general()? {
            value.apply(p);
        } else {
            self.save_general(General::from_project(p))?;
        }
        Ok(())
    }

    pub(crate) fn onboarding_completed(&self) -> Result<bool, String> {
        let raw: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM native_windows WHERE project='onboarding'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        Ok(raw.is_some_and(|s| s == "true" || s == "1"))
    }

    pub(crate) fn set_onboarding_completed(&self, completed: bool) -> Result<(), String> {
        self.save_window_value("onboarding", if completed { "true" } else { "false" })
    }
}

#[test]
fn general_survives_restart_and_stale_workspace_saves() {
    let dir = tempfile::tempdir().expect("directory");
    let file = dir.path().join("settings.sqlite");
    let open =
        || Database::connect(rusqlite::Connection::open(&file).expect("sqlite")).expect("db");
    let db = open();
    let mut first = Project::new(dir.path().join("first"));
    first.language = 0;
    first.preferences.close_behavior = CloseBehavior::Background;
    db.apply_general(&mut first).expect("migrate");
    let mut other = Project::new(dir.path().join("other"));
    other.model.width = 378.;
    db.apply_general(&mut other).expect("load");
    assert_eq!(other.language, 0);
    assert_eq!(other.preferences.close_behavior, CloseBehavior::Background);
    first.palette = 3;
    first.language = 2;
    first.preferences.close_behavior = CloseBehavior::Close;
    db.save_general(General::from_project(&first))
        .expect("global");
    db.save(&mut other).expect("old workspace");
    drop(db);
    let db = open();
    let mut restored = db.load(&other.root).expect("workspace");
    db.apply_general(&mut restored).expect("apply");
    assert_eq!(
        General::from_project(&restored),
        General::from_project(&first)
    );
    assert_eq!(restored.model.width, 378.);
}
