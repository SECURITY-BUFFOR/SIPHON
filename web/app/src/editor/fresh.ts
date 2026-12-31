/** New elements: neutral ones, which take on the look of the page they come into. */
import { ready, type Around, type Ready } from './blocks';
import type { OnPaper } from './paper';

export type New =
  | Ready | Field | OnPaper
  | 'heading' | 'text' | 'points' | 'link' | 'qrcode' | 'image' | 'line' | 'box' | 'columns' | 'button' | 'choice' | 'checkbox';
type Field = 'input' | 'email' | 'password' | 'code' | 'long' | 'list';
/** `select`: where the part begins that people want to change first. */
export type Fresh = { text: string; select: number };

const FIELDS: Record<Field, { label: string; name: string; control: string; end?: string }> = {
  input: { label: 'New field', name: 'field', control: '<input type="text" ' },
  email: { label: 'Email address', name: 'email', control: '<input type="email" autocomplete="email" ' },
  password: { label: 'Password', name: 'password', control: '<input type="password" ' },
  code: { label: 'Code', name: 'code', control: '<input type="text" inputmode="numeric" autocomplete="one-time-code" maxlength="6" ' },
  long: { label: 'New field', name: 'field', control: '<textarea rows="4" ', end: '</textarea>' },
  list: { label: 'New list', name: 'list', control: '<select ', end: '<option>First</option><option>Second</option></select>' },
};
const column = (text: string) => `<div style="flex: 1 1 200px"><p>${text}</p></div>`;

const isField = (what: New): what is Field => Object.hasOwn(FIELDS, what);

/** A new element. `free` finds a name that nothing has yet, and `line` is what a new line begins with. */
export function fresh(what: New, free: (name: string) => string, around: Around, line: string): Fresh {
  const from = (text: string, part: string) => ({ text, select: text.indexOf(part) });
  if (isField(what)) {
    const field = FIELDS[what];
    // One word for both, so that the text stays easy to read.
    const name = free(field.name);
    const control = `${field.control}id="${name}" name="${name}">${field.end ?? ''}`;
    return from(`<div><label for="${name}">${field.label}</label> ${control}</div>`, control);
  }
  const answer = (group: string, text: string) => `<label><input type="radio" name="${group}" value="${text}"> ${text}</label>`;
  switch (what) {
    case 'heading':
      return { text: '<h2>New heading</h2>', select: 0 };
    case 'points':
      return { text: '<ul><li>First</li><li>Second</li></ul>', select: 0 };
    case 'link':
      return from('<p><a href="{{ link }}">Open the page</a></p>', '<a');
    case 'qrcode':
      return { text: '<img src="{{ qrcode }}" alt="QR code" width="180" height="180">', select: 0 };
    case 'image':
      return { text: '<img alt="New image">', select: 0 };
    case 'line':
      return { text: '<hr>', select: 0 };
    case 'box':
      return { text: '<div style="padding: 16px; border: 1px solid #cccccc"><p>New text</p></div>', select: 0 };
    case 'columns':
      return { text: `<div style="display: flex; flex-wrap: wrap; gap: 16px">${column('Left')}${column('Right')}</div>`, select: 0 };
    case 'button':
      return { text: '<button type="submit">Send</button>', select: 0 };
    case 'choice': {
      const group = free('choice');
      return { text: `<fieldset><legend>New question</legend>${answer(group, 'Yes')} ${answer(group, 'No')}</fieldset>`, select: 0 };
    }
    case 'checkbox':
      return from(`<div><label><input type="checkbox" name="${free('checkbox')}" value="yes"> New checkbox</label></div>`, '<input');
    case 'text':
      return { text: '<p>New text</p>', select: 0 };
    default:
      return { text: ready(what as Ready, free, around).join(line), select: 0 };
  }
}
