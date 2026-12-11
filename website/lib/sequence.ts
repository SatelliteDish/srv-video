// Draws the sequence diagrams in the docs, which are written in Mermaid's language. Mermaid itself is
// large and needs a browser, and this is all that's used of it. Anything else fails the build.

interface Message { kind: 'message'; from: number; to: number; text: string; reply: boolean }
interface Note { kind: 'note'; over: number; text: string }

const CHAR = 7.3; // Roughly how wide a letter is at this size.
const ROW = 50;
const TOP = 56;
const PADDING = 16;

const escape = (text: string) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');

export function parseSequence(source: string): { names: string[]; steps: (Message | Note)[] } {
  const ids: string[] = [];
  const names: string[] = [];
  const steps: (Message | Note)[] = [];
  const find = (id: string, line: string) => {
    const at = ids.indexOf(id);
    if (at === -1) throw new Error(`Nobody in this diagram is called "${id}": ${line}`);
    return at;
  };
  for (const line of source.split('\n').map((l) => l.trim()).filter(Boolean)) {
    if (line === 'sequenceDiagram') continue;
    const participant = /^participant (\w+) as (.+)$/.exec(line);
    const note = /^Note over (\w+): (.+)$/.exec(line);
    const message = /^(\w+?)(--?)>>(\w+): (.+)$/.exec(line);
    if (participant) { ids.push(participant[1]); names.push(participant[2]); }
    else if (note) steps.push({ kind: 'note', over: find(note[1], line), text: note[2] });
    else if (message) steps.push({ kind: 'message', from: find(message[1], line), reply: message[2] === '--', to: find(message[3], line), text: message[4] });
    else throw new Error(`Diagrams can't have this in them: ${line}`);
  }
  return { names, steps };
}

export function drawSequence(source: string): string {
  const { names, steps } = parseSequence(source);
  const width = (text: string) => text.length * CHAR;

  // Far enough apart for the longest thing said between each two neighbours.
  const gaps = names.slice(1).map((name, i) => Math.max(
    150,
    (width(name) + width(names[i])) / 2 + 60,
    ...steps.flatMap((s) => (s.kind === 'message' && Math.min(s.from, s.to) === i && Math.abs(s.from - s.to) === 1 ? width(s.text) + 32 : [])),
  ));
  // Enough room at the edges for the names and notes there.
  const edge = (who: number) => Math.max(
    width(names[who]) / 2 + PADDING,
    ...steps.flatMap((s) => (s.kind === 'note' && s.over === who ? width(s.text) / 2 + PADDING : [])),
  ) + 2;
  const x = [edge(0)];
  for (const gap of gaps) x.push(x.at(-1)! + gap);
  const total = Math.ceil(x.at(-1)! + edge(names.length - 1));
  const height = TOP + steps.length * ROW + 14;

  const parts = names.map((name, i) => {
    const w = width(name) + PADDING * 2;
    return `<line class="life" x1="${x[i]}" x2="${x[i]}" y1="34" y2="${height}"/><rect class="who" x="${x[i] - w / 2}" y="1" width="${w}" height="33"/><text x="${x[i]}" y="22">${escape(name)}</text>`;
  });
  steps.forEach((step, i) => {
    const y = TOP + i * ROW + 26;
    if (step.kind === 'note') {
      const w = width(step.text) + PADDING * 2;
      parts.push(`<rect class="note" x="${x[step.over] - w / 2}" y="${y - 22}" width="${w}" height="32"/><text x="${x[step.over]}" y="${y - 1}">${escape(step.text)}</text>`);
      return;
    }
    const [from, to] = [x[step.from], x[step.to]];
    const back = to > from ? -1 : 1;
    parts.push(`<text x="${(from + to) / 2}" y="${y - 9}">${escape(step.text)}</text>`
      + `<line class="arrow${step.reply ? ' reply' : ''}" x1="${from}" x2="${to}" y1="${y}" y2="${y}"/>`
      + `<path class="head" d="M${to} ${y}l${back * 9} -4.5v9z"/>`);
  });
  const said = steps.map((s) => (s.kind === 'note' ? `${names[s.over]}: ${s.text}` : `${names[s.from]} to ${names[s.to]}: ${s.text}`)).join('. ');
  return `<svg class="sequence" viewBox="0 0 ${total} ${height}" width="${total}" height="${height}" role="img" aria-label="${escape(said)}">${parts.join('')}</svg>`;
}
