use crate::model::Agent;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub instructions: String,
}
pub static DEFAULTS: LazyLock<Vec<Profile>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../src/lib/gitCommitDefaults.json"
    ))
    .expect("git profiles")
});

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub auto_fetch: bool,
    pub minutes: usize,
    pub agent: Option<Agent>,
    pub selected: usize,
    pub profiles: Vec<Profile>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_fetch: true,
            minutes: 5,
            agent: None,
            selected: 1,
            profiles: DEFAULTS.clone(),
        }
    }
}
impl Settings {
    pub fn save(
        &mut self,
        index: Option<usize>,
        name: &str,
        rules: &str,
        make_default: bool,
    ) -> Result<(), &'static str> {
        let name = name.trim();
        let rules = rules.trim();
        if name.is_empty() {
            return Err("nameRequired");
        }
        if rules.is_empty() {
            return Err("instructionsRequired");
        }
        if self
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| Some(i) != index && p.name.to_lowercase() == name.to_lowercase())
        {
            return Err("nameDuplicate");
        }
        let i = index.unwrap_or(self.profiles.len());
        if index.is_none() {
            let id = (1..)
                .map(|n| format!("custom-{n}"))
                .find(|id| !self.profiles.iter().any(|p| p.id == *id))
                .expect("available id");
            self.profiles.push(Profile {
                id,
                name: name.into(),
                instructions: rules.into(),
            });
        } else if let Some(p) = self.profiles.get_mut(i) {
            p.name = name.into();
            p.instructions = rules.into();
        }
        if make_default {
            self.selected = i
        }
        Ok(())
    }
    pub fn restore_defaults(&mut self) {
        let selected = self.profiles.get(self.selected).map(|p| p.id.clone());
        self.profiles
            .retain(|p| !DEFAULTS.iter().any(|d| d.id == p.id));
        self.profiles.splice(..0, DEFAULTS.iter().cloned());
        self.selected = self
            .profiles
            .iter()
            .position(|p| Some(&p.id) == selected.as_ref())
            .unwrap_or(1);
    }
    pub fn remove(&mut self, i: usize) {
        if self.profiles.len() <= 1 || i >= self.profiles.len() {
            return;
        }
        self.profiles.remove(i);
        if self.selected == i {
            self.selected = 0
        } else if self.selected > i {
            self.selected -= 1
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn git_settings_labels_exist() {
        for i in 0..3 {
            let labels = crate::style::locale(i);
            for key in [
                "edit",
                "delete",
                "cancel",
                "gitAutoFetch",
                "gitAutoFetchInterval",
                "gitFetchMinutes",
                "gitRefreshSettingsHint",
            ] {
                assert!(labels[key].is_string(), "{i}: {key}");
            }
        }
    }

    #[test]
    fn original_defaults_and_round_trip() {
        let mut s: Settings = serde_json::from_str("{}").expect("old preferences");
        assert!(s.auto_fetch);
        assert_eq!(s.minutes, 5);
        assert_eq!(s.profiles[s.selected].id, "balanced");
        s.agent = Some(Agent::Claude);
        s.minutes = 1;
        s.save(None, " Team ", " Test ", true).expect("create");
        let mut s: Settings =
            serde_json::from_value(serde_json::to_value(s).expect("save")).expect("read");
        assert_eq!((s.agent, s.minutes), (Some(Agent::Claude), 1));
        assert_eq!(s.save(None, "team", "x", false), Err("nameDuplicate"));
        assert_eq!(
            s.save(Some(3), "Team", " ", false),
            Err("instructionsRequired")
        );
        s.remove(0);
        assert_eq!(s.profiles[s.selected].instructions, "Test");
        s.restore_defaults();
        assert_eq!(s.profiles.len(), 4);
        assert_eq!(s.profiles[s.selected].name, "Team");
        s.remove(0);
        s.remove(s.selected);
        assert_eq!(s.selected, 0);
        s.remove(0);
        s.remove(0);
        assert_eq!(s.profiles.len(), 1);
    }
}
