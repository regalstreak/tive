// Pointing at a thing on a page. `pick()` begins, `picked()` says what came of it
// as JSON, or nothing yet; `unpick()` ends it. Runs apart from the page.
function unpick() {
  window.__tivePick?.end();
  delete window.__tivePick;
}
function pick() {
  unpick();
  const frame = document.createElement('div'), label = document.createElement('div');
  const look = 'position:fixed;z-index:2147483647;pointer-events:none;margin:0;box-sizing:border-box;';
  frame.style.cssText = look + 'border:2px solid #3b8cff;background:rgba(59,140,255,.16);border-radius:4px;display:none';
  label.style.cssText = look + 'background:#3b8cff;color:#fff;font:12px/18px ui-monospace,monospace;padding:1px 7px;border-radius:4px;display:none;max-width:70vw;overflow:hidden;white-space:nowrap;text-overflow:ellipsis';
  document.documentElement.append(frame, label);
  let at = null;
  const state = { said: '' };
  const name = (el) => el.tagName.toLowerCase() + (el.id ? `#${el.id}` : '')
    + [...el.classList].slice(0, 3).map((one) => `.${one}`).join('');
  const mark = (el) => {
    at = el;
    const box = el.getBoundingClientRect();
    Object.assign(frame.style, { display: 'block', left: `${box.x}px`, top: `${box.y}px`, width: `${box.width}px`, height: `${box.height}px` });
    label.textContent = `${name(el)}  ${Math.round(box.width)} × ${Math.round(box.height)}`;
    const above = box.y > 24;
    Object.assign(label.style, { display: 'block', left: `${Math.max(2, box.x)}px`, top: `${above ? box.y - 22 : Math.min(innerHeight - 22, box.bottom + 2)}px` });
  };
  // The shortest way to it that leads nowhere else.
  const way = (el) => {
    const one = (text) => { try { return document.querySelectorAll(text).length === 1; } catch { return false; } };
    const test = el.getAttribute('data-testid');
    if (test && one(`[data-testid="${CSS.escape(test)}"]`)) return `[data-testid="${test}"]`;
    const steps = [];
    for (let here = el; here && here !== document.documentElement; here = here.parentElement) {
      if (here.id && one(`#${CSS.escape(here.id)}`)) { steps.unshift(`#${CSS.escape(here.id)}`); break; }
      const same = [...(here.parentElement?.children || [])].filter((other) => other.tagName === here.tagName);
      const tag = here.tagName.toLowerCase();
      steps.unshift(same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(here) + 1})` : tag);
      if (one(steps.join(' > '))) break;
    }
    return steps.join(' > ');
  };
  const describe = (el) => {
    const box = el.getBoundingClientRect(), style = getComputedStyle(el);
    const copy = el.cloneNode(true);
    // Never what someone typed as a password.
    for (const field of [copy, ...copy.querySelectorAll('input')]) if (field.type === 'password') field.removeAttribute('value');
    const html = copy.outerHTML.replace(/\s+/g, ' ');
    const looks = ['color', 'background-color', 'font-size', 'font-weight', 'display', 'padding', 'margin', 'border-radius'];
    return JSON.stringify({
      address: location.href, name: name(el), way: way(el), text: (el.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 300),
      html: html.length > 1200 ? html.slice(0, 1200) + '…' : html,
      style: looks.map((one) => `${one}: ${style.getPropertyValue(one)}`).join('; '),
      box: [box.x, box.y, box.width, box.height].map(Math.round), room: [innerWidth, innerHeight],
    });
  };
  const under = (event) => {
    const el = event.target;
    return el instanceof Element && el !== document.documentElement ? el : document.body;
  };
  const stop = (event) => { event.preventDefault(); event.stopImmediatePropagation(); };
  const moves = (event) => mark(under(event));
  const chooses = (event) => {
    stop(event);
    const said = describe(at || under(event));
    state.end();
    // The picture that is taken next must not have our frame in it.
    requestAnimationFrame(() => setTimeout(() => { state.said = said; }, 30));
  };
  const keys = (event) => {
    if (event.key === 'Escape') { stop(event); state.end(); state.said = '{}'; }
    // Up to what is around it, and down again to what was pointed at.
    if (event.key === 'ArrowUp' && at?.parentElement && at !== document.body) { stop(event); mark(at.parentElement); }
  };
  const all = [['pointermove', moves], ['mousedown', stop], ['mouseup', stop], ['pointerdown', stop], ['pointerup', stop],
    ['click', chooses], ['keydown', keys]];
  all.forEach(([what, does]) => window.addEventListener(what, does, true));
  state.end = () => {
    all.forEach(([what, does]) => window.removeEventListener(what, does, true));
    frame.remove();
    label.remove();
  };
  window.__tivePick = state;
}
function picked() {
  const said = window.__tivePick?.said;
  if (said) delete window.__tivePick;
  // It went to another page meanwhile.
  return window.__tivePick || said ? said : '{}';
}
