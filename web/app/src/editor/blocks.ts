/** Ready-made parts of pages and emails: neutral ones, without a brand or colours of their own. */
import { inQuotes } from './html';

export type Ready = 'header' | 'card' | 'three' | 'question' | 'scale' | 'contact' | 'signin' | 'sentcode' | 'notice' | 'footer' | Mailed;
type Mailed = 'mailheader' | 'mailbutton' | 'mailcolumns' | 'mailnotice' | 'signature' | 'mailfooter';
/** They stand beside a form that is selected, and not in it. */
export const WHOLE = new Set<string>(['header', 'card', 'three', 'contact', 'signin', 'sentcode', 'notice', 'footer'] satisfies Ready[]);
/** What is around the place where one comes. */
export type Around = {
  /** It is in a form. `sends`: with a button. */
  form: boolean;
  sends: boolean;
  /** The page has a place for messages. */
  message: boolean;
  /** Whether the page says itself how these elements look. */
  styled: (tag: string) => boolean;
  /** It is in a table. */
  cell: boolean;
  /** How text looks there, for mail programs that take nothing on. */
  text: string;
};
type Free = (name: string) => string;

const LINE = '1px solid #cccccc';
const COLOUR = '{{company.colour}}';

function parts(free: Free, around: Around) {
  const look = (tag: string, style: string) => (around.styled(tag) ? '' : ` style="${style}"`);
  const button = (text: string) => `<button type="submit"${look('button', `padding: 10px 24px; border: 0; background: ${COLOUR}; color: #ffffff; font: inherit; font-weight: bold`)}>${text}</button>`;
  /** What people fill in stands in a form. `width`: how wide it is at most on a page without columns. */
  const form = (lines: string[], send: string, width = 640) => {
    const all = [...lines, ...(around.sends ? [] : [button(send)])];
    return around.form ? ['<div>', ...all, '</div>'] : [`<form method="post" style="max-width: ${width}px; margin: 0 0 24px">`, ...all, '</form>'];
  };
  const field = (label: string, wanted: string, attributes: string, tag = 'input') => {
    const name = free(wanted);
    const box = look(tag, 'display: block; width: 100%; box-sizing: border-box; padding: 8px 12px; border: 1px solid #767676; font: inherit');
    return [
      `<div${look('label', 'margin: 0 0 16px')}>`,
      `<label for="${name}"${look('label', 'display: block; margin: 0 0 4px; font-weight: bold')}>${label}</label>`,
      `<${tag} id="${name}" name="${name}"${attributes}${box}>${tag === 'textarea' ? '</textarea>' : ''}`,
      '</div>',
    ];
  };
  const group = (...lines: string[]) => ['<fieldset style="margin: 0 0 24px; padding: 0; border: 0">', '<legend style="margin: 0 0 8px; padding: 0; font-weight: bold">New question</legend>', ...lines, '</fieldset>'];
  /** Alone it needs a form. In one, it is only this. */
  const alone = (lines: string[]) => (around.form && around.sends ? lines : form(lines, 'Send'));
  return { form, field, group, alone };
}

const table = (attributes: string) => `<table role="presentation"${attributes} cellpadding="0" cellspacing="0" border="0"`;
function mailed(what: Mailed, { cell, text }: Around): string[] {
  const own = inQuotes(text);
  const whole = cell ? `${table(' width="100%"')}>` : `${table(' align="center" width="100%"')} style="max-width: 560px; margin: 0 auto">`;
  const td = (style: string, ...lines: string[]) => [whole, '<tr>', `<td style="${style}; ${own}">`, ...lines, '</td>', '</tr>', '</table>'];
  const p = (text: string, below = '0') => `<p style="margin: 0 0 ${below}">${text}</p>`;
  switch (what) {
    case 'mailheader':
      return [
        ...td(`padding: 0 0 16px; border-bottom: 4px solid ${COLOUR}`, '<img src="{{company.logo}}" alt="{{company.name}}" style="display: block; max-width: 180px; max-height: 48px">').slice(0, -1),
        // Mail programs know no space around tables.
        '<tr>', '<td height="24" style="height: 24px; font-size: 0; line-height: 0">&nbsp;</td>', '</tr>', '</table>',
      ];
    case 'mailbutton':
      return td(
        'padding: 0 0 24px',
        p('New text', '16px'),
        `${table('')}>`,
        '<tr>',
        // Outlook knows no space inside of links, so there the cell has it.
        `<td bgcolor="${COLOUR}" style="background: ${COLOUR}; mso-padding-alt: 10px 24px; ${own}">`,
        '<a href="{{ link }}" style="display: inline-block; padding: 10px 24px; color: #ffffff; text-decoration: none">Open the page</a>',
        '</td>',
        '</tr>',
        '</table>',
      );
    case 'mailcolumns': {
      const column = (title: string, side: string) => [`<td width="50%" valign="top" style="padding: 0 0 24px; padding-${side}: 12px; ${own}">`, p(`<b>${title}</b>`, '8px'), p('New text'), '</td>'];
      return [whole, '<tr>', ...column('Left', 'right'), ...column('Right', 'left'), '</tr>', '</table>'];
    }
    case 'mailnotice':
      return [whole, '<tr>', `<td bgcolor="#f3f3f3" style="padding: 12px 16px; border-left: 4px solid ${COLOUR}; background: #f3f3f3; ${own}; color: #333333">`, p('<b>Please note:</b> New text'), '</td>', '</tr>', '</table>'];
    case 'signature':
      return td('padding: 16px 0', p('Kind regards', '16px'), p('<b>First and last name</b><br>Department<br>{{company.name}}'));
    default:
      return [whole, '<tr>', `<td style="padding: 16px 0; border-top: ${LINE}; ${own}; font-size: 13px">`, p('{{company.name}}'), '</td>', '</tr>', '</table>'];
  }
}

/** The lines of a part. `free` finds a name that nothing has yet. */
export function ready(what: Ready, free: Free, around: Around): string[] {
  const { form, field, group, alone } = parts(free, around);
  switch (what) {
    case 'header':
      return [
        `<header style="display: flex; flex-wrap: wrap; align-items: center; gap: 16px; margin: 0 0 24px; padding: 16px 0; border-bottom: ${LINE}">`,
        '<img src="{{company.logo}}" alt="" style="display: block; max-width: 180px; max-height: 48px">',
        '<b>{{company.name}}</b>',
        '</header>',
      ];
    case 'card':
      return [
        `<div style="margin: 0 0 24px; padding: 24px; border: ${LINE}; border-top: 4px solid ${COLOUR}; background: #ffffff; color: #333333">`,
        '<h2 style="margin: 0 0 8px">New heading</h2>',
        '<p style="margin: 0">New text</p>',
        '</div>',
      ];
    case 'three': {
      const column = (title: string) => ['<div style="flex: 1 1 160px">', `<h3 style="margin: 0 0 8px">${title}</h3>`, '<p style="margin: 0">New text</p>', '</div>'];
      return ['<div style="display: flex; flex-wrap: wrap; gap: 24px; margin: 0 0 24px">', ...column('First'), ...column('Second'), ...column('Third'), '</div>'];
    }
    case 'question': {
      const name = free('question');
      const answer = (text: string) => `<label style="display: block; margin: 0 0 8px; font-weight: normal"><input type="radio" name="${name}" value="${text}" style="width: auto; margin: 0 8px 0 0">${text}</label>`;
      return alone(group(...['First answer', 'Second answer', 'Third answer'].map(answer)));
    }
    case 'scale': {
      const name = free('scale');
      const step = (n: number) => `<label style="flex: 1 1 32px; margin: 0; font-weight: normal; text-align: center"><input type="radio" name="${name}" value="${n}" style="display: block; width: auto; margin: 0 auto 4px">${n}</label>`;
      return alone(
        group(
          '<div style="display: flex">', ...[1, 2, 3, 4, 5].map(step), '</div>',
          '<div style="display: flex; justify-content: space-between; gap: 16px; margin: 4px 0 0; font-size: 14px">', '<span>Not at all</span>', '<span>Very much</span>', '</div>',
        ),
      );
    }
    case 'contact':
      return form(
        [
          ...field('Name', 'name', ' type="text" autocomplete="name"'),
          ...field('Email address', 'email', ' type="email" autocomplete="email"'),
          ...field('Message', 'message', ' rows="5"', 'textarea'),
        ],
        'Send',
      );
    case 'signin':
      return form(
        [
          ...(around.message ? [] : ['<p role="alert" data-message></p>']),
          ...field('User name', 'username', ' type="text" autocomplete="username" autocapitalize="none" spellcheck="false"'),
          ...field('Password', 'password', ' type="password" autocomplete="current-password"'),
        ],
        'Sign in',
        400,
      );
    case 'sentcode':
      return form(['<p style="margin: 0 0 16px">Enter the code that was sent to you.</p>', ...field('Code', 'code', ' type="text" inputmode="numeric" autocomplete="one-time-code" maxlength="6"')], 'Continue', 400);
    case 'notice':
      return [`<div style="margin: 0 0 24px; padding: 12px 16px; border-left: 4px solid ${COLOUR}; background: #f3f3f3; color: #333333">`, '<p style="margin: 0"><b>Please note:</b> New text</p>', '</div>'];
    case 'footer':
      return [`<footer style="margin: 24px 0 0; padding: 16px 0; border-top: ${LINE}; font-size: 14px">`, '<p style="margin: 0">{{company.name}}</p>', '</footer>'];
    default:
      return mailed(what, around);
  }
}
