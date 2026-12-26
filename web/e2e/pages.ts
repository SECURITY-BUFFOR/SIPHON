// Pages with which the editor is tried, and how a browser reads them.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect } from '@playwright/test';
import { parse, serialize, type DefaultTreeAdapterMap } from 'parse5';
import { Source, type Change } from '../app/src/editor/source';

export type Element = DefaultTreeAdapterMap['element'];
export type Parent = DefaultTreeAdapterMap['parentNode'];

const root = join(__dirname, '../..');
const folder = (path: string) => readdirSync(join(root, path)).filter((f) => f.endsWith('.html')).map((f): [string, string] => [f, readFileSync(join(root, path, f), 'utf8')]);
export const MESSY: Record<string, string> = {
  'lines and letters': '<!DOCTYPE html>\r\n<HTML><Body CLASS=x>\r\n\t<P Title=\'a "b"\'>Zażółć 😀\r\n\t<IMG SRC=a.png ALT="x"/>\r\n\t<Ul>\r\n\t\t<LI>One\r\n\t\t<LI>Two<Li>Three</UL>\r\n</Body></HTML>\r\n',
  'no end tags': '<p>one<p>two<div>three</div>four<ul><li>a<li>b</ul>rest<table><tr><td>1<td>2<tr><td>3</table><select><option>x<option>y</select>',
  'crossed tags': '<div><b>bold <i>both</b> italic</i> plain</div><p><b>open<p>still bold</p></b><span>end</span>',
  'a table with more in it': '<table><div>out</div><tr><td>x</td></tr><caption>c</caption></table><p>after</p>',
  attributes: '<a href=x/ class="a"title=\'b\' id=1 id=2 disabled =odd>text</a><br/><input value="&quot;a&amp;b&quot;" required><p style="color:red;;background: url(\'a;b.png\') ; COLOR : blue !important">x</p>',
  'signs in text': '<p>\n  a &lt; b &amp;amp; &nbsp;c\n</p><textarea>\n\nx</textarea><pre>\n one\n  two</pre><title>A &amp; B</title><label>Name: <input name=n> (required)</label>',
  drawing: '<svg viewBox="0 0 1 1"><path d="M0 0"/><g><circle r="1"/></g></svg><p>x</p>',
  'comments and scripts': '<p>a<!-- b -->c</p><script>if (a<b) x("</p>")</script><style>p{}</style><template><p>in</p></template><noscript><p>n</p></noscript><p></p>',
  'a title without an end': '<p>x</p><title>A<p>b',
  'no value, no end': '<input id=><p>Help: <b>call</p>\n<table><form></form><tr><td>x</table><noscript></noscript>',
  'only text': 'Hello',
  nothing: '',
};
const pages = [...folder('crates/siphon-core/tests/pages'), ...folder('crates/siphon-core/src/example'), ...Object.entries(MESSY)];

/** All elements that stand in the text themselves, in its order. */
export function elements(html: string) {
  const found: { at: number; end: number; e: Element }[] = [];
  // An element without an end tag ends before those of the whole page.
  const tail = html.search(/<\/(body|html)\s*>\s*(<\/html\s*>\s*)?$/i);
  const endOf = ({ startOffset, endOffset, endTag }: { startOffset: number; endOffset: number; endTag?: unknown }) => (!endTag && startOffset < tail ? Math.min(endOffset, tail) : endOffset);
  const walk = (p: Parent) => {
    for (const c of p.childNodes) {
      if (!('tagName' in c)) continue;
      const place = c.sourceCodeLocation;
      if (place?.startTag) found.push({ at: place.startTag.startOffset, end: Math.max(endOf(place), place.startTag.endOffset), e: c });
      walk(c);
    }
  };
  const doc = parse(html, { sourceCodeLocationInfo: true, scriptingEnabled: false });
  walk(doc);
  return { doc, found };
}
export const words = (html: string) => html.replace(/[\t\n\f\r ]+/g, '');
/** The page as browsers read it, without its spaces. */
export const read = (html: string) => words(serialize(parse(html, { scriptingEnabled: false }), { scriptingEnabled: false }));

/** Runs `check` for every element of every page. */
export function everywhere(check: (html: string, place: { at: number; end: number; e: Element }, source: Source, name: string) => void) {
  for (const [name, html] of pages) {
    const source = new Source(html);
    for (const place of elements(html).found) check(html, place, source, `${name}, ${place.e.tagName} at ${place.at}`);
  }
}
export function inside(change: Change | null, from: number, to: number, name: string) {
  for (const e of change?.edits ?? []) expect(e.from >= from && e.to <= to && e.from <= e.to, `${name}: ${JSON.stringify(e)}`).toBe(true);
}
