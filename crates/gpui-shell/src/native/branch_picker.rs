//! 分支选择器。两处触发器共享搜索、目录展开和命令处理。
mod worktrees;
use crate::{
    git::{
        self,
        branch::{Kind, Operation},
        Action, Snapshot,
    },
    input::Input,
    quick_find::EntryMatcher,
    shell::{symbol, tip, Popup},
    ui::{self, tokens, ControlSize},
    Workbench,
};
use git::worktree::Tree;
use gpui::{
    div, prelude::*, px, uniform_list, App, Context, Div, Entity, KeyDownEvent, ScrollStrategy,
    Stateful, UniformListScrollHandle, Window,
};
use std::collections::{BTreeMap, BTreeSet};
pub(super) use worktrees::smoke_worktrees;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Group {
    Local,
    Remote,
    Tags,
    Stars,
}
impl Group {
    fn label(self) -> &'static str {
        match self {
            Self::Local => "branchLocal",
            Self::Remote => "branchRemote",
            Self::Tags => "branchTags",
            Self::Stars => "branchFavorites",
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            Self::Remote => "refs/remotes/",
            Self::Tags => "refs/tags/",
            _ => "refs/heads/",
        }
    }
}
type Folders = BTreeSet<(Group, String)>;

#[derive(Clone, Debug, PartialEq)]
enum Mode {
    Browse,
    More(String),
    TreeMore(Tree),
    Create,
    Rename(String),
    Worktree(Option<String>),
    Checkout(Group, String),
}
impl Mode {
    fn label(&self) -> &'static str {
        match self {
            Self::Create => "branchNew",
            Self::Rename(_) => "branchRename",
            Self::Worktree(_) => "branchWorktree",
            Self::Checkout(Group::Tags, _) => "branchFromTag",
            Self::Checkout(..) => "gitCheckoutRemoteBranch",
            Self::More(_) | Self::TreeMore(_) => "branchMore",
            Self::Browse => "gitBranchSearchPlaceholder",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Folder(Group, String, usize),
    Branch(Group, String, bool),
    Edit(Mode),
    Delete(String),
    Merge(String),
    Tree(Tree),
    Copy(&'static str, String),
    Remove(Tree),
    Submit,
    Empty,
}
pub(super) struct Picker {
    trees: Option<worktrees::State>,
    input: Entity<Input>,
    open: Folders,
    mode: Mode,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    query: String,
}

impl Picker {
    pub(super) fn directory(&self) -> Option<&Entity<Input>> {
        self.trees.as_ref()?.directory.as_ref()
    }

    pub(super) fn visible_input(&self) -> Option<&Entity<Input>> {
        (!matches!(self.mode, Mode::More(_) | Mode::TreeMore(_))).then_some(&self.input)
    }
}

fn open_path(name: &str) -> Folders {
    let mut open = Folders::from([(Group::Local, String::new()), (Group::Stars, String::new())]);
    for (i, _) in name.match_indices('/') {
        open.insert((Group::Local, name[..i].to_owned()));
    }
    open
}

// 只为展开的目录生成子行。每层先列出分支，再列子目录。
fn tree(out: &mut Vec<Row>, group: Group, names: &[String], open: &Folders, prefix: &str) {
    let mut dirs = BTreeMap::new();
    for name in names {
        let Some(rest) = name.strip_prefix(prefix) else {
            continue;
        };
        if let Some((part, _)) = rest.split_once('/') {
            *dirs.entry(part).or_insert(0) += 1;
        } else {
            out.push(Row::Branch(group, name.clone(), false));
        }
    }
    for (part, count) in dirs {
        let path = format!("{prefix}{part}");
        out.push(Row::Folder(group, path.clone(), count));
        if open.contains(&(group, path.clone())) {
            tree(out, group, names, open, &format!("{path}/"));
        }
    }
}

fn browse_rows(repo: &Snapshot, favorites: &BTreeSet<String>, open: &Folders, q: &str) -> Vec<Row> {
    let mut rows = vec![];
    let mut matcher = EntryMatcher::default();
    if q.is_empty() {
        rows.extend([Row::Edit(Mode::Create), Row::Edit(Mode::Worktree(None))]);
        let starred: Vec<_> = repo
            .branches
            .iter()
            .filter(|n| favorites.contains(*n))
            .collect();
        if !starred.is_empty() {
            rows.push(Row::Folder(Group::Stars, String::new(), starred.len()));
            if open.contains(&(Group::Stars, String::new())) {
                rows.extend(
                    starred
                        .into_iter()
                        .map(|n| Row::Branch(Group::Local, n.clone(), true)),
                );
            }
        }
    }
    for (group, names) in [
        (Group::Local, &repo.branches),
        (Group::Remote, &repo.remote_branches),
        (Group::Tags, &repo.tags),
    ] {
        if q.is_empty() {
            let count = if group == Group::Remote {
                names
                    .iter()
                    .filter_map(|n| n.split_once('/').map(|p| p.0))
                    .collect::<BTreeSet<_>>()
                    .len()
            } else {
                names.len()
            };
            rows.push(Row::Folder(group, String::new(), count));
            if open.contains(&(group, String::new())) {
                tree(&mut rows, group, names, open, "");
            }
        } else {
            let mut results: Vec<_> = names
                .iter()
                .filter_map(|n| matcher.label_tier(n, q).map(|rank| (rank, n)))
                .collect();
            results.sort_unstable();
            rows.extend(
                results
                    .into_iter()
                    .map(|(_, n)| Row::Branch(group, n.clone(), true)),
            );
        }
    }
    if !q.is_empty() && !repo.branches.iter().any(|n| n == q) && git::branch::valid_name(q) {
        rows.push(Row::Edit(Mode::Create));
    }
    if rows.is_empty() {
        rows.push(Row::Empty);
    }
    rows
}

impl Workbench {
    pub(super) fn open_branch_picker(&mut self, cx: &mut Context<Self>) {
        let current = self.tools.git.as_ref().map_or("", |s| s.branch.as_str());
        let input = cx.new(|cx| {
            let mut input = Input::new(self.theme, "", cx);
            input.placeholder = self.t("gitBranchSearchPlaceholder");
            input.search_icon = true;
            input.height = Some(30.);
            input
        });
        let mut previous = String::new();
        cx.observe(&input, move |this, field, cx| {
            let Some(p) = &mut this.chrome.branch_picker else {
                return;
            };
            if p.input != field {
                return;
            }
            let value = field.read(cx).text();
            if value != previous {
                previous = value;
                p.selected = None;
                p.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        self.chrome.branch_picker = Some(Picker {
            trees: None,
            input,
            open: open_path(current),
            mode: Mode::Browse,
            selected: None,
            scroll: Default::default(),
            query: String::new(),
        });
    }

    fn branch_rows(&self, cx: &App) -> Vec<Row> {
        let (Some(p), Some(repo)) = (&self.chrome.branch_picker, &self.tools.git) else {
            return vec![];
        };
        match &p.mode {
            Mode::Browse if p.trees.is_some() => self.tree_rows(p, repo, cx),
            Mode::TreeMore(tree) => worktrees::actions(tree, repo),
            Mode::Browse => browse_rows(
                repo,
                &self.project.model.favorite_branches,
                &p.open,
                p.input.read(cx).text().trim(),
            ),
            Mode::More(name) => {
                let mut rows = vec![
                    Row::Edit(Mode::Rename(name.clone())),
                    Row::Edit(Mode::Worktree(Some(name.clone()))),
                ];
                if name != &repo.branch {
                    rows.extend([Row::Merge(name.clone()), Row::Delete(name.clone())]);
                }
                rows
            }
            _ => vec![Row::Submit],
        }
    }

    fn picker_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let placeholder = self.t(if mode == Mode::Browse && self.tree_picker_open() {
            "treeSearch"
        } else if mode == Mode::Browse {
            "gitBranchSearchPlaceholder"
        } else {
            "gitBranchNamePlaceholder"
        });
        let directory = (self.tree_picker_open() && matches!(mode, Mode::Worktree(_))).then(|| {
            cx.new(|cx| {
                let mut field = Input::new(self.theme, "", cx);
                field.placeholder = self.t("treeDirectory");
                field.height = Some(30.);
                field
            })
        });
        let Some(p) = &mut self.chrome.branch_picker else {
            return;
        };
        if let Some(trees) = &mut p.trees {
            trees.directory = directory;
        }
        if p.mode == Mode::Browse {
            p.query = p.input.read(cx).text();
        }
        let value = match &mode {
            Mode::Browse | Mode::Create => p.query.clone(),
            Mode::Rename(n) => n.clone(),
            Mode::Checkout(Group::Remote, n) => {
                n.split_once('/').map_or(n.as_str(), |(_, v)| v).to_owned()
            }
            Mode::Checkout(_, n) => n.clone(),
            _ => String::new(),
        };
        p.selected = None;
        p.scroll = Default::default();
        p.mode = mode;
        p.input.update(cx, |input, cx| {
            input.search_icon = p.mode == Mode::Browse;
            input.placeholder = placeholder;
            input.set(&value, cx);
            if p.mode != Mode::Browse {
                input.select_all(cx);
            }
        });
        cx.notify();
    }

    fn branch_submit(&self, row: Row, cx: &App) -> Result<(Action, String), &'static str> {
        let repo = self.tools.git.as_ref().ok_or("noRepo")?;
        let p = self.chrome.branch_picker.as_ref().ok_or("stale")?;
        let name = p.input.read(cx).text().trim().to_owned();
        let op = |source: String, kind: Kind, detail: String| {
            let oid = if source == "HEAD" {
                repo.head_oid.ok_or("branchNoHead")?
            } else {
                *repo.tips.get(&source).ok_or("stale")?
            };
            Ok((Action::Branch(Operation { source, oid, kind }), detail))
        };
        match row {
            Row::Branch(Group::Local, n, _) => Ok((Action::Switch(n.clone()), n)),
            Row::Delete(n) => op(
                format!("refs/heads/{n}"),
                Kind::Delete,
                self.t("gitBranchDeleteConfirm").replace("{{name}}", &n),
            ),
            Row::Merge(n) => op(
                format!("refs/heads/{n}"),
                Kind::Merge,
                self.t("branchMergeHint")
                    .replace("{{name}}", &n)
                    .replace("{{branch}}", &repo.branch),
            ),
            Row::Submit => {
                if !git::branch::valid_name(&name) || repo.branches.contains(&name) {
                    return Err("branchInvalid");
                }
                match &p.mode {
                    Mode::Create => Ok((Action::Create(name.clone()), name)),
                    Mode::Checkout(group, n) => op(
                        format!("{}{n}", group.prefix()),
                        Kind::Checkout(name.clone()),
                        format!("{n} → {name}"),
                    ),
                    Mode::Rename(n) => op(
                        format!("refs/heads/{n}"),
                        Kind::Rename(name.clone()),
                        format!("{n} → {name}"),
                    ),
                    Mode::Worktree(base) => {
                        let directory =
                            p.directory().map(|d| d.read(cx).text()).unwrap_or_default();
                        let path = if directory.trim().is_empty() {
                            git::branch::worktree_path(repo, &name)
                        } else {
                            git::branch::sibling_path(repo, directory.trim())
                        }
                        .ok_or("branchPathTaken")?;
                        let source = base
                            .as_ref()
                            .map_or_else(|| "HEAD".into(), |n| format!("refs/heads/{n}"));
                        let detail = format!(
                            "{} → {name}\n{}",
                            base.as_ref().unwrap_or(&repo.branch),
                            path.display()
                        );
                        op(
                            source,
                            Kind::Worktree {
                                name,
                                path,
                                open: p.trees.is_some(),
                            },
                            detail,
                        )
                    }
                    _ => Err("stale"),
                }
            }
            _ => Err("stale"),
        }
    }

    fn branch_pick(&mut self, row: Row, w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.chrome.menu, Some((Popup::Branches { .. }, ..))) {
            return;
        }
        match row {
            Row::Folder(group, path, _) => {
                if let Some(p) = &mut self.chrome.branch_picker {
                    let key = (group, path);
                    if !p.open.remove(&key) {
                        p.open.insert(key);
                    }
                    cx.notify();
                }
            }
            Row::Tree(tree) => self.pick_tree(tree, cx),
            Row::Copy(_, value) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
                self.chrome.menu = None;
                self.toast(ui::Toast::Success, self.t("treeCopied"), cx);
            }
            Row::Edit(mode) => self.picker_mode(mode, cx),
            Row::Branch(group, n, _) if group != Group::Local => {
                self.picker_mode(Mode::Checkout(group, n), cx)
            }
            Row::Branch(_, n, _) if self.tools.git.as_ref().is_some_and(|s| s.branch == n) => {
                self.chrome.menu = None;
                cx.notify()
            }
            Row::Empty => {}
            _ if self.tools.git_busy => self.toast(ui::Toast::Info, self.t("loading"), cx),
            Row::Remove(tree) => self.remove_tree(tree, w, cx),
            _ => match self.branch_submit(row, cx) {
                Ok((action, detail)) => {
                    self.chrome.menu = None;
                    self.git_confirm(action, detail, w, cx);
                }
                Err(key) => self.toast(ui::Toast::Error, self.t(key), cx),
            },
        }
    }

    pub(super) fn branch_picker_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = &self.chrome.branch_picker else {
            return;
        };
        if p.input.read(cx).composing() || p.directory().is_some_and(|d| d.read(cx).composing()) {
            return;
        }
        let k = e.keystroke.key.as_str();
        if k == "tab" {
            if let Some(dir) = p.directory() {
                use gpui::Focusable;
                let next = if dir.focus_handle(cx).is_focused(w) {
                    &p.input
                } else {
                    dir
                };
                next.focus_handle(cx).focus(w, cx);
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
        }
        match k {
            "escape" if p.mode != Mode::Browse => self.picker_mode(Mode::Browse, cx),
            "escape" if !p.input.read(cx).text().is_empty() => {
                p.input.clone().update(cx, |v, cx| v.set("", cx))
            }
            "escape" => {
                self.chrome.menu = None;
                cx.notify();
            }
            "up" | "down" | "enter" | "left" | "right" => {
                if matches!(k, "left" | "right") && p.selected.is_none() {
                    return;
                }
                let rows = self.branch_rows(cx);
                let len = rows.len();
                if len == 0 {
                    return;
                }
                let selected = p.selected.filter(|&i| i < len);
                match k {
                    "enter" => {
                        if !e.is_held {
                            let i = selected.unwrap_or(0);
                            self.branch_pick(rows[i].clone(), w, cx);
                        }
                    }
                    "left" | "right" => {
                        let Some(i) = selected else { return };
                        let Row::Folder(group, path, _) = &rows[i] else {
                            return;
                        };
                        if p.open.contains(&(*group, path.clone())) == (k == "left") {
                            self.branch_pick(rows[i].clone(), w, cx);
                        }
                    }
                    _ => {
                        let i = if k == "up" {
                            (selected.unwrap_or(0) + len - 1) % len
                        } else {
                            selected.map_or(0, |i| (i + 1) % len)
                        };
                        if let Some(p) = &mut self.chrome.branch_picker {
                            p.selected = Some(i);
                            p.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                            cx.notify();
                        }
                    }
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn branch_item(&self, i: usize, row: &Row, cx: &Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let p = self
            .chrome
            .branch_picker
            .as_ref()
            .expect("active branch picker");
        let mut item = if matches!(row, Row::Delete(_) | Row::Remove(_)) {
            ui::danger_menu_item(t, ("branch-item", i))
        } else {
            ui::menu_item_with_disabled(t, ("branch-item", i), matches!(row, Row::Empty))
        }
        .group("branch-row")
        .px(px(8.))
        .gap(px(6.))
        .rounded(px(tokens::RADIUS_CONTROL))
        .text_size(px(tokens::TEXT_BODY))
        .when(p.selected == Some(i), |d| d.bg(t.hover));
        let (icon, text) = match row {
            Row::Folder(group, path, count) => {
                let expanded = p.open.contains(&(*group, path.clone()));
                let root = path.is_empty();
                let depth = if root {
                    0
                } else {
                    path.matches('/').count() + 1
                };
                let label = if root {
                    self.t(group.label())
                } else {
                    path.rsplit('/').next().unwrap_or_default().into()
                };
                item = item
                    .pl(px(8. + depth.min(6) as f32 * 13.))
                    .when(root, |d| {
                        d.border_t_1()
                            .border_color(t.card_border)
                            .text_color(t.muted)
                            .text_size(px(tokens::TEXT_LABEL))
                    })
                    .child(symbol(if expanded { "down" } else { "right" }, 12.))
                    .when(!root, |d| {
                        d.child(symbol(if expanded { "open-folder" } else { "folder" }, 14.))
                    })
                    .child(div().flex_1().truncate().child(label))
                    .child(ui::inline_count_badge(t, *count, false));
                ("", String::new())
            }
            Row::Branch(group, name, full) => {
                let local = *group == Group::Local;
                let current = local && self.tools.git.as_ref().is_some_and(|s| s.branch == *name);
                let depth = if *full {
                    0
                } else {
                    name.matches('/').count().min(6) + 1
                };
                let text = if *full {
                    name.as_str()
                } else {
                    name.rsplit('/').next().unwrap_or(name)
                };
                let icon = if current {
                    "check"
                } else if *group == Group::Tags {
                    "branch-tag"
                } else {
                    "git"
                };
                item = item
                    .pl(px(8. + 13. * depth as f32))
                    .when(current, |d| d.bg(t.active))
                    .child(
                        div()
                            .flex_none()
                            .text_color(if current { t.accent } else { t.muted })
                            .child(symbol(icon, 14.)),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(text.to_owned()))
                    .tooltip(tip(name.clone(), t));
                if local {
                    let starred = self.project.model.favorite_branches.contains(name);
                    let star = name.clone();
                    let more = name.clone();
                    item = item
                        .gap(px(4.))
                        .child(
                            ui::icon_button(
                                t,
                                ("star-branch", i),
                                ControlSize::IconSm,
                                div()
                                    .text_color(if starred { t.accent } else { t.muted })
                                    .child(symbol(
                                        if starred {
                                            "branch-starred"
                                        } else {
                                            "branch-star"
                                        },
                                        14.,
                                    )),
                            )
                            .when(!starred && !current, |d| {
                                d.invisible().group_hover("branch-row", |d| d.visible())
                            })
                            .tooltip(tip(
                                self.t(if starred {
                                    "branchUnstar"
                                } else {
                                    "branchStar"
                                }),
                                t,
                            ))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let stars = &mut this.project.model.favorite_branches;
                                    if !stars.remove(&star) {
                                        stars.insert(star.clone());
                                    }
                                    if let Some(p) = &mut this.chrome.branch_picker {
                                        p.selected = None;
                                        p.open.insert((Group::Stars, String::new()));
                                    }
                                    this.changed(cx);
                                },
                            )),
                        )
                        .child(
                            ui::icon_button(
                                t,
                                ("more-branch", i),
                                ControlSize::IconSm,
                                symbol("more", 14.),
                            )
                            .when(!current, |d| {
                                d.invisible().group_hover("branch-row", |d| d.visible())
                            })
                            .tooltip(tip(self.t("branchMore"), t))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.picker_mode(Mode::More(more.clone()), cx)
                                },
                            )),
                        );
                }
                ("", String::new())
            }
            Row::Edit(mode) => {
                let q = p.input.read(cx).text();
                let text = if *mode == Mode::Create && !q.trim().is_empty() {
                    self.t("gitBranchCreateFromQuery")
                        .replace("{{name}}", q.trim())
                } else {
                    self.t(mode.label())
                };
                (
                    match mode {
                        Mode::Rename(_) => "edit-icon",
                        Mode::Worktree(_) => "create-folder",
                        _ => "plus",
                    },
                    text,
                )
            }
            Row::Tree(tree) => {
                item = self.tree_item(item, i, tree, p, cx);
                ("", String::new())
            }
            Row::Copy(label, _) => ("copy", self.t(label)),
            Row::Remove(tree) => ("trash", self.t(tree.remove_label())),
            Row::Merge(_) => ("git", self.t("gitMergeBranch")),
            Row::Delete(_) => ("trash", self.t("gitDeleteBranch")),
            Row::Submit if p.trees.is_some() => ("check", self.t("treeCreateSwitch")),
            Row::Empty if p.trees.is_some() => ("search", self.t("treeEmpty")),
            Row::Submit => ("check", self.t(p.mode.label())),
            Row::Empty => ("search", self.t("gitBranchNoMatch")),
        };
        if !icon.is_empty() {
            item = item
                .child(symbol(icon, 14.))
                .child(div().flex_1().truncate().child(text));
        }
        let row = row.clone();
        item.on_click(cx.listener(move |this, _, w, cx| this.branch_pick(row.clone(), w, cx)))
    }

    pub(super) fn branch_popup(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        above: bool,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let p = self.chrome.branch_picker.as_ref()?;
        let rows = self.branch_rows(cx);
        let trees = p.trees.is_some() && p.mode == Mode::Browse;
        let width = (if p.trees.is_some() { 420f32 } else { 320f32 }).min((w - 12.).max(1.));
        let (mut height, bottom) = Self::branch_menu_layout(rows.len(), h, above);
        if trees || p.directory().is_some() {
            let extra = if trees {
                36. + rows.len() as f32 * (32. - tokens::MENU_ITEM_H)
            } else {
                35.
            };
            height = (height + extra)
                .min((h - crate::layout::STATUS - 10.).max(1.))
                .min(crate::shell::BRANCH_MENU_MAX_HEIGHT);
        }
        let t = self.theme;
        let top = bottom
            .map_or(y.min(h - height - 6.), |b| h - height - b)
            .max(4.);
        let mut menu = ui::popup_surface(t)
            .id("panel-menu")
            .left(px(x.min(w - width - 6.).max(4.)))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .p(px(4.))
            .gap(px(5.));
        let mut head = ui::row().px(px(3.)).h(px(32.)).gap(px(4.));
        if p.mode != Mode::Browse {
            head = head.child(
                ui::icon_button(t, "branch-back", ControlSize::IconSm, symbol("back", 14.))
                    .tooltip(tip(self.t("backFile"), t))
                    .on_click(cx.listener(|this, _, _, cx| this.picker_mode(Mode::Browse, cx))),
            );
        }
        head = match &p.mode {
            Mode::TreeMore(tree) => head.child(
                div()
                    .flex_1()
                    .truncate()
                    .child(tree.path.display().to_string()),
            ),
            Mode::More(n) => head.child(div().flex_1().truncate().child(n.clone())),
            _ => head.child(div().flex_1().min_w_0().child(p.input.clone())),
        };
        if trees && !p.input.read(cx).text().is_empty() {
            head = head.child(
                ui::icon_button(t, "tree-clear", ControlSize::IconSm, symbol("close", 14.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = &this.chrome.branch_picker {
                            p.input.update(cx, |field, cx| field.set("", cx));
                        }
                    })),
            );
        }
        menu = menu.child(head);
        if let Some(directory) = p.directory() {
            menu = menu.child(
                ui::row()
                    .pl(px(30.))
                    .pr(px(3.))
                    .h(px(30.))
                    .child(div().flex_1().min_w_0().child(directory.clone())),
            );
        }
        if !rows.is_empty() {
            let list = uniform_list(
                "branch-list",
                rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| this.branch_item(i, &rows[i], cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&p.scroll)
            .flex_1()
            .min_h_0();
            menu = menu.child(list);
        }
        if trees {
            menu = menu.child(
                ui::menu_item(t, "tree-new")
                    .flex_none()
                    .border_t_1()
                    .border_color(t.card_border)
                    .child(symbol("plus", 14.))
                    .child(self.t("branchWorktree"))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.picker_mode(Mode::Worktree(None), cx)),
                    ),
            );
        }
        Some(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_paths_favorites_and_filtered_results_keep_full_targets() {
        let current = "feature/ui/sidebar";
        let repo = Snapshot {
            branch: current.into(),
            branches: vec![current.into(), "main".into(), "release/v1".into()],
            remote_branches: vec!["origin/feature/ui/sidebar".into(), "origin/main".into()],
            tags: vec!["v1".into()],
            ..Default::default()
        };
        let open = open_path(current);
        let stars = BTreeSet::from(["main".into(), "gone".into()]);
        let rows = browse_rows(&repo, &stars, &open, "");
        assert!(rows.contains(&Row::Folder(Group::Stars, String::new(), 1)));
        assert!(rows.contains(&Row::Folder(Group::Remote, String::new(), 1)));
        let origin = Row::Folder(Group::Remote, "origin".into(), 2);
        assert!(!rows.contains(&origin));
        let mut expanded = open.clone();
        expanded.insert((Group::Remote, String::new()));
        assert!(browse_rows(&repo, &stars, &expanded, "").contains(&origin));
        assert!(rows.contains(&Row::Branch(Group::Local, current.into(), false)));
        assert!(!rows.contains(&Row::Branch(Group::Local, "release/v1".into(), false)));
        assert!(!rows
            .iter()
            .any(|row| matches!(row, Row::Branch(Group::Tags, _, _))));
        let filtered = browse_rows(&repo, &stars, &open, "sdb");
        assert_eq!(filtered[0], Row::Branch(Group::Local, current.into(), true));
        assert_eq!(
            filtered[1],
            Row::Branch(Group::Remote, "origin/feature/ui/sidebar".into(), true)
        );
        assert_eq!(filtered[2], Row::Edit(Mode::Create));
        assert!(!browse_rows(&repo, &stars, &open, "main").contains(&Row::Edit(Mode::Create)));
    }

    #[test]
    fn project_stars_round_trip_without_requiring_a_migration() {
        let empty = serde_json::to_value(crate::model::Model::default()).expect("model");
        assert!(empty.get("favorite_branches").is_none());
        let mut model: crate::model::Model = serde_json::from_value(empty).expect("old model");
        model.favorite_branches.insert("main".into());
        let saved = serde_json::to_vec(&model).expect("save");
        let loaded: crate::model::Model = serde_json::from_slice(&saved).expect("load");
        assert!(loaded.favorite_branches.contains("main"));
    }
}

pub(super) async fn smoke(
    view: Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    use crate::smoke::{drag, keys};
    use gpui::Focusable;
    use std::time::Duration;
    view.update(cx, |this, cx| {
        this.onboarding.hydrate(true);
        this.project.model.sidebar = true;
        this.panel = crate::Panel::Git;
        cx.notify();
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| !this.tools.git_busy) {
            break;
        }
    }
    view.update(cx, |this, cx| {
        this.tools.git = Some(Snapshot {
            branch: "main".into(),
            branches: vec![
                "experiment/native-workbench".into(),
                "main".into(),
                "release/test".into(),
            ],
            remote_branches: vec!["origin/main".into(), "origin/demo".into()],
            tags: vec!["v1".into()],
            ..Default::default()
        });
        this.project.model.favorite_branches.clear();
        cx.notify();
    });
    for step in 0..13 {
        cx.background_executor()
            .timer(Duration::from_millis(85))
            .await;
        window
            .update(cx, |_, w, cx| {
                let picker = |cx: &App| {
                    view.read(cx)
                        .chrome
                        .branch_picker
                        .as_ref()
                        .expect("picker")
                        .input
                        .clone()
                };
                match step {
                    0 => drag(w, cx, 108., 68., 0., 0.),
                    1 => {
                        assert!(picker(cx).focus_handle(cx).is_focused(w));
                        let (_, x, y) = view.read(cx).chrome.menu.expect("branch popup");
                        drag(w, cx, x + 85., y + 57. + 4. * tokens::MENU_ITEM_H, 0., 0.);
                    }
                    2 => {
                        assert!(view.read(cx).branch_rows(cx).contains(&Row::Branch(
                            Group::Local,
                            "experiment/native-workbench".into(),
                            false
                        )));
                        let (_, x, y) = view.read(cx).chrome.menu.expect("branch popup");
                        drag(w, cx, x + 266., y + 57. + 3. * tokens::MENU_ITEM_H, 0., 0.);
                    }
                    3 => {
                        assert!(view
                            .read(cx)
                            .project
                            .model
                            .favorite_branches
                            .contains("main"));
                        keys(w, cx, &["n", "a", "t"]);
                    }
                    4 => {
                        assert_eq!(picker(cx).read(cx).text(), "nat");
                        keys(w, cx, &["enter"]);
                        assert!(view.read(cx).chrome.menu.is_none());
                        assert!(view.read(cx).chrome.confirm.is_some());
                    }
                    5 => keys(w, cx, &["escape"]),
                    6 => drag(w, cx, 108., 68., 0., 0.),
                    7 => keys(w, cx, &["down", "enter"]),
                    8 => {
                        assert_eq!(
                            view.read(cx)
                                .chrome
                                .branch_picker
                                .as_ref()
                                .expect("picker")
                                .mode,
                            Mode::Create
                        );
                        keys(w, cx, &["escape"]);
                    }
                    9 => {
                        let (_, x, y) = view.read(cx).chrome.menu.expect("branch popup");
                        drag(w, cx, x + 295., y + 57. + 3. * tokens::MENU_ITEM_H, 0., 0.);
                    }
                    10 => {
                        assert_eq!(
                            view.read(cx)
                                .chrome
                                .branch_picker
                                .as_ref()
                                .expect("picker")
                                .mode,
                            Mode::More("main".into())
                        );
                        keys(w, cx, &["enter"]);
                    }
                    11 => {
                        assert!(picker(cx).focus_handle(cx).is_focused(w));
                        assert_eq!(picker(cx).read(cx).text(), "main");
                        keys(w, cx, &["escape"]);
                    }
                    _ => {
                        drag(w, cx, 510., 120., 0., 0.);
                        assert!(view.read(cx).chrome.menu.is_none());
                        println!("BRANCH_PICKER_OK");
                    }
                }
            })
            .expect("window");
    }
}
