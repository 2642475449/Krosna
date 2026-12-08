import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Dropdown } from "antd";
import { useTranslation } from "react-i18next";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { ImagePreviewModal } from "./MarkdownPreview";
import { formatLabels, type MarkdownFormat } from "./livePreview/markdownLiveHelpers";
import { externalSyncAnnotation, fileSource, sourceExtensions, syncFileSource } from "./livePreview/markdownLiveSource";
import { applyLiveMarkdownFormat, livePreviewExtensions } from "./livePreview/markdownLiveExtensions";
import { livePreviewConfigFacet } from "./livePreview/markdownLiveWidgets";
import { markdownLiveEditorTheme, markdownLiveHighlightStyle } from "./livePreview/markdownLiveTheme";

interface Props {
  value: string;
  filePath: string;
  projectPath: string;
  activeTheme: string;
  readOnly?: boolean;
  onChange: (value: string) => void;
  onSave: () => void;
  onOpenExternalLink: (href: string) => void;
  onOpenProjectPath: (path: string) => void;
  initialScrollTop: number;
  onScroll: (top: number) => void;
}

const searchPhrases = ["Find", "Replace", "next", "previous", "all", "match case", "regexp", "by word", "replace", "replace all",
  "close", "current match", "on line", "replaced match on line $", "replaced $ matches", "Go to line", "go"] as const;

function LiveImageDialog({ src, alt, label, onClose }: { src: string; alt: string; label: string; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);
  return createPortal(
    <dialog ref={dialog} aria-label={alt || label} onCancel={onClose} className="m-0 h-screen w-screen max-h-none max-w-none border-0 bg-transparent p-0">
      <ImagePreviewModal src={src} alt={alt} onClose={onClose} />
    </dialog>, document.body,
  );
}

export default function MarkdownLiveEditor(props: Props) {
  const { t } = useTranslation();
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const latest = useRef(props);
  const lastSource = useRef(props.value);
  const compartment = useMemo(() => new Compartment(), []);
  const [image, setImage] = useState<{ src: string; alt: string } | null>(null);
  useLayoutEffect(() => { latest.current = props; });
  const config = useMemo(() => [
    livePreviewConfigFacet.of({
      filePath: props.filePath, projectPath: props.projectPath,
      dark: (props.activeTheme || document.documentElement.getAttribute("data-theme") || "").startsWith("dark"),
      t, save: () => latest.current.onSave(), openExternal: href => latest.current.onOpenExternalLink(href),
      openProject: path => latest.current.onOpenProjectPath(path), previewImage: (src, alt) => setImage({ src, alt }),
    }),
    EditorState.readOnly.of(!!props.readOnly), EditorView.editable.of(!props.readOnly),
    EditorView.contentAttributes.of({ "aria-label": t("fileTabs.markdownEditor"), spellcheck: "false" }),
    EditorState.phrases.of(Object.fromEntries(searchPhrases.map(phrase => [phrase, t("fileTabs.markdownSearch." + phrase)]))),
  ], [props.activeTheme, props.filePath, props.projectPath, props.readOnly, t]);
  const initialConfig = useRef(config);
  useLayoutEffect(() => { initialConfig.current = config; }, [config]);
  useLayoutEffect(() => {
    if (!host.current) return;
    const source = latest.current.value;
    lastSource.current = source;
    const editor = new EditorView({
      parent: host.current,
      state: EditorState.create({ doc: source, extensions: [
        compartment.of(initialConfig.current), sourceExtensions(source), livePreviewExtensions, markdownLiveEditorTheme, markdownLiveHighlightStyle,
        EditorView.updateListener.of(update => {
          if (!update.docChanged || update.transactions.some(tr => tr.annotation(externalSyncAnnotation) !== undefined)) return;
          const value = fileSource(update.state);
          lastSource.current = value;
          latest.current.onChange(value);
        }),
      ] }),
    });
    view.current = editor;
    const top = latest.current.initialScrollTop;
    const onScroll = () => latest.current.onScroll(editor.scrollDOM.scrollTop);
    editor.scrollDOM.addEventListener("scroll", onScroll);
    if (top) editor.requestMeasure({ read: () => top, write: value => { editor.scrollDOM.scrollTop = value; } });
    return () => {
      editor.scrollDOM.removeEventListener("scroll", onScroll);
      editor.destroy();
      view.current = null;
    };
  }, [compartment, props.filePath, props.projectPath]);
  useLayoutEffect(() => {
    const editor = view.current;
    if (editor && compartment.get(editor.state) !== config) editor.dispatch({ effects: compartment.reconfigure(config) });
  }, [compartment, config]);
  useLayoutEffect(() => {
    const editor = view.current;
    if (editor && lastSource.current !== props.value) {
      lastSource.current = props.value;
      editor.dispatch(syncFileSource(editor.state, props.value));
    }
  }, [props.value]);
  return <>
    <Dropdown trigger={["contextMenu"]} disabled={props.readOnly} menu={{
      items: (Object.keys(formatLabels) as MarkdownFormat[]).map(key => ({ key, label: t("fileTabs." + formatLabels[key]) })),
      onClick: ({ key }) => {
        const editor = view.current;
        if (!editor) return;
        applyLiveMarkdownFormat(key as MarkdownFormat)(editor);
        editor.focus();
      },
    }}>
      <div ref={host} className="app-markdown-live-editor h-full min-h-0" />
    </Dropdown>
    {image && <LiveImageDialog {...image} label={t("fileTabs.markdownViewImage")} onClose={() => setImage(null)} />}
  </>;
}
