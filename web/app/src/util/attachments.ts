/** Files that come with an email, one of a kind for everybody. */
import type { Attachment, AttachmentKind, Paper, Tells } from '@/api/types';

/** So many can come with one email. */
export const ATTACHMENTS_MAX = 5;

const OFFICE = (program: string) => `${program} opens files from emails in a protected view, which loads nothing. SIPHON sees that somebody opened it as soon as they click “Enable Editing”, and those who only look are missing.`;
const BROWSER = 'It opens in the browser, and SIPHON sees that at once. Some mail servers hold such files back.';

/** `sees`: what SIPHON learns of it, and what not. */
export const KINDS: Record<AttachmentKind, { title: string; ending: string; icon: string; sees: string }> = {
  docx: { title: 'Word document', ending: 'docx', icon: 'mdi-file-word-outline', sees: OFFICE('Word') },
  xlsx: { title: 'Excel workbook', ending: 'xlsx', icon: 'mdi-file-excel-outline', sees: OFFICE('Excel') },
  pptx: {
    title: 'PowerPoint presentation', ending: 'pptx', icon: 'mdi-file-powerpoint-outline',
    sees: 'PowerPoint loads nothing until somebody clicks “Enable Editing” and then “Enable Content”, so SIPHON sees few of those who open it. Give it a link: whoever uses that is seen.',
  },
  pdf: { title: 'PDF document', ending: 'pdf', icon: 'mdi-file-pdf-box', sees: 'A PDF cannot tell that somebody opened it. SIPHON sees who uses its link or scans its QR code.' },
  html: { title: 'Web page', ending: 'html', icon: 'mdi-language-html5', sees: BROWSER },
  svg: { title: 'Drawing (SVG)', ending: 'svg', icon: 'mdi-svg', sees: BROWSER },
  ics: { title: 'Calendar invitation', ending: 'ics', icon: 'mdi-calendar-outline', sees: 'A calendar cannot tell that somebody opened it. SIPHON sees who uses the link, which is always in the invitation.' },
  own: {
    title: 'A file of your own', ending: '', icon: 'mdi-file-upload-outline',
    sees: 'Word, Excel, PowerPoint, PDF, HTML or SVG, up to 5 MB and without macros. Everybody gets a copy with what stands for them: {{ first_name }}, {{ company.name }} and the others, {{ link }} for their link, and {{ qrcode }} for their QR code. In a PDF only links that lead to {{ link }} are changed.',
  },
};
/** Whether people design it in SIPHON. */
export const isDesigned = (kind: AttachmentKind) => kind !== 'ics' && kind !== 'own';
export const NAME_HINT = 'Everybody can have a name of their own: Invoice for {{ last_name }}';
/** Files that somebody can bring along. */
export const OWN = ['docx', 'xlsx', 'pptx', 'pdf', 'html', 'htm', 'svg'].map((ending) => `.${ending}`).join(',');

export const endingIn = (path: string) => /\.([a-z0-9]+)$/i.exec(path)?.[1].toLowerCase() ?? '';
const endingOf = (a: Pick<Attachment, 'kind' | 'file'>) => (a.kind === 'own' ? endingIn(a.file) : KINDS[a.kind].ending);
/** The name with the ending of this file, in place of that of another kind. */
export function named(a: Pick<Attachment, 'kind' | 'file' | 'name'>): string {
  const ending = endingOf(a);
  const known = [...Object.values(KINDS).map((k) => k.ending), 'htm'].filter(Boolean);
  const name = a.name.trim();
  if (!name || !ending || endingIn(name) === ending) return name;
  return `${known.includes(endingIn(name)) ? name.replace(/\.[a-z0-9]+$/i, '') : name}.${ending}`;
}

/** Works without HTTPS, too, where browsers have no `randomUUID`. */
export function newId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-');
}

/** What a new file of this kind is printed on. */
export const paperOf = (kind: AttachmentKind): Paper => ({
  size: kind === 'pptx' ? 'wide' : 'a4', sideways: false, margin: 20, colour: '#ffffff', font: 'calibri', text: kind === 'pptx' ? 18 : 11, ink: '#1f2933',
});
const UPRIGHT: Record<Paper['size'], [width: number, height: number]> = { a4: [210, 297], a5: [148, 210], letter: [215.9, 279.4], wide: [190.5, 338.7], slide: [190.5, 254] };
/** Slides lie on their side already. */
export const isSlide = ({ size }: Pick<Paper, 'size'>) => size === 'wide' || size === 'slide';
/** Other sizes lie as they usually do: `sideways` means another thing for slides than for paper. */
export const resized = (paper: Paper, size: Paper['size']): Paper => ({ ...paper, size, sideways: isSlide({ size }) === isSlide(paper) && paper.sideways });
/** So many pixels its pages need on the screen, with what is around them. */
export const roomFor = (paper: Paper) => Math.ceil(UPRIGHT[paper.size][paper.sideways !== isSlide(paper) ? 1 : 0] * (96 / 25.4)) + 64;
/** The same file as another kind. Slides are larger than paper, and so is their text. */
export function turned<T extends Omit<Attachment, 'html'>>(a: T, kind: AttachmentKind): T {
  const now = { ...a, kind };
  const { size, text } = paperOf(kind);
  const was = paperOf(a.kind);
  if (size === was.size) return { ...now, name: named(now) };
  const paper = a.paper.size === was.size ? resized(a.paper, size) : a.paper;
  return { ...now, paper: { ...paper, text: a.paper.text === was.text ? text : a.paper.text }, name: named(now) };
}

/** A new one, with words that somebody changes. */
export const fresh = (): Attachment => ({
  id: newId(), kind: 'docx', name: 'Document.docx', html: '', paper: paperOf('docx'), title: 'Meeting', text: 'Hello {{ first_name }},\n\nplease join this meeting.', button: 'Open the page',
  qrcode: false, file: '', days: 1, time: '10:00', minutes: 30,
});

/** "SIPHON sees when it is opened and when its link is used." */
export function sees({ opened, link, code }: Tells): string {
  const all = [opened && 'when it is opened', link && 'when its link is used', code && 'when its QR code is scanned'].filter((x) => x !== false);
  if (!all.length) return 'SIPHON sees nothing of it.';
  return `SIPHON sees ${all.length > 1 ? `${all.slice(0, -1).join(', ')} and ${all.at(-1)}` : all[0]}.`;
}
