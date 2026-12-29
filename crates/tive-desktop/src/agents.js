const shown = (el) => {
  const box = el.getBoundingClientRect(), style = getComputedStyle(el);
  return box.width > 0 && box.height > 0 && style.visibility !== 'hidden' && style.display !== 'none';
};
const CONTROLS = 'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link],'
  + '[role=tab], [role=menuitem], [role=checkbox], [role=switch], [role=option], [contenteditable=""], [contenteditable=true], [onclick]';
const short = (text, most = 120) => {
  const flat = (text || '').replace(/\s+/g, ' ').trim();
  return flat.length > most ? flat.slice(0, most - 1) + '…' : flat;
};
const nameOf = (el) => short(el.getAttribute('aria-label') || el.labels?.[0]?.innerText || el.innerText
  || el.placeholder || el.title || el.alt || el.querySelector?.('img')?.alt || el.name);
const find = (ref) => {
  const el = (window.__tive || [])[ref - 1];
  if (!el || !el.isConnected) throw new Error(`nothing has the number ${ref} any more; read the page again`);
  return el;
};
function read(query) {
  const all = [...document.querySelectorAll(CONTROLS)].filter(shown);
  window.__tive = all;
  const wanted = query.toLowerCase();
  const controls = all.map((el, ix) => {
    const kind = el.getAttribute('role') || (el.tagName === 'A' ? 'link' : el.tagName === 'INPUT' ? el.type : el.tagName.toLowerCase());
    // Never what someone typed as a password.
    const value = el.type === 'password' ? (el.value ? '(filled)' : '') : ['checkbox', 'radio'].includes(el.type) ? (el.checked ? 'on' : 'off') : el.value;
    return { ref: ix + 1, kind, name: nameOf(el), value: short(value === undefined ? '' : String(value), 80), off: !!el.disabled };
  }).filter((c) => !wanted || `${c.kind} ${c.name}`.toLowerCase().includes(wanted));
  const text = (document.body?.innerText || '').replace(/\n{3,}/g, '\n\n');
  const lines = wanted ? text.split('\n').filter((line) => line.toLowerCase().includes(wanted)).join('\n') : text;
  return JSON.stringify({ address: location.href, title: document.title, text: lines.slice(0, 20000),
    cut: lines.length > 20000, controls: controls.slice(0, 300), more: Math.max(0, controls.length - 300) });
}
function click(ref) {
  const el = find(ref);
  el.scrollIntoView({ block: 'center' });
  const box = el.getBoundingClientRect();
  const at = { bubbles: true, cancelable: true, view: window, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 };
  for (const kind of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) {
    el.dispatchEvent(new (kind.startsWith('pointer') ? PointerEvent : MouseEvent)(kind, at));
  }
  el.focus?.();
  el.click();
}
function press(el, key) {
  const how = { key, code: key.length === 1 ? `Key${key.toUpperCase()}` : key, bubbles: true, cancelable: true };
  const goes = el.dispatchEvent(new KeyboardEvent('keydown', how));
  if (goes && key === 'Enter' && el.form && el.tagName === 'INPUT') el.form.requestSubmit();
  el.dispatchEvent(new KeyboardEvent('keyup', how));
}
function type(ref, text, enter) {
  const el = find(ref);
  el.scrollIntoView({ block: 'center' });
  el.focus();
  if (el.tagName === 'SELECT') {
    const option = [...el.options].find((o) => o.value === text || o.text.trim() === text);
    if (!option) throw new Error(`there is no choice “${text}”`);
    el.value = option.value;
  } else if ('value' in el) {
    // Around whatever a framework put in the way, or it does not notice.
    const own = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(own.prototype, 'value').set.call(el, text);
  } else {
    getSelection().selectAllChildren(el);
    document.execCommand('insertText', false, text);
  }
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  if (enter) press(el, 'Enter');
}
const key = (name) => press(document.activeElement || document.body, name);
function scroll(to) {
  if (to === 'top') window.scrollTo(0, 0);
  else if (to === 'bottom') window.scrollTo(0, document.documentElement.scrollHeight);
  else window.scrollBy(0, (to === 'up' ? -0.85 : 0.85) * innerHeight);
}
// What `watch.js` kept, from the page's own world.
function told(what, failed) {
  const all = window.__tiveLog?.[what] || [];
  const wrong = (one) => one.failed || one.kind === 'error' || one.kind === 'warn';
  return JSON.stringify(failed ? all.filter(wrong) : all);
}
function evaluate(script) {
  const said = (0, eval)(script);
  return typeof said === 'string' ? said : JSON.stringify(said) ?? '';
}
