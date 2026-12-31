// Shows a page that the parent sends, and tells the parent what happens on it. The page comes
// from somebody else, so this runs without any access to the parent.
let page = 0;
/** The parent knows from the number whether this is still about the page that it shows. */
const tell = (message) => parent.postMessage({ ...message, page }, '*');
const design = designer(tell);

function answers(form, button) {
  const data = button ? new FormData(form, button) : new FormData(form);
  return [...data].map(([name, value]) => [name, typeof value === 'string' ? value : value.name]);
}

// A form that a script sends makes no event.
HTMLFormElement.prototype.submit = function () {
  tell({ sent: answers(this) });
};

function listenForPreview() {
  // After the scripts of the page, which may have a reason to stop it.
  addEventListener('submit', (e) => {
    if (e.defaultPrevented) return;
    e.preventDefault();
    tell({ sent: answers(e.target, e.submitter) });
  });
  addEventListener('click', (e) => {
    const link = e.target instanceof Element ? e.target.closest('a[href], area[href]') : null;
    if (link && !link.getAttribute('href').startsWith('#')) e.preventDefault();
  });
}
/** Whoever may only look at a page changes nothing on it. */
function listenForNothing() {
  for (const name of ['mousedown', 'click', 'submit', 'beforeinput', 'dragstart', 'drop']) addEventListener(name, (e) => e.preventDefault(), true);
}

function show(html, mode) {
  const top = mode === 'preview' ? 0 : scrollY;
  // This also removes every listener.
  document.open();
  listen();
  ({ design: design.listen, look: listenForNothing, preview: listenForPreview })[mode]();
  document.write(html);
  document.close();
  if (mode === 'design') design.shown();
  const back = () => scrollTo({ top, behavior: 'instant' });
  back();
  // Without its pictures the page may have been too short for that.
  if (top) addEventListener('load', back, { once: true });
}

/** Fonts that this computer may not have. */
function bring(fonts) {
  for (const { family, weight, style, data } of fonts) document.fonts.add(new FontFace(family, data, { weight, style }));
  document.fonts.ready.then(design.place);
}

function listen() {
  addEventListener('message', (e) => {
    if (e.source !== parent) return;
    if (typeof e.data.show === 'string') {
      page = e.data.page;
      show(e.data.show, e.data.mode);
    }
    if (e.data.fonts) bring(e.data.fonts);
    design.hear(e.data);
  });
}

listen();
tell({ ready: true });
