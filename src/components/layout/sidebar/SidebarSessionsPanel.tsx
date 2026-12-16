import {
  CodeOutlined,
  DownOutlined,
  HistoryOutlined,
  InboxOutlined,
  PushpinOutlined,
  PushpinFilled,
} from "@ant-design/icons";
import { Dropdown, Empty, Tooltip } from "antd";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useWorkspaceRows } from "@/hooks/useWorkspaceRows";
import type { SidebarHover, SidebarPart } from "@/lib/workspaceSidebarInput";
import { SIDEBAR_ROWS_CHANGED, visibleRows } from "@/lib/workspaceRows";
import { getSessionFeedback } from "@/lib/sessionFeedback";
import { WorkbenchEmptyArtwork } from "@/components/ui/WorkbenchGlyph";
import type { MenuProps } from "antd";
import dayjs from "dayjs";
import relativeTime from "dayjs/plugin/relativeTime";
import "dayjs/locale/zh-cn";
import "dayjs/locale/ja";
import type { Session } from "@/types";
import { AgentActivityIcon } from "@/components/AgentActivityIcon";
import { AgentSessionStatus } from "@/components/AgentSessionStatus";
import { useTranslation } from "react-i18next";
import type { AttentionItem } from "@/lib/attention";
import {
  DEFAULT_STALE_SESSION_DAYS,
  getSessionTime,
  getStaleSessionThresholdMs,
  partitionSidebarSessions,
} from "@/lib/sessionActivity";

dayjs.extend(relativeTime);

interface SidebarSessionsPanelProps {
  currentProject: { name: string; path: string } | null;
  sessions: Session[];
  attentionItems: AttentionItem[];
  activeSessionId: string | null;
  locale: string;
  noProjectText: string;
  noSessionsText: string;
  archiveSessionText: string;
  pinSessionText: string;
  unpinSessionText: string;
  pinnedSectionText: string;
  sessionsSectionText: string;
  staleSectionText: string;
  archiveStaleSessionsText: string;
  pinnedCollapsed: boolean;
  sessionsCollapsed: boolean;
  staleCollapsed: boolean;
  staleSessionDays?: number;
  now?: number;
  onTogglePinned: () => void;
  onToggleSessions: () => void;
  onToggleStale: () => void;
  onOpenSession: (sessionId: string) => void;
  onArchiveSession: (sessionId: string) => void;
  onArchiveStaleSessions: (sessionIds: string[]) => void;
  onTogglePinSession: (sessionId: string) => void;
  getSessionMenuItems: (session: Session) => MenuProps["items"];
}

const SESSION_ROW_HEIGHT = 48;

function relativeTimeLabel(timestamp: number, locale: string) {
  return dayjs(timestamp)
    .locale(locale.startsWith("zh") ? "zh-cn" : locale.startsWith("ja") ? "ja" : "en")
    .fromNow();
}

interface SessionSlot {
  index: number;
  compact: boolean;
  live: boolean;
  input: boolean;
  part?: SidebarPart;
  tooltip?: SidebarPart;
  enter?: () => void;
  leave?: () => void;
}

function SessionRows({ sessions, collapsed, activeId, locale, attention, renderItem, activate }: {
  activate: (session: Session, part: SidebarPart) => void;
  sessions: Session[];
  collapsed: boolean;
  activeId: string | null;
  locale: string;
  attention: Map<string, AttentionItem>;
  renderItem: (session: Session, slot: SessionSlot) => ReactNode;
}) {
  const preview = typeof window !== "undefined" && "__KROSNA_GPUI__" in window;
  // 键盘进入组内时保留完整 Tab 顺序，滚动不能卸载仍有焦点的操作按钮。
  const [focusWithin, setFocusWithin] = useState(false);
  const virtual = preview && !focusWithin && sessions.length > 40 &&
    window.CSS?.supports?.("height", "calc(attr(data-rows type(<number>), 0) * 48px)");
  const [range, setRange] = useState({ start: 0, end: 32 });
  const [hover, setHover] = useState<string | null>(null);
  const pendingFocus = useRef<{ row: HTMLElement; reverse: boolean } | null>(null);
  const [tooltip, setTooltip] = useState<SidebarHover>();
  const { ref, native, interactive, hover: pointer } = useWorkspaceRows(collapsed || focusWithin ? null : {
    keyAt: (index) => sessions[index]?.id,
    action(index, event) {
      if (event.phase === "click") activate(sessions[index], event.part);
    },
    count: sessions.length,
    rowHeight: SESSION_ROW_HEIGHT,
    read(index) {
      const session = sessions[index];
      const status = getSessionFeedback(session, attention.get(session.id))?.state;
      return {
        kind: "session", name: session.name, agent: session.agentId ?? "claude",
        active: session.id === activeId, time: relativeTimeLabel(getSessionTime(session).timestamp, locale),
        status: status === "unknown" ? undefined : status,
      };
    },
  });
  const hovered = interactive ? pointer?.key : hover;
  useEffect(() => {
    if (!pointer || pointer.part === "session") return;
    const timer = window.setTimeout(() => setTooltip(pointer), 500);
    return () => window.clearTimeout(timer);
  }, [pointer]);
  useLayoutEffect(() => {
    const focus = pendingFocus.current;
    if (!focus || !focusWithin) return;
    pendingFocus.current = null;
    const buttons = focus.row.querySelectorAll("button");
    buttons[focus.reverse ? buttons.length - 1 : 0]?.focus({ preventScroll: true });
  }, [focusWithin]);
  const start = virtual ? Math.min(range.start, sessions.length) : 0;
  const end = virtual ? Math.min(range.end, sessions.length) : sessions.length;
  useLayoutEffect(() => {
    const node = ref.current;
    const viewport = node?.closest<HTMLElement>(".app-project-tree-scroll");
    if (!node || !viewport || !virtual || collapsed) return;
    const measure = () => {
      const view = viewport.getBoundingClientRect();
      const top = node.getBoundingClientRect().top;
      const next = visibleRows(sessions.length, view.top - top, view.bottom - top, SESSION_ROW_HEIGHT, 6);
      setRange((prev) => prev.start === next.start && prev.end === next.end ? prev : next);
    };
    measure();
    const sizing = new ResizeObserver(measure);
    sizing.observe(viewport);
    sizing.observe(node.closest(".app-sidebar-panel") ?? node);
    viewport.addEventListener("scroll", measure, { passive: true });
    return () => {
      sizing.disconnect();
      viewport.removeEventListener("scroll", measure);
    };
  }, [collapsed, ref, sessions.length, virtual]);

  useEffect(() => {
    const node = ref.current;
    if (!native || !node) return;
    // 前台刚读过的完成标记会自行过期。每组只维护一个最近的刷新计时器。
    let timer: number | undefined;
    const schedule = () => {
      let expires = Infinity;
      for (let i = start; i < end; i++) {
        const session = sessions[i];
        const feedback = getSessionFeedback(session, attention.get(session.id));
        if (feedback?.expiresAt) expires = Math.min(expires, feedback.expiresAt);
      }
      if (Number.isFinite(expires)) {
        timer = window.setTimeout(() => {
          node.dispatchEvent(new Event(SIDEBAR_ROWS_CHANGED, { bubbles: true }));
          schedule();
        }, Math.max(1, expires - Date.now()));
      }
    };
    schedule();
    return () => window.clearTimeout(timer);
  }, [attention, end, native, ref, sessions, start]);

  return (
    <div
      ref={ref}
      className="app-accordion__inner"
      onFocusCapture={preview ? (event) => {
        const row = event.target;
        if (row.hasAttribute("data-gpui-focus")) {
          const reverse = event.relatedTarget instanceof Node &&
            !!(row.compareDocumentPosition(event.relatedTarget) & Node.DOCUMENT_POSITION_FOLLOWING);
          pendingFocus.current = { row, reverse };
        }
        setFocusWithin(true);
      } : undefined}
      onBlurCapture={preview ? (event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setFocusWithin(false);
      } : undefined}
    >
      {(!preview || !collapsed) && <>
        {start > 0 && <div aria-hidden="true" className="app-session-spacer" data-rows={start} />}
        {sessions.slice(start, end).map((session, offset) => renderItem(session, {
          index: start + offset,
          compact: native && hovered !== session.id,
          live: native && hovered === session.id,
          input: interactive,
          part: pointer?.key === session.id ? pointer.part : undefined,
          tooltip: pointer && tooltip === pointer && pointer.key === session.id ? pointer.part : undefined,
          enter: preview && !interactive ? () => setHover(session.id) : undefined,
          leave: preview && !interactive ? () => setHover(null) : undefined,
        }))}
        {end < sessions.length && <div aria-hidden="true" className="app-session-spacer" data-rows={sessions.length - end} />}
      </>}
    </div>
  );
}

function SidebarSessionsPanel({
  currentProject,
  sessions,
  attentionItems,
  activeSessionId,
  locale,
  noProjectText,
  noSessionsText,
  archiveSessionText,
  pinSessionText,
  unpinSessionText,
  pinnedSectionText,
  sessionsSectionText,
  staleSectionText,
  archiveStaleSessionsText,
  pinnedCollapsed,
  sessionsCollapsed,
  staleCollapsed,
  staleSessionDays = DEFAULT_STALE_SESSION_DAYS,
  now,
  onTogglePinned,
  onToggleSessions,
  onToggleStale,
  onOpenSession,
  onArchiveSession,
  onArchiveStaleSessions,
  onTogglePinSession,
  getSessionMenuItems,
}: SidebarSessionsPanelProps) {
  const { t } = useTranslation();
  const attention = useMemo(() => {
    const items = new Map<string, AttentionItem>();
    for (const item of attentionItems) {
      if (!items.has(item.sessionId)) items.set(item.sessionId, item);
    }
    return items;
  }, [attentionItems]);
  if (!currentProject) {
    return (
      <Empty
        description={noProjectText}
        className="mt-16"
        image={<WorkbenchEmptyArtwork kind="terminal" />}
      />
    );
  }

  if (sessions.length === 0) {
    return (
      <Empty
        description={noSessionsText}
        className="mt-16"
        image={<WorkbenchEmptyArtwork kind="terminal" />}
      />
    );
  }

  const { pinnedSessions, recentSessions, staleSessions } = partitionSidebarSessions(
    sessions,
    activeSessionId,
    now,
    getStaleSessionThresholdMs(staleSessionDays),
  );

  function activate(session: Session, part: SidebarPart) {
    if (part === "pin") onTogglePinSession(session.id);
    else if (part === "archive") onArchiveSession(session.id);
    else onOpenSession(session.id);
  }

  function renderSessionItem(session: Session, slot: SessionSlot) {
    const isActive = activeSessionId === session.id;
    const titleColor = isActive ? "var(--cs-text-primary)" : "var(--cs-text-secondary)";
    const { timestamp, kind } = getSessionTime(session);
    const timeLabel = relativeTimeLabel(timestamp, locale);
    const pointerTooltip = slot.tooltip === "pin" ? (session.pinned ? unpinSessionText : pinSessionText)
      : slot.tooltip === "archive" ? archiveSessionText : slot.tooltip === "title" ? session.name : undefined;
    const timeTooltip = slot.compact ? "" : kind === "activity"
      ? `${t("sidebar.sessionLastActivity", { time: dayjs(timestamp).format("YYYY-MM-DD HH:mm:ss") })}\n${t("sidebar.sessionCreatedAt", { time: dayjs(session.createdAt).format("YYYY-MM-DD HH:mm:ss") })}`
      : t("sidebar.sessionCreatedAt", { time: dayjs(timestamp).format("YYYY-MM-DD HH:mm:ss") });

    return (
      <Dropdown
        key={session.id}
        menu={{ items: getSessionMenuItems(session) }}
        trigger={["contextMenu"]}
      >
        <div
          data-active={isActive ? "true" : "false"}
          data-gpui-index={slot.index}
          data-gpui-live={slot.live ? "" : undefined}
          data-gpui-hover={slot.part}
          data-gpui-focus={slot.input && slot.compact ? "" : undefined}
          tabIndex={slot.input && slot.compact ? 0 : undefined}
          role={slot.input && slot.compact ? "group" : undefined}
          aria-label={slot.compact ? [session.name, timeLabel].join(" ") : undefined}
          onMouseEnter={slot.enter}
          onMouseLeave={slot.leave}
          className="app-sidebar-list-item app-session-list-item group relative flex items-center gap-2 cursor-pointer"
          onClick={() => onOpenSession(session.id)}
        >
          {/* 原生悬停提示放在侧栏外，避免浮层与命中区域互相遮挡。 */}
          {pointerTooltip && (
            <Tooltip open trigger={[]} title={pointerTooltip} placement="right" align={{ offset: [24, 0] }} autoAdjustOverflow={false}>
              <span className="absolute right-0 h-1 w-1 pointer-events-none" aria-hidden="true" />
            </Tooltip>
          )}
          {!slot.compact && <>
            <span className="inline-flex h-[18px] w-[18px] shrink-0 items-center justify-center">
              <AgentActivityIcon
                agentId={session.agentId ?? "claude"}
                active={session.active}
                status={session.status}
                size={17}
              />
            </span>
            <div className="flex-1 min-w-0">
              <div
                className="flex min-w-0 items-center text-[13px] font-medium"
                style={{ color: titleColor }}
              >
                <Tooltip title={session.name} mouseEnterDelay={0.5}>
                  <span className="min-w-0 flex-1 truncate">{session.name}</span>
                </Tooltip>
              </div>
            </div>
          </>}
          {(!slot.input || !slot.compact) && <div className="app-session-trailing ml-auto grid shrink-0 items-center">
            {!slot.compact && <div className="app-session-summary flex items-center justify-end gap-2">
              <Tooltip title={<span className="whitespace-pre-line">{timeTooltip}</span>} mouseEnterDelay={0.5}>
                <span className="app-session-time whitespace-nowrap text-xs">
                  {timeLabel}
                </span>
              </Tooltip>
              <AgentSessionStatus session={session} />
            </div>}
            <div className="app-session-actions flex items-center justify-end">
              <Tooltip title={session.pinned ? unpinSessionText : pinSessionText} mouseEnterDelay={0.5}>
                <button
                  type="button"
                  aria-label={session.pinned ? unpinSessionText : pinSessionText}
                  className="flex h-6 w-6 items-center justify-center rounded-sm"
                  style={{ color: "var(--cs-text-tertiary)" }}
                  onClick={(e) => {
                    e.stopPropagation();
                    onTogglePinSession(session.id);
                  }}
                  onMouseEnter={(e) => (e.currentTarget.style.color = "var(--cs-primary)")}
                  onMouseLeave={(e) => (e.currentTarget.style.color = "var(--cs-text-tertiary)")}
                >
                  {!slot.compact && (session.pinned ? <PushpinFilled className="text-sm" /> : <PushpinOutlined className="text-sm" />)}
                </button>
              </Tooltip>
              <Tooltip title={archiveSessionText} mouseEnterDelay={0.5}>
                <button
                  type="button"
                  aria-label={archiveSessionText}
                  className="flex h-6 w-6 items-center justify-center rounded-sm"
                  style={{ color: "var(--cs-text-tertiary)" }}
                  onClick={(e) => {
                    e.stopPropagation();
                    onArchiveSession(session.id);
                  }}
                  onMouseEnter={(e) => (e.currentTarget.style.color = "var(--cs-primary)")}
                  onMouseLeave={(e) => (e.currentTarget.style.color = "var(--cs-text-tertiary)")}
                >
                  {!slot.compact && <InboxOutlined className="text-sm" />}
                </button>
              </Tooltip>
            </div>
          </div>}
        </div>
      </Dropdown>
    );
  }

  return (
    <div className="app-sidebar-panel space-y-0.5">
      <div
        className="mb-1.5 flex items-center gap-2 px-2.5 py-1"
        style={{ color: "var(--cs-text-secondary)" }}
      >
        <span className="text-[11px] font-semibold">
          {t("sidebar.sessionSummary", { count: sessions.length })}
        </span>
      </div>
      {pinnedSessions.length > 0 && (
        <>
          <div
            className="app-sidebar-section-header flex items-center gap-1.5 px-2.5 pt-1.5 pb-1 cursor-pointer select-none rounded-lg"
            style={{ color: "var(--cs-text-secondary)" }}
            onClick={onTogglePinned}
          >
            <PushpinOutlined className="text-[10px]" />
            <span className="text-[10px] font-medium uppercase tracking-wider flex-1">
              {pinnedSectionText}
            </span>
            <span
              className="inline-flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-semibold"
              style={{
                background: "color-mix(in srgb, var(--cs-text-secondary) 8%, transparent)",
                color: "var(--cs-text-tertiary)",
              }}
            >
              {pinnedSessions.length}
            </span>
            <DownOutlined className="app-disclosure-chevron text-[9px]" data-open={!pinnedCollapsed} />
          </div>
          <div className="app-accordion" data-open={!pinnedCollapsed ? "true" : "false"} aria-hidden={pinnedCollapsed}>
            <SessionRows
              sessions={pinnedSessions} collapsed={pinnedCollapsed} activeId={activeSessionId}
              locale={locale} attention={attention} renderItem={renderSessionItem} activate={activate}
            />
          </div>
        </>
      )}
      {pinnedSessions.length > 0 && recentSessions.length > 0 && (
        <div
          className="mx-3 my-1.5"
          style={{ borderTop: "1px solid var(--cs-border-sidebar)" }}
        />
      )}
      {recentSessions.length > 0 && (
        <>
          <div
            className="app-sidebar-section-header flex items-center gap-1.5 px-2.5 py-1 cursor-pointer select-none rounded-lg"
            style={{ color: "var(--cs-text-secondary)" }}
            onClick={onToggleSessions}
          >
            <CodeOutlined className="text-[10px]" />
            <span className="text-[10px] font-medium uppercase tracking-wider flex-1">
              {sessionsSectionText}
            </span>
            <span
              className="inline-flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-semibold"
              style={{
                background: "color-mix(in srgb, var(--cs-text-secondary) 8%, transparent)",
                color: "var(--cs-text-tertiary)",
              }}
            >
              {recentSessions.length}
            </span>
            <DownOutlined className="app-disclosure-chevron text-[9px]" data-open={!sessionsCollapsed} />
          </div>
          <div className="app-accordion" data-open={!sessionsCollapsed ? "true" : "false"} aria-hidden={sessionsCollapsed}>
            <SessionRows
              sessions={recentSessions} collapsed={sessionsCollapsed} activeId={activeSessionId}
              locale={locale} attention={attention} renderItem={renderSessionItem} activate={activate}
            />
          </div>
        </>
      )}
      {(pinnedSessions.length > 0 || recentSessions.length > 0) && staleSessions.length > 0 && (
        <div
          className="mx-3 my-1.5"
          style={{ borderTop: "1px solid var(--cs-border-sidebar)" }}
        />
      )}
      {staleSessions.length > 0 && (
        <>
          <div
            className="app-sidebar-section-header flex items-center gap-1.5 px-2.5 py-1 cursor-pointer select-none rounded-lg"
            style={{ color: "var(--cs-text-secondary)" }}
            onClick={onToggleStale}
          >
            <HistoryOutlined className="text-[10px]" />
            <span className="text-[10px] font-medium uppercase tracking-wider flex-1">
              {staleSectionText}
            </span>
            <span
              className="inline-flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-semibold"
              style={{
                background: "color-mix(in srgb, var(--cs-text-secondary) 8%, transparent)",
                color: "var(--cs-text-tertiary)",
              }}
            >
              {staleSessions.length}
            </span>
            <Tooltip title={archiveStaleSessionsText} mouseEnterDelay={0.5}>
              <button
                type="button"
                aria-label={archiveStaleSessionsText}
                className="flex h-5 w-5 items-center justify-center rounded-sm"
                style={{ color: "var(--cs-text-tertiary)" }}
                onClick={(e) => {
                  e.stopPropagation();
                  onArchiveStaleSessions(staleSessions.map((session) => session.id));
                }}
                onMouseEnter={(e) => (e.currentTarget.style.color = "var(--cs-primary)")}
                onMouseLeave={(e) => (e.currentTarget.style.color = "var(--cs-text-tertiary)")}
              >
                <InboxOutlined className="text-xs" />
              </button>
            </Tooltip>
            <DownOutlined className="app-disclosure-chevron text-[9px]" data-open={!staleCollapsed} />
          </div>
          <div className="app-accordion" data-open={!staleCollapsed ? "true" : "false"} aria-hidden={staleCollapsed}>
            <SessionRows
              sessions={staleSessions} collapsed={staleCollapsed} activeId={activeSessionId}
              locale={locale} attention={attention} renderItem={renderSessionItem} activate={activate}
            />
          </div>
        </>
      )}
    </div>
  );
}

export default SidebarSessionsPanel;
