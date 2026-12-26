// Pieces of the page. Whatever comes from somewhere else goes in as text, never as HTML.

export function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === false) continue;
    if (name.startsWith('on')) node.addEventListener(name.slice(2), value);
    else node.setAttribute(name, value === true ? '' : value);
  }
  node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}

export const count = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`;

const unescaped = (text) => text.replace(/\\([!-/:-@[-`{-~])/g, '$1');

function table(lines) {
  const cells = (line) => line.replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((cell) => unescaped(cell.trim()));
  const [head, , ...rows] = lines;
  return el(
    'div',
    { class: 'wide' },
    el(
      'table',
      {},
      el('thead', {}, el('tr', {}, cells(head).map((cell) => el('th', {}, cell)))),
      el('tbody', {}, rows.map((row) => el('tr', {}, cells(row).map((cell) => el('td', {}, cell))))),
    ),
  );
}

/** Markdown as somebody can read it before it is a finding: paragraphs, lists and tables. The rest of it stays as it was typed. */
export function preview(markdown) {
  return markdown
    .trim()
    .split(/\n\s*\n/)
    .map((block) => {
      const lines = block.split('\n').map((line) => line.trim());
      if (lines.length > 1 && lines[0].startsWith('|') && /^\|[\s:|-]+\|$/.test(lines[1])) return table(lines);
      if (lines.every((line) => line.startsWith('- '))) return el('ul', {}, lines.map((line) => el('li', {}, unescaped(line.slice(2)).replace(/^<(.+)>$/, '$1'))));
      const heading = /^\*\*([^*]+)\*\*$/.exec(block.trim());
      return el('p', {}, heading ? el('strong', {}, unescaped(heading[1])) : unescaped(lines.join('\n')));
    });
}
