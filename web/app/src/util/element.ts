import { isButton } from '@/editor/place';
import type { Printed } from '@/editor/paper';
import type { Found, New, Ready } from '@/editor/source';

const NAMES: Record<string, string> = {
  body: 'page', p: 'text', span: 'text', b: 'text', strong: 'text', i: 'text', em: 'text', u: 'text', small: 'text', br: 'line end', hr: 'line',
  a: 'link', img: 'picture', form: 'form', label: 'label', select: 'list', option: 'answer', textarea: 'field', button: 'button', fieldset: 'group', legend: 'question',
  div: 'box', section: 'box', main: 'box', header: 'box', footer: 'box', article: 'box', nav: 'box', ul: 'bullet points', ol: 'numbered points', li: 'point',
  center: 'box', aside: 'box', figure: 'box', blockquote: 'quote', pre: 'text', h1: 'heading', dl: 'list of terms', dt: 'term', dd: 'text',
  iframe: 'other page', video: 'video', audio: 'sound', tbody: 'rows', thead: 'rows', tfoot: 'rows',
  table: 'table', tr: 'row', td: 'cell', th: 'cell', style: 'styles', script: 'script', svg: 'drawing',
};
const BUTTONS = ['submit', 'button', 'reset', 'image'];
type Named = Pick<Found, 'tag' | 'attributes'>;
const typeOf = (e: Named) => (e.attributes.type ?? '').trim().toLowerCase();

/** An element in plain words. In a file, each `section` is a page of it. */
export function nameOf(e: Named, noun: Noun = 'page'): string {
  if (noun === 'attachment') {
    if (e.tag === 'section') return 'page';
    if (e.tag === 'body') return 'file';
    if (isButton(e)) return 'button';
  }
  if (/^h[1-6]$/.test(e.tag)) return 'heading';
  if (e.tag === 'input') return BUTTONS.includes(typeOf(e)) ? 'button' : isChoice(e) ? 'answer' : 'field';
  return NAMES[e.tag] ?? e.tag;
}
/** One of several answers, or a box to tick. */
export const isChoice = (e: Named) => e.tag === 'input' && ['radio', 'checkbox'].includes(typeOf(e));
/** Whether people fill it in. */
export const isField = (e: Found) => ['select', 'textarea'].includes(e.tag) || (e.tag === 'input' && !BUTTONS.includes(typeOf(e)));

export const KINDS = [
  { value: 'text', title: 'Text' },
  { value: 'email', title: 'Email address' },
  { value: 'password', title: 'Password' },
  { value: 'number', title: 'Number' },
  { value: 'tel', title: 'Phone number' },
  { value: 'date', title: 'Date' },
  { value: 'checkbox', title: 'Checkbox' },
  { value: 'radio', title: 'One of several answers' },
  { value: 'file', title: 'File' },
  { value: 'hidden', title: 'Hidden' },
];
export const kindOf = (e: Found) => (KINDS.some((k) => k.value === typeOf(e)) ? typeOf(e) : 'text');

/** With an icon, or a drawing when it is a ready-made part. */
export type Block = { title: string; icon?: string; what: New };
const ready = (...blocks: [Ready | Printed, string][]) => ({ group: 'Ready-made', blocks: blocks.map(([what, title]): Block => ({ title, what })) });
const TEXTS: Block[] = [
  { title: 'Heading', icon: 'mdi-format-header-1', what: 'heading' },
  { title: 'Text', icon: 'mdi-format-text', what: 'text' },
  { title: 'Points', icon: 'mdi-format-list-bulleted', what: 'points' },
  { title: 'Line', icon: 'mdi-minus', what: 'line' },
];
const PICTURE: Block = { title: 'Picture', icon: 'mdi-image-outline', what: 'image' };
type Blocks = { group: string; blocks: Block[] }[];
const PAGE_BLOCKS: Blocks = [
  { group: 'Text', blocks: TEXTS },
  {
    group: 'Picture and layout',
    blocks: [PICTURE, { title: 'Box', icon: 'mdi-square-outline', what: 'box' }, { title: 'Two columns', icon: 'mdi-view-column-outline', what: 'columns' }],
  },
  {
    group: 'Form',
    blocks: [
      { title: 'Field', icon: 'mdi-form-textbox', what: 'input' },
      { title: 'Long answer', icon: 'mdi-form-textarea', what: 'long' },
      { title: 'Email address', icon: 'mdi-at', what: 'email' },
      { title: 'Password', icon: 'mdi-form-textbox-password', what: 'password' },
      { title: 'Code', icon: 'mdi-numeric', what: 'code' },
      { title: 'List', icon: 'mdi-form-dropdown', what: 'list' },
      { title: 'Choice', icon: 'mdi-radiobox-marked', what: 'choice' },
      { title: 'Checkbox', icon: 'mdi-checkbox-marked-outline', what: 'checkbox' },
      { title: 'Button', icon: 'mdi-gesture-tap-button', what: 'button' },
    ],
  },
  ready(
    ['header', 'Header'], ['card', 'Card'], ['three', 'Three columns'], ['question', 'Question'], ['scale', 'Scale 1 to 5'],
    ['contact', 'Contact form'], ['signin', 'Sign-in form'], ['sentcode', 'Code form'], ['notice', 'Notice'], ['footer', 'Footer'],
  ),
];
/** The same for an email, in which nobody can fill in anything. */
const EMAIL_BLOCKS: Blocks = [
  { group: 'Text', blocks: TEXTS },
  {
    group: 'Picture and link',
    blocks: [PICTURE, { title: 'Link to the campaign', icon: 'mdi-link', what: 'link' }, { title: 'QR code', icon: 'mdi-qrcode', what: 'qrcode' }],
  },
  ready(['mailheader', 'Header'], ['mailbutton', 'Text with button'], ['mailcolumns', 'Two columns'], ['mailnotice', 'Notice'], ['signature', 'Signature'], ['mailfooter', 'Footer']),
];
/** And for a file that comes with an email. */
const FILE_BLOCKS: Blocks = [
  { group: 'Text', blocks: TEXTS },
  {
    group: 'Link and picture',
    blocks: [
      { title: 'Button', icon: 'mdi-gesture-tap-button', what: 'filebutton' }, { title: 'Link', icon: 'mdi-link', what: 'link' }, { title: 'QR code', icon: 'mdi-qrcode', what: 'qrcode' },
      PICTURE, { title: 'Logo', icon: 'mdi-domain', what: 'logo' },
    ],
  },
  {
    group: 'Layout',
    blocks: [
      { title: 'Table', icon: 'mdi-table', what: 'table' }, { title: 'Two columns', icon: 'mdi-view-column-outline', what: 'columns' },
      { title: 'Box', icon: 'mdi-square-outline', what: 'box' }, { title: 'New page', icon: 'mdi-file-plus-outline', what: 'sheet' },
    ],
  },
  ready(['filehead', 'Letterhead'], ['filescan', 'QR code with text'], ['filenotice', 'Notice'], ['fileamounts', 'Amounts'], ['filesigned', 'Signature'], ['filesmall', 'Small print']),
];
/** What somebody edits: a page of a scenario, its email, or a file that comes with the email. */
export type Noun = 'page' | 'email' | 'attachment';
export const BLOCKS: Record<Noun, Blocks> = { page: PAGE_BLOCKS, email: EMAIL_BLOCKS, attachment: FILE_BLOCKS };
/** People want to write in them first. */
export const WRITTEN: New[] = ['heading', 'text', 'link', 'button', 'filebutton'];
