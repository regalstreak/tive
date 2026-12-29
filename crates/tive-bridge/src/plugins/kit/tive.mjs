// The kit for plugins of Tive in JavaScript and TypeScript. See GUIDE.md.
// It speaks JSON-RPC, one message a line, on stdin and stdout; nothing here is needed to do the same.

import { createInterface } from "node:readline";

const out = process.stdout;
let last = 0;
const waiting = new Map();

/** Says something to Tive. */
const say = (frame) => out.write(JSON.stringify({ jsonrpc: "2.0", ...frame }) + "\n");

/** Asks Tive for something, and resolves with the answer. */
function ask(method, params) {
  const id = ++last;
  return new Promise((resolve, reject) => {
    waiting.set(id, { resolve, reject });
    say({ id, method, params });
  });
}

// What a plugin prints is for its log. Only we speak to Tive.
for (const name of ["log", "info", "debug"]) console[name] = (...all) => console.error(...all);

const described = (type) => (props = {}) => ({ type, ...props });
/** `ui.column([..])`, `ui.column(a, b)` or `ui.column({gap: "large"}, a, b)`. */
const holding = (type) => (...all) => {
  const first = all[0];
  const isProps = first && typeof first === "object" && !Array.isArray(first) && !("type" in first);
  const props = isProps ? all.shift() : {};
  const children = [...(props.children ?? []), ...all].flat(9).filter((part) => part !== null && part !== undefined && part !== false && part !== "");
  return { type, ...props, children };
};

export const ui = {
  column: holding("column"),
  row: holding("row"),
  card: holding("card"),
  section: (title, ...children) => ({ ...holding("section")(...children), title }),
  form: holding("form"),
  split: described("split"),
  panes: described("panes"),
  tree: described("tree"),
  tabs: described("tabs"),
  divider: described("divider"),
  space: described("space"),
  text: (text, props = {}) => ({ type: "text", text: String(text ?? ""), ...props }),
  title: (text, props = {}) => ({ type: "text", text: String(text ?? ""), size: "title", ...props }),
  heading: (text, props = {}) => ({ type: "text", text: String(text ?? ""), size: "heading", ...props }),
  note: (text, props = {}) => ({ type: "text", text: String(text ?? ""), size: "small", tone: "muted", ...props }),
  markdown: (text, props = {}) => ({ type: "markdown", text: String(text ?? ""), ...props }),
  code: (text, language, props = {}) => ({ type: "code", text: String(text ?? ""), language, ...props }),
  diff: (text, props = {}) => ({ type: "diff", text: String(text ?? ""), ...props }),
  picture: (path, props = {}) => ({ type: "picture", path, ...props }),
  media: (path, props = {}) => ({ type: "media", path, ...props }),
  icon: (name, props = {}) => ({ type: "icon", name, ...props }),
  badge: (text, tone, props = {}) => ({ type: "badge", text: String(text ?? ""), tone, ...props }),
  progress: (value, props = {}) => ({ type: "progress", value, ...props }),
  chart: described("chart"),
  /** `ui.facts({Size: "3 MB", Kind: "PNG"})` */
  facts: (items) => ({ type: "facts", items: Array.isArray(items) ? items : Object.entries(items).map(([label, value]) => ({ label, value: String(value ?? "") })) }),
  empty: (title, detail, props = {}) => ({ type: "empty", title, detail, ...props }),
  button: (label, action, props = {}) => ({ type: "button", label, do: action, ...props }),
  input: described("input"),
  search: described("search"),
  toggle: described("toggle"),
  choice: described("choice"),
  list: described("list"),
  table: described("table"),
  board: described("board"),
  drawing: described("drawing"),
  /** Another block, alive: `ui.block("terminal:ID", { height: 300 })`. */
  block: (block, props = {}) => ({ type: "block", block, ...props }),
  /** The same thing in several ways, of which each screen shows one:
      `ui.looks([{ id: "list", title: "List", icon: "list", part }, ..], { first: view.wide ? "map" : "list" })`. */
  looks: (looks, { first = looks[0]?.id, screen = "look", ...props } = {}) =>
    ui.column(
      { grow: true, ...props },
      looks.length > 1 && ui.tabs({ screen, value: first, options: looks.map(({ part, ...option }) => option) }),
      looks.map(({ id, part }) => ({ ...(typeof part === "string" ? ui.text(part) : part), ...(looks.length > 1 && { when: { [screen]: id } }) })),
    ),
};

const shaped = (shape) => (props = {}) => ({ shape, ...props });
/** What lies in a `ui.drawing`: `draw.rect({ x: 0, y: 0, w: 80, h: 40, fill: "blue" })`. */
export const draw = {
  rect: shaped("rect"),
  circle: shaped("circle"),
  line: shaped("line"),
  text: (text, props = {}) => ({ shape: "text", text: String(text ?? ""), ...props }),
  picture: (path, props = {}) => ({ shape: "picture", path, ...props }),
  icon: (icon, props = {}) => ({ shape: "icon", icon, ...props }),
  block: (block, props = {}) => ({ shape: "block", block, ...props }),
};

const named = (block) => ({ ...block, block: `${block.kind}:${block.id}` });
const followers = [];

/** What can be asked of Tive, about a view if there is one. */
const wishes = (view) => ({
  /** A few words that show for a moment. */
  toast: (text) => ask("toast", { view, text: String(text) }),
  /** Puts something into the message box. */
  compose: (text) => ask("compose", { view, text }),
  openLink: (url) => ask("link", { view, url }),
  copy: (text) => ask("copy", { view, text }),
  /** Shows a file, with whatever shows such files. */
  openFile: (path, options = {}) => ask("open_file", { view, path, ...options }),
  /** `show` is "beside", "float", "tab" or "window", which a phone shows as a page. With `show: false` it is only made, to lie in this view as `ui.block("view:" + id)`. */
  openView: (name, params = {}, plugin, options = {}) => ask("open_view", { view, name, params, plugin, ...options }),
  /** Closes this view, as a window does once it has done its work. */
  close: () => ask("close_view", { view }),
  /** Whatever `tive api` lists, about this project: `view.tive("terminal_text", { terminal: id })`. */
  tive: (method, params = {}) => ask("tive", { view, method, params }),
  /** What there is in this project. `block` is what `ui.block` and `draw.block` take. */
  blocks: async () => (await ask("tive", { view, method: "blocks" })).blocks.map(named),
  /** `work({event, block})` whenever a block is opened, renamed, closed, or has another state. */
  follow(work) {
    followers.push({ view: this, work });
    return ask("follow", { view });
  },
  /** Starts an agent on a task: beside the chat this was opened from, or with `new` in one of its own. */
  agent: (text, options = {}) => ask("agent", { view, text, ...options }),
  /** Runs a command in a terminal that the user can watch. */
  run: (command, options = {}) => ask("run", { view, command, ...options }),
  /** Calls a method of another plugin. */
  call: (plugin, method, params = {}) => ask("call", { view, plugin, method, params }),
  /** Moves a file to where the system keeps what was thrown away. */
  trash: (path) => ask("trash", { path }),
});

/** What all views of a project share, as Tive keeps it. */
class Shared {
  static #sent = 0;
  static #all = new Map();
  #mine = new Map();
  values = {};

  constructor(project) {
    this.project = project;
  }

  static of(project) {
    let shared = Shared.#all.get(project);
    if (!shared) Shared.#all.set(project, (shared = new Shared(project)));
    return shared;
  }

  /** `null` takes a value away. Resolves once Tive has it, and fails if it does not take it. */
  share(set, options = {}) {
    if (typeof set === "function") set = set(this.values);
    // As it will be elsewhere: without functions, and nobody else's to change.
    set = JSON.parse(JSON.stringify(set, (_, value) => (value === undefined ? null : value)));
    Shared.#sent += 1;
    for (const name of Object.keys(set)) this.#mine.set(name, Shared.#sent);
    this.#take(set);
    return ask("share", { project: this.project, set, ...options });
  }

  step(method) {
    Shared.#sent += 1;
    return ask(method, { project: this.project });
  }

  /** From elsewhere. What is older than our own is left out. */
  hear(set, heard) {
    this.#take(Object.fromEntries(Object.entries(set).filter(([name]) => (this.#mine.get(name) ?? 0) <= heard)));
  }

  #take(set) {
    // The same object, so that whoever has it sees what is new.
    for (const [name, value] of Object.entries(set)) {
      if (value === null) delete this.values[name];
      else this.values[name] = value;
    }
  }
}

class View {
  #plugin;
  #handlers = new Map();
  #rows = new Map();
  // Of rows, which stay on screen over many a drawing.
  #ofRows = new Map();
  #timers = [];
  #due = false;
  #kept;
  #isClosed = false;

  constructor(about, plugin) {
    this.#plugin = plugin;
    this.id = about.view;
    this.name = about.name;
    /** What it was opened with. */
    this.params = about.params ?? {};
    /** The folder of the project. */
    this.project = about.project;
    this.chat = about.chat;
    /** What `keep` was given last, also after a restart. */
    this.kept = about.kept ?? undefined;
    this.#kept = this.kept;
    this.wide = about.wide;
    this.visible = about.visible;
    /** Whatever the plugin wants to remember while it runs. */
    this.state = {};
    Object.assign(this, wishes(about.view));
    // `({ shared, share }) => ..` takes a view as well as what a method is given.
    for (const name of ["share", "undo", "redo", "keep", "update"]) this[name] = this[name].bind(this);
  }

  /** What all views of this plugin share in the project, by name. Changed with `share`. */
  get shared() {
    return Shared.of(this.project).values;
  }

  /** `share({ turn: "white" })`; with `live: true` not kept, with `undo: false` not to be undone. */
  share(set, options) {
    const done = Shared.of(this.project).share(set, options);
    this.redraw?.();
    return done;
  }

  undo() {
    return Shared.of(this.project).step("undo");
  }

  redo() {
    return Shared.of(this.project).step("redo");
  }

  /** Remembers something small over restarts and changes of the code: as `kept`. */
  keep(value) {
    this.kept = this.#kept = value;
    this.update();
  }

  /** Draws again. Not needed at the end of what a part does. */
  update() {
    if (this.#due || this.#isClosed) return;
    this.#due = true;
    setImmediate(() => this.#draw());
  }

  /** Does something every so many milliseconds, while someone looks. Draws after it. */
  every(ms, work) {
    this.#timers.push(setInterval(() => this.visible && this.run_(work), ms));
  }

  /** Runs something of the plugin, says so if it fails, and draws. */
  async run_(work, ...given) {
    try {
      const doing = work(...given);
      this.update();
      return await doing;
    } catch (error) {
      console.error(error?.stack ?? error);
      this.toast(error?.message ?? String(error));
    } finally {
      this.update();
    }
  }

  async #draw() {
    this.#due = false;
    if (this.#isClosed) return;
    let tree;
    // What is on screen works until there is something else.
    const [handlers, rows] = [new Map(), new Map()];
    try {
      tree = await this.#plugin.render(this);
      if (Array.isArray(tree)) tree = ui.column(tree);
      tree ??= ui.empty("Nothing to show");
      // Of the view as a whole.
      tree = { ...tree, ...(this.keys && { keys: this.keys }), ...(this.menu && { menu: this.menu }) };
      tree = this.#plain(tree ?? ui.empty("Nothing to show"), "", handlers, rows);
      [this.#handlers, this.#rows] = [handlers, rows];
    } catch (error) {
      console.error(error?.stack ?? error);
      tree = ui.empty("This could not be drawn", String(error?.message ?? error), { icon: "warning" });
    }
    say({ method: "show", params: { view: this.id, tree, title: this.title, icon: this.icon, state: this.status, note: this.note ?? "", kept: this.#kept } });
  }

  /** Functions stay here, and are known by where they are. What has an `id` is known by that. */
  #plain(value, at, handlers, rows) {
    if (typeof value === "function") {
      handlers.set(at, value);
      return at;
    }
    if (Array.isArray(value)) {
      return value.map((one, ix) => this.#plain(one, `${at}/${one && typeof one === "object" && one.id !== undefined ? "#" + one.id : ix}`, handlers, rows));
    }
    if (value && typeof value === "object") {
      const plain = {};
      for (const [name, one] of Object.entries(value)) {
        if (one === undefined) continue;
        if (name === "rows" && typeof one === "function") {
          const list = value.id ?? at;
          rows.set(list, one);
          plain.id = list;
          continue;
        }
        plain[name] = this.#plain(one, `${at}/${name}`, handlers, rows);
      }
      return plain;
    }
    return value;
  }

  event(action, value) {
    const work = this.#handlers.get(action) ?? this.#ofRows.get(action);
    if (work) return this.run_(work, value, this);
    if (this.#plugin.event) return this.run_(this.#plugin.event, this, action, value);
  }

  async rows(list, from, count) {
    // It may still be opening what these are rows of.
    for (let tries = 0; !this.#rows.has(list) && !this.#isClosed && tries < 200; tries++) await new Promise((done) => setTimeout(done, 25));
    const work = this.#rows.get(list);
    if (!work) return { rows: [] };
    const rows = await work({ from, count, view: this });
    if (this.#ofRows.size > 50_000) this.#ofRows.clear();
    return { rows: this.#plain(rows, `${list}/rows/${from}`, this.#ofRows, new Map()) };
  }

  show(on, wide) {
    this.visible = on;
    if (wide !== undefined) this.wide = wide;
    if (on) this.update();
  }

  end() {
    this.#isClosed = true;
    for (let ix = followers.length; ix--; ) if (followers[ix].view === this) followers.splice(ix, 1);
    this.#timers.forEach(clearInterval);
  }
}

/** Runs the plugin. See `Plugin` in tive.d.ts. */
export function serve(plugin) {
  const views = new Map();
  const kind = (name) => plugin.views?.[name] ?? plugin;
  const tive = wishes();

  const answers = {
    initialize: async (about) => {
      Object.assign(tive, { data: about.data, plugin: about.plugin });
      await plugin.start?.(tive);
      return { protocol: 1 };
    },
    rows: ({ view, list, from, count }) => views.get(view)?.rows(list, from ?? 0, count) ?? { rows: [] },
    call: async ({ method, params, view, project }) => {
      const work = plugin.methods?.[method];
      if (!work) throw new Error(`there is no method “${method}”`);
      const shared = Shared.of(project);
      const about = { view: views.get(view), project, tive, share: (set, options) => shared.share(set, options) };
      const result = await work(params, Object.defineProperty(about, "shared", { get: () => shared.values }));
      views.forEach((view) => view.update());
      return result ?? null;
    },
  };
  const hears = {
    open: async (about) => {
      views.get(about.view)?.end();
      const view = new View(about, kind(about.name));
      // Others look at the same.
      view.redraw = () => views.forEach((one) => one.project === view.project && one.update());
      views.set(view.id, view);
      const opening = kind(about.name).open;
      if (opening) await view.run_(() => opening(view));
      else view.update();
    },
    close: ({ view }) => {
      const gone = views.get(view);
      if (!gone) return;
      gone.end();
      views.delete(view);
      return kind(gone.name).close?.(gone);
    },
    visible: ({ view, visible, wide }) => views.get(view)?.show(visible, wide),
    happened: ({ event, block, project }) => {
      for (const { view, work } of [...followers]) {
        if (view.project !== undefined && view.project !== project) continue;
        const about = { event, block: named(block) };
        if (view.run_) view.run_(work, about);
        else Promise.resolve(work(about)).catch((error) => console.error(error?.stack ?? error));
      }
    },
    shared: ({ project, set, heard }) => {
      Shared.of(project).hear(set, heard);
      views.forEach((view) => view.project === project && view.update());
    },
    event: ({ view, action, value }) => views.get(view)?.event(action, value),
  };

  createInterface({ input: process.stdin, crlfDelay: Infinity }).on("line", async (line) => {
    let frame;
    try {
      frame = JSON.parse(line);
    } catch {
      return;
    }
    const { id, method, params } = frame;
    if (!method) {
      const waits = waiting.get(id);
      waiting.delete(id);
      if (frame.error) waits?.reject(new Error(frame.error.message));
      else waits?.resolve(frame.result);
      return;
    }
    try {
      const result = await (answers[method] ?? hears[method])?.(params ?? {});
      if (id !== undefined) say({ id, result: result ?? null });
    } catch (error) {
      // A method that refuses is no fault of the program: one line. What the system or the language throws is told whole.
      const refuses = method === "call" && error?.constructor === Error && error.code === undefined;
      console.error(refuses ? `${params?.method}: ${error.message}` : (error?.stack ?? error));
      if (id !== undefined) say({ id, error: { code: -32000, message: error?.message ?? String(error) } });
    }
    // Tive is gone, and there is nobody to do anything for.
  }).on("close", () => process.exit(0));

  return tive;
}

process.on("unhandledRejection", (error) => console.error(error?.stack ?? error));
