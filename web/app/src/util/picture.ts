import { type Axis, draw, type Drawing, KINDS, type Lines, SMALL, STRONG, TITLE, wide } from '@/util/chart';

// Pictures for reports. They look the same on every screen: black on white, and always as wide.

const WIDTH = 900;
const SCALE = 2;
const EDGE = 24;
const [INK, MUTED, FAINT] = ['#000000', '#525252', '#cccccc'];

type Pen = CanvasRenderingContext2D;

async function painted(title: string, below: string, height: number, paint: (pen: Pen) => void): Promise<Blob> {
  // Fonts are loaded when something on the page uses them, and a picture may be the first.
  await Promise.all([TITLE, SMALL, STRONG].map((font) => document.fonts.load(font)));
  const canvas = document.createElement('canvas');
  const head = below ? 74 : 54;
  [canvas.width, canvas.height] = [WIDTH * SCALE, (head + height + EDGE) * SCALE];
  const pen = canvas.getContext('2d');
  if (!pen) throw new Error('This browser cannot draw pictures.');
  pen.scale(SCALE, SCALE);
  pen.fillStyle = '#ffffff';
  pen.fillRect(0, 0, WIDTH, canvas.height);
  write(pen, cut(title, WIDTH - 2 * EDGE, TITLE), EDGE, 36, INK, TITLE);
  if (below) write(pen, cut(below, WIDTH - 2 * EDGE), EDGE, 58, MUTED);
  pen.translate(EDGE, head);
  paint(pen);
  return new Promise((resolve, reject) => canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error('The picture could not be made.'))), 'image/png'));
}

function write(pen: Pen, text: string, x: number, y: number, colour = INK, font = SMALL, align: CanvasTextAlign = 'left') {
  [pen.font, pen.fillStyle, pen.textAlign] = [font, colour, align];
  pen.fillText(text, x, y);
}

function cut(text: string, width: number, font = SMALL): string {
  if (wide(text, font) <= width) return text;
  const letters = [...text];
  while (letters.length && wide(`${letters.join('')}…`, font) > width) letters.pop();
  return `${letters.join('').trimEnd()}…`;
}

function rule(pen: Pen, x: number, y: number, toX: number, toY: number, colour: string, width = 1) {
  [pen.strokeStyle, pen.lineWidth] = [colour, width];
  pen.beginPath();
  pen.moveTo(x, y);
  pen.lineTo(toX, toY);
  pen.stroke();
}

function lines(pen: Pen, d: Drawing) {
  for (const [i, level] of d.levels.entries()) {
    rule(pen, d.left, level.y, d.right, level.y, i ? FAINT : MUTED);
    write(pen, level.text, d.left - 8, level.y + 4, MUTED, SMALL, 'right');
  }
  for (const tick of d.ticks) write(pen, tick.text, tick.x, d.height - 6, MUTED, SMALL, 'center');
  for (const line of d.lines) {
    const colour = KINDS[line.key].light;
    [pen.strokeStyle, pen.lineWidth, pen.lineJoin] = [colour, 2, 'round'];
    pen.stroke(new Path2D(line.path));
    rule(pen, line.x, line.y, line.label.x - 4, line.label.y, colour);
    pen.beginPath();
    pen.arc(line.x, line.y, 4, 0, 2 * Math.PI);
    pen.fillStyle = colour;
    pen.fill();
    write(pen, line.value, line.label.x, line.label.y + 4, INK, STRONG);
    write(pen, line.name, line.label.x + wide(`${line.value} `, STRONG), line.label.y + 4);
  }
}

/** A chart with lines as a PNG. `below` says what it counts. */
export function picture(title: string, below: string, axis: Axis, values: Lines): Promise<Blob> {
  const drawing = draw(WIDTH - 2 * EDGE, 320, axis, values);
  return painted(title, below, drawing.height, (pen) => lines(pen, drawing));
}

export type Bar = { text: string; value: string; share: string; part: number };

/** Bars with their names as a PNG. `part` of a bar is between 0 and 1. */
export function bars(title: string, below: string, all: Bar[]): Promise<Blob> {
  const row = 28;
  return painted(title, below, all.length * row, (pen) => {
    const widest = (of: (bar: Bar) => string, font?: string) => Math.ceil(Math.max(...all.map((bar) => wide(of(bar), font))));
    const names = Math.min(widest((bar) => bar.text), 340);
    const values = names + 20 + widest((bar) => bar.value, STRONG);
    const from = values + 12 + widest((bar) => bar.share) + 16;
    for (const [i, bar] of all.entries()) {
      const middle = i * row + row / 2;
      write(pen, cut(bar.text, names), 0, middle + 5);
      write(pen, bar.value, values, middle + 5, INK, STRONG, 'right');
      write(pen, bar.share, from - 16, middle + 5, MUTED, SMALL, 'right');
      rule(pen, from, middle - 7, from, middle + 7, MUTED);
      pen.fillStyle = KINDS.password.light;
      if (bar.part) pen.fillRect(from, middle - 7, Math.max(2, (WIDTH - 2 * EDGE - from) * bar.part), 14);
    }
  });
}
