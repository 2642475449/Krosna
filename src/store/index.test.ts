import { afterEach, describe, expect, it, vi } from "vitest";
import type { Session, WindowProjectContext } from "@/types";
import { createDefaultWorkspace } from "./utils/workspace";
import { applyPersistentSettingsToStore, createAppStore, getPersistentSettingsSnapshot } from "./index";
import { useAppStore } from "./index";
import { SCHEDULED_TASKS_TAB_ID } from "@/lib/scheduledTasks";
import type { TabEntity } from "./types";
import { getAgentUserResponseBaseline } from "@/lib/agentUserResponse";
import { getSessionFeedback } from "@/lib/sessionFeedback";

it("reuses the Git log for a repository without replacing the source file", () => {
  const store = createAppStore();
  const root = "D:/workspace/demo";
  store.setState({
    currentProject: { name: "demo", path: root },
    projectWorkspaces: { [root]: createDefaultWorkspace() },
  });
  const file = store.getState().openFileTab(root + "/src/a.ts", { preview: false })!;
  expect(store.getState().openGitLogTab("a.ts", "bad", root)).toBeNull();
  const id = store.getState().openGitLogTab("src/a.ts", "1".repeat(40), root)!;
  expect(store.getState().focusedTabId).toBe(id);
  store.getState().openTab(file);
  expect(store.getState().openGitLogTab("src/b.ts", "2".repeat(40), root)).toBe(id);
  const state = store.getState();
  expect(state.tabsById[id]?.gitLogTarget).toMatchObject({ hash: "2".repeat(40), root });
  expect(state.tabsById[file]?.kind).toBe("file");
  expect(state.panesById[state.activePaneId!].tabIds).toEqual([file, id]);
});

function createSession(
  id: string,
  name: string,
  path = "D:/workspace/demo",
  overrides: Partial<Session> = {}
): Session {
  return {
    id,
    name,
    path,
    createdAt: 100,
    active: true,
    status: "running",
    unreadCount: 0,
    ...overrides,
  };
}

function createProjectContext(
  projectPath = "D:/workspace/demo",
  overrides: Partial<WindowProjectContext> = {}
): WindowProjectContext {
  return {
    windowLabel: "project:test",
    mode: "project",
    projectPath,
    projectName: projectPath.split(/[\\/]/).pop(),
    ...overrides,
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("resolves a permission indicator through updateSession and preserves the next question", () => {
  const store = createAppStore();
  const projectPath = "D:/workspace/demo";
  const session = createSession("permission", "Codex", projectPath, {
    agentId: "codex", status: "waiting", statusRevision: 4,
  });
  store.setState({
    currentProject: { path: projectPath, name: "demo" },
    projectSessions: { [projectPath]: [session] },
    projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    sessions: [session],
  });
  store.getState().pushSessionEvent({
    id: "permission-4", sessionId: session.id, projectPath, revision: 4,
    sessionName: session.name, eventType: "permission_request", title: "Approve", body: "",
    severity: "warning", source: "codex", requiresAttention: true, actionable: true, createdAt: 200,
  });
  const baseline = getAgentUserResponseBaseline(store.getState().sessions[0]);
  expect(baseline).toEqual({ revision: 4, eventType: "permission_request" });
  store.getState().updateSession(session.id, {
    status: "running", statusRevision: 5, statusUpdatedAt: 300, lastEventType: "user_response",
  });
  const attention = store.getState().projectAttentionItems[projectPath][0];
  expect(attention.disposition).toBe("resolved");
  expect(getSessionFeedback(store.getState().sessions[0], attention)?.state).toBe("running");

  store.getState().updateSession(session.id, {
    status: "waiting", statusRevision: 6, statusUpdatedAt: 400, lastEventType: "waiting_input",
  });
  store.getState().pushSessionEvent({
    id: "question-6", sessionId: session.id, projectPath, revision: 6,
    sessionName: session.name, eventType: "waiting_input", title: "Choose", body: "",
    severity: "warning", source: "codex", requiresAttention: true, actionable: true, createdAt: 400,
  });
  expect(getAgentUserResponseBaseline(store.getState().sessions[0])).toEqual({
    revision: 6, eventType: "waiting_input",
  });
  expect(getSessionFeedback(store.getState().sessions[0], store.getState().projectAttentionItems[projectPath][0])?.state).toBe("waiting");
});

it.each([1.2, 1.5, 1.8])("normalizes legacy persisted line height %s to 1 on save", (terminalLineHeight) => {
  const previous = getPersistentSettingsSnapshot();
  try {
    applyPersistentSettingsToStore({ ...previous, terminalLineHeight });
    expect(getPersistentSettingsSnapshot().terminalLineHeight).toBe(1);
  } finally {
    applyPersistentSettingsToStore(previous);
  }
});

it.each(["openTab", "setActiveSession"] as const)("%s preserves unread completion when the window is not foreground", action => {
  const store = createAppStore();
  const projectPath = "D:/workspace/demo";
  const session = createSession("background", "Background", projectPath, { status: "completed", agentId: "codex" });
  store.setState({
    currentProject: { path: projectPath, name: "demo" },
    projectSessions: { [projectPath]: [session] },
    projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    sessions: [session],
  });
  store.getState().pushSessionEvent({
    id: "background-complete", sessionId: session.id, projectPath,
    sessionName: session.name, eventType: "assistant_complete", title: "Complete", body: "",
    severity: "success", source: "codex", requiresAttention: true, actionable: true, createdAt: 500,
  });
  vi.stubGlobal("document", { visibilityState: "visible", hasFocus: () => false });
  store.getState()[action](session.id);
  expect(store.getState().projectAttentionItems[projectPath][0].disposition).toBe("open");
  expect(store.getState().sessions[0].unreadCount).toBeGreaterThan(0);
  expect(store.getState().sessionEvents[0].read).not.toBe(true);
  store.getState().markSessionRead(session.id);
  expect(store.getState().projectAttentionItems[projectPath][0].disposition).toBe("resolved");
});

it("persists the preferred recognition language through the real store action", () => {
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); },
  };
  const first = createAppStore(storage);
  expect(first.getState().asrLanguage).toBe("auto");
  for (const language of ["zh", "en", "ja", "auto"] as const) {
    first.getState().setAsrLanguage(language);
    expect(createAppStore(storage).getState().asrLanguage).toBe(language);
  }
  for (const state of [{}, { asrLanguage: "invalid" }]) {
    values.set("krosna-settings", JSON.stringify({ version: 5, state }));
    expect(createAppStore(storage).getState().asrLanguage).toBe("auto");
  }
});

it("includes recognition language in SQLite snapshots and normalizes older records", () => {
  const previous = getPersistentSettingsSnapshot();
  try {
    useAppStore.getState().setAsrLanguage("ja");
    const snapshot = getPersistentSettingsSnapshot();
    expect(snapshot.asrLanguage).toBe("ja");
    applyPersistentSettingsToStore({ ...snapshot, asrLanguage: "zh" });
    expect(useAppStore.getState().asrLanguage).toBe("zh");
    applyPersistentSettingsToStore({ ...snapshot, asrLanguage: undefined });
    expect(useAppStore.getState().asrLanguage).toBe("auto");
    applyPersistentSettingsToStore({ ...snapshot, asrLanguage: "ms" });
    expect(useAppStore.getState().asrLanguage).toBe("auto");
  } finally {
    applyPersistentSettingsToStore(previous);
  }
});

it("persists manual renames through the real store action and keeps every title snapshot in sync", () => {
  const store = createAppStore();
  const projectPath = "D:/workspace/demo";
  store.getState().setCurrentProject({ path: projectPath, name: "demo" });
  store.getState().addSession(createSession("s1", "Generated title", projectPath, {
    titleSource: "auto", generatedTitle: "Generated title",
  }));

  store.getState().updateSession("s1", { name: "First manual title", titleSource: "manual" });
  store.getState().updateSession("s1", { name: "Second manual title", titleSource: "manual" });
  store.getState().updateSession("s1", { generatedTitle: "Late generated title", status: "completed" });

  const state = store.getState();
  expect(state.sessions[0]).toMatchObject({
    name: "Second manual title", manualTitle: "Second manual title", titleSource: "manual",
    generatedTitle: "Late generated title", status: "completed",
  });
  expect(state.projectSessions[projectPath][0]).toEqual(state.sessions[0]);
  expect(state.tabsById.s1.title).toBe("Second manual title");
  expect(state.projectWorkspaces[projectPath].tabsById.s1.title).toBe("Second manual title");
});

it("applies only the native title belonging to the current Codex session through updateSession", () => {
  const store = createAppStore();
  const projectPath = "D:/workspace/demo";
  store.getState().setCurrentProject({ path: projectPath, name: "demo" });
  store.getState().addSession(createSession("s1", "Generated title", projectPath, {
    agentId: "codex", agentSessionId: "thread-current",
    titleSource: "auto", generatedTitle: "Generated title",
  }));

  store.getState().updateSession("s1", { nativeTitle: { sessionId: "thread-old", title: "Stale title" } });
  expect(store.getState().sessions[0].name).toBe("Generated title");
  store.getState().updateSession("s1", { nativeTitle: { sessionId: "thread-current", title: "Native title" } });
  expect(store.getState().sessions[0].name).toBe("Native title");
  expect(store.getState().tabsById.s1.title).toBe("Native title");
});

it("keeps file, diff, task and marketplace tabs while a session update normalizes the workspace", () => {
  const store = createAppStore();
  const projectPath = "D:/workspace/demo";
  store.getState().setCurrentProject({ path: projectPath, name: "demo" });
  store.getState().addSession(createSession("s1", "Session", projectPath));
  const fileId = store.getState().openFileTab(`${projectPath}/src/main.ts`, { preview: false })!;
  const diffId = store.getState().openGitDiffTab({
    path: "src/main.ts", name: "main.ts", staged: true,
    originalContent: "before", modifiedContent: "after",
    originalLabel: "HEAD", modifiedLabel: "Index", isBinary: false,
  }, { preview: false })!;
  store.getState().openTab("__settings__");
  store.getState().openTab(SCHEDULED_TASKS_TAB_ID);
  const marketplace: TabEntity = {
    id: "marketplace", kind: "skill-market", resourceId: "marketplace", title: "Marketplace",
    closable: true, pinned: false, dirty: false, preview: false, createdAt: 1, lastActivatedAt: 1,
  };
  const workspace = store.getState().projectWorkspaces[projectPath];
  const withMarketplace = {
    ...workspace,
    tabsById: { ...workspace.tabsById, marketplace },
    panesById: { ...workspace.panesById, main: {
      ...workspace.panesById.main,
      tabIds: [...workspace.panesById.main.tabIds, marketplace.id],
    } },
  };
  store.setState({ projectWorkspaces: { [projectPath]: withMarketplace } });

  store.getState().updateSession("s1", { name: "Renamed", titleSource: "manual" });
  const state = store.getState();
  expect(state.openTabs).toEqual(["s1", fileId, diffId, "__settings__", SCHEDULED_TASKS_TAB_ID, marketplace.id]);
  expect(state.tabsById[fileId].title).toBe("main.ts");
  expect(state.tabsById[diffId].title).toBe("main.ts (索引)");
  expect(state.tabsById[marketplace.id]).toEqual(marketplace);
  expect(state.tabsById.s1.title).toBe("Renamed");
});

describe("useAppStore actions", () => {
  it("initializeWindowContext keeps session history but starts with an empty home workspace", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-05-15T12:00:00Z"));

    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, { unreadCount: 2 });
    const workspace = createDefaultWorkspace();

    workspace.panesById.main.tabIds = ["s1", "missing"];
    workspace.panesById.main.activeTabId = "missing";
    workspace.panesById.main.history = ["missing", "s1"];

    store.setState({
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: workspace },
      recentProjects: [],
    });

    store.getState().initializeWindowContext(createProjectContext(projectPath));

    const state = store.getState();
    expect(state.windowContextReady).toBe(true);
    expect(state.currentProject).toEqual({ path: projectPath, name: "demo" });
    expect(state.sessions).toHaveLength(1);
    expect(state.openTabs).toEqual([]);
    expect(state.activeSessionId).toBeNull();
    expect(state.panesById.main.activeTabId).toBeNull();
    expect(state.panesById.main.tabIds).toEqual([]);
    expect(state.tabsById).toEqual({});
    expect(state.focusedTabId).toBeNull();
    expect(state.unreadTotal).toBe(2);
    expect(state.recentProjects[0]).toMatchObject({
      path: projectPath,
      name: "demo",
      lastOpenedAt: new Date("2026-05-15T12:00:00Z").getTime(),
    });
  });

  it("setCurrentProject switches project and updates recent projects", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-05-15T12:10:00Z"));

    const store = createAppStore();
    const projectPath = "D:/workspace/alpha";
    const session = createSession("s1", "Alpha", projectPath, { unreadCount: 3 });

    store.setState({
      projectSessions: { [projectPath]: [session] },
      recentProjects: [{ path: "D:/workspace/old", name: "old", lastOpenedAt: 1 }],
    });

    store.getState().setCurrentProject({ path: projectPath, name: "alpha" });

    const state = store.getState();
    expect(state.currentProject).toEqual({ path: projectPath, name: "alpha" });
    expect(state.sessions[0].id).toBe("s1");
    expect(state.unreadTotal).toBe(3);
    expect(state.recentProjects[0].path).toBe(projectPath);
  });

  it("addSession and setActiveSession open tab and clear unread count", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    });

    store.getState().addSession(
      createSession("s1", "新会话", projectPath, {
        unreadCount: 5,
        active: false,
        status: undefined,
        agentId: "codex",
        agentExecutablePath: "C:/tools/codex.exe",
      })
    );
    store.getState().setActiveSession("s1");

    const state = store.getState();
    expect(state.sessions).toHaveLength(1);
    expect(state.sessions[0].titleSource).toBe("default");
    expect(state.sessions[0].status).toBe("waiting");
    expect(state.sessions[0].unreadCount).toBe(0);
    expect(state.sessions[0].agentId).toBe("codex");
    expect(state.sessions[0].agentExecutablePath).toBe("C:/tools/codex.exe");
    expect(state.openTabs).toEqual(["s1"]);
    expect(state.activeSessionId).toBe("s1");
    expect(state.unreadTotal).toBe(0);
  });

  it("closeTab discards ephemeral terminal state instead of preserving a resumable session", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    });

    store.getState().addSession(
      createSession("terminal", "PowerShell", projectPath, {
        agentId: "powershell",
        ephemeral: true,
        hasPromptHistory: false,
      }),
    );
    expect(store.getState().openTabs).toEqual(["terminal"]);

    store.getState().closeTab("terminal");

    expect(store.getState().projectSessions[projectPath]).toEqual([]);
    expect(store.getState().sessions).toEqual([]);
    expect(store.getState().openTabs).toEqual([]);
  });

  it("splitTab moves the selected tab into a new pane and activates it", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const sessionA = createSession("a", "A", projectPath);
    const sessionB = createSession("b", "B", projectPath);
    const workspace = createDefaultWorkspace();
    workspace.panesById.main.tabIds = ["a", "b"];
    workspace.panesById.main.activeTabId = "b";
    workspace.panesById.main.history = ["a", "b"];
    workspace.tabsById = {
      a: { id: "a", kind: "session", resourceId: "a", title: "A", closable: true, pinned: false, dirty: false, preview: false, createdAt: 1, lastActivatedAt: 1 },
      b: { id: "b", kind: "session", resourceId: "b", title: "B", closable: true, pinned: false, dirty: false, preview: false, createdAt: 2, lastActivatedAt: 2 },
    };

    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [sessionA, sessionB] },
      projectWorkspaces: { [projectPath]: workspace },
      sessions: [sessionA, sessionB],
      tabsById: workspace.tabsById,
      panesById: workspace.panesById,
      activeSessionId: "b",
      openTabs: ["a", "b"],
    });

    store.getState().splitTab("b", "right", "main");

    const state = store.getState();
    const newPane = Object.values(state.panesById).find((pane) => pane.id !== "main");
    expect(state.panesById.main.tabIds).toEqual(["a"]);
    expect(newPane?.tabIds).toEqual(["b"]);
    expect(state.activePaneId).toBe(newPane?.id);
    expect(state.activeSessionId).toBe("b");
    expect(state.layout.root).toMatchObject({ type: "split", direction: "horizontal" });

    store.getState().closeTab("b");
    const collapsed = store.getState();
    expect(Object.keys(collapsed.panesById)).toEqual(["main"]);
    expect(collapsed.layout.root).toEqual({ type: "pane", paneId: "main" });
    expect(collapsed.activeSessionId).toBe("a");
  });

  it("removeSession and removeAllSessions clean workspace tabs", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const sessionA = createSession("a", "A", projectPath);
    const sessionB = createSession("b", "B", projectPath);
    const workspace = createDefaultWorkspace();
    workspace.panesById.main.tabIds = ["a", "b"];
    workspace.panesById.main.activeTabId = "b";
    workspace.panesById.main.history = ["a", "b"];

    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [sessionA, sessionB] },
      projectWorkspaces: { [projectPath]: workspace },
      sessions: [sessionA, sessionB],
      tabsById: {
        a: { id: "a", kind: "session", resourceId: "a", title: "A", closable: true, pinned: false, dirty: false, preview: false, createdAt: 1, lastActivatedAt: 1 },
        b: { id: "b", kind: "session", resourceId: "b", title: "B", closable: true, pinned: false, dirty: false, preview: false, createdAt: 2, lastActivatedAt: 2 },
      },
      panesById: workspace.panesById,
      activeSessionId: "b",
      openTabs: ["a", "b"],
    });

    store.getState().removeSession("b");
    let state = store.getState();
    expect(state.sessions.map((session) => session.id)).toEqual(["a"]);
    expect(state.openTabs).toEqual(["a"]);
    expect(state.activeSessionId).toBe("a");

    store.getState().removeAllSessions();
    state = store.getState();
    expect(state.sessions).toEqual([]);
    expect(state.openTabs).toEqual([]);
    expect(state.activeSessionId).toBeNull();
  });

  it("closeTab marks closed session inactive so it can be resumed from sidebar", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      active: true,
      status: "running",
    });
    const workspace = createDefaultWorkspace();
    workspace.panesById.main.tabIds = ["s1"];
    workspace.panesById.main.activeTabId = "s1";
    workspace.panesById.main.history = ["s1"];

    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: workspace },
      sessions: [session],
      tabsById: {
        s1: {
          id: "s1",
          kind: "session",
          resourceId: "s1",
          title: "会话一",
          closable: true,
          pinned: false,
          dirty: false,
          preview: false,
          createdAt: 1,
          lastActivatedAt: 1,
        },
      },
      panesById: workspace.panesById,
      activeSessionId: "s1",
      openTabs: ["s1"],
    });

    store.getState().closeTab("s1");

    const state = store.getState();
    expect(state.openTabs).toEqual([]);
    expect(state.activeSessionId).toBeNull();
    expect(state.sessions[0]).toMatchObject({
      id: "s1",
      active: false,
      status: "stopped",
    });
  });

  it("archiveSession stores archived session as inactive and stopped", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      active: true,
      status: "running",
    });
    const workspace = createDefaultWorkspace();
    workspace.panesById.main.tabIds = ["s1"];
    workspace.panesById.main.activeTabId = "s1";
    workspace.panesById.main.history = ["s1"];

    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: workspace },
      projectArchivedSessions: { [projectPath]: [] },
      sessions: [session],
      tabsById: {
        s1: {
          id: "s1",
          kind: "session",
          resourceId: "s1",
          title: "会话一",
          closable: true,
          pinned: false,
          dirty: false,
          preview: false,
          createdAt: 1,
          lastActivatedAt: 1,
        },
      },
      panesById: workspace.panesById,
      activeSessionId: "s1",
      openTabs: ["s1"],
    });

    store.getState().archiveSession("s1");

    const state = store.getState();
    expect(state.sessions).toEqual([]);
    expect(state.openTabs).toEqual([]);
    expect(state.activeSessionId).toBeNull();
    expect(state.projectArchivedSessions[projectPath][0]).toMatchObject({
      id: "s1",
      archived: true,
      active: false,
      status: "stopped",
    });
  });

  it("archiveAllSessionsInSection normalizes archived session runtime state", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const pinnedSession = createSession("p1", "Pinned", projectPath, {
      pinned: true,
      active: true,
      status: "running",
    });
    const normalSession = createSession("n1", "Normal", projectPath, {
      pinned: false,
      active: true,
      status: "running",
    });
    const workspace = createDefaultWorkspace();
    workspace.panesById.main.tabIds = ["p1", "n1"];
    workspace.panesById.main.activeTabId = "n1";
    workspace.panesById.main.history = ["p1", "n1"];

    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [pinnedSession, normalSession] },
      projectWorkspaces: { [projectPath]: workspace },
      projectArchivedSessions: { [projectPath]: [] },
      sessions: [pinnedSession, normalSession],
      tabsById: {
        p1: {
          id: "p1",
          kind: "session",
          resourceId: "p1",
          title: "Pinned",
          closable: true,
          pinned: true,
          dirty: false,
          preview: false,
          createdAt: 1,
          lastActivatedAt: 1,
        },
        n1: {
          id: "n1",
          kind: "session",
          resourceId: "n1",
          title: "Normal",
          closable: true,
          pinned: false,
          dirty: false,
          preview: false,
          createdAt: 2,
          lastActivatedAt: 2,
        },
      },
      panesById: workspace.panesById,
      activeSessionId: "n1",
      openTabs: ["p1", "n1"],
    });

    store.getState().archiveAllSessionsInSection("normal");

    const state = store.getState();
    expect(state.sessions.map((session) => session.id)).toEqual(["p1"]);
    expect(state.openTabs).toEqual(["p1"]);
    expect(state.projectArchivedSessions[projectPath][0]).toMatchObject({
      id: "n1",
      archived: true,
      active: false,
      status: "stopped",
    });
  });

  it("focusSessionFromEvent switches project, opens tab and marks event read", () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-05-15T12:20:00Z"));

    const store = createAppStore();
    const targetPath = "D:/workspace/target";
    const targetSession = createSession("s2", "目标会话", targetPath, { unreadCount: 4 });

    store.setState({
      currentProject: { path: "D:/workspace/source", name: "source" },
      projectSessions: { [targetPath]: [targetSession] },
      projectWorkspaces: { [targetPath]: createDefaultWorkspace() },
      sessionEvents: [
        {
          id: "e1",
          sessionId: "s2",
          projectPath: targetPath,
          sessionName: "目标会话",
          eventType: "waiting_input",
          title: "等待输入",
          body: "",
          severity: "warning",
          source: "runtime",
          requiresAttention: true,
          actionable: true,
          createdAt: 200,
          read: false,
        },
      ],
      recentProjects: [],
    });

    store.getState().focusSessionFromEvent({
      id: "e1",
      sessionId: "s2",
      projectPath: targetPath,
      sessionName: "目标会话",
      eventType: "waiting_input",
      title: "等待输入",
      body: "",
      severity: "warning",
      source: "runtime",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
    });

    const state = store.getState();
    expect(state.currentProject).toEqual({ path: targetPath, name: "target" });
    expect(state.sessions[0].unreadCount).toBe(0);
    expect(state.openTabs).toEqual(["s2"]);
    expect(state.activeSessionId).toBe("s2");
    expect(state.sessionEvents[0].read).toBe(true);
    expect(state.recentProjects[0]).toMatchObject({
      path: targetPath,
      name: "target",
      lastOpenedAt: new Date("2026-05-15T12:20:00Z").getTime(),
    });
  });

  it("pushSessionEvent keeps newly started sessions in waiting state", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "新会话", projectPath, { status: "waiting" });

    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });

    store.getState().pushSessionEvent({
      id: "e1",
      sessionId: "s1",
      projectPath,
      sessionName: "新会话",
      eventType: "session_started",
      title: "会话已启动",
      body: "",
      severity: "info",
      source: "runtime",
      requiresAttention: false,
      actionable: true,
      createdAt: 200,
    });

    const state = store.getState();
    expect(state.sessions[0].status).toBe("waiting");
    expect(state.sessions[0].lastEventType).toBe("session_started");
  });

  it("records terminal command completion without changing the interactive shell status", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("terminal-1", "PowerShell", projectPath, {
      agentId: "powershell",
      status: "waiting",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });

    expect(store.getState().pushSessionEvent({
      id: "terminal-command:terminal-1:1",
      revision: null,
      sessionId: "terminal-1",
      projectPath,
      sessionName: "PowerShell",
      eventType: "terminal_command_complete",
      title: "命令已完成",
      body: "",
      severity: "success",
      source: "terminal",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
      metadata: { commandId: 1, durationMs: 30_000, exitCode: 0 },
    })).toBe("accepted");

    const state = store.getState();
    expect(state.sessions[0].status).toBe("waiting");
    expect(state.sessions[0].unreadCount).toBe(1);
    expect(state.sessions[0].lastEventType).toBe("terminal_command_complete");
  });

  it("pushSessionEvent deduplicates events before unread state changes", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath);
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });
    const event = {
      id: "event-1",
      revision: 1,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "permission_request" as const,
      title: "等待授权",
      body: "",
      severity: "warning" as const,
      source: "codex_hook",
      requiresAttention: true,
      actionable: true,
      dedupeKey: "permission-1",
      createdAt: 200,
    };

    expect(store.getState().pushSessionEvent(event)).toBe("accepted");
    expect(store.getState().pushSessionEvent({ ...event, id: "event-2" })).toBe("duplicate");
    expect(store.getState().sessionEvents).toHaveLength(1);
    expect(store.getState().sessions[0].unreadCount).toBe(1);

    store.getState().openTab("s1");
    expect(store.getState().sessionEvents[0].read).toBe(true);
    expect(store.getState().sessions[0].unreadCount).toBe(0);

    expect(store.getState().pushSessionEvent({
      id: "runtime-update",
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "session_started",
      title: "会话已启动",
      body: "",
      severity: "info",
      source: "runtime",
      requiresAttention: false,
      actionable: true,
      createdAt: 300,
    })).toBe("accepted");
    expect(store.getState().sessions[0].unreadCount).toBe(0);
  });

  it("pushSessionEvent treats non-attention events as read", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, { status: "waiting" });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });

    expect(store.getState().pushSessionEvent({
      id: "started",
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "session_started",
      title: "会话已启动",
      body: "",
      severity: "info",
      source: "runtime",
      requiresAttention: false,
      actionable: true,
      createdAt: 200,
    })).toBe("accepted");

    expect(store.getState().sessionEvents[0].read).toBe(true);
    expect(store.getState().sessions[0].unreadCount).toBe(0);
  });

  it("revisioned attention events cannot roll back runtime status", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      status: "running",
      statusRevision: 3,
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });

    const staleResult = store.getState().pushSessionEvent({
      id: "old-waiting",
      revision: 2,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "waiting_input",
      title: "等待输入",
      body: "",
      severity: "warning",
      source: "claude_hook",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
    });
    expect(staleResult).toBe("stale");

    const pairedResult = store.getState().pushSessionEvent({
      id: "current-complete",
      revision: 3,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "assistant_complete",
      title: "已完成",
      body: "",
      severity: "info",
      source: "claude_hook",
      requiresAttention: true,
      actionable: true,
      createdAt: 300,
    });
    expect(pairedResult).toBe("accepted");
    expect(store.getState().sessions[0].status).toBe("running");
    expect(store.getState().sessionEvents).toHaveLength(1);
  });

  it("delayed completion cannot revive a stopped session", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      status: "stopped",
      statusRevision: 2,
      statusUpdatedAt: 400,
      lastEventAt: 400,
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });

    const result = store.getState().pushSessionEvent({
      id: "delayed-complete",
      revision: 3,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "assistant_complete",
      title: "已完成",
      body: "",
      severity: "info",
      source: "claude_hook",
      requiresAttention: true,
      actionable: true,
      createdAt: 300,
    });

    expect(result).toBe("stale");
    expect(store.getState().sessions[0].status).toBe("stopped");
    expect(store.getState().sessionEvents).toHaveLength(0);
  });

  it("projects accepted events into one Attention item per Session", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      status: "waiting",
      statusRevision: 1,
      agentId: "codex",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });

    const permissionEvent = {
      id: "permission-1",
      revision: 1,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "permission_request" as const,
      title: "等待授权",
      body: "打开会话处理",
      severity: "warning" as const,
      source: "codex",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
    };

    expect(store.getState().pushSessionEvent(permissionEvent)).toBe("accepted");
    expect(store.getState().projectAttentionItems[projectPath]).toHaveLength(1);
    expect(store.getState().projectAttentionItems[projectPath][0]).toMatchObject({
      kind: "permission",
      disposition: "open",
      sourceEventId: "permission-1",
    });
    expect(store.getState().pushSessionEvent(permissionEvent)).toBe("duplicate");
    expect(store.getState().projectAttentionItems[projectPath]).toHaveLength(1);
  });

  it("does not open Attention for a completion already observed in the foreground", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      status: "completed",
      statusRevision: 1,
      agentId: "claude",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
      activeSessionId: "s1",
    });

    expect(store.getState().pushSessionEvent({
      id: "foreground-complete",
      revision: 1,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "assistant_complete",
      title: "已完成",
      body: "打开查看结果",
      severity: "success",
      source: "claude",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
      read: true,
      observedAtDelivery: true,
    })).toBe("accepted");

    expect(store.getState().projectAttentionItems[projectPath][0]).toMatchObject({
      kind: "completion",
      disposition: "resolved",
      seenAt: 200,
      resolutionReason: "observed-in-foreground",
    });
    expect(store.getState().sessions[0].unreadCount).toBe(0);
  });

  it("resolves an Attention item when a newer run starts", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      status: "waiting",
      statusRevision: 2,
      agentId: "claude",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });
    store.getState().pushSessionEvent({
      id: "waiting-1",
      revision: 2,
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "waiting_input",
      title: "等待输入",
      body: "",
      severity: "warning",
      source: "claude",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
    });

    store.getState().updateSession("s1", {
      status: "running",
      statusRevision: 3,
      statusUpdatedAt: 300,
    });

    expect(store.getState().projectAttentionItems[projectPath][0]).toMatchObject({
      disposition: "resolved",
      resolvedAt: 300,
      resolutionReason: "new-run-started",
    });
  });

  it("opening a Session resolves completion but only sees waiting", () => {
    vi.useFakeTimers();
    vi.setSystemTime(500);
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const waitingSession = createSession("waiting", "等待会话", projectPath, {
      status: "waiting",
      agentId: "codex",
    });
    const completedSession = createSession("completed", "完成会话", projectPath, {
      status: "completed",
      agentId: "claude",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [waitingSession, completedSession] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [waitingSession, completedSession],
    });
    store.getState().pushSessionEvent({
      id: "waiting-event",
      sessionId: "waiting",
      projectPath,
      sessionName: "等待会话",
      eventType: "waiting_input",
      title: "等待输入",
      body: "",
      severity: "warning",
      source: "codex",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
    });
    store.getState().pushSessionEvent({
      id: "complete-event",
      sessionId: "completed",
      projectPath,
      sessionName: "完成会话",
      eventType: "assistant_complete",
      title: "已完成",
      body: "",
      severity: "success",
      source: "claude",
      requiresAttention: true,
      actionable: true,
      createdAt: 300,
    });

    store.getState().openTab("waiting");
    store.getState().openTab("completed");

    const items = store.getState().projectAttentionItems[projectPath];
    expect(items.find((item) => item.sessionId === "waiting")).toMatchObject({
      disposition: "open",
      seenAt: 500,
    });
    expect(items.find((item) => item.sessionId === "completed")).toMatchObject({
      disposition: "resolved",
      resolutionReason: "session-opened",
      resolvedAt: 500,
    });
  });

  it("switching directly to an existing Session tab resolves its completion", () => {
    vi.useFakeTimers();
    vi.setSystemTime(550);
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const backgroundSession = createSession("background", "后台会话", projectPath, {
      status: "completed",
      agentId: "claude",
    });
    const foregroundSession = createSession("foreground", "当前会话", projectPath, {
      status: "waiting",
      agentId: "codex",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [backgroundSession, foregroundSession] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [backgroundSession, foregroundSession],
    });

    // Both Sessions already exist as tabs, while the foreground Session covers
    // the completed background Session in the same Pane.
    store.getState().openTab("background");
    store.getState().openTab("foreground");
    store.getState().pushSessionEvent({
      id: "background-complete",
      sessionId: "background",
      projectPath,
      sessionName: "后台会话",
      eventType: "assistant_complete",
      title: "已完成",
      body: "",
      severity: "success",
      source: "claude",
      requiresAttention: true,
      actionable: true,
      createdAt: 500,
    });

    expect(store.getState().projectAttentionItems[projectPath][0]).toMatchObject({
      sessionId: "background",
      disposition: "open",
    });

    // Clicking the existing tab is enough evidence that the completion was
    // viewed; the user must not have to visit Attention Center as a second step.
    store.getState().setActiveSession("background");

    expect(store.getState().projectAttentionItems[projectPath][0]).toMatchObject({
      sessionId: "background",
      disposition: "resolved",
      resolutionReason: "session-opened",
      resolvedAt: 550,
    });
  });

  it("supports manual disposition and expires items when Sessions are deleted", () => {
    vi.useFakeTimers();
    vi.setSystemTime(600);
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    const session = createSession("s1", "会话一", projectPath, {
      status: "error",
      agentId: "antigravity",
    });
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectSessions: { [projectPath]: [session] },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
      sessions: [session],
    });
    store.getState().pushSessionEvent({
      id: "error-event",
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "process_error",
      title: "执行失败",
      body: "",
      severity: "error",
      source: "antigravity",
      requiresAttention: true,
      actionable: true,
      createdAt: 200,
    });
    const id = store.getState().projectAttentionItems[projectPath][0].id;

    store.getState().markAttentionSeen(id);
    expect(store.getState().projectAttentionItems[projectPath][0].seenAt).toBe(600);
    store.getState().dismissAttention(id);
    expect(store.getState().projectAttentionItems[projectPath][0].disposition).toBe("dismissed");

    store.getState().pushSessionEvent({
      id: "error-event-2",
      sessionId: "s1",
      projectPath,
      sessionName: "会话一",
      eventType: "process_error",
      title: "再次失败",
      body: "",
      severity: "error",
      source: "antigravity",
      requiresAttention: true,
      actionable: true,
      createdAt: 300,
    });
    store.getState().removeSession("s1");
    expect(store.getState().projectAttentionItems[projectPath][0]).toMatchObject({
      sourceEventId: "error-event-2",
      disposition: "expired",
      resolutionReason: "session-deleted",
    });
  });

  it("records Hook, event and notification diagnostics without persistence side effects", () => {
    const store = createAppStore();
    store.getState().setAgentHookDiagnostic({
      agentId: "codex",
      configured: true,
      configPath: "C:/Users/test/.codex/hooks.json",
      checkedAt: 100,
    });
    store.getState().recordAttentionEventDiagnostic({
      eventId: "event-1",
      sessionId: "s1",
      eventType: "assistant_complete",
      source: "codex",
      revision: 2,
      createdAt: 200,
      receivedAt: 210,
      outcome: "accepted",
      requiresAttention: true,
      foreground: true,
    });
    store.getState().recordNotificationDelivery({
      eventId: "event-1",
      eventType: "assistant_complete",
      status: "suppressed",
      reason: "foreground-session",
      updatedAt: 220,
    });

    expect(store.getState().attentionDiagnostics).toMatchObject({
      hooks: { codex: { configured: true, checkedAt: 100 } },
      lastEvent: { eventId: "event-1", outcome: "accepted", foreground: true },
      lastNotification: {
        eventId: "event-1",
        status: "suppressed",
        reason: "foreground-session",
      },
    });
  });
});

describe("Remote notification settings", () => {
  const originalSettings = getPersistentSettingsSnapshot();

  afterEach(() => {
    applyPersistentSettingsToStore(originalSettings);
  });

  it("migrates legacy Feishu preferences into a remote notification channel", () => {
    applyPersistentSettingsToStore({
      ...originalSettings,
      remoteNotifications: undefined,
      feishuNotificationEnabled: true,
      feishuNotificationThresholdMs: 600000,
      feishuNotificationEvents: {
        completed: true,
        error: true,
        waiting: false,
        permission: true,
      },
    });

    expect(getPersistentSettingsSnapshot()).toMatchObject({
      remoteNotifications: {
        feishu: {
          enabled: true,
          thresholdMs: 600000,
          events: {
            completed: true,
            error: true,
            waiting: false,
            permission: true,
          },
        },
      },
    });
  });

  it("keeps the latest delivery diagnostic for each notification channel", () => {
    const store = createAppStore();
    store.getState().recordNotificationDelivery({
      channel: "system",
      eventId: "system-event",
      eventType: "assistant_complete",
      status: "sent",
      updatedAt: 100,
    });
    store.getState().recordNotificationDelivery({
      channel: "feishu",
      eventId: "feishu-event",
      eventType: "assistant_complete",
      status: "failed",
      error: "network unavailable",
      updatedAt: 110,
    });

    expect(store.getState().attentionDiagnostics.lastNotifications).toMatchObject({
      system: { eventId: "system-event", status: "sent" },
      feishu: { eventId: "feishu-event", status: "failed" },
    });
  });
});
it("falls back to the default language for unsupported persisted settings", () => {
  const originalSettings = getPersistentSettingsSnapshot();
  try {
    applyPersistentSettingsToStore({ ...originalSettings, language: "retired-locale" });
    expect(useAppStore.getState().language).toBe("zh_CN");
  } finally {
    applyPersistentSettingsToStore(originalSettings);
  }
});

it("normalizes unsupported languages when rehydrating local storage", async () => {
  const store = createAppStore({
    getItem: () => JSON.stringify({ state: { language: "retired-locale" }, version: 5 }),
    setItem: () => {},
    removeItem: () => {},
  });
  await store.persist.rehydrate();
  expect(store.getState().language).toBe("zh_CN");
});

describe("language persistence", () => {
  const originalLanguage = useAppStore.getState().language;

  afterEach(() => {
    useAppStore.setState({ language: originalLanguage });
  });

  it("preserves Japanese setting when applying persisted settings", () => {
    const baseSettings = getPersistentSettingsSnapshot();
    applyPersistentSettingsToStore({
      ...baseSettings,
      language: "ja",
    });

    expect(useAppStore.getState().language).toBe("ja");
  });
});

describe("git commit message profile settings", () => {
  const originalSettings = getPersistentSettingsSnapshot();

  afterEach(() => {
    applyPersistentSettingsToStore(originalSettings);
  });

  it("round-trips profiles and repairs a missing default", () => {
    applyPersistentSettingsToStore({
      ...originalSettings,
      gitCommitMessageProfiles: [
        { id: "custom", name: "Custom", instructions: "One line only" },
      ],
      defaultGitCommitMessageProfileId: "missing",
    });

    expect(getPersistentSettingsSnapshot()).toMatchObject({
      gitCommitMessageProfiles: [
        { id: "custom", name: "Custom", instructions: "One line only" },
      ],
      defaultGitCommitMessageProfileId: "custom",
    });
  });
});

describe("terminal scrollback settings", () => {
  const originalSettings = getPersistentSettingsSnapshot();

  afterEach(() => {
    applyPersistentSettingsToStore(originalSettings);
  });

  it.each([5_000, 20_000, 50_000])("round-trips a selected scrollback size of %i rows", (rows) => {
    applyPersistentSettingsToStore({
      ...originalSettings,
      terminalScrollback: rows,
    });

    expect(getPersistentSettingsSnapshot().terminalScrollback).toBe(rows);
  });

  it("falls back to 10,000 rows for unsupported values", () => {
    applyPersistentSettingsToStore({
      ...originalSettings,
      terminalScrollback: 12_345,
    });

    expect(getPersistentSettingsSnapshot().terminalScrollback).toBe(10_000);
  });
});

describe("git diff tab previews", () => {
  const createDiff = (path: string) => ({
    path,
    name: path.split("/").pop() ?? path,
    staged: false,
    hunkActionsAvailable: true,
    originalContent: "before",
    modifiedContent: "after",
    originalLabel: "HEAD",
    modifiedLabel: "Working Tree",
    isBinary: false,
  });

  it("releases replaced preview bodies and every document after closing all tabs", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/memory-test";
    store.setState({ currentProject: { path: projectPath, name: "memory-test" },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() } });
    const pinned = store.getState().openGitDiffTab(createDiff("pinned.ts"));
    for (let index = 0; index < 100; index++) {
      const id = store.getState().openGitDiffTab({ ...createDiff(`file-${index}.ts`),
        originalContent: `before ${index}`, modifiedContent: `after ${index}`,
        originalImage: `data:image/png;base64,${index}`,
      }, { preview: true });
      expect(Object.keys(store.getState().gitDiffDocuments).sort()).toEqual([pinned!, id!].sort());
    }
    for (const id of store.getState().openTabs) store.getState().closeTab(id);
    expect(store.getState().openTabs).toEqual([]);
    expect(store.getState().gitDiffDocuments).toEqual({});
  });

  it("preserves a preview body while another pane still references it", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/memory-test";
    store.setState({ currentProject: { path: projectPath, name: "memory-test" },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() } });
    const first = store.getState().openGitDiffTab(createDiff("shared.ts"), { preview: true })!;
    const originalPane = store.getState().activePaneId!;
    store.getState().splitTab(first, "right", originalPane, "copy");
    const next = store.getState().openGitDiffTab(createDiff("next.ts"), { preview: true })!;
    expect(store.getState().gitDiffDocuments[first]).toBeDefined();
    expect(store.getState().panesById[originalPane].tabIds).toContain(first);
    store.getState().closeTab(first, originalPane);
    expect(store.getState().gitDiffDocuments[first]).toBeUndefined();
    expect(store.getState().gitDiffDocuments[next]).toBeDefined();
    store.getState().closeTab(next);
    expect(store.getState().gitDiffDocuments).toEqual({});
  });

  it("reuses one preview tab when different changed files are single-clicked", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    });

    const firstId = store.getState().openGitDiffTab(createDiff("src/one.ts"), { preview: true });
    const secondId = store.getState().openGitDiffTab(createDiff("src/two.ts"), { preview: true });
    const state = store.getState();

    expect(state.openTabs).toEqual([secondId]);
    expect(state.tabsById[firstId!]).toBeUndefined();
    expect(state.tabsById[secondId!]).toMatchObject({
      title: "two.ts (工作树)",
      preview: true,
    });
  });

  it("keeps a double-clicked diff and uses a new preview for the next single click", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    });

    const pinnedId = store.getState().openGitDiffTab(createDiff("src/one.ts"), { preview: false });
    const previewId = store.getState().openGitDiffTab(createDiff("src/two.ts"), { preview: true });
    const state = store.getState();

    expect(state.openTabs).toEqual([pinnedId, previewId]);
    expect(state.tabsById[pinnedId!].preview).toBe(false);
    expect(state.tabsById[previewId!].preview).toBe(true);
  });

  it("reuses one preview tab across files selected from the commit graph", () => {
    const store = createAppStore();
    const projectPath = "D:/workspace/demo";
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    });

    const firstId = store.getState().openGitDiffTab({
      ...createDiff("src/one.ts"),
      revision: "1111111111111111111111111111111111111111",
    }, { preview: true });
    const secondId = store.getState().openGitDiffTab({
      ...createDiff("src/two.ts"),
      revision: "2222222222222222222222222222222222222222",
    }, { preview: true });
    const reopenedId = store.getState().openGitDiffTab({
      ...createDiff("src/two.ts"),
      revision: "2222222222222222222222222222222222222222",
    }, { preview: true });
    const state = store.getState();

    expect(reopenedId).toBe(secondId);
    expect(state.openTabs).toEqual([secondId]);
    expect(state.tabsById[firstId!]).toBeUndefined();
    expect(state.tabsById[secondId!]).toMatchObject({
      title: "two.ts (工作树)",
      preview: true,
    });
  });
});

describe("editor typography persistence", () => {
  const originalEditorFontSize = useAppStore.getState().editorFontSize;
  const nativeEditorLigatures = useAppStore.getState().nativeEditorLigatures;

  afterEach(() => {
    useAppStore.setState({ editorFontSize: originalEditorFontSize, nativeEditorLigatures });
  });

  it("persists editor font size independently from terminal font size", () => {
    const baseSettings = getPersistentSettingsSnapshot();
    applyPersistentSettingsToStore({
      ...baseSettings,
      editorFontSize: 16,
      nativeEditorLigatures: true,
      terminalFontSize: 12,
    });

    const state = useAppStore.getState();
    expect(state.editorFontSize).toBe(16);
    expect(getPersistentSettingsSnapshot().nativeEditorLigatures).toBe(true);
    expect(state.terminalFontSize).toBe(12);
  });
});

describe("ASR region persistence", () => {
  const originalAsrRegion = useAppStore.getState().asrRegion;

  afterEach(() => {
    useAppStore.setState({ asrRegion: originalAsrRegion });
  });

  it("round-trips a supported region through persistent settings", () => {
    const baseSettings = getPersistentSettingsSnapshot();
    applyPersistentSettingsToStore({
      ...baseSettings,
      asrRegion: "singapore",
    });

    expect(useAppStore.getState().asrRegion).toBe("singapore");
    expect(getPersistentSettingsSnapshot().asrRegion).toBe("singapore");
  });

  it("falls back to Beijing for an invalid or missing persisted region", () => {
    const baseSettings = getPersistentSettingsSnapshot();
    applyPersistentSettingsToStore({
      ...baseSettings,
      asrRegion: "unsupported",
    });

    expect(useAppStore.getState().asrRegion).toBe("beijing");
  });
});

it("round-trips voice cleanup model and switch through persistent settings", () => {
  const previous = getPersistentSettingsSnapshot();
  try {
    applyPersistentSettingsToStore({
      ...previous,
      asrModel: "qwen3-asr-flash",
      voicePolishEnabled: false,
      voicePolishApiKey: "polish-test-key",
      voicePolishModel: "deepseek-v4-pro",
      voicePolishStyle: "structured",
      voicePolishInstructions: "中文使用简体，其他语言保持原样。",
    });
    expect(useAppStore.getState().voicePolishEnabled).toBe(false);
    expect(getPersistentSettingsSnapshot().voicePolishModel).toBe("deepseek-v4-pro");
    expect(getPersistentSettingsSnapshot().voicePolishApiKey).toBe("polish-test-key");
    expect(getPersistentSettingsSnapshot().voicePolishStyle).toBe("structured");
    expect(getPersistentSettingsSnapshot().voicePolishInstructions).toBe("中文使用简体，其他语言保持原样。");
    useAppStore.getState().setAsrModel("mimo-v2.5-asr");
    expect(useAppStore.getState().voicePolishModel).toBe("deepseek-v4-pro");
    applyPersistentSettingsToStore({
      ...previous,
      asrModel: "qwen3-asr-flash",
      voicePolishModel: "qwen-flash",
    });
    expect(useAppStore.getState().voicePolishModel).toBe("deepseek-flash");
  } finally {
    applyPersistentSettingsToStore(previous);
  }
});

it("restores independent cleanup credentials and presets through Zustand persistence", () => {
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); },
  };
  const first = createAppStore(storage);
  first.getState().setVoicePolishApiKey("test-only-credential");
  first.getState().setVoicePolishModel("deepseek-v4-pro");
  first.getState().setVoicePolishEnabled(false);
  first.getState().setVoicePolishStyle("continuous");
  first.getState().setVoicePolishInstructions("中文使用简体。\n保留 API 名称。");
  const restored = createAppStore(storage).getState();
  expect(restored.voicePolishApiKey).toBe("test-only-credential");
  expect(restored.voicePolishModel).toBe("deepseek-v4-pro");
  expect(restored.voicePolishEnabled).toBe(false);
  expect(restored.voicePolishStyle).toBe("continuous");
  expect(restored.voicePolishInstructions).toBe("中文使用简体。\n保留 API 名称。");
  const second = createAppStore(storage);
  second.getState().setVoicePolishInstructions("");
  expect(createAppStore(storage).getState().voicePolishInstructions).toBe("");
  expect(restored.asrApiKey).toBe("");
});

it.each(["deepseek", "dashscope", "mimo"])("isolates the legacy %s cleanup key during migration", (provider) => {
  const values = new Map<string, string>([["krosna-settings", JSON.stringify({
    version: 5,
    state: { voicePolishProvider: provider, voicePolishAuthMode: "api", voicePolishRegion: "beijing",
      voicePolishModel: provider === "deepseek" ? "deepseek-v4-pro" : "qwen-plus",
      voicePolishApiKey: "test-only-credential", voicePolishStyle: "structured" },
  })]]);
  const store = createAppStore({
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => { values.set(key, value); },
    removeItem: (key) => { values.delete(key); },
  });
  expect(store.getState().voicePolishApiKey).toBe(provider === "deepseek" ? "test-only-credential" : "");
  expect(store.getState().voicePolishModel).toBe(provider === "deepseek" ? "deepseek-v4-pro" : "deepseek-flash");
  expect(store.getState().voicePolishStyle).toBe("structured");
  expect(JSON.parse(values.get("krosna-settings") ?? "{}").state).not.toHaveProperty("voicePolishProvider");
});

it("migrates the four former styles from v4 while preserving cleanup credentials", () => {
  for (const [previous, expected] of [
    ["faithful", "continuous"], ["clear", "paragraphs"],
    ["academic", "paragraphs"], ["casual", "paragraphs"],
  ]) {
    const values = new Map<string, string>([["krosna-settings", JSON.stringify({
      version: 4,
      state: { voicePolishStyle: previous, voicePolishApiKey: "test-only-credential" },
    })]]);
    const store = createAppStore({
      getItem: (key) => values.get(key) ?? null,
      setItem: (key, value) => { values.set(key, value); },
      removeItem: (key) => { values.delete(key); },
    });
    expect(store.getState().voicePolishStyle).toBe(expected);
    expect(store.getState().voicePolishApiKey).toBe("test-only-credential");
    expect(JSON.parse(values.get("krosna-settings") ?? "{}").version).toBe(6);
  }
});

it("retires saved custom voice prompts when migrating local settings", () => {
  const values = new Map<string, string>([["krosna-settings", JSON.stringify({
    state: { voicePolishStyle: "custom", voicePolishCustomPrompt: "obsolete instructions" },
    version: 3,
  })]]);
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); },
  };
  const restored = createAppStore(storage).getState();
  expect(restored.voicePolishStyle).toBe("paragraphs");
  expect(restored.voicePolishInstructions).toBe("");
  const persisted = JSON.parse(values.get("krosna-settings") ?? "{}") as {
    version?: number;
    state?: { voicePolishCustomPrompt?: string };
  };
  expect(persisted.version).toBe(6);
  expect(persisted.state?.voicePolishCustomPrompt).toBeUndefined();
});

it("persistent settings normalize network proxy values", () => {
  const original = getPersistentSettingsSnapshot();
  try {
    applyPersistentSettingsToStore({
      ...original,
      networkProxyMode: "custom",
      networkCustomProxyUrl: "  http://127.0.0.1:7897  ",
      networkNoProxy: "example.test",
    });
    expect(getPersistentSettingsSnapshot()).toMatchObject({
      networkProxyMode: "custom",
      networkCustomProxyUrl: "http://127.0.0.1:7897",
      networkNoProxy: "example.test,localhost,127.0.0.1,::1",
    });
  } finally {
    applyPersistentSettingsToStore(original);
  }
});

describe("git automatic fetch settings", () => {
  it("defaults old settings to enabled and preserves an explicit opt-out and interval", () => {
    const original = getPersistentSettingsSnapshot();
    try {
      useAppStore.getState().setGitAutoFetch(true, 20);
      const saved = getPersistentSettingsSnapshot();
      expect(saved.gitAutoFetch).toBe(true);
      expect(saved.gitAutoFetchIntervalMinutes).toBe(20);
      applyPersistentSettingsToStore(saved);
      expect(useAppStore.getState().gitAutoFetchIntervalMinutes).toBe(20);
      useAppStore.getState().setGitAutoFetch(false);
      const disabled = getPersistentSettingsSnapshot();
      expect(disabled.gitAutoFetch).toBe(false);
      applyPersistentSettingsToStore(disabled);
      expect(useAppStore.getState().gitAutoFetch).toBe(false);
      expect(useAppStore.getState().gitAutoFetchIntervalMinutes).toBe(20);
      const legacy = { ...saved } as Partial<typeof saved>;
      delete legacy.gitAutoFetch; delete legacy.gitAutoFetchIntervalMinutes;
      applyPersistentSettingsToStore(legacy as typeof saved);
      expect(useAppStore.getState().gitAutoFetch).toBe(true);
      expect(useAppStore.getState().gitAutoFetchIntervalMinutes).toBe(5);
    } finally { applyPersistentSettingsToStore(original); }
  });
});

it("updates agent defaults atomically and round trips effort through SQLite snapshots", () => {
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); },
  };
  const store = createAppStore(storage);
  const defaults = {
    claude: { skipPermissions: true, effort: "max" },
    codex: { yolo: true, approvalMode: "on-request", sandboxMode: "read-only", effort: "high" },
    antigravity: { dangerouslySkipPermissions: true, sandbox: true, mode: "plan" },
    qoder: { permissionMode: "bypass_permissions" },
  } as const;
  let updates = 0;
  const unsubscribe = store.subscribe(() => { updates++; });
  store.getState().setAllAgentPermissionDefaults(defaults);
  unsubscribe();
  expect(updates).toBe(1);
  expect(store.getState().agentPermissionDefaults).toEqual(defaults);
  const previous = getPersistentSettingsSnapshot();
  try {
    applyPersistentSettingsToStore({ ...previous, agentPermissionDefaults: defaults });
    expect(getPersistentSettingsSnapshot().agentPermissionDefaults).toEqual(defaults);
    applyPersistentSettingsToStore({ ...previous, agentPermissionDefaults: {
      claude: { skipPermissions: false },
      codex: { yolo: false, approvalMode: "on-request", sandboxMode: "workspace-write" },
    } });
    expect(useAppStore.getState().agentPermissionDefaults.claude?.effort).toBe("inherit");
    expect(useAppStore.getState().agentPermissionDefaults.codex?.effort).toBe("inherit");
  } finally {
    applyPersistentSettingsToStore(previous);
  }
});

describe("file tab previews", () => {
  const setupProjectStore = (projectPath = "D:/workspace/demo") => {
    const store = createAppStore();
    store.setState({
      currentProject: { path: projectPath, name: "demo" },
      projectWorkspaces: { [projectPath]: createDefaultWorkspace() },
    });
    return { store, projectPath };
  };

  it("promotes a preview tab on non-preview open and never downgrades a pinned tab on preview open", () => {
    const { store, projectPath } = setupProjectStore();
    const firstId = store.getState().openFileTab(`${projectPath}/src/a.ts`, { preview: true })!;
    expect(store.getState().tabsById[firstId].preview).toBe(true);

    store.getState().openFileTab(`${projectPath}/src/a.ts`, { preview: false });
    expect(store.getState().tabsById[firstId].preview).toBe(false);

    const secondId = store.getState().openFileTab(`${projectPath}/src/b.ts`, { preview: true })!;
    expect(store.getState().tabsById[secondId].preview).toBe(true);

    // Single-clicking an already pinned tab must keep it pinned and preserve the other preview tab
    store.getState().openFileTab(`${projectPath}/src/a.ts`, { preview: true });
    expect(store.getState().tabsById[firstId].preview).toBe(false);
    expect(store.getState().tabsById[secondId].preview).toBe(true);
    expect(store.getState().openTabs).toEqual([firstId, secondId]);
  });

  it("cleans up pane.history when replacing a preview tab", () => {
    const { store, projectPath } = setupProjectStore();
    const firstId = store.getState().openFileTab(`${projectPath}/src/one.ts`, { preview: true })!;
    const secondId = store.getState().openFileTab(`${projectPath}/src/two.ts`, { preview: true })!;
    const pane = store.getState().panesById[store.getState().activePaneId!];

    expect(pane.tabIds).toEqual([secondId]);
    expect(pane.history).toEqual([secondId]);
    expect(pane.history).not.toContain(firstId);
    expect(store.getState().tabsById[firstId]).toBeUndefined();
  });

  it("preserves a preview tab in tabsById while another split pane still references it", () => {
    const { store, projectPath } = setupProjectStore();
    const sharedId = store.getState().openFileTab(`${projectPath}/src/shared.ts`, { preview: true })!;
    const originalPaneId = store.getState().activePaneId!;
    store.getState().splitTab(sharedId, "right", originalPaneId, "copy");
    const splitPaneId = store.getState().activePaneId!;
    expect(splitPaneId).not.toBe(originalPaneId);

    const nextId = store.getState().openFileTab(`${projectPath}/src/next.ts`, { preview: true })!;
    const state = store.getState();

    expect(state.tabsById[sharedId]).toBeDefined();
    expect(state.panesById[originalPaneId].tabIds).toContain(sharedId);
    expect(state.panesById[splitPaneId].tabIds).toEqual([nextId]);
    expect(state.panesById[splitPaneId].history).toEqual([nextId]);

    store.getState().closeTab(sharedId, originalPaneId);
    expect(store.getState().tabsById[sharedId]).toBeUndefined();
  });

  it("auto-pins a preview tab when it becomes dirty and keeps it pinned after saving", () => {
    const { store, projectPath } = setupProjectStore();
    const previewId = store.getState().openFileTab(`${projectPath}/src/draft.ts`, { preview: true })!;
    expect(store.getState().tabsById[previewId].preview).toBe(true);

    store.getState().setTabDirty(previewId, true);
    expect(store.getState().tabsById[previewId]).toMatchObject({
      dirty: true,
      preview: false,
    });

    store.getState().setTabDirty(previewId, false);
    expect(store.getState().tabsById[previewId]).toMatchObject({
      dirty: false,
      preview: false,
    });

    const nextPreviewId = store.getState().openFileTab(`${projectPath}/src/other.ts`, { preview: true })!;
    expect(store.getState().openTabs).toEqual([previewId, nextPreviewId]);
  });
});
