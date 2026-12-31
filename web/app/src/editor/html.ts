/** How a browser reads HTML, and what stands where in its text. */
import { parse, type DefaultTreeAdapterMap } from 'parse5';

export type Element = DefaultTreeAdapterMap['element'];
export type TextNode = DefaultTreeAdapterMap['textNode'];
export type Parent = DefaultTreeAdapterMap['parentNode'];
export type Child = DefaultTreeAdapterMap['childNode'];

export const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']);
/** Text in them is no text for people, or the browser puts it somewhere else. */
export const TEXTLESS = new Set([
  ...VOID, 'script', 'style', 'xmp', 'iframe', 'noembed', 'noframes', 'plaintext', 'template', 'html', 'head', 'frameset', 'table', 'tbody', 'thead', 'tfoot', 'tr', 'colgroup',
  'select', 'optgroup', 'datalist', 'ul', 'ol', 'dl', 'picture', 'video', 'audio', 'object',
]);
export const HTML = 'http://www.w3.org/1999/xhtml';
/** Elements of a drawing that show text. */
export const DRAWN_TEXT = new Set(['text', 'tspan', 'title', 'desc']);
export const ROWS = new Set(['table', 'tbody', 'thead', 'tfoot', 'tr']);
/** Spaces and lines in them count. */
export const AS_WRITTEN = new Set(['pre', 'textarea', 'listing']);
export const FIXED = new Set(['html', 'head', 'body']);
/** New elements can stand directly in them. */
const TAKES_IN = ['body', 'div', 'form', 'main', 'section', 'article', 'header', 'footer', 'aside', 'nav', 'fieldset', 'td', 'th', 'li', 'dd', 'blockquote', 'center', 'figure', 'details', 'dialog'];
/** Some elements stand only in certain others. */
const HOMES: Record<string, string[]> = {
  li: ['ul', 'ol', 'menu'], dt: ['dl'], dd: ['dl'], td: ['tr'], th: ['tr'], tr: ['table', 'tbody', 'thead', 'tfoot'],
  tbody: ['table'], thead: ['table'], tfoot: ['table'], caption: ['table'], colgroup: ['table'], legend: ['fieldset'], option: ['select'],
};
/** What can stand in what. */
export class Places {
  constructor(readonly takesIn: string[], readonly homes: Record<string, string[]>) {}
  takes(parent: string, child: string): boolean {
    return Object.hasOwn(this.homes, child) ? this.homes[child].includes(parent) : this.takesIn.includes(parent);
  }
}
/** Of pages and emails. */
export const WEB = new Places(TAKES_IN, HOMES);
/** Of a file: each `section` is a page of it, and everything stands on one. */
export const PAPER = new Places(['section', 'div', 'td', 'th', 'li', 'blockquote'], { ...HOMES, section: ['body'] });
export const CONTROLS = new Set(['input', 'select', 'textarea', 'button', 'output']);
/** Attributes that name ids. */
export const REFERS = new Set(['for', 'form', 'list', 'headers', 'aria-labelledby', 'aria-describedby', 'aria-controls', 'aria-owns', 'aria-errormessage']);

// What HTML takes for a space. JavaScript's \s also has the one that does not break.
export const SPACE = '\\t\\n\\f\\r ';
export const SPACES = new RegExp(`[${SPACE}]+`, 'g');
export const ATTRIBUTE = new RegExp(`[${SPACE}/]*([^${SPACE}/>][^${SPACE}/>=]*)(?:[${SPACE}]*=[${SPACE}]*("[^"]*"|'[^']*'|[^${SPACE}>]*))?`, 'y');

export const isElement = (n: unknown): n is Element => typeof (n as Element).tagName === 'string';
export const isText = (n: { nodeName: string }): n is TextNode => n.nodeName === '#text';
export const read = (html: string) => parse(html, { sourceCodeLocationInfo: true, scriptingEnabled: false });
/** How many elements stand in the text themselves. */
const written = (doc: Parent) => [...elements(doc)].filter((e) => e.sourceCodeLocation?.startTag).length;
export const nameOf = (a: Element['attrs'][number]) => (a.prefix ? `${a.prefix}:${a.name}` : a.name);
export const valueOf = (e: Element, name: string) => e.attrs.find((a) => nameOf(a).toLowerCase() === name)?.value ?? null;
export const inText = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\u00a0/g, '&nbsp;');
export const inQuotes = (text: string) => text.replace(/&/g, '&amp;').replace(/"/g, '&quot;');

/** In the order of the text. Without calling itself: pages can have thousands of elements in each other. */
export function* elements(parent: Parent): Generator<Element> {
  const rest = parent.childNodes.filter(isElement).reverse();
  for (let e = rest.pop(); e; e = rest.pop()) {
    yield e;
    for (let i = e.childNodes.length - 1; i >= 0; i--) {
      const child = e.childNodes[i];
      if (isElement(child)) rest.push(child);
    }
  }
}

/** A page as browsers understand it, without its spaces. */
export function meaning(doc: Parent): string {
  const parts: string[] = [];
  const rest: (Child | string)[] = [...doc.childNodes].reverse();
  for (let n = rest.pop(); n !== undefined; n = rest.pop()) {
    if (typeof n === 'string') parts.push(n);
    else if (isText(n)) parts.push(inText(n.value));
    else if (isElement(n)) {
      parts.push(`<${n.tagName}`, ...n.attrs.map((a) => ` ${nameOf(a)}="${inQuotes(a.value)}"`), '>');
      const inside: Child[] = 'content' in n ? (n as DefaultTreeAdapterMap['template']).content.childNodes : n.childNodes;
      rest.push(`</${n.tagName}>`);
      for (let i = inside.length - 1; i >= 0; i--) rest.push(inside[i]);
    } else parts.push('data' in n ? `<!--${n.data}-->` : `<!${JSON.stringify([n.nodeName, 'name' in n ? n.name : ''])}>`);
  }
  return `${written(doc)} ${parts.join('').replace(SPACES, '')}`;
}
