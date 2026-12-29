// Runs in every page before its own scripts, and keeps what it says and loads,
// for whoever makes the page and for their agent. Told by `tive browser console`
// and `network`. It stays in the page and goes with it.
(() => {
  if (window.__tiveLog) return;
  const MOST = 400;
  const log = { console: [], network: [] };
  Object.defineProperty(window, '__tiveLog', { value: log });
  const add = (list, one) => { list.push(one); if (list.length > MOST) list.shift(); return one; };
  const say = (value) => {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return value.stack?.includes(value.message) ? value.stack : `${value}\n${value.stack || ''}`.trim();
    if (value instanceof Element) return value.outerHTML.slice(0, 200);
    try { return JSON.stringify(value) ?? String(value); } catch { return String(value); }
  };
  const note = (kind, text) => add(log.console, { kind, text: text.slice(0, 2000), at: Date.now() });
  for (const kind of ['debug', 'log', 'info', 'warn', 'error']) {
    const own = console[kind];
    console[kind] = function (...all) {
      note(kind, all.map(say).join(' '));
      return own.apply(this, all);
    };
  }
  addEventListener('error', (event) => {
    const from = event.target;
    if (from && from !== window && from.tagName) {
      const address = from.src || from.href || '';
      note('error', `could not load ${from.tagName.toLowerCase()} ${address}`);
      const known = log.network.findLast((one) => one.address === address);
      if (known) known.failed = true;
      else add(log.network, { method: 'GET', address, status: 0, kind: from.tagName.toLowerCase(), failed: true });
      return;
    }
    note('error', `${event.message}${event.filename ? `\n    at ${event.filename}:${event.lineno}:${event.colno}` : ''}`);
  }, true);
  addEventListener('unhandledrejection', (event) => note('error', `not handled: ${say(event.reason)}`));
  addEventListener('securitypolicyviolation', (event) => {
    note('error', `${event.blockedURI} was blocked by the page's policy (${event.violatedDirective})`);
  });
  const whole = (address) => { try { return new URL(address, document.baseURI).href; } catch { return String(address); } };
  const begin = (method, address, kind) => {
    const from = performance.now();
    const one = add(log.network, { method: String(method).toUpperCase(), address: whole(address), kind, waits: true });
    return (status, why) => {
      delete one.waits;
      one.status = status;
      one.ms = Math.round(performance.now() - from);
      if (why) one.why = why;
      if (!status || status >= 400) one.failed = true;
    };
  };
  const fetches = window.fetch;
  if (fetches) {
    window.fetch = function (what, how) {
      const done = begin(how?.method || what?.method || 'GET', what?.url || what, 'fetch');
      const answer = fetches.apply(this, arguments);
      answer.then((said) => done(said.status), (why) => done(0, String(why?.message || why)));
      return answer;
    };
  }
  const { open, send } = XMLHttpRequest.prototype;
  XMLHttpRequest.prototype.open = function (method, address) {
    this.__tive = [method, address];
    return open.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function () {
    if (this.__tive) {
      const done = begin(...this.__tive, 'xhr');
      this.addEventListener('loadend', () => done(this.status));
    }
    return send.apply(this, arguments);
  };
  // All the rest that it loads.
  try {
    new PerformanceObserver((list) => {
      for (const one of list.getEntries()) {
        if (['fetch', 'xmlhttprequest'].includes(one.initiatorType)) continue;
        const status = one.responseStatus || undefined;
        const failed = status >= 400 || undefined;
        add(log.network, { method: 'GET', address: one.name, kind: one.initiatorType, status, ms: Math.round(one.duration), failed });
      }
    }).observe({ type: 'resource', buffered: true });
  } catch { /* An old browser. */ }
})();
