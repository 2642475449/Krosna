import { beforeAll, expect, it } from "vitest";
import { getTextmateHighlighter, textmateTokenScope } from "./textmate";

let highlighter: Awaited<ReturnType<typeof getTextmateHighlighter>>;
beforeAll(async () => { highlighter = await getTextmateHighlighter(); }, 30000);

it("bundles Java and component grammars without remote loaders", () => {
  expect(highlighter.getLoadedLanguages()).toEqual(expect.arrayContaining(["java", "tsx", "vue", "rust", "python"]));
});
it("distinguishes Java annotations, methods and strings", () => {
  const grammar = highlighter.getLanguage("java");
  const scopes = (line: string) => grammar.tokenizeLine(line, null).tokens.map((token) => textmateTokenScope(token.scopes));
  expect(scopes('@Autowired')).toContain("annotation");
  expect(scopes('public void saveRecord() {')).toContain("function");
  expect(scopes('String value = "hello";')).toContain("string");
});
it("recognizes TSX tags and attributes", () => {
  const result = highlighter.getLanguage("tsx").tokenizeLine('const view = <button title="Save">Save</button>;', null);
  expect(result.tokens.some((token) => textmateTokenScope(token.scopes) === "annotation")).toBe(true);
  expect(result.tokens.some((token) => textmateTokenScope(token.scopes) === "string")).toBe(true);
});
