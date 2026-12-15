import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { CopyOutlined, DiffOutlined, LoadingOutlined, ReloadOutlined, SearchOutlined } from "@ant-design/icons";
import { message } from "antd";
import { gitGraphCommit, gitGraphCommitFiles, gitGraphCommitStats, gitGraphFileDiff, gitGraphHistory } from "@/lib/api";
import { getFileIconByName } from "@/lib/fileIcon";
import { formatCompactCommitDate } from "@/lib/gitFileHistory";
import { useAppStore } from "@/store";
import type { GitGraphChangedFile, GitGraphCommit, GitGraphCommitDetail } from "@/types";
import { GitGraphCommitMarkdown } from "./layout/sidebar/GitGraphCommitMarkdown";
import "./GitLogTabView.css";

interface Props {
  projectPath: string;
  commitHash: string;
  path: string;
}

const PAGE = 150;
const HEIGHT = 28;
const COLORS = ["var(--cs-primary)", "#ab72dc", "#229989", "#ce8547", "#d56289"];
const x = (lane: number) => 10 + lane * 11;

// Each live lane points at the next ancestor due in this lane. Reuse vacated
// slots, connect merge parents and collapse branches at shared ancestors.
function graph(commits: GitGraphCommit[]) {
  const pending: (string | null)[] = [];
  const slot = () => {
    const free = pending.indexOf(null);
    return free === -1 ? pending.length : free;
  };
  return commits.map((commit) => {
    let lane = pending.indexOf(commit.oid);
    if (lane < 0) lane = slot();
    const paths: string[] = [];
    const draw = (i: number, d: string) => {
      if (i < 12) paths[i] = (paths[i] ?? "") + d;
    };
    pending.forEach((oid, i) => {
      if (oid) draw(i, `M${x(i)} 0V${i === lane ? HEIGHT / 2 : HEIGHT}`);
    });
    pending[lane] = null;
    commit.parentOids.forEach((oid, index) => {
      let target = pending.indexOf(oid);
      if (target < 0) {
        target = index ? slot() : lane;
        pending[target] = oid;
      }
      draw(target, `M${x(lane)} 14C${x(lane)} 23 ${x(target)} 19 ${x(target)} 28`);
    });
    return { lane, paths, width: Math.min(142, x(Math.max(lane, paths.length - 1)) + 10) };
  });
}

function HistoryRows({ commits, selected, select, filtered }: {
  commits: GitGraphCommit[]; selected: string; select: (oid: string) => void; filtered: boolean;
}) {
  const { t } = useTranslation();
  const rows = useMemo(() => filtered ? [] : graph(commits), [commits, filtered]);
  const id = useId();
  const ref = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(0);
  const [height, setHeight] = useState(500);
  const index = commits.findIndex(c => c.oid === selected);
  const first = Math.max(0, Math.floor(top / HEIGHT) - 5);
  const last = Math.ceil((top + height) / HEIGHT) + 5;

  useLayoutEffect(() => {
    const el = ref.current!;
    const observer = new ResizeObserver(() => { if (el.clientHeight) setHeight(el.clientHeight); });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    const el = ref.current!;
    const offset = index * HEIGHT;
    if (index < 0) el.scrollTop = 0;
    else if (offset < el.scrollTop || offset + HEIGHT > el.scrollTop + height) {
      el.scrollTop = Math.max(0, offset - Math.floor(height / 2));
    }
    setTop(el.scrollTop);
  }, [index, height, filtered]);

  function navigate(e: KeyboardEvent) {
    const next: Record<string, number> = {
      ArrowUp: index - 1, ArrowDown: index + 1, Home: 0, End: commits.length - 1,
      PageDown: index + Math.floor(height / HEIGHT), PageUp: index - Math.floor(height / HEIGHT),
    };
    if (next[e.key] === undefined || !commits.length) return;
    e.preventDefault();
    select(commits[Math.min(commits.length - 1, Math.max(0, next[e.key]))].oid);
  }

  return <div className="gl-rows app-project-tree-scroll" role="listbox" tabIndex={0} ref={ref}
    aria-label={t("sidebar.gitGraphPanel")} aria-activedescendant={index >= first && index < last ? id + selected : undefined}
    onKeyDown={navigate} onScroll={e => setTop(e.currentTarget.scrollTop)}>
    <div style={{ height: commits.length * HEIGHT, position: "relative" }}>
      {commits.slice(first, last).map((c, i) => {
        const row = rows[first + i];
        const refs = c.refs.map(r => r.name).join(", ");
        return <div key={c.oid} id={id + c.oid} role="option" aria-selected={c.oid === selected}
          className="gl-row" style={{ top: (first + i) * HEIGHT, height: HEIGHT }}
          aria-setsize={commits.length} aria-posinset={first + i + 1}
          onClick={() => select(c.oid)} title={c.summary + "\n" + c.oid}>
          <svg aria-hidden width={row?.width ?? 20} height={HEIGHT}>
            {row?.paths.map((d, k) => <path key={k} d={d} fill="none" stroke={COLORS[k % COLORS.length]} strokeWidth="1.6" />)}
            <circle cx={x(Math.min(row?.lane ?? 0, 11))} cy={14} r={4} fill={COLORS[(row?.lane ?? 0) % COLORS.length]} />
          </svg>
          {refs && <span className="gl-ref" title={refs}>{refs}</span>}
          <span className="gl-summary">{c.summary}</span>
          <span className="gl-author" title={c.authorEmail}>{c.authorName}</span>
          <time>{formatCompactCommitDate(c.timestampMs)}</time>
        </div>;
      })}
    </div>
  </div>;
}

function FileWindow({ files, children }: {
  files: GitGraphChangedFile[];
  children: (file: GitGraphChangedFile) => React.ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState([0, 40]);
  useLayoutEffect(() => {
    const list = ref.current!;
    const pane = list.parentElement!;
    const measure = () => {
      const offset = pane.getBoundingClientRect().top - list.getBoundingClientRect().top;
      const start = Math.max(0, Math.floor(offset / HEIGHT) - 8);
      const end = Math.max(start + 1, Math.ceil((offset + (pane.clientHeight || 700)) / HEIGHT) + 8);
      setRange(prev => prev[0] === start && prev[1] === end ? prev : [start, end]);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(pane);
    if (pane.firstElementChild) observer.observe(pane.firstElementChild);
    pane.addEventListener("scroll", measure, { passive: true });
    measure();
    return () => { observer.disconnect(); pane.removeEventListener("scroll", measure); };
  }, []);
  return <div ref={ref} className="gl-file-list" style={{ height: files.length * HEIGHT, paddingTop: range[0] * HEIGHT }}>
    {files.slice(range[0], range[1]).map(children)}
  </div>;
}

function Inspector({ projectPath, path, commit, jump }: Pick<Props,"projectPath" | "path"> & {
  commit: GitGraphCommit; jump: (oid: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const openGitDiffTab = useAppStore(s => s.openGitDiffTab);
  const [detail, setDetail] = useState<Pick<GitGraphCommitDetail, "body" | "files">>();
  const [stats, setStats] = useState<[number, number]>();
  const [statsError, setStatsError] = useState("");
  const [retryStats, setRetryStats] = useState(0);
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [opening, setOpening] = useState("");
  const request = useRef(0);
  const { oid } = commit;

  useEffect(() => {
    let valid = true;
    setError("");
    gitGraphCommitFiles(projectPath, oid).then(result => {
      if (valid) setDetail(result);
    }).catch(e => { if (valid) setError(String(e)); });
    return () => { valid = false; request.current++; };
  }, [oid, projectPath, attempt]);

  // Delay only the expensive line counts so keyboard navigation skips
  // intermediate commits. The file list and diff actions are already usable.
  useEffect(() => {
    if (!detail) return;
    let valid = true;
    const timer = window.setTimeout(() => {
      gitGraphCommitStats(projectPath, oid).then(result => {
        if (valid) setStats(result);
      }).catch(e => { if (valid) setStatsError(String(e)); });
    }, 100);
    return () => { valid = false; window.clearTimeout(timer); };
  }, [detail, oid, projectPath, retryStats]);

  async function openFile(file: GitGraphChangedFile) {
    const token = ++request.current;
    setOpening(file.path);
    try {
      const diff = await gitGraphFileDiff(projectPath, oid, file.path, file.oldPath);
      if (token !== request.current) return;
      openGitDiffTab({
        ...diff, path: diff.filePath, oldPath: file.oldPath, name: diff.filePath.split(/[/\\]/).pop() || diff.filePath,
        staged: false, revision: oid, changeKind: file.status, hunkActionsAvailable: false,
      }, { preview: true });
    } catch (e) {
      if (token === request.current) message.error(t("sidebar.gitGraphFileDiffFailed") + " · " + String(e));
    } finally {
      if (token === request.current) setOpening("");
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(oid);
      message.success(t("gitFileHistory.hashCopied", { hash: commit.shortOid }));
    } catch { message.error(t("sidebar.gitGraphCopyRevisionFailed")); }
  }
  const current = (file: GitGraphChangedFile) => file.path === path || file.oldPath === path;
  const files = useMemo(() => {
    const list = detail?.files ?? [];
    const target = list.findIndex(f => f.path === path || f.oldPath === path);
    return target > 0 ? [list[target], ...list.slice(0, target), ...list.slice(target + 1)] : list;
  }, [detail, path]);
  return <aside className="gl-detail app-project-tree-scroll">
    <div className="gl-info">
      <button type="button" className="gl-hash" title={t("gitFileHistory.copyHash") + " · " + oid} onClick={copy}>
        <CopyOutlined /> {commit.shortOid}
      </button>
      <h3>{commit.summary}</h3>
      {detail?.body && <GitGraphCommitMarkdown source={detail.body} className="gl-message" />}
      <div className="gl-byline"><strong>{commit.authorName}</strong> {commit.authorEmail}</div>
      <time>{new Date(commit.timestampMs).toLocaleString(i18n.language)}</time>
      {!!commit.parentOids.length && <div className="gl-parents">
        {t("gitFileHistory.parents")}
        {commit.parentOids.map(parent => <button type="button" className="gl-hash" key={parent}
          title={parent} onClick={() => jump(parent)}>{parent.slice(0,7)}</button>)}
      </div>}
      {commit.refs.map(r => <span className="gl-ref" key={r.kind + r.name}>{r.name}</span>)}
    </div>
    {error ? <div className="gl-notice" role="alert">{error}
      <button onClick={() => setAttempt(n => n + 1)}>{t("gitFileHistory.retry")}</button></div>
      : !detail ? <div className="gl-notice" role="status"><LoadingOutlined /> {t("sidebar.gitGraphTooltipLoading")}</div>
      : <>
        <div className="gl-stats">
          <span>{t("sidebar.gitGraphTooltipFilesChanged", { count: files.length })}</span>
          {stats ? <><b>+{stats[0]}</b><b>−{stats[1]}</b></>
            : statsError ? <button type="button" title={statsError} onClick={() => {
              setStatsError(""); setRetryStats(n => n + 1);
            }}>{t("gitFileHistory.retry")}</button>
              : <LoadingOutlined aria-label={t("sidebar.gitGraphTooltipLoading")} />}
        </div>
        <FileWindow files={files}>{file => {
          const name = file.path.split("/").pop()!;
          return <button type="button" key={file.path} className="gl-file" disabled={opening === file.path}
            data-current={current(file)} onClick={() => void openFile(file)}
            title={[t("gitFileHistory.shortcutOpenDiff"), file.oldPath, file.path].filter(Boolean).join("\n")}>
            <span data-status={file.status}>{file.status[0]?.toUpperCase()}</span>
            <span className="gl-icon">{getFileIconByName(name).icon}</span>
            <span className="gl-filename">{name}</span>
            <small>{file.path.slice(0, -name.length)}</small>
            {opening === file.path ? <LoadingOutlined /> : <DiffOutlined />}
          </button>;
        }}</FileWindow>
      </>}
  </aside>;
}

function Log({ projectPath, commitHash, path }: Props) {
  const { t } = useTranslation();
  const [anchor, setAnchor] = useState(commitHash);
  const [selected, setSelected] = useState(commitHash);
  const [commits, setCommits] = useState<GitGraphCommit[]>([]);
  const [loading, setLoading] = useState(true);
  const [more, setMore] = useState(false);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [refresh, setRefresh] = useState(0);
  const [split, setSplit] = useState(69);
  const root = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const generation = useRef(0);
  const current = commits.find(c => c.oid === selected);

  useEffect(() => {
    const token = ++generation.current;
    setLoading(true);
    setError("");
    setMore(false);
    setCommits([]);
    setSelected(anchor);
    async function load() {
      const target = await gitGraphCommit(projectPath, anchor);
      if (token !== generation.current) return;
      setCommits([target]);
      setSelected(target.oid);
      const recent = await gitGraphHistory(projectPath, PAGE);
      if (token !== generation.current) return;
      if (recent.some(c => c.oid === target.oid)) {
        setCommits(recent);
        setMore(recent.length === PAGE);
      } else {
        const older = await gitGraphHistory(projectPath, PAGE, target.oid);
        if (token !== generation.current) return;
        setCommits([target, ...older]);
        setMore(older.length === PAGE);
      }
    }
    void load().catch(e => {
      if (token === generation.current) setError(String(e));
    }).finally(() => { if (token === generation.current) setLoading(false); });
    return () => { generation.current++; };
  }, [anchor, projectPath, refresh]);

  async function loadMore() {
    const token = generation.current;
    setLoading(true);
    setError("");
    try {
      const page = await gitGraphHistory(projectPath, PAGE, commits[commits.length - 1].oid);
      if (token !== generation.current) return;
      const known = new Set(commits.map(c => c.oid));
      const extra = page.filter(c => !known.has(c.oid));
      setCommits([...commits, ...extra]);
      setMore(page.length === PAGE && extra.length > 0);
    } catch (e) {
      if (token === generation.current) setError(String(e));
    } finally {
      if (token === generation.current) setLoading(false);
    }
  }

  const needle = query.trim().toLowerCase();
  const visible = useMemo(() => needle ? commits.filter(c =>
    [c.summary, c.authorName, c.authorEmail, c.oid, ...c.refs.map(r => r.name)].some(value => value.toLowerCase().includes(needle))
  ) : commits, [commits, needle]);

  function jump(oid: string) {
    setQuery("");
    if (commits.some(c => c.oid === oid)) setSelected(oid);
    else setAnchor(oid);
  }
  function resize(pct: number) { setSplit(Math.max(35, Math.min(80, pct))); }

  return <div className="gl-root" ref={root}
    onKeyDown={e => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        e.stopPropagation();
        input.current?.select();
        input.current?.focus();
      }
    }}>
    <section className="gl-history" style={{ flexBasis: split + "%" }}>
      <div className="gl-toolbar">
        <label><SearchOutlined />
          <input ref={input} type="search" value={query} onChange={e => setQuery(e.target.value)}
            placeholder={t("gitFileHistory.searchPlaceholder")} aria-label={t("gitFileHistory.searchPlaceholder")}
            onKeyDown={e => {
              if (e.key === "Escape") setQuery("");
              if (e.key === "Enter" && visible.length) setSelected(visible[0].oid);
            }}/>
        </label>
        <span>{t("gitFileHistory.commitCount", { count: visible.length })}</span>
        <button title={path + " · " + commitHash} onClick={() => jump(commitHash)}>{commitHash.slice(0,7)}</button>
        <button title={t("gitFileHistory.refresh")} aria-label={t("gitFileHistory.refresh")}
          disabled={loading} onClick={() => setRefresh(n => n + 1)}>{loading ? <LoadingOutlined /> : <ReloadOutlined />}</button>
      </div>
      {error && <div className="gl-notice" role="alert">{error}
        {!more && <button onClick={() => setRefresh(n => n + 1)}>{t("gitFileHistory.retry")}</button>}
      </div>}
      {visible.length ? <HistoryRows commits={visible} selected={selected} select={setSelected} filtered={!!needle} />
        : !error && <div className="gl-notice" role="status">{t(loading ? "gitFileHistory.loadingHistory" : "gitFileHistory.emptyFiltered")}</div>}
      {more && <button className="gl-load" disabled={loading} onClick={loadMore}>
        {t(loading ? "sidebar.gitGraphLoadingMore" : "gitFileHistory.loadMore")}
      </button>}
    </section>
    <div className="gl-divider" role="separator" tabIndex={0} aria-orientation="vertical"
      aria-valuenow={split} aria-valuemin={35} aria-valuemax={80} aria-label={t("sidebar.gitGraphPanel")}
      onPointerDown={e => { if (e.button === 0) e.currentTarget.setPointerCapture(e.pointerId); }}
      onPointerMove={e => {
        if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
        const rect = root.current!.getBoundingClientRect();
        resize(Math.round(100 * (e.clientX - rect.left) / rect.width));
      }}
      onDoubleClick={() => setSplit(69)}
      onKeyDown={e => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        resize(split + (e.key === "ArrowRight" ? 2 : -2));
      }}/>
    {current && <Inspector key={current.oid} commit={current} projectPath={projectPath} path={path} jump={jump} />}
  </div>;
}

export default function GitLogTabView(props: Props) {
  return <Log key={JSON.stringify([props.projectPath, props.commitHash, props.path])} {...props} />;
}
