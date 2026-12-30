use super::*;
use crate::status_bar::tree_name;
use std::{collections::HashMap, path::PathBuf};

pub(super) struct State {
    pub(super) directory: Option<Entity<Input>>,
    counts: HashMap<PathBuf, usize>,
}

pub(super) fn actions(tree: &Tree, repo: &Snapshot) -> Vec<Row> {
    let mut rows = vec![Row::Copy("copyPath", tree.path.display().to_string())];
    if !tree.missing {
        if let Some(name) = &tree.branch {
            rows.push(Row::Copy("treeCopyBranch", name.clone()));
        } else if !tree.oid.is_empty() {
            rows.push(Row::Copy("treeCopyOid", tree.oid.clone()));
        }
    }
    if tree.removable(&repo.root) {
        rows.push(Row::Remove(tree.clone()));
    }
    rows
}

fn middle(value: &str, limit: usize) -> String {
    let n = value.chars().count();
    if n <= limit {
        return value.to_owned();
    }
    let end = limit / 2;
    format!(
        "{}…{}",
        value.chars().take(limit - end - 1).collect::<String>(),
        value.chars().skip(n - end).collect::<String>()
    )
}

impl Workbench {
    pub(crate) fn tree_picker_open(&self) -> bool {
        matches!(
            self.chrome.menu,
            Some((Popup::Branches { above_status: true }, ..))
        ) && self
            .chrome
            .branch_picker
            .as_ref()
            .is_some_and(|p| p.trees.is_some())
    }

    pub(crate) fn open_tree_picker(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(repo) = &self.tools.git else { return };
        let root = repo.root.clone();
        let epoch = self.epoch;
        self.popup(Popup::Branches { above_status: true }, x, 0., cx);
        let placeholder = self.t("treeSearch");
        let Some(p) = &mut self.chrome.branch_picker else {
            return;
        };
        p.input.update(cx, |input, cx| {
            input.placeholder = placeholder;
            cx.notify()
        });
        p.trees = Some(State {
            directory: None,
            counts: HashMap::new(),
        });
        let input = p.input.entity_id();
        // 先显示已有快照，打开后重新读取注册信息，再逐个查询其他工作树。
        cx.spawn(async move |this, cx| {
            let dir = root.clone();
            let result = cx
                .background_spawn(async move { git::worktree::list(&dir) })
                .await;
            let valid = |this: &Self| {
                this.epoch == epoch
                    && this.tree_picker_open()
                    && this
                        .chrome
                        .branch_picker
                        .as_ref()
                        .is_some_and(|p| p.input.entity_id() == input)
                    && this
                        .tools
                        .git
                        .as_ref()
                        .is_some_and(|repo| repo.root == root)
            };
            let trees = match result {
                Ok(trees) => trees,
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        if valid(this) {
                            this.git_error_toast(&Action::Refresh, &e, cx)
                        }
                    });
                    return;
                }
            };
            if !this
                .update(cx, |this, cx| {
                    if !valid(this) {
                        return false;
                    }
                    if let Some(repo) = &mut this.tools.git {
                        if repo.worktrees != trees {
                            repo.worktrees = trees.clone();
                            if let Some(p) = &mut this.chrome.branch_picker {
                                p.selected = None;
                            }
                            cx.notify();
                        }
                    }
                    true
                })
                .unwrap_or(false)
            {
                return;
            }
            for tree in trees {
                if tree.path == root || tree.missing || tree.bare {
                    continue;
                }
                let path = tree.path.clone();
                let changes = cx.background_spawn(async move { tree.changes() }).await;
                if !this
                    .update(cx, |this, cx| {
                        if !valid(this) {
                            return false;
                        }
                        if let (Some(state), Some(n)) = (
                            this.chrome
                                .branch_picker
                                .as_mut()
                                .and_then(|p| p.trees.as_mut()),
                            changes,
                        ) {
                            state.counts.insert(path, n);
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn tree_label(&self, tree: &Tree) -> String {
        if tree.main && !tree.bare {
            self.t("statusMainTree")
        } else {
            tree_name(&tree.path)
        }
    }

    pub(super) fn tree_rows(&self, p: &Picker, repo: &Snapshot, cx: &App) -> Vec<Row> {
        let q = p
            .input
            .read(cx)
            .text()
            .trim()
            .to_lowercase()
            .replace('\\', "/");
        let mut rows: Vec<_> = repo
            .worktrees
            .iter()
            .filter(|tree| {
                q.is_empty()
                    || self.tree_label(tree).to_lowercase().contains(&q)
                    || tree
                        .path
                        .to_string_lossy()
                        .to_lowercase()
                        .replace('\\', "/")
                        .contains(&q)
                    || tree
                        .branch
                        .as_ref()
                        .is_some_and(|b| b.to_lowercase().contains(&q))
                    || tree.oid.starts_with(&q)
            })
            .cloned()
            .map(Row::Tree)
            .collect();
        if rows.is_empty() {
            rows.push(Row::Empty)
        }
        rows
    }

    pub(super) fn pick_tree(&mut self, tree: Tree, cx: &mut Context<Self>) {
        let Some(repo) = &self.tools.git else { return };
        if !repo.worktrees.contains(&tree) {
            return;
        }
        if tree.missing || tree.bare {
            self.picker_mode(Mode::TreeMore(tree), cx);
            return;
        }
        self.chrome.menu = None;
        if tree.path != repo.root {
            self.open_project(tree.path, cx)
        }
        cx.notify()
    }

    pub(super) fn remove_tree(&mut self, tree: Tree, w: &mut Window, cx: &mut Context<Self>) {
        if !self
            .tools
            .git
            .as_ref()
            .is_some_and(|r| tree.removable(&r.root) && r.worktrees.contains(&tree))
        {
            self.toast(ui::Toast::Error, self.t("stale"), cx);
            return;
        }
        if self
            .chrome
            .branch_picker
            .as_ref()
            .and_then(|p| p.trees.as_ref())
            .and_then(|s| s.counts.get(&tree.path))
            .is_some_and(|n| *n > 0)
        {
            self.toast(ui::Toast::Warning, self.t("treeDirty"), cx);
            return;
        }
        let hint = self.t(if tree.missing {
            "treeCleanHint"
        } else {
            "treeRemoveHint"
        });
        let detail = format!("{hint}\n{}", tree.path.display());
        self.chrome.menu = None;
        self.git_confirm(Action::RemoveTree(tree), detail, w, cx)
    }

    pub(super) fn tree_item(
        &self,
        item: Stateful<Div>,
        i: usize,
        tree: &Tree,
        p: &Picker,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let current = self.tools.git.as_ref().is_some_and(|r| r.root == tree.path);
        let count = if current {
            self.tools.git.as_ref().map(|repo| repo.changed_files)
        } else {
            p.trees
                .as_ref()
                .and_then(|s| s.counts.get(&tree.path))
                .copied()
        };
        let label = self.tree_label(tree);
        let branch = if tree.missing {
            self.t("treeMissing")
        } else if tree.bare {
            self.t("treeBare")
        } else {
            tree.branch.clone().unwrap_or_else(|| {
                format!(
                    "{} · {}",
                    tree.oid.get(..7).unwrap_or_default(),
                    self.t("gitDetached")
                )
            })
        };
        let mut hint = format!("{}\n{}", tree.path.display(), branch);
        if let Some(n) = count {
            hint.push('\n');
            hint.push_str(&self.t("treeChanges").replace("{{count}}", &n.to_string()));
        }
        let more = tree.clone();
        item.h(px(32.))
            .when(current && p.selected.is_none(), |d| d.bg(t.active))
            .when(tree.missing || tree.bare, |d| d.text_color(t.muted))
            .child(
                div()
                    .w(px(15.))
                    .flex_none()
                    .text_color(t.accent)
                    .when(current, |d| d.child(symbol("check", 14.))),
            )
            .child(
                ui::row()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().min_w_0().truncate().child(middle(&label, 27)))
                    .when(count.is_some_and(|n| n > 0), |d| {
                        d.child(div().size(px(6.)).flex_none().rounded_full().bg(t.accent))
                    }),
            )
            .child(
                div()
                    .max_w(px(157.))
                    .truncate()
                    .text_color(t.muted)
                    .text_size(px(tokens::TEXT_LABEL))
                    .child(middle(&branch, 25)),
            )
            .child(
                ui::icon_button(
                    t,
                    ("tree-more", i),
                    ControlSize::IconSm,
                    symbol("more", 14.),
                )
                .when(!current && p.selected != Some(i), |d| {
                    d.invisible().group_hover("branch-row", |d| d.visible())
                })
                .tooltip(tip(self.t("branchMore"), t))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.picker_mode(Mode::TreeMore(more.clone()), cx)
                })),
            )
            .tooltip(tip(hint, t))
    }
}

pub(crate) async fn smoke_worktrees(
    view: Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    use crate::{
        shell::MenuTrigger,
        smoke::{drag, keys},
    };
    use gpui::Focusable;
    use std::time::Duration;
    view.update(cx, |this, cx| {
        this.onboarding.hydrate(true);
        this.refresh_chrome(cx);
    });
    for _ in 0..150 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if view.update(cx, |this, _| {
            !this.tools.git_busy && this.tools.git.is_some()
        }) {
            break;
        }
    }
    view.update(cx, |this, cx| this.popup(Popup::GitActions, 80., 80., cx));
    for step in 0..12 {
        cx.background_executor()
            .timer(Duration::from_millis(140))
            .await;
        window
            .update(cx, |_, w, cx| {
                let point = |cx: &App, tree: bool| {
                    view.read(cx)
                        .chrome
                        .menu_regions
                        .borrow()
                        .iter()
                        .find(|(_, trigger)| {
                            if tree {
                                matches!(trigger, MenuTrigger::Worktrees)
                            } else {
                                matches!(trigger, MenuTrigger::Branches(true))
                            }
                        })
                        .expect("status trigger")
                        .0
                        .center()
                };
                let mode = |cx: &App| {
                    view.read(cx)
                        .chrome
                        .branch_picker
                        .as_ref()
                        .expect("picker")
                        .mode
                        .clone()
                };
                match step {
                    0 | 5 | 6 => {
                        let pos = point(cx, step != 5);
                        drag(w, cx, pos.x.into(), pos.y.into(), 0., 0.);
                        assert_eq!(view.read(cx).tree_picker_open(), step != 5);
                    }
                    1 => {
                        let p = view.read(cx).chrome.branch_picker.as_ref().expect("picker");
                        assert!(p.input.focus_handle(cx).is_focused(w));
                        keys(w, cx, &["z", "z", "z", "z", "z", "z", "z", "z"]);
                    }
                    2 => {
                        assert_eq!(view.read(cx).branch_rows(cx), [Row::Empty]);
                        keys(w, cx, &["escape"]);
                    }
                    3 => {
                        assert!(matches!(
                            view.read(cx).branch_rows(cx).first(),
                            Some(Row::Tree(_))
                        ));
                        let size = w.viewport_size();
                        drag(
                            w,
                            cx,
                            f32::from(size.width) - 100.,
                            f32::from(size.height) - crate::layout::STATUS - 24.,
                            0.,
                            0.,
                        );
                    }
                    4 => {
                        assert_eq!(mode(cx), Mode::Worktree(None));
                        keys(w, cx, &["t","r","e","e","t","e","s","t","tab","d","i","r"]);
                        let state = view.read(cx);
                        let (action,_) = state.branch_submit(Row::Submit,cx).expect("valid worktree");
                        assert!(matches!(action,Action::Branch(Operation{ kind:Kind::Worktree{open:true,path,..},..}) if path.ends_with("dir")));
                        keys(w, cx, &["escape"]);
                    }
                    7 => {
                        assert_eq!(mode(cx), Mode::Browse);
                        keys(w, cx, &["down", "enter"]);
                        assert!(view.read(cx).chrome.menu.is_none());
                    }
                    8 => {
                        view.update(cx, |this, cx| this.open_tree_picker(w.viewport_size().width.into(), cx));
                    }
                    9 => {
                        let size=w.viewport_size();
                        let state=view.read(cx);
                        let n=state.branch_rows(cx).len();
                        let height=(83.+32.*n as f32).min(crate::shell::BRANCH_MENU_MAX_HEIGHT);
                        let top=f32::from(size.height)-crate::layout::STATUS-6.-height;
                        drag(w,cx,f32::from(size.width)-30.,top+58.,0.,0.);
                    }
                    10 => {
                        assert!(matches!(mode(cx),Mode::TreeMore(_)));
                        assert!(matches!(view.read(cx).branch_rows(cx).first(),Some(Row::Copy("copyPath",_))));
                        keys(w,cx,&["escape"]);
                    }
                    _ => {
                        drag(w, cx, 40., 160., 0., 0.);
                        assert!(view.read(cx).chrome.menu.is_none());
                        println!("WORKTREE_PICKER_OK");
                    }
                }
            })
            .expect("window");
    }
}
