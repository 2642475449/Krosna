import { readFileSync } from "node:fs";
import { expect, it, vi } from "vitest";
import { getMonacoLanguage } from "./monaco";

vi.mock("./monacoRuntime", () => ({
  languages: {
    getLanguages: () => [
      { id: "javascript", extensions: [".js", ".mjs", ".cjs", ".jsx"] },
      { id: "typescript", extensions: [".ts", ".mts", ".cts", ".tsx"] },
      { id: "markdown", extensions: [".md", ".markdown"] },
      { id: "bat", extensions: [".bat", ".cmd"] },
      { id: "c", extensions: [".c", ".h"] },
      { id: "dockerfile", filenames: ["Dockerfile"] },
      { id: "ini", filenames: [".editorconfig"], extensions: [".properties"] },
    ],
  },
}));

it.each([
  ["public/vendor/ppt/frame-cache.mjs", "javascript"],
  ["project/config.CJS", "javascript"],
  ["project/vite.config.mts", "typescript"],
  ["project/config.cts", "typescript"],
  ["project/Component.jsx", "jsx"],
  ["project/Component.tsx", "tsx"],
  ["project/README.markdown", "markdown"],
  ["project/build.cmd", "bat"],
  ["project/Cargo.toml", "toml"],
  ["project/Widget.cs", "csharp"],
  ["project/App.vue", "vue"],
  ["project/include.h", "cpp"],
  ["project/.editorconfig", "ini"],
  ["project/.gitignore", "shell"],
  ["project/Dockerfile", "dockerfile"],
  ["project/GNUmakefile", "makefile"],
  ["project/README", "plaintext"],
  ["project/notes.tsv", "plaintext"],
])("selects the language for %s", (file, language) => {
  expect(getMonacoLanguage(file)).toBe(language);
});

it("keeps editor interactions and JSON validation with tokenizers instead of compiler services", () => {
  const runtime = readFileSync(new URL("./monacoRuntime.ts", import.meta.url), "utf8");
  const workers = readFileSync(new URL("./monacoWorkers.ts", import.meta.url), "utf8");
  expect(runtime).toContain("editor/editor.all.js");
  expect(runtime).toContain("language/json/monaco.contribution.js");
  for (const language of ["typescript", "html", "css"]) {
    expect(runtime).not.toContain(`language/${language}/monaco.contribution.js`);
    expect(runtime).toContain(`basic-languages/${language}/${language}.contribution.js`);
    expect(workers).not.toContain(`language/${language}/`);
  }
  expect(runtime).not.toContain("editor.main");
  expect(runtime).not.toMatch(/from ["']monaco-editor["']/);
});
