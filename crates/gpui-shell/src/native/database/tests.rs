use super::*;
use crate::{layout::Axis, model::Agent};
use tempfile::tempdir;

fn connect(path: &Path) -> Database {
    Database::connect(Connection::open(path).expect("sqlite")).expect("schema")
}

#[test]
fn deleting_archives_persists_without_removing_restored_sessions() -> Result<(), String> {
    let temp = tempdir().map_err(|e| e.to_string())?;
    let path = temp.path().join("state.sqlite");
    let root = temp.path();
    let db = connect(&path);
    let mut p = db.load(root)?;
    let first = p.model.create_session(Agent::Claude, root.to_owned());
    let second = p.model.create_session(Agent::Codex, root.to_owned());
    p.model.archive(first);
    p.model.archive(second);
    db.save(&mut p)?;
    let mut p = db.load(root)?;
    p.model.resume(second);
    p.model.remove_archives(&[first, second].into_iter().collect());
    db.save(&mut p)?;
    drop(db);
    let restored = connect(&path).load(root)?;
    assert!(restored.model.session(first).is_none());
    assert!(restored.model.session(second).is_some_and(|s| !s.archived));
    Ok(())
}

#[test]
fn reopen_restores_focus_layout_and_sessions_without_cached_text() {
    let temp = tempdir().expect("temp");
    let root = temp.path().join("项目 A");
    let path = temp.path().join("state.sqlite");
    let db = connect(&path);
    let mut p = db.load(&root).expect("new");
    p.dir = root.join("src");
    p.preferences.font_size = 19;
    p.preferences.commands.push("git status".into());
    p.palette = 3;
    p.language = 2;
    let m = &mut p.model;
    m.width = 304.;
    m.open(Some(p.dir.join("main.rs")));
    m.panes[0].tabs[0].preview = Preview::Text("PRIVATE_FILE_CONTENT".into());
    m.split(Axis::X);
    let h = m.tree.frame(1006., 650., None).handles[0];
    m.tree.resize(h, 630.);
    let session = m.create_session(Agent::Codex, p.dir.clone());
    let focus = m.active;
    db.save(&mut p).expect("save");
    drop(db);
    let db = connect(&path);
    let raw = store::read(&db.0, root.to_str().expect("path"))
        .expect("read")
        .expect("saved")
        .0;
    assert!(!raw.contains("PRIVATE_FILE_CONTENT"));
    let mut legacy: serde_json::Value = serde_json::from_str(&raw).expect("json");
    legacy
        .as_object_mut()
        .expect("object")
        .remove("preferences");
    assert_eq!(
        serde_json::from_value::<Project>(legacy)
            .expect("legacy")
            .preferences
            .font_size,
        14
    );
    let p = db.load(&root).expect("reopen");
    assert_eq!(p.preferences.commands, ["git status"]);
    assert_eq!(p.preferences.font_size, 19);
    assert_eq!(p.dir, root.join("src"));
    assert_eq!((p.palette, p.language), (3, 2));
    let m = p.model;
    assert_eq!(m.active, focus);
    assert_eq!(m.width, 304.);
    assert_eq!(m.tree.frame(1006., 650., None).panes[0].1.w, 630.);
    assert_eq!(m.pane(focus).tab().session, Some(session));
    assert_eq!(m.session(session).expect("record").cwd, p.dir);
    assert!(matches!(m.panes[0].tab().preview, Preview::Loading));
}

#[test]
fn archive_removes_all_views_and_restore_reuses_session() {
    let temp = tempdir().expect("temp");
    let db = connect(&temp.path().join("state.sqlite"));
    let root = temp.path();
    let mut p = db.load(root).expect("new");
    let m = &mut p.model;
    let id = m.create_session(Agent::Claude, root.into());
    m.split(Axis::Y);
    m.split(Axis::X);
    m.archive(id);
    assert_eq!(m.panes.len(), 1);
    assert!(m.pane(m.active).tab().session.is_none());
    db.save(&mut p).expect("save");
    let mut m = db.load(root).expect("reload").model;
    assert!(m.session(id).expect("archived").archived);
    m.resume(id);
    m.resume(id);
    assert_eq!(m.pane(m.active).tabs.len(), 1);
    assert_eq!(m.pane(m.active).tab().session, Some(id));
    m.close(m.active, 0);
    assert!(!m.session(id).expect("closed").archived);
    m.resume(id);
    assert_eq!(m.sessions.len(), 1);
}

#[test]
fn projects_isolate_state_and_older_window_cannot_overwrite() {
    let temp = tempdir().expect("temp");
    let path = temp.path().join("state.sqlite");
    let db = connect(&path);
    let other = connect(&path);
    let a = temp.path().join("a");
    let b = temp.path().join("b");
    let mut first = db.load(&a).expect("new");
    db.save(&mut first).expect("save");
    let mut stale = other.load(&a).expect("load");
    first.model.create_session(Agent::PowerShell, a.clone());
    db.save(&mut first).expect("save");
    assert_eq!(other.save(&mut stale), Err("WORKSPACE_CONFLICT".into()));
    let mut second = db.load(&b).expect("other project");
    assert!(second.model.sessions.is_empty());
    db.save(&mut second).expect("save");
    assert_eq!(db.recent().expect("recent"), [b, a.clone()]);
    assert_eq!(other.load(&a).expect("current").model.sessions.len(), 1);
}

#[test]
fn rejects_invalid_snapshots_before_accessing_tabs_or_paths() {
    let temp = tempdir().expect("temp");
    let root = temp.path();
    let db = connect(&root.join("state.sqlite"));
    let mut p = Project::new(root.into());
    db.save(&mut p).expect("save");
    for patch in [
        ("/model/active", serde_json::json!(0)),
        ("/model/panes/0/selected", serde_json::json!(100)),
        ("/model/tree/Leaf", serde_json::json!(8)),
        (
            "/model/panes/0/tabs/0/path",
            serde_json::json!(root.join("../outside")),
        ),
        ("/version", serde_json::json!(99)),
    ] {
        let mut json = serde_json::to_value(&p).expect("snapshot");
        *json.pointer_mut(patch.0).expect("field") = patch.1;
        store::write(&db.0, root.to_str().expect("path"), &json.to_string(), 1).expect("write");
        assert!(db.load(root).is_err(), "{}", patch.0);
    }
}

#[test]
fn settings_upgrade_and_fresh_start_keep_session_records() {
    let old: Preferences = serde_json::from_str(r#"{"font_size":17}"#).expect("old preferences");
    assert!(old.restore_tabs);
    assert_eq!(old.scrollback, 10000);
    let root = tempdir().expect("temp");
    let db = Database::connect(Connection::open_in_memory().expect("sqlite")).expect("schema");
    let mut project = db.load(root.path()).expect("project");
    let id = project
        .model
        .create_session(Agent::Codex, root.path().to_owned());
    project.model.split(Axis::X);
    project.preferences = Preferences {
        restore_tabs: false,
        scrollback: 1_000_001,
        follow_system: true,
        stale_days: 7,
        disable_proxy: true,
        confirm_close: true,
        ..old
    };
    db.save(&mut project).expect("save");
    let mut restored = db.load(root.path()).expect("reload");
    assert_eq!(restored.model.panes.len(), 2);
    restored.apply_startup_preferences();
    assert_eq!(restored.model.panes.len(), 1);
    assert!(restored.model.panes[0].tab().session.is_none());
    assert!(restored.model.session(id).is_some());
    let p = restored.preferences;
    assert!(p.follow_system && p.disable_proxy && p.confirm_close);
    assert_eq!((p.scrollback, p.stale_days, p.font_size), (1_000_000, 7, 17));
}
#[test]
fn stale_sessions_exclude_running_pinned_archived_and_recent() {
    let mut m = Model::default();
    let id = m.create_session(Agent::Codex, PathBuf::new());
    let s = &mut m.sessions[0];
    let now = s.last_used + 86_400_000;
    assert!(s.stale(1, now, false));
    assert!(!s.stale(0, now, false));
    assert!(!s.stale(1, now, true));
    assert!(!s.stale(1, now - 1, false));
    s.pinned = true;
    assert!(!s.stale(1, now, false));
    s.pinned = false;
    m.archive(id);
    assert!(!m.sessions[0].stale(1, now, false));
}

#[test]
fn display_defaults_and_roundtrip() -> serde_json::Result<()> {
    let mut p: super::Preferences = serde_json::from_str("{}")?;
    assert_eq!(p.display.shell(), crate::model::Agent::PowerShell);
    assert_eq!(p.display.editor_size, 14);
    p.display.cmd = true;
    p.display.leading = 16;
    p.display.font = 3;
    p.display.indent = 2;
    p.display.pet_activity = true;
    p.display.markdown_source = true;
    let restored: super::Preferences = serde_json::from_value(serde_json::to_value(p)?)?;
    let d = restored.display;
    assert_eq!(d.shell(), crate::model::Agent::Cmd);
    assert_eq!(d.family(), Some("JetBrains Mono"));
    assert_eq!(d.line_factor(), 1.6);
    assert_eq!(d.indent, 2);
    assert!(d.pet_activity && d.markdown_source);
    assert_eq!(d.shell_id(), "cmd");

    let mut custom: super::Preferences = serde_json::from_str("{}")?;
    custom.display.set_shell_id("git-bash".into());
    let custom_restored: super::Preferences = serde_json::from_value(serde_json::to_value(custom)?)?;
    assert_eq!(custom_restored.display.shell_id(), "git-bash");
    assert!(!custom_restored.display.cmd);
    assert_eq!(custom_restored.display.shell(), crate::model::Agent::PowerShell);
    Ok(())
}
