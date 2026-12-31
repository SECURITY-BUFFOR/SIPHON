/** Small drawings of ready-made parts, 44 wide and 30 high. `line`: its edges, `fill`: what stands in it. */
import type { Printed } from '@/editor/paper';
import type { Ready } from '@/editor/source';

type Box = [x: number, y: number, width: number, height: number];
const boxes = (...all: Box[]) => all.map(([x, y, w, h]) => `M${x} ${y}h${w}v${h}h${-w}z`).join('');
const dots = (...all: [x: number, y: number][]) => all.map(([x, y]) => `M${x - 2.5} ${y}a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0`).join('');
type Drawing = { line?: string; fill?: string };

const COLUMNS: Drawing = { fill: boxes([4, 6, 16, 3], [4, 13, 16, 1.5], [4, 17, 13, 1.5], [24, 6, 16, 3], [24, 13, 16, 1.5], [24, 17, 13, 1.5]) };
const HEADER: Drawing = { line: 'M2 22.5h40', fill: boxes([4, 8, 9, 9], [17, 11, 16, 3]) };
const NOTICE: Drawing = { line: boxes([4, 7.5, 36, 15]), fill: boxes([4, 7, 3, 16], [11, 12, 22, 2], [11, 16.5, 16, 1.5]) };
const FOOTER: Drawing = { line: 'M2 16.5h40', fill: boxes([4, 20, 18, 2]) };
const SIGNATURE: Drawing = { fill: boxes([4, 5, 14, 1.5], [4, 12, 22, 3], [4, 18, 16, 1.5], [4, 22, 19, 1.5]) };
export const DRAWINGS: Record<Ready | Printed, Drawing> = {
  header: HEADER,
  mailheader: HEADER,
  card: { line: boxes([6.5, 3.5, 31, 23]), fill: boxes([6, 3, 32, 3], [11, 10, 14, 3], [11, 16, 22, 1.5], [11, 20, 17, 1.5]) },
  three: { fill: boxes([3, 6, 11, 3], [3, 13, 11, 1.5], [3, 17, 8, 1.5], [17, 6, 11, 3], [17, 13, 11, 1.5], [17, 17, 8, 1.5], [31, 6, 11, 3], [31, 13, 11, 1.5], [31, 17, 8, 1.5]) },
  question: { line: dots([8, 13], [8, 20], [8, 27]), fill: boxes([5, 4, 24, 3], [14, 12.2, 18, 1.5], [14, 19.2, 14, 1.5], [14, 26.2, 20, 1.5]) },
  scale: { line: dots([6, 17], [14, 17], [22, 17], [30, 17], [38, 17]), fill: boxes([5, 6, 24, 3], [3, 24, 8, 1.5], [33, 24, 8, 1.5]) },
  contact: { line: boxes([4.5, 2.5, 35, 4], [4.5, 9.5, 35, 9]), fill: boxes([4, 22, 14, 6]) },
  signin: { line: boxes([8.5, 3.5, 27, 5], [8.5, 12.5, 27, 5]), fill: boxes([8, 21, 28, 6], [11, 14.5, 2, 1.5], [15, 14.5, 2, 1.5], [19, 14.5, 2, 1.5]) },
  sentcode: { line: boxes([4.5, 6.5, 5, 8], [11.5, 6.5, 5, 8], [18.5, 6.5, 5, 8], [25.5, 6.5, 5, 8], [32.5, 6.5, 5, 8]), fill: boxes([4, 19, 16, 6]) },
  notice: NOTICE,
  mailnotice: NOTICE,
  footer: FOOTER,
  mailfooter: FOOTER,
  mailbutton: { fill: boxes([4, 4, 36, 1.5], [4, 8, 28, 1.5], [4, 15, 20, 9]) },
  mailcolumns: COLUMNS,
  signature: SIGNATURE,
  filehead: { line: 'M2 22.5h40', fill: boxes([4, 8, 12, 8], [27, 9, 13, 1.5], [30, 13, 10, 1.5]) },
  filescan: { fill: boxes([4, 6, 7, 7], [15, 6, 7, 7], [4, 17, 7, 7], [15, 17, 3, 3], [19, 21, 3, 3], [27, 9, 13, 3], [27, 16, 13, 1.5], [27, 20, 9, 1.5]) },
  filenotice: NOTICE,
  fileamounts: { line: 'M4.5 4.5h35v15h-35zM4.5 9.5h35M4.5 14.5h35M29 4.5v15', fill: boxes([27, 23, 13, 3]) },
  filesigned: SIGNATURE,
  filesmall: FOOTER,
};
