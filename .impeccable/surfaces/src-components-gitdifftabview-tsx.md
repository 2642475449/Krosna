---
version: 1
slug: "src-components-gitdifftabview-tsx"
primary_target: "src/components/GitDiffTabView.tsx"
related_targets: ["src/lib/monaco.ts","src/styles/diff.css"]
---

# Surface Brief: Git Diff Review Tab (`src/components/GitDiffTabView.tsx`)

- **Mode:** Operate
- **Scope:** Extend existing Git diff tab inside Krosna's established visual world ("The Quiet Workbench", `DESIGN.md`).
- **Audience & Task:** Developers reviewing working-tree, staged, or historical code changes inside Krosna without leaving their terminal/agent workspace. Core tasks: scan hunks quickly without scrolling through hundreds of unchanged lines, jump between hunks, stage/unstage/discard individual hunks, toggle view options (fold unchanged, side-by-side/inline, wrap, ignore whitespace), and jump to the source file.
- **Constraints:** Preserve Monaco `createDiffEditor`, `GitConflictTabView`, image diff, and binary fallback. Follow `DESIGN.md` rules: flat-by-default toolbar/code surfaces, paired contrast (WCAG AA), zero inline styles, zero hardcoded hex colors, `--cs-*` tokens across all 4 themes, i18n across zh-CN / en-US / ja-JP, new state in `src/store/slices/`.

## Direction contract

THESIS: Turn Krosna's read-only Monaco diff tab into a calm, high-density code review workbench that folds unchanged noise by default and brings hunk-level Git actions directly to the developer's eyes—refusing both full-file visual clutter and harsh unstyled VS Code red/green stripes.

OWN-WORLD: Krosna "The Quiet Workbench" (`light-glass`, `light-warm`, `dark-starry`, `dark-mocha`) with flat 1px `--cs-border-sidebar` framing, muted theme-harmonized `--cs-diff-*` washes for additions/deletions/folded bands, Inter UI chrome, and Geist Mono tabular telemetry (`+N -M`, `1 / N`, comparison labels, paths).

STORY: Opening any changed file immediately focuses the first hunk with long unchanged sections collapsed to 4 context lines; the developer reads diff stats and change position at a glance, toggles fold/inline/wrap/whitespace freely, and stages, unstages, or safely discards individual hunks without switching back to the sidebar.

FIRST VIEWPORT: A flat 38px review toolbar pinned above the full-bleed Monaco diff surface—left side carries file icon, filename, muted relative path, comparison pair (`index -> worktree`), and tabular `+N -M` telemetry; right side groups prev/next hunk navigation (`1 / N`), contextual active-hunk review actions (`Stage`/`Unstage`, confirmed `Discard`), four compact view toggles (`Fold unchanged`, `Side-by-side/Inline`, `Wrap`, `Ignore whitespace`), and `Open file`. Below it, Monaco renders muted diff washes, collapsed unchanged bars, and an active/hovered floating hunk action pill anchored to the right margin.

FORM: Compact Operate Review Workbench extending Krosna's tab surface. seed: none (pinned) "先在现有 Monaco Diff 上做完整审阅升级（折叠未改动区、配色与顶栏重塑、块级操作、视图切换）"

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
