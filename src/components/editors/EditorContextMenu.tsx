import { cloneElement, useEffect, useRef, useState, type HTMLAttributes, type ReactElement } from "react";
import { Dropdown, message, type MenuProps } from "antd";
import { EditorView } from "@codemirror/view";
import { redo, redoDepth, selectAll, undo, undoDepth } from "@codemirror/commands";
import { gotoLine, openSearchPanel } from "@codemirror/search";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/store";
import { inspectAgentClis } from "@/lib/api";
import { openAuxiliaryQuestion } from "@/lib/auxiliaryDock";
import { buildFileSideQuestionPrompt, sanitizeTerminalSelection, type SideQuestionContext } from "@/lib/sideQuestion";
import { SideQuestionComposer } from "@/components/SideQuestionComposer";
import { AgentIcon } from "@/components/AgentIcon";
import type { AgentCliInfo } from "@/types";

type FileContext = Extract<SideQuestionContext, { kind: "file" }>;

export function selectedContext(view: EditorView, filePath: string): FileContext | null {
  const { doc, selection } = view.state;
  const { from, to, empty } = selection.main;
  if (empty) return null;
  return {
    kind: "file", filePath,
    startLine: doc.lineAt(from).number,
    endLine: doc.lineAt(to - 1).number,
    selection: sanitizeTerminalSelection(doc.sliceString(from, to)),
  };
}

export async function editorClipboard(view: EditorView, action: "copy" | "cut" | "paste") {
  const { doc, selection, readOnly } = view.state;
  if (readOnly && action !== "copy") return;
  let insert = "";
  if (action === "paste") {
    insert = await navigator.clipboard.readText();
    if (!insert) return;
  } else {
    const selected = selection.ranges.filter((range) => !range.empty);
    if (!selected.length) return;
    await navigator.clipboard.writeText(selected.map(({ from, to }) => doc.sliceString(from, to)).join("\n"));
    if (action === "copy") return;
  }
  // Clipboard permission prompts can outlive the tab, selection, or editable state.
  if (!view.dom.isConnected || view.state.readOnly || doc !== view.state.doc || !selection.eq(view.state.selection)) return;
  view.dispatch({
    ...view.state.replaceSelection(insert),
    userEvent: action === "cut" ? "delete.cut" : "input.paste",
    scrollIntoView: true,
  });
}

interface Props {
  children: ReactElement<HTMLAttributes<HTMLElement>>;
  filePath?: string;
  onSave?: () => void;
  onWrap?: (view: EditorView) => void;
}

export function EditorContextMenu({ children, filePath, onSave, onWrap }: Props) {
  const { t } = useTranslation();
  const projectPath = useAppStore((s) => s.currentProject?.path);
  const target = useRef<EditorView | null>(null);
  const [view, setView] = useState<EditorView | null>(null);
  const [agents, setAgents] = useState<AgentCliInfo[]>([]);
  const [draft, setDraft] = useState<{ context: FileContext; agent: AgentCliInfo; projectPath: string } | null>(null);
  const [question, setQuestion] = useState("");
  const submitting = useRef(false);
  const state = view?.state;
  const editable = !!state && !state.readOnly;
  const selected = state?.selection.ranges.some((range) => !range.empty);
  const canAsk = !!(state && !state.selection.main.empty && filePath && projectPath);

  useEffect(() => {
    if (!canAsk) return;
    let disposed = false;
    void inspectAgentClis().then((items) => {
      if (!disposed) setAgents(items.filter((agent) => agent.installed));
    }).catch((error) => console.warn("Could not list installed agents", error));
    return () => { disposed = true; };
  }, [canAsk]);

  const items: MenuProps["items"] = [];
  const item = (key: string, extra: string, disabled = false, label = t("editorContextMenu." + key)) =>
    items.push({ key, extra, disabled, label });
  if (editable) {
    item("undo", "Ctrl+Z", !undoDepth(state));
    item("redo", "Ctrl+Y", !redoDepth(state));
    items.push({ type: "divider" });
    item("cut", "Ctrl+X", !selected);
  }
  item("copy", "Ctrl+C", !selected);
  if (editable) item("paste", "Ctrl+V");
  item("selectAll", "Ctrl+A", !state?.doc.length);
  items.push({ type: "divider" });
  item("find", "Ctrl+F", false, t("fileTabs.markdownSearch.Find"));
  item("jump", "Ctrl+G", false, t("fileTabs.markdownSearch.Go to line"));
  if (onWrap) item("wrap", "Alt+Z", false, t("bottomRunner.wordWrap"));
  if (editable) item("save", "Ctrl+S", !onSave);
  if (filePath && projectPath) {
    items.push({ type: "divider" }, {
      key: "agents", label: t("terminal.askInSidebar"), disabled: !canAsk || !agents.length,
      children: agents.map((agent) => ({
        key: "ask:" + agent.id, label: agent.name, icon: <AgentIcon agentId={agent.id} size={15} />,
      })),
    });
  }

  function run({ key }: { key: string }) {
    const editor = target.current;
    setView(null);
    if (!editor?.dom.isConnected) return;
    if (key.startsWith("ask:") && projectPath && filePath) {
      const agent = agents.find((candidate) => candidate.id === key.slice(4));
      const context = selectedContext(editor, filePath);
      if (agent && context?.selection.text) {
        submitting.current = false;
        setQuestion("");
        setDraft({ agent, projectPath, context });
      }
      return;
    }
    editor.focus();
    switch (key) {
      case "copy": case "paste": case "cut":
        void editorClipboard(editor, key).catch((error) => message.error(String(error)));
        break;
      case "undo": undo(editor); break;
      case "redo": redo(editor); break;
      case "selectAll": selectAll(editor); break;
      case "find": openSearchPanel(editor); break;
      case "jump": gotoLine(editor); break;
      case "wrap": onWrap?.(editor); break;
      case "save": if (!editor.state.readOnly) onSave?.(); break;
    }
  }

  return (
    <>
      <Dropdown
        trigger={["contextMenu"]}
        open={!!view}
        onOpenChange={(open) => setView(open ? target.current : null)}
        menu={{ items, onClick: run }}
      >
        {cloneElement(children, {
          onContextMenuCapture(event) {
            const element = event.target;
            target.current = element instanceof HTMLElement && element.closest(".cm-scroller")
              ? EditorView.findFromDOM(element) : null;
          },
        })}
      </Dropdown>
      {draft && (
        <SideQuestionComposer
          open
          agent={draft.agent}
          context={draft.context}
          question={question}
          onQuestionChange={setQuestion}
          onCancel={() => setDraft(null)}
          onSubmit={() => {
            if (submitting.current || !question.trim()) return;
            submitting.current = true;
            openAuxiliaryQuestion({
              projectPath: draft.projectPath, agent: draft.agent, question: question.trim(),
              prompt: buildFileSideQuestionPrompt({ ...draft, question }),
            });
            setDraft(null);
          }}
        />
      )}
    </>
  );
}
