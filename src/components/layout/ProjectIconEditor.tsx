import { CheckOutlined, ExclamationCircleOutlined, PictureOutlined, UndoOutlined } from "@ant-design/icons";
import { Button, Modal, Switch } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { projectPathKey } from "@/lib/openProjects";
import { PROJECT_ICON_COLORS, isProjectIconEmoji } from "@/lib/projectIcons";
import { useProjectIconsStore } from "@/store/slices/projectIcons";
import { ProjectIconGlyph } from "./ProjectIcon";

type IconEditorTab = "default" | "image";

export function ProjectIconEditor({ onClosed }: { onClosed?: () => void }) {
  const { t } = useTranslation();
  const editor = useProjectIconsStore((state) => state.editor);
  const detected = useProjectIconsStore((state) =>
    editor ? state.icons[projectPathKey(editor.project.path)]?.src : null,
  );
  const update = useProjectIconsStore((state) => state.setEditorDraft);
  const close = useProjectIconsStore((state) => state.setEditorClosed);
  const save = useProjectIconsStore((state) => state.setEditorSaved);
  const upload = useProjectIconsStore((state) => state.setEditorImage);
  const [preferAuto, setPreferAuto] = useState(true);

  const editorPath = editor?.project.path ?? null;
  const editorLoaded = editor?.loaded ?? false;
  const editorMode = editor?.draft.mode ?? null;

  useEffect(() => {
    if (!editorPath || !editorLoaded) return;
    setPreferAuto(editorMode !== "initials");
  }, [editorPath, editorLoaded]);

  const busy = !!editor && (editor.saving || editor.importing || editor.loading || !editor.loaded);
  const invalid = !!editor && (
    (editor.draft.mode === "emoji" && !isProjectIconEmoji(editor.draft.emoji ?? ""))
    || (editor.draft.mode === "image" && !editor.draft.image)
  );
  const isImageMode = editor?.draft.mode === "image";
  const activeTab: IconEditorTab | null = !editor
    ? null
    : isImageMode
      ? "image"
      : editor.draft.mode === "emoji"
        ? null
        : "default";
  const autoEnabled = editor?.draft.mode === "auto";
  const isCleanAuto = !!editor && editor.draft.mode === "auto" && !editor.draft.emoji && !editor.draft.image;

  const handleSelectTab = (tab: IconEditorTab) => {
    if (tab === "image") {
      update({ mode: "image", emoji: undefined });
      return;
    }
    update({ mode: preferAuto ? "auto" : "initials", emoji: undefined });
  };

  const handleAutoToggle = (checked: boolean) => {
    setPreferAuto(checked);
    update({ mode: checked ? "auto" : "initials", emoji: undefined });
  };

  const handleReset = () => {
    setPreferAuto(true);
    update({ mode: "auto", emoji: undefined, image: undefined });
  };

  const autoDescription = autoEnabled
    ? t(detected ? "projectIcons.autoDetectedHint" : "projectIcons.autoFallbackHint")
    : t("projectIcons.initialsHint");

  return (
    <Modal
      centered
      className="app-project-icon-modal"
      afterClose={onClosed}
      title={t("projectIcons.title")}
      open={!!editor}
      onCancel={close}
      closable={!editor?.saving}
      mask={{ closable: false }}
      keyboard={!editor?.saving}
      width={416}
      footer={
        editor ? (
          <div className="app-project-icon-editor__footer">
            <Button
              type="text"
              className="app-project-icon-editor__reset"
              icon={<UndoOutlined />}
              disabled={busy || isCleanAuto}
              onClick={handleReset}
            >
              {t("projectIcons.reset")}
            </Button>
            <div className="app-project-icon-editor__actions">
              <Button disabled={editor.saving} onClick={close}>
                {t("common.cancel")}
              </Button>
              <Button
                type="primary"
                loading={editor.saving}
                disabled={busy || invalid}
                onClick={() => void save()}
              >
                {t("common.save")}
              </Button>
            </div>
          </div>
        ) : null
      }
    >
      {editor ? (
        <div className="app-project-icon-editor" aria-busy={editor.loading || editor.saving || editor.importing}>
          <div className="app-project-icon-editor__preview">
            <ProjectIconGlyph
              key={editor.project.path}
              name={editor.project.name}
              color={editor.draft.color}
              preference={editor.draft}
              detected={detected}
            />
            <div className="app-project-icon-editor__meta">
              <div className="app-project-icon-editor__name" title={editor.project.name}>
                {editor.project.name}
              </div>
              <div className="app-project-icon-editor__path" title={editor.project.path}>
                {editor.project.path}
              </div>
            </div>
          </div>

          <div className="app-project-icon-editor__modes" role="group" aria-label={t("projectIcons.mode")}>
            <button
              type="button"
              disabled={busy}
              aria-pressed={activeTab === "default"}
              onClick={() => handleSelectTab("default")}
            >
              {t("projectIcons.initials")}
            </button>
            <button
              type="button"
              disabled={busy}
              aria-pressed={activeTab === "image"}
              onClick={() => handleSelectTab("image")}
            >
              {t("projectIcons.image")}
            </button>
          </div>

          {isImageMode ? (
            <div className="app-project-icon-editor__image-panel">
              <Button
                icon={<PictureOutlined />}
                onClick={() => void upload()}
                loading={editor.importing}
                disabled={editor.saving || editor.loading || !editor.loaded}
              >
                {t(editor.draft.image ? "projectIcons.replaceImage" : "projectIcons.chooseImage")}
              </Button>
              <p className="app-project-icon-editor__hint">{t("projectIcons.imageHint")}</p>
            </div>
          ) : (
            <div className="app-project-icon-editor__default-panel">
              <div className="app-project-icon-editor__toggle-row">
                <div className="app-project-icon-editor__toggle-copy">
                  <label htmlFor="app-project-icon-auto-toggle" className="app-project-icon-editor__toggle-label">
                    {t("projectIcons.autoLogoLabel")}
                  </label>
                  <p className="app-project-icon-editor__hint">{autoDescription}</p>
                </div>
                <Switch
                  id="app-project-icon-auto-toggle"
                  size="small"
                  checked={autoEnabled}
                  disabled={busy}
                  onChange={handleAutoToggle}
                />
              </div>

              <div className="app-project-icon-editor__color-section">
                <p id="app-project-icon-colors-label" className="app-project-icon-editor__section-label">
                  {t(autoEnabled ? "projectIcons.fallbackColor" : "projectIcons.color")}
                </p>
                <div className="app-project-icon-editor__colors" role="group" aria-labelledby="app-project-icon-colors-label">
                  {PROJECT_ICON_COLORS.map((color, index) => (
                    <button
                      key={color}
                      type="button"
                      className={`app-project-icon-editor__color app-project-icon--swatch-${index}`}
                      aria-label={t(`projectIcons.colors.${color}`)}
                      title={t(`projectIcons.colors.${color}`)}
                      aria-pressed={editor.draft.color === index}
                      disabled={busy}
                      onClick={() => update({ color: index })}
                    >
                      {editor.draft.color === index ? <CheckOutlined aria-hidden="true" /> : null}
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}

          {editor.error ? (
            <div role="alert" className="app-project-icon-editor__error">
              <ExclamationCircleOutlined className="app-project-icon-editor__error-icon" aria-hidden="true" />
              <span>{editor.error}</span>
            </div>
          ) : null}
        </div>
      ) : null}
    </Modal>
  );
}
