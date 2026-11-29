export function ProjectEntryHighlight({ text, indices }: { text: string; indices?: number[] }) {
  if (!indices?.length) return text;
  const characters = Array.from(text);
  const fragments = [];
  let offset = 0;
  for (let index = 0; index < indices.length; index += 1) {
    const start = indices[index];
    let end = start + 1;
    while (indices[index + 1] === end) {
      index += 1;
      end += 1;
    }
    fragments.push(characters.slice(offset, start).join(""));
    fragments.push(
      <mark className="app-project-entry-match" key={start}>
        {characters.slice(start, end).join("")}
      </mark>,
    );
    offset = end;
  }
  fragments.push(characters.slice(offset).join(""));
  return <>{fragments}</>;
}
