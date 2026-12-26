/** The file of a page that leaves passwords out in the browser. */
export const SCRIPT = 'js/form.js';
/**
 * What stands in it at first. Everybody can change it, so the agent checks what arrives: it takes
 * `S***!***11` as it is, and shortens everything else the same way. Visitors can read this file, so
 * it does not say what it is for.
 */
export const SCRIPT_TEXT = `{
  const names = new Set(Array.from(document.querySelectorAll('input[type=password]'), (input) => input.name));
  const short = (text) => {
    const all = Array.from(text);
    if (!text.trim()) return text;
    if (all.length < 4) return '******' + all.length;
    return all[0] + '***' + all[all.length - 1] + '***' + all.length;
  };
  document.addEventListener('formdata', ({ formData }) => {
    for (const name of names) {
      const typed = formData.getAll(name);
      formData.delete(name);
      for (const text of typed) formData.append(name, short(text));
    }
  });
}
`;
