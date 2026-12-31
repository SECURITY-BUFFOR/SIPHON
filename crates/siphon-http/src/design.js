// What people do with the page in Design: select, type, drag and resize. Nothing is changed here for
// good. The parent is told what somebody wants, changes the text of the page and sends it again.
// An element is named by `data-at`, its place in that text.
function designer(tell) {
  const PICKED = 'data-picked';
  const DRAGGED = 'data-dragged';
  const STYLE = `
    [data-at]:hover:not([${PICKED}], [contenteditable], [contenteditable] *, :has([data-at]:hover)) { outline: 1px dashed #6a3fc4 !important; outline-offset: 1px; }
    [${PICKED}], [contenteditable="true"] { outline: 2px solid #6a3fc4 !important; outline-offset: 1px; }
    [contenteditable="true"] { cursor: text !important; -webkit-user-select: text !important; user-select: text !important; }
    [${DRAGGED}] { opacity: 0.4 !important; }
    *, ::before, ::after { transition: none !important; }`;
  const OVER = `
    * { box-sizing: border-box; }
    [hidden] { display: none !important; }
    .line { position: fixed; background: #6a3fc4; box-shadow: 0 0 0 1px #fff; }
    .line.box { background: rgba(106, 63, 196, 0.18); outline: 2px dashed #6a3fc4; }
    .handle { position: fixed; width: 11px; height: 11px; margin: -5px 0 0 -5px; background: #fff; border: 2px solid #6a3fc4; pointer-events: auto; touch-action: none; }
    .handle[data-side="x"] { cursor: ew-resize; }
    .handle[data-side="y"] { cursor: ns-resize; }
    .handle[data-side="xy"] { cursor: nwse-resize; }
    .guide { position: fixed; background: #c2410c; }
    .size { position: fixed; padding: 2px 6px; background: #6a3fc4; color: #fff; font: 12px/1.4 sans-serif; white-space: nowrap; }`;
  /** One thing, even though it stands in a line of text. */
  const WHOLE = ['img', 'input', 'select', 'textarea', 'button', 'video', 'audio', 'iframe', 'object', 'canvas', 'svg'];
  /** They go with what is around them. */
  const PARTS = ['legend', 'caption', 'option', 'optgroup', 'summary', 'figcaption', 'source'];
  const EDGE = 40;
  /** So many pixels are a millimetre. */
  const MM = 96 / 25.4;
  /** What is so near to an edge or to the middle of a page goes there. */
  const NEAR = 6;
  /** What people change about the look of words. */
  const LOOKS = { 'font-weight': 'font-weight', 'font-style': 'font-style', 'text-decoration': 'text-decoration-line' };
  // A form gives its fields by their names, also one that is called "children".
  const inside = Object.getOwnPropertyDescriptor(Element.prototype, 'children').get;

  /** `paper`: each section is a page of a file, and has its size in millimetres. */
  let rules = { takesIn: [], homes: {}, looks: [], paper: false };
  let picked = [];
  let typing = null;
  let pressed = null;
  let drag = null;
  let sizing = null;
  let over = null;
  let marked = 0;

  const find = (at) => document.querySelector(`[data-at="${Number(at)}"]`);
  const atOf = (e) => Number(e.getAttribute('data-at'));
  const named = (e) => (e instanceof Element ? e.closest('[data-at]') : null);
  const chosen = () => picked.map(find).filter(Boolean);

  // ---- what is selected ----

  function pick(list) {
    const now = list.map(Number);
    const same = String(now) === String(picked);
    picked = now;
    document.querySelectorAll(`[${PICKED}]`).forEach((e) => e.removeAttribute(PICKED));
    const all = chosen();
    all.forEach((e) => e.setAttribute(PICKED, ''));
    if (!same) all[0]?.scrollIntoView({ block: 'nearest' });
    describe();
    place();
  }

  /** How the selected element looks, wherever that comes from. */
  function describe() {
    const [element] = chosen();
    if (!element) return;
    const style = getComputedStyle(element);
    const around = element.parentElement ? getComputedStyle(element.parentElement).display : '';
    tell({ look: { ...Object.fromEntries(rules.looks.map((name) => [name, style.getPropertyValue(name)])), around } });
    if (rules.paper) tell({ stands: stands(element) });
  }

  // ---- on paper ----

  const mm = (pixels) => Math.round((pixels / MM) * 10) / 10;
  const isCell = (e) => ['td', 'th'].includes(e.localName);
  /** Whether it stands anywhere on its page, and not in the text. */
  const isFree = (e) => rules.paper && getComputedStyle(e).position === 'absolute' && !!e.closest('section[data-at]');
  /** The first sheet of a page, on which things can stand free. */
  function sheetOf(section) {
    const { left, top, width } = section.getBoundingClientRect();
    const { paddingLeft, minHeight } = getComputedStyle(section);
    return { left, top, width, height: parseFloat(minHeight), margin: parseFloat(paddingLeft) };
  }
  /** Where an element is on its page, in millimetres. */
  function stands(e) {
    const section = e.closest('section');
    if (!section || section === e || atOf(e) === null) return null;
    const [own, sheet] = [e.getBoundingClientRect(), sheetOf(section)];
    return {
      at: atOf(e), left: mm(own.left - sheet.left), top: mm(own.top - sheet.top), width: mm(own.width), height: mm(own.height),
      page: { width: mm(sheet.width), height: mm(sheet.height), margin: mm(sheet.margin) },
    };
  }

  /** Free elements are taken in the hand, at this point. */
  function lift(own, x, y) {
    const free = own.map((e) => {
      const { left, top } = e.getBoundingClientRect();
      return { e, left: left + scrollX, top: top + scrollY, before: e.getAttribute('style'), section: e.closest('section') };
    });
    // Otherwise the next page would hide them.
    free.forEach(({ section }) => (section.style.zIndex = 1));
    return { own, free, from: [x + scrollX, y + scrollY], to: free[0].section };
  }
  /** Moves them with the mouse. `exact`: nothing pulls them to an edge. */
  function carry(x, y, exact) {
    const { free, from } = drag;
    const under = document.elementsFromPoint(x, y).find((e) => e.localName === 'section' && e.hasAttribute('data-at'));
    const to = under ?? drag.to;
    const sheet = sheetOf(to);
    const [first] = free;
    const box = first.e.getBoundingClientRect();
    const along = (at, size, whole) => {
      const edges = [[sheet.margin, sheet.margin], [(whole - size) / 2, whole / 2], [whole - sheet.margin - size, whole - sheet.margin]];
      const best = edges.reduce((a, b) => (Math.abs(b[0] - at) < Math.abs(a[0] - at) ? b : a));
      if (!exact && Math.abs(best[0] - at) <= NEAR) return best;
      return [Math.max(0, Math.min(at, whole - size)), null];
    };
    const [left, upright] = along(first.left + x - from[0] - sheet.left, box.width, sheet.width);
    const [top, level] = along(first.top + y - from[1] - sheet.top, box.height, sheet.height);
    const by = { x: left + sheet.left + scrollX - first.left, y: top + sheet.top + scrollY - first.top };
    for (const { e, left, top, section } of free) {
      const own = section.getBoundingClientRect();
      e.style.setProperty('left', `${left + by.x - scrollX - own.left}px`, 'important');
      e.style.setProperty('top', `${top + by.y - scrollY - own.top}px`, 'important');
    }
    Object.assign(drag, { x, y, exact, to, by });
    const { upright: tall, level: wide } = over.guides;
    [tall.hidden, wide.hidden] = [upright === null, level === null];
    Object.assign(tall.style, { left: `${sheet.left + (upright ?? 0)}px`, top: `${sheet.top}px`, width: '1px', height: `${sheet.height}px` });
    Object.assign(wide.style, { left: `${sheet.left}px`, top: `${sheet.top + (level ?? 0)}px`, width: `${sheet.width}px`, height: '1px' });
    label(`${mm(left)} | ${mm(top)} mm`, first.e.getBoundingClientRect());
    drag.turn ??= requestAnimationFrame(onward);
  }
  function letGo(done) {
    const { free, by, to } = drag;
    if (drag.turn) cancelAnimationFrame(drag.turn);
    drag = null;
    [over.guides.upright.hidden, over.guides.level.hidden, over.size.hidden] = [true, true, true];
    free.forEach(({ section }) => (section.style.zIndex = ''));
    if (done && by) {
      const sheet = sheetOf(to);
      const all = free.map(({ e, left, top }) => ({ at: atOf(e), left: Math.max(0, mm(left + by.x - scrollX - sheet.left)), top: Math.max(0, mm(top + by.y - scrollY - sheet.top)) }));
      tell({ moved: { into: atOf(to), all } });
    } else {
      for (const { e, before } of free) {
        if (before === null) e.removeAttribute('style');
        else e.setAttribute('style', before);
      }
    }
    place();
  }
  /** Tells a size or a place beside an element. */
  function label(text, box) {
    over.size.hidden = false;
    over.size.textContent = text;
    over.size.style.left = `${box.right + 8}px`;
    over.size.style.top = `${box.bottom + 8}px`;
  }

  /** Whether its size can be changed: words in a line and the cells of a table have none of their own. */
  function sizeable(e) {
    if (['html', 'body'].includes(e.localName) || ['checkbox', 'radio', 'hidden'].includes(e.type)) return false;
    // The width of a cell is that of its column.
    if (rules.paper && isCell(e)) return true;
    if (rules.paper && ['section', 'ul', 'ol', 'li'].includes(e.localName)) return false;
    const { display } = getComputedStyle(e);
    return WHOLE.includes(e.localName) || !(display === 'inline' || display === 'none' || display === 'contents' || display.startsWith('table-'));
  }

  /** Puts the handles where the selected element is, and tells where that is. */
  function place() {
    if (!over) return;
    const all = typing ? typing.parts : chosen();
    const boxes = all.map((e) => e.getBoundingClientRect()).filter((b) => b.width || b.height);
    const [left, top] = [Math.min(...boxes.map((b) => b.left)), Math.min(...boxes.map((b) => b.top))];
    const [right, bottom] = [Math.max(...boxes.map((b) => b.right)), Math.max(...boxes.map((b) => b.bottom))];
    tell({ box: boxes.length && !drag ? [left, top, right - left, bottom - top] : null });
    const shown = all.length === 1 && boxes.length && !typing && !drag && sizeable(all[0]);
    // On paper, a text is as high as its lines.
    const isHigh = shown && (!rules.paper || ['div', 'a', 'img'].includes(all[0].localName));
    for (const [side, handle] of Object.entries(over.handles)) {
      // A picture keeps its shape.
      handle.hidden = !shown || (side !== 'x' && !isHigh) || (side === 'y' && all[0].localName === 'img') || (side !== 'xy' && Math.min(right - left, bottom - top) < (rules.paper ? 14 : 30));
      handle.style.left = `${side === 'y' ? (left + right) / 2 : right}px`;
      handle.style.top = `${side === 'x' ? (top + bottom) / 2 : bottom}px`;
    }
  }

  /** Shows the selected elements as they look in a state, such as under the mouse. */
  function pretend(css) {
    over.state.textContent = css ? `[${PICKED}] { ${css} }` : '';
  }

  // ---- where something can be dropped ----

  function takes(parent, tags) {
    return tags.every((tag) => {
      if (tag === 'form' && parent.closest('form')) return false;
      return Object.hasOwn(rules.homes, tag) ? rules.homes[tag].includes(parent.localName) : rules.takesIn.includes(parent.localName);
    });
  }
  const children = (e, own) => [...inside.call(e)].filter((c) => c.hasAttribute('data-at') && !own.includes(c));
  const seen = (e) => e.getClientRects().length > 0;
  /** Only words: something new goes beside it rather than into it. */
  const onlyText = (e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()) && ![...inside.call(e)].some((c) => getComputedStyle(c).display !== 'inline' || WHOLE.includes(c.localName));

  function beside(e, x, y, own) {
    const parent = e.parentElement;
    const all = children(parent, own);
    const visible = all.filter(seen);
    const box = e.getBoundingClientRect();
    const inRow = (o) => {
      if (!o) return false;
      const b = o.getBoundingClientRect();
      const shared = Math.min(b.bottom, box.bottom) - Math.max(b.top, box.top);
      return shared > Math.min(b.height, box.height) / 2 && (b.right <= box.left + 1 || box.right <= b.left + 1);
    };
    const number = visible.indexOf(e);
    const row = inRow(visible[number - 1]) || inRow(visible[number + 1]);
    const first = row ? x < (box.left + box.right) / 2 : y < (box.top + box.bottom) / 2;
    const next = first ? e : (all[all.indexOf(e) + 1] ?? null);
    const line = row ? [(first ? box.left : box.right) - 2, box.top, 4, box.height] : [box.left, (first ? box.top : box.bottom) - 2, box.width, 4];
    // What is around it may have no tag in the text.
    const into = parent.hasAttribute('data-at') ? { into: atOf(parent) } : parent === document.body ? { into: null } : { into: null, beside: atOf(e) };
    return { ...into, before: next && atOf(next), line };
  }
  function within(e, x, y, own) {
    const all = children(e, own).filter(seen);
    if (!all.length) {
      if (!e.hasAttribute('data-at') && e !== document.body) return null;
      const { left, top, width, height } = e.getBoundingClientRect();
      return { into: e.hasAttribute('data-at') ? atOf(e) : null, before: null, line: [left, top, width, Math.max(height, 8)], box: true };
    }
    const far = (c) => {
      const b = c.getBoundingClientRect();
      return Math.hypot(Math.max(b.left - x, 0, x - b.right), Math.max(b.top - y, 0, y - b.bottom));
    };
    return beside(all.reduce((best, c) => (far(c) < far(best) ? c : best)), x, y, own);
  }
  function spot(x, y, tags, own) {
    if (x < 0 || y < 0 || x > innerWidth || y > innerHeight) return null;
    const hit = document.elementsFromPoint(x, y).map(named).find((e) => e && !own.some((o) => o.contains(e)));
    for (let e = !hit || hit === document.documentElement ? document.body : hit; e && e !== document.documentElement; e = e.parentElement) {
      const around = e !== document.body && takes(e.parentElement, tags);
      const { top, bottom } = e.getBoundingClientRect();
      const edge = Math.min(8, (bottom - top) / 4);
      const atEdge = y < top + edge || y > bottom - edge;
      if (takes(e, tags) && !(around && (atEdge || onlyText(e)))) return within(e, x, y, own);
      if (around) return beside(e, x, y, own);
    }
    return null;
  }

  /** Shows where it would go. Near the upper and lower end, the page goes on. */
  function hover(x, y, tags, own) {
    drag = { ...drag, x, y, tags, own, spot: spot(x, y, tags, own) };
    const { line } = over;
    line.hidden = !drag.spot;
    if (drag.spot) {
      const [left, top, width, height] = drag.spot.line;
      line.className = drag.spot.box ? 'line box' : 'line';
      Object.assign(line.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
    }
    drag.turn ??= requestAnimationFrame(onward);
  }
  function onward() {
    if (!drag) return;
    drag.turn = null;
    const { x, y, tags, own, exact } = drag;
    const by = y < 0 || y > innerHeight ? 0 : y < EDGE ? y - EDGE : y > innerHeight - EDGE ? y - innerHeight + EDGE : 0;
    const before = scrollY;
    if (by) scrollBy({ top: by / 3, behavior: 'instant' });
    if (scrollY === before) return;
    if (drag.free) carry(x, y, exact);
    else hover(x, y, tags, own);
  }
  function endDrag(done) {
    if (!drag) return;
    if (drag.free) return letGo(done);
    const { spot: to, own } = drag;
    if (drag.turn) cancelAnimationFrame(drag.turn);
    own.forEach((e) => e.removeAttribute(DRAGGED));
    drag = null;
    over.line.hidden = true;
    if (done && to) tell({ drop: { at: own.map(atOf), into: to.into, before: to.before, ...('beside' in to ? { beside: to.beside } : {}) } });
    place();
  }
  /** Something that comes from beside the page, or `null` when it is gone. */
  function dragOver(now) {
    if (!now) return endDrag(false);
    const own = (now.at ?? []).map(find).filter(Boolean);
    const begins = !drag;
    if (begins && own.length && own.every(isFree)) drag = lift(own, now.x, now.y);
    if (drag?.free) carry(now.x, now.y, false);
    else hover(now.x, now.y, own.length ? own.map((e) => e.localName) : [now.tag], own);
    if (begins && !drag.free) {
      own.forEach((e) => e.setAttribute(DRAGGED, ''));
      place();
    }
    if (!now.done) return;
    endDrag(true);
    tell({ busy: false });
  }

  /** What is dragged when somebody pulls here: not one bold word, but its paragraph. */
  function grabbed(e) {
    const drawing = e.closest('svg');
    let now = drawing ?? e;
    while (now && (PARTS.includes(now.localName) || !now.hasAttribute('data-at') || (getComputedStyle(now).display === 'inline' && !WHOLE.includes(now.localName)))) now = now.parentElement;
    // Whoever pulls at an empty place of a sheet does not mean the whole page.
    return now && !['html', 'body', ...(rules.paper ? ['section'] : [])].includes(now.localName) ? now : null;
  }

  // ---- size ----

  /** What says how wide the last column of a cell is, where somebody pulls, and a cell that stands only there. */
  function columnOf(cell) {
    const table = cell.closest('table');
    const last = (c) => [...c.parentElement.cells].slice(0, c.cellIndex + 1).reduce((sum, x) => sum + x.colSpan, -1);
    const like = cell.colSpan === 1 ? cell : [...table.rows].flatMap((row) => [...row.cells]).find((c) => c.colSpan === 1 && last(c) === last(cell));
    if (!like) return [cell, cell];
    if (!table.querySelector('colgroup')) table.prepend(document.createElement('colgroup'));
    const columns = table.querySelector('colgroup');
    const count = Math.max(...[...table.rows].map((row) => [...row.cells].reduce((sum, c) => sum + c.colSpan, 0)));
    while (columns.childElementCount < count) columns.append(document.createElement('col'));
    return [columns.children[last(cell)], like];
  }
  function resize(e, side) {
    const [chosenOne] = chosen();
    if (!chosenOne || e.button) return;
    const [element, like] = rules.paper && isCell(chosenOne) ? columnOf(chosenOne) : [chosenOne, chosenOne];
    e.preventDefault();
    e.target.setPointerCapture(e.pointerId);
    tell({ busy: true });
    const style = getComputedStyle(element);
    const box = chosenOne.getBoundingClientRect();
    const sum = (...names) => (style.boxSizing === 'border-box' ? 0 : names.reduce((all, name) => all + parseFloat(style[name]), 0));
    sizing = {
      element, side, at: atOf(chosenOne), seen: chosenOne, x: e.clientX, y: e.clientY, before: element.getAttribute('style'), picture: element.localName === 'img',
      width: like.getBoundingClientRect().width - sum('paddingLeft', 'paddingRight', 'borderLeftWidth', 'borderRightWidth'),
      height: box.height - sum('paddingTop', 'paddingBottom', 'borderTopWidth', 'borderBottomWidth'),
    };
  }
  function resizing(e) {
    if (!sizing) return;
    const { element, side, picture, x, y, seen: shown } = sizing;
    const now = {};
    if (side !== 'y') now.width = Math.max(8, Math.round(sizing.width + e.clientX - x));
    if (side !== 'x' && !picture) now.height = Math.max(8, Math.round(sizing.height + e.clientY - y));
    sizing.now = now;
    if (now.width) element.style.setProperty('width', `${now.width}px`, 'important');
    if (now.height) {
      element.style.setProperty('height', `${now.height}px`, 'important');
      element.style.setProperty('min-height', '0', 'important');
    }
    if (picture) element.style.setProperty('height', 'auto', 'important');
    const box = shown.getBoundingClientRect();
    label(rules.paper ? `${mm(box.width)} × ${mm(box.height)} mm` : `${Math.round(box.width)} × ${Math.round(box.height)}`, box);
    place();
  }
  function endSizing(done) {
    if (!sizing) return;
    const { element, at, before, now } = sizing;
    sizing = null;
    over.size.hidden = true;
    if (before === null) element.removeAttribute('style');
    else element.setAttribute('style', before);
    if (done && now) tell({ sized: { at, ...now } });
    tell({ busy: false });
    place();
  }

  // ---- typing ----

  const caretAt = (x, y) => {
    if (document.caretPositionFromPoint) {
      const at = document.caretPositionFromPoint(x, y);
      return at && [at.offsetNode, at.offset];
    }
    const range = document.caretRangeFromPoint?.(x, y);
    return range && [range.startContainer, range.startOffset];
  };
  const partOf = (node) => typing?.parts.findIndex((p) => p.contains(node)) ?? -1;
  function editable(e) {
    e.setAttribute('contenteditable', 'true');
    // An empty one would have no height.
    if (!e.hasChildNodes()) e.append(document.createElement('br'));
  }
  function put(node, offset) {
    getSelection().collapse(node, offset);
  }
  /** The part with the cursor, and how many letters stand before it. */
  function caret() {
    const selection = getSelection();
    const part = selection.rangeCount ? partOf(selection.focusNode) : -1;
    if (part < 0) return [typing.parts.length - 1, Infinity];
    const range = document.createRange();
    range.selectNodeContents(typing.parts[part]);
    range.setEnd(selection.focusNode, selection.focusOffset);
    return [part, range.toString().length];
  }
  /** Its look, and where it leads, as somebody wrote it there. */
  const lookOf = (e) => Object.fromEntries(Object.entries(LOOKS).map(([name, long]) => [name, e.style.getPropertyValue(long)]));
  const asWritten = (e) => ({ tag: e.localName, href: e.getAttribute('href'), look: lookOf(e) });
  /** Elements that people cannot type in, such as fields, stay whatever happens to the words around them. */
  const lost = () => typing.still.some((at) => !typing.parts.some((p) => p.querySelector(`[data-at="${at}"]`)));
  /** When such ones are selected together with words, only the words between two of them are meant: those at the cursor. */
  function onlyWords() {
    const selection = getSelection();
    if (!typing.still.length || selection.isCollapsed) return;
    const range = selection.getRangeAt(0);
    const fixed = typing.still.map(find).filter((e) => e && range.intersectsNode(e));
    if (!fixed.length) return;
    const gaps = [...fixed, null].map((e, i) => {
      const gap = range.cloneRange();
      if (i) gap.setStartAfter(fixed[i - 1]);
      if (e) gap.setEndBefore(e);
      return gap;
    });
    const here = gaps.find((g) => g.toString().trim() && g.isPointInRange(selection.focusNode, selection.focusOffset));
    const words = here ?? gaps.find((g) => g.toString().trim()) ?? gaps.at(-1);
    selection.setBaseAndExtent(words.startContainer, words.startOffset, words.endContainer, words.endOffset);
  }
  function selectAll() {
    const selection = getSelection();
    const part = typing.parts[Math.max(0, partOf(selection.focusNode))];
    const range = document.createRange();
    range.selectNodeContents(part);
    // The cursor tells which words are meant, so they are found around it.
    for (const e of typing.still.map(find)) {
      if (!e || !part.contains(e)) continue;
      const behind = e.compareDocumentPosition(selection.focusNode) & Node.DOCUMENT_POSITION_FOLLOWING;
      const after = document.createRange();
      after.setStartAfter(e);
      if (behind || after.comparePoint(selection.focusNode, selection.focusOffset) >= 0) range.setStartAfter(e);
      else {
        range.setEndBefore(e);
        break;
      }
    }
    selection.setBaseAndExtent(range.startContainer, range.startOffset, range.endContainer, range.endOffset);
  }

  function setCaret([part, letters]) {
    const e = typing.parts[Math.min(part, typing.parts.length - 1)];
    e.focus({ preventScroll: true });
    const texts = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
    let last = null;
    for (let n = texts.nextNode(); n; n = texts.nextNode()) {
      if (letters <= n.data.length) return put(n, letters);
      letters -= n.data.length;
      last = n;
    }
    if (last) put(last, last.data.length);
    else put(e, 0);
  }

  function type({ at, still, next, all, x, y }) {
    const element = find(at);
    if (!element) return;
    stop(false);
    const was = new Map([element, ...element.querySelectorAll('[data-at]')].map((e) => [atOf(e), asWritten(e)]));
    typing = { at, still, next, was, parts: [element], before: [], after: [], last: null, safe: null };
    still.forEach((n) => find(n)?.setAttribute('contenteditable', 'false'));
    editable(element);
    element.focus({ preventScroll: true });
    const point = x === undefined ? null : caretAt(x, y);
    if (all) getSelection().selectAllChildren(element);
    else if (point && element.contains(point[0])) put(...point);
    else setCaret([0, Infinity]);
    document.execCommand('styleWithCSS', false, false);
    tell({ writes: true });
    marks();
    place();
  }
  /** `told`: the parent does not know yet that it is over. */
  function stop(told) {
    if (!typing) return;
    document.querySelectorAll('[contenteditable]').forEach((e) => e.removeAttribute('contenteditable'));
    typing = null;
    getSelection().removeAllRanges();
    document.activeElement?.blur();
    if (told) tell({ writes: false });
    place();
  }

  /** What stands in it now, for the text of the page. */
  function words(parent) {
    const list = [];
    const add = (word) => {
      if (typeof word === 'string' && typeof list.at(-1) === 'string') list.push(list.pop() + word);
      else if (word !== '') list.push(word);
    };
    for (const n of parent.childNodes) {
      if (n.nodeType === 3) add(n.data);
      else if (n.nodeType === 8) add({ note: n.data });
      else if (n.nodeType !== 1) continue;
      else if (n.hasAttribute('data-at')) {
        const at = atOf(n);
        const before = typing.was.get(at);
        const now = asWritten(n);
        // The browser takes away a mark by making something else of its element.
        if (typing.still.includes(at)) add({ at });
        else if (before && now.tag !== before.tag) words(n).forEach(add);
        else {
          const style = Object.entries(now.look).filter(([name, value]) => before && value !== before.look[name]);
          add({ at, words: words(n), ...(now.href !== null && now.href !== before?.href ? { href: now.href } : {}), ...(style.length ? { style: Object.fromEntries(style.map(([name, value]) => [name, value || null])) } : {}) });
        }
      } else if (n.localName === 'br') add({ tag: 'br' });
      else {
        const tag = { b: 'b', strong: 'b', i: 'i', em: 'i', u: 'u', a: 'a' }[n.localName];
        const style = Object.fromEntries(Object.entries(lookOf(n)).filter(([, value]) => value));
        if (tag === 'a') add({ tag, href: n.getAttribute('href') ?? '', words: words(n) });
        else if (tag) add({ tag, words: words(n) });
        else if (Object.keys(style).length) add({ tag: 'span', style, words: words(n) });
        else words(n).forEach(add);
      }
    }
    return list;
  }
  function written(part) {
    const list = words(part);
    // The browser keeps an empty line open with one more line end.
    if (list.at(-1)?.tag === 'br') list.pop();
    return list;
  }
  function changed() {
    const { href } = asWritten(typing.parts[0]);
    tell({ typing: { at: typing.at, parts: typing.parts.map(written), ...(href === typing.was.get(typing.at).href ? {} : { href }) } });
    marks();
    place();
  }
  /** The link in which the cursor stands. It can be the element itself. */
  function linkHere() {
    const { focusNode: node } = getSelection();
    const link = (node instanceof Element ? node : node?.parentElement)?.closest('a');
    return link && partOf(link) >= 0 ? link : null;
  }
  /** What the words at the cursor are. */
  function marks() {
    if (!typing) return;
    const selection = getSelection();
    if (partOf(selection.focusNode) < 0) return;
    const link = linkHere();
    // No link stands in another one.
    const inLink = !!typing.parts[0].parentElement.closest('a');
    const is = (name) => document.queryCommandState(name);
    tell({ marks: { b: is('bold'), i: is('italic'), u: is('underline'), href: link?.getAttribute('href') ?? null, words: !selection.isCollapsed && !inLink, link: !!link } });
  }

  // The browser's own Undo knows nothing about new paragraphs.
  const copyOf = () => ({ parts: typing.parts.map((e) => [e, [...e.childNodes].map((n) => n.cloneNode(true)), e.getAttribute('href')]), caret: caret() });
  function restore({ parts, caret: at }) {
    typing.parts.filter((e) => !parts.some(([p]) => p === e)).forEach((e) => e.remove());
    parts.forEach(([e, nodes, href], i) => {
      e.replaceChildren(...nodes.map((n) => n.cloneNode(true)));
      if (href !== null) e.setAttribute('href', href);
      else e.removeAttribute('href');
      if (i && !e.isConnected) parts[i - 1][0].after(e);
    });
    typing.parts = parts.map(([e]) => e);
    setCaret(at);
    changed();
  }
  /** Before a change. Letters that are typed without a pause go together. */
  function remember(kind) {
    const now = performance.now();
    const goesOn = kind && typing.last?.kind === kind && now - typing.last.at < 1000;
    typing.last = { kind, at: now };
    if (typing.still.length) typing.safe = { copy: copyOf(), steps: typing.before.length };
    if (!goesOn) typing.before.push(copyOf());
    typing.after = [];
  }
  /** What was typed is told, unless something is gone that has to stay: then it is as before. */
  function typed() {
    const { safe } = typing;
    typing.safe = null;
    if (!lost()) return changed();
    typing.before.length = Math.min(typing.before.length, safe?.steps ?? Infinity);
    if (safe) restore(safe.copy);
  }
  function undo(back) {
    const [from, to] = back ? [typing.before, typing.after] : [typing.after, typing.before];
    const step = from.pop();
    typing.last = null;
    if (!step) return false;
    to.push(copyOf());
    restore(step);
    return true;
  }

  function nextPart() {
    if (!typing.next) return document.execCommand('insertLineBreak');
    const selection = getSelection();
    onlyWords();
    selection.deleteFromDocument();
    const number = partOf(selection.focusNode);
    const part = typing.parts[number];
    if (!part) return;
    const rest = document.createRange();
    rest.selectNodeContents(part);
    rest.setStart(selection.focusNode, selection.focusOffset);
    const next = document.createElement(typing.next);
    if (typing.next === part.localName) {
      for (const { name, value } of part.attributes) if (!['id', 'data-at', PICKED, 'contenteditable'].includes(name)) next.setAttribute(name, value);
    }
    next.append(rest.extractContents());
    if (next.firstChild?.nodeType === 3) next.firstChild.data = next.firstChild.data.trimStart();
    for (const e of [part, next]) if (!e.textContent.trim() && !e.querySelector('br, img')) e.replaceChildren();
    editable(part);
    editable(next);
    part.after(next);
    typing.parts.splice(number + 1, 0, next);
    next.focus({ preventScroll: true });
    put(next, 0);
    next.scrollIntoView({ block: 'nearest' });
  }
  /** Joins a part with the one before it. */
  function join(number) {
    const [one, two] = [typing.parts[number - 1], typing.parts[number]];
    if (!one || !two) return false;
    if (one.lastChild?.localName === 'br' && !one.lastChild.hasAttribute('data-at')) one.lastChild.remove();
    remember(null);
    const letters = one.textContent.length;
    one.append(...two.childNodes);
    two.remove();
    typing.parts.splice(number, 1);
    setCaret([number - 1, letters]);
    changed();
    return true;
  }
  /** Whether nothing stands between the cursor and this end of its part. */
  function atEnd(start) {
    const selection = getSelection();
    const part = typing.parts[partOf(selection.focusNode)];
    if (!part || !selection.isCollapsed) return false;
    const range = document.createRange();
    range.selectNodeContents(part);
    if (start) range.setEnd(selection.focusNode, selection.focusOffset);
    else range.setStart(selection.focusNode, selection.focusOffset);
    return !range.toString() && !range.cloneContents().querySelector('[contenteditable="false"], img, br[data-at]');
  }
  function insert(text) {
    onlyWords();
    text.replace(/\r/g, '').split(/\n+/).forEach((line, i) => {
      if (i) nextPart();
      if (line) document.execCommand('insertText', false, line);
    });
  }
  function beforeInput(e) {
    const number = partOf(getSelection().focusNode);
    if (!inPart(e.target)) return e.preventDefault();
    const { inputType: kind } = e;
    if (kind === 'insertParagraph') {
      e.preventDefault();
      remember(null);
      nextPart();
      typed();
    } else if (!getSelection().isCollapsed && e.cancelable && /^(insertText|delete\w+)$/.test(kind) && typing.still.some((at) => find(at) && getSelection().containsNode(find(at), true))) {
      // A field is selected, too, but only words are typed over.
      e.preventDefault();
      remember(null);
      onlyWords();
      if (kind === 'insertText') document.execCommand('insertText', false, e.data);
      else document.execCommand('delete');
      typed();
    } else if (kind === 'deleteContentBackward' && number > 0 && atEnd(true)) {
      e.preventDefault();
      join(number);
    } else if (kind === 'deleteContentForward' && number < typing.parts.length - 1 && atEnd(false)) {
      e.preventDefault();
      join(number + 1);
    } else if (/^(insert(Text|CompositionText|FromComposition|ReplacementText|LineBreak)|delete\w+|format(Bold|Italic|Underline))$/.test(kind)) remember(e.data === ' ' ? null : kind);
    else e.preventDefault();
  }
  /** The browser forgets where the cursor was when something beside the page takes it. */
  function goOn() {
    typing.parts[Math.max(0, partOf(getSelection().focusNode))].focus({ preventScroll: true });
  }
  /** Bold, italic, underlined or a link, for the selected words. */
  function mark(what, href) {
    if (!typing) return;
    const selection = getSelection();
    goOn();
    remember(null);
    if (what === 'a') {
      const link = linkHere();
      const own = link && link.contains(selection.anchorNode);
      // The browser would make a new one, without what else somebody gave it.
      if (own && href) link.setAttribute('href', href);
      else if (own && typing.parts.includes(link)) link.removeAttribute('href');
      else if (href || own) {
        if (own && selection.isCollapsed) selection.selectAllChildren(link);
        if (!typing.parts[0].parentElement.closest('a')) document.execCommand(href ? 'createLink' : 'unlink', false, href || undefined);
      } else document.execCommand('unlink');
    } else document.execCommand({ b: 'bold', i: 'italic', u: 'underline' }[what]);
    changed();
  }

  /** How far down the cursor is. */
  const lineOf = () => {
    const selection = getSelection();
    return selection.rangeCount ? selection.getRangeAt(0).getClientRects()[0]?.top : undefined;
  };
  function keyWhileTyping(e, key, command) {
    if (e.isComposing) return;
    const button = typing.parts[0].closest('button');
    // From there, Tab goes to what comes next.
    if (key === 'tab') return stop(true);
    if (key === 'escape') stop(true);
    else if (command && key === 'a') selectAll();
    else if (command && (key === 'z' || key === 'y')) {
      if (!undo(key === 'z' && !e.shiftKey)) {
        stop(true);
        tell({ key, shift: e.shiftKey, ctrl: true });
      }
    } else if (command && (key === 's' || key === 'k')) {
      // Whether words are selected may not have been told yet.
      marks();
      tell({ key, shift: e.shiftKey, ctrl: true });
    } else if (key === ' ' && button) {
      // It would press the button.
      remember(null);
      document.execCommand('insertText', false, ' ');
    } else {
      if (/^arrow/.test(key) && typing.parts.length > 1 && !e.shiftKey) {
        const [before, line] = [caret(), lineOf()];
        const back = key === 'arrowup' || key === 'arrowleft';
        setTimeout(() => {
          const other = before[0] + (back ? -1 : 1);
          if (!typing?.parts[other]) return;
          const now = caret();
          // In the first and the last line, the browser goes to the end of the line instead.
          const stays = /up|down/.test(key) && now[0] === before[0] && Math.abs(lineOf() - line) < 2;
          if (stays || String(now) === String(before)) setCaret([other, back ? Infinity : 0]);
        });
      }
      return;
    }
    e.preventDefault();
  }

  // ---- mouse and keyboard ----

  const inPart = (target) => typing && target instanceof Node && partOf(target) >= 0 && !(target instanceof Element ? target : target.parentElement).closest('[contenteditable="false"]');

  function listen() {
    addEventListener('resize', () => {
      describe();
      place();
    });
    addEventListener('scroll', place, true);
    addEventListener('load', place, true);

    addEventListener('pointerdown', (e) => {
      // The button was let go of where nobody told us.
      if (drag || sizing) release(false)();
      pressed = null;
      if (e.target === over.host || e.button || e.pointerType === 'touch' || inPart(e.target)) return;
      const element = named(e.target);
      pressed = element && { element, x: e.clientX, y: e.clientY, id: e.pointerId, later: null };
    }, true);
    addEventListener('mousedown', (e) => {
      if (e.target === over.host) return e.preventDefault();
      if (inPart(e.target)) return;
      // Nothing reacts: lists do not open, and nothing can be typed that would be lost.
      e.preventDefault();
      focus();
      stop(true);
      const element = named(e.target);
      if (!element) return;
      const at = atOf(element);
      const add = e.shiftKey || e.ctrlKey || e.metaKey;
      // Perhaps all that are selected are dragged now.
      if (!add && pressed && picked.length > 1 && picked.includes(at)) pressed.later = at;
      // Not only when the button is up again: a change may have replaced the page by then.
      else tell({ picked: at, add });
    }, true);
    addEventListener('pointermove', (e) => {
      if (sizing) return resizing(e);
      if (pressed && !drag && Math.hypot(e.clientX - pressed.x, e.clientY - pressed.y) > 5) {
        const several = chosen();
        const own = several.length > 1 && several.some((c) => c.contains(pressed.element)) ? several : [grabbed(pressed.element)].filter(Boolean);
        if (!own.length) return (pressed = null);
        if (own.length === 1) tell({ picked: atOf(own[0]), add: false });
        document.documentElement.setPointerCapture(pressed.id);
        tell({ busy: true });
        if (own.every(isFree)) drag = lift(own, pressed.x, pressed.y);
        else {
          own.forEach((x) => x.setAttribute(DRAGGED, ''));
          drag = { own };
        }
        place();
      }
      if (drag?.free && pressed) carry(e.clientX, e.clientY, e.altKey);
      else if (drag && pressed) hover(e.clientX, e.clientY, drag.own.map((x) => x.localName), drag.own);
    }, true);
    const release = (done) => () => {
      if (sizing) endSizing(done);
      else if (pressed && drag) {
        endDrag(done);
        tell({ busy: false });
      } else if (done && pressed?.later != null) tell({ picked: pressed.later, add: false });
      pressed = null;
    };
    addEventListener('pointerup', release(true), true);
    addEventListener('pointercancel', release(false), true);
    addEventListener('dragstart', (e) => e.preventDefault(), true);
    addEventListener('drop', (e) => e.preventDefault(), true);

    addEventListener('click', (e) => {
      e.preventDefault();
      // With the keyboard.
      const element = e.detail || typing ? null : named(e.target);
      if (element) tell({ picked: atOf(element), add: false });
    }, true);
    addEventListener('dblclick', (e) => {
      const element = inPart(e.target) ? null : named(e.target);
      if (element) tell({ type: { at: atOf(element), x: e.clientX, y: e.clientY } });
    }, true);
    addEventListener('submit', (e) => e.preventDefault(), true);

    addEventListener('keydown', (e) => {
      const key = e.key.toLowerCase();
      const command = (e.ctrlKey || e.metaKey) && !e.altKey;
      if (drag || sizing) {
        if (key === 'escape') release(false)();
        return e.preventDefault();
      }
      if (typing) return keyWhileTyping(e, key, command);
      if (['tab', 'pageup', 'pagedown', 'home', 'end'].includes(key)) return;
      e.preventDefault();
      // Where the keyboard is, Enter selects first.
      const on = document.activeElement === document.body ? null : named(document.activeElement);
      if (key === 'enter' && on && !picked.includes(atOf(on))) return tell({ picked: atOf(on), add: false });
      tell({ key, shift: e.shiftKey, alt: e.altKey, ctrl: e.ctrlKey || e.metaKey });
    }, true);
    addEventListener('beforeinput', beforeInput, true);
    addEventListener('input', () => typing && typed(), true);
    addEventListener('paste', (e) => {
      e.preventDefault();
      if (!typing) return;
      remember(null);
      insert(e.clipboardData.getData('text/plain'));
      typed();
    }, true);
    document.addEventListener('selectionchange', () => {
      clearTimeout(marked);
      marked = setTimeout(marks, 50);
    });
  }

  /** After a page was written into the frame. */
  function shown() {
    [typing, pressed, drag, sizing] = [null, null, null, null];
    const style = document.createElement('style');
    style.textContent = STYLE;
    const host = document.createElement('div');
    host.style.cssText = 'all: initial !important; position: fixed !important; inset: 0 !important; z-index: 2147483647 !important; pointer-events: none !important;';
    const root = host.attachShadow({ mode: 'open' });
    root.innerHTML = `<style>${OVER}</style><div class="line" hidden></div><i class="guide" hidden></i><i class="guide" hidden></i><b class="handle" data-side="x" hidden></b><b class="handle" data-side="y" hidden></b><b class="handle" data-side="xy" hidden></b><span class="size" hidden></span>`;
    const state = document.createElement('style');
    document.documentElement.append(style, state, host);
    const handles = Object.fromEntries([...root.querySelectorAll('.handle')].map((e) => [e.dataset.side, e]));
    for (const [side, handle] of Object.entries(handles)) handle.addEventListener('pointerdown', (e) => resize(e, side));
    const [upright, level] = root.querySelectorAll('.guide');
    over = { host, handles, state, guides: { upright, level }, line: root.querySelector('.line'), size: root.querySelector('.size') };
  }

  return {
    listen,
    shown,
    /** Everything stands elsewhere. */
    place,
    hear(message) {
      if (message.rules) ({ rules } = message);
      if (!over) return;
      if (typeof message.state === 'string') pretend(message.state);
      if (message.pick) pick(message.pick);
      if (message.type) type(message.type);
      if (message.stop) stop(false);
      if (message.taken && typing) {
        // What was typed until now is a step in the text, with an Undo there.
        Object.assign(typing, { before: [], after: [], last: null });
        goOn();
      }
      if (message.mark) mark(message.mark, message.href);
      if (message.goOn && typing) goOn();
      if ('over' in message) dragOver(message.over);
      if (message.click) {
        const element = named(document.elementFromPoint(message.click.x, message.click.y));
        if (element) tell({ picked: atOf(element), add: message.click.add });
      }
    },
  };
}
