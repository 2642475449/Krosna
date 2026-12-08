import { Annotation, EditorSelection, EditorState, StateEffect, StateField, Transaction } from "@codemirror/state";
import { invertedEffects } from "@codemirror/commands";
import { findTextChange, lineBreakPattern } from "./markdownLiveHelpers";

export const externalSyncAnnotation = Annotation.define<string>();
const restoreBreak = StateEffect.define<{ pos: number; ending: string }>({
  map: (value, mapping) => ({ ...value, pos: mapping.mapPos(value.pos, 1) }),
});

const endings = StateField.define<readonly string[]>({
  create: () => [],
  update(previous, tr) {
    const external = tr.annotation(externalSyncAnnotation);
    if (external !== undefined) return external.match(lineBreakPattern) ?? [];
    if (!tr.docChanged) return previous;
    const next: string[] = [];
    let cursor = 0;
    const append = (end: number) => {
      while (cursor < end) next.push(previous[cursor++]);
    };
    tr.changes.iterChanges((from, to, _start, _end, inserted) => {
      const first = tr.startState.doc.lineAt(from).number - 1;
      const last = tr.startState.doc.lineAt(to).number - 1;
      append(first);
      for (let i = 0; i < inserted.lines - 1; i++) {
        next.push(previous[Math.min(first + i, last)] ?? previous[first - 1] ?? "\n");
      }
      cursor = last;
    });
    append(previous.length);
    for (const effect of tr.effects) {
      if (effect.is(restoreBreak) && effect.value.pos < tr.newDoc.length) {
        const line = tr.newDoc.lineAt(effect.value.pos);
        if (line.to === effect.value.pos) next[line.number - 1] = effect.value.ending;
      }
    }
    return next;
  },
});

export function sourceExtensions(source: string) {
  return [
    endings.init(() => source.match(lineBreakPattern) ?? []),
    invertedEffects.of(tr => {
      const effects: StateEffect<unknown>[] = [];
      tr.changes.iterChangedRanges((from, to) => {
        const doc = tr.startState.doc;
        const original = tr.startState.field(endings);
        for (let line = doc.lineAt(from).number; line < doc.lineAt(to).number; line++) {
          effects.push(restoreBreak.of({ pos: doc.line(line).to, ending: original[line - 1] }));
        }
      });
      return effects;
    }),
  ];
}

export function fileSource(state: EditorState) {
  const breaks = state.field(endings);
  const parts: string[] = [];
  let index = 0;
  for (const line of state.doc.iterLines()) parts.push(line, breaks[index++] ?? "");
  return parts.join("");
}

export function syncFileSource(state: EditorState, value: string) {
  const normalized = value.replace(lineBreakPattern, "\n");
  const before = state.doc.toString();
  const annotations = [externalSyncAnnotation.of(value), Transaction.addToHistory.of(false)];
  if (before === normalized) return { annotations };
  const patch = findTextChange(before, normalized);
  const changes = state.changes(patch);
  const mapPosition = (pos: number) => pos >= patch.from && pos < patch.to
    ? Math.min(pos, patch.from + patch.insert.length) : changes.mapPos(pos, 1);
  const selection = EditorSelection.create(state.selection.ranges.map(range =>
    EditorSelection.range(mapPosition(range.anchor), mapPosition(range.head))
  ), state.selection.mainIndex);
  return { changes, selection, annotations };
}
