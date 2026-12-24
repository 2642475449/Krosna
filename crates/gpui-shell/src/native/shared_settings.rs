use crate::{
    database::{general::General, CloseBehavior},
    ui, Workbench,
};
use gpui::Context;

impl Workbench {
    // 仅向其他工作台发出已保存的变更，不触发对方的工作区延迟写入。
    pub(crate) fn share(
        &self,
        cx: &mut Context<Self>,
        mut apply: impl FnMut(&mut Workbench, &mut Context<Workbench>),
    ) {
        for view in self.other_workbenches(cx) {
            view.update(cx, |other, cx| {
                apply(other, cx);
                cx.notify();
            });
        }
    }

    pub(crate) fn save_open_mode(&mut self, mode: usize, cx: &mut Context<Self>) {
        match self.database.set_open_mode(mode) {
            Ok(()) => self.share(cx, |_, _| {}),
            Err(e) => self.toast(ui::Toast::Error, e, cx),
        }
        cx.notify();
    }

    pub(crate) fn set_close_behavior(
        &mut self,
        close: CloseBehavior,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut next = General::from_project(&self.project);
        next.close = close;
        self.publish_general(next, cx)
    }

    pub(crate) fn update_theme(&mut self, cx: &mut Context<Self>) {
        if self.publish_general(General::from_project(&self.project), cx) {
            self.refresh_appearance(cx);
            crate::lifecycle::refresh_labels(self, cx);
        } else {
            if let Ok(Some(saved)) = self.database.general() {
                saved.apply(&mut self.project);
            }
            self.refresh_appearance(cx);
        }
    }

    pub(super) fn smoke_shared_settings(&mut self, cx: &mut Context<Self>) {
        let peer = self.other_workbenches(cx).pop().expect("second window");
        let root = peer.read(cx).project.root.clone();
        let width = peer.read(cx).project.model.width;
        let old = General::from_project(&self.project);
        let sound = self.project.preferences.sound_enabled;
        self.project.language = (old.language + 1) % 3;
        self.project.preferences.follow_system = false;
        self.project.palette = (old.palette + 1) % 4;
        self.update_theme(cx);
        assert!(self.set_close_behavior(CloseBehavior::Close, cx));
        self.project.preferences.sound_enabled = !sound;
        self.notifications_changed(cx);
        self.save_binding(Some(("voiceInput", "Ctrl+Shift+J")), cx);
        let mode = self.database.open_mode();
        self.save_open_mode(2, cx);
        let visible = self.voice.config.visible;
        self.voice.config.visible = !visible;
        assert!(self.save_voice(None, cx));
        let recent = root.join("hidden");
        self.recent.push(recent.clone());
        peer.update(cx, |other, _| other.recent.push(recent.clone()));
        self.remove_recent(&recent, cx);
        assert!(!self.recent.contains(&recent));
        let mut icon = self.icon_pref(&root);
        icon.mode = "emoji".into();
        icon.emoji = "🌱".into();
        self.store_project_icon(&root, &icon, cx)
            .expect("save icon");
        let other = peer.read(cx);
        assert_eq!(other.database.open_mode(), 2);
        assert_eq!(other.voice.config.visible, !visible);
        assert!(!other.recent.contains(&recent));
        assert_eq!(other.project.root, root);
        assert_eq!(other.project.model.width, width);
        assert_eq!(
            General::from_project(&other.project),
            General::from_project(&self.project)
        );
        assert_eq!(other.project.preferences.sound_enabled, !sound);
        assert_eq!(other.bindings.voice_key(), "Ctrl+Shift+J");
        assert_eq!(other.icon_pref(&root).emoji, icon.emoji);
        self.save_open_mode(mode, cx);
        self.voice.config.visible = visible;
        assert!(self.save_voice(None, cx));
        old.apply(&mut self.project);
        self.update_theme(cx);
        self.project.preferences.sound_enabled = sound;
        self.notifications_changed(cx);
        self.save_binding(None, cx);
        eprintln!("SHARED_SETTINGS_SMOKE passed");
    }

    fn publish_general(&mut self, next: General, cx: &mut Context<Self>) -> bool {
        if let Err(e) = self.database.save_general(next) {
            self.toast(ui::Toast::Error, e, cx);
            return false;
        }
        next.apply(&mut self.project);
        self.share(cx, |other, cx| {
            let prev = General::from_project(&other.project);
            next.apply(&mut other.project);
            if prev.language != next.language
                || prev.palette != next.palette
                || prev.follow_system != next.follow_system
            {
                other.refresh_appearance(cx);
            }
        });
        cx.notify();
        true
    }
}
