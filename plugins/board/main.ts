import { existsSync, mkdirSync, readFileSync, renameSync, watch, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { serve, ui, type View } from "tive";

/** `chat` is that of the agent who was given it. */
type Card = { id: string; title: string; detail?: string; chat?: string };
type Column = { id: string; title: string; tone?: "blue" | "yellow" | "purple" | "green"; cards: Card[] };

const EMPTY: Column[] = [
  { id: "todo", title: "To do", tone: "blue", cards: [] },
  { id: "doing", title: "Doing", tone: "yellow", cards: [] },
  { id: "review", title: "To review", tone: "purple", cards: [] },
  { id: "done", title: "Done", tone: "green", cards: [] },
];

// In the project, so that git, agents and everyone who works on it have the same.
const file = (project: string) => join(project, ".tive", "board.json");

function load(project: string): Column[] {
  if (!existsSync(file(project))) return structuredClone(EMPTY);
  return JSON.parse(readFileSync(file(project), "utf8")).columns;
}

/** What the board of a project was before the last changes made here, the newest at the end. */
const before = new Map<string, string[]>();

function undo(project: string) {
  const last = before.get(project)?.pop();
  if (last === undefined) return false;
  save(project, JSON.parse(last), false);
  return true;
}

function save(project: string, columns: Column[], keeps = true) {
  const place = file(project);
  if (keeps) before.set(project, [...(before.get(project) ?? []), JSON.stringify(load(project))].slice(-50));
  mkdirSync(dirname(place), { recursive: true });
  writeFileSync(`${place}.new`, JSON.stringify({ columns }, null, 2) + "\n");
  renameSync(`${place}.new`, place);
}

function column(columns: Column[], id = "todo") {
  const found = columns.find((one) => one.id === id || one.title.toLowerCase() === id.toLowerCase());
  if (!found) throw new Error(`there is no column “${id}”, only: ${columns.map((one) => one.id).join(", ")}`);
  return found;
}

/** Takes a card out of wherever it is. */
function take(columns: Column[], id: string) {
  for (const { cards } of columns) {
    const at = cards.findIndex((card) => card.id === id);
    if (at >= 0) return cards.splice(at, 1)[0];
  }
  throw new Error(`there is no card “${id}”`);
}

function change<T>(project: string, work: (columns: Column[]) => T) {
  const columns = load(project);
  const result = work(columns);
  save(project, columns);
  return result;
}

const add = (project: string, title: string, to?: string, detail?: string) =>
  change(project, (columns) => {
    if (!title?.trim()) throw new Error("a card needs a title");
    const card: Card = { id: Math.random().toString(36).slice(2, 7), title: title.trim(), ...(detail ? { detail } : {}) };
    column(columns, to).cards.push(card);
    return card;
  });

const move = (project: string, id: string, to: string, at = Infinity) =>
  change(project, (columns) => {
    const target = column(columns, to);
    target.cards.splice(at, 0, take(columns, id));
  });

const everyCard = (columns: Column[]) => columns.flatMap((one) => one.cards);

const edit = (project: string, id: string, { title, detail }: { title?: string; detail?: string }) =>
  change(project, (columns) => {
    const card = everyCard(columns).find((one) => one.id === id);
    if (!card) throw new Error(`there is no card “${id}”`);
    if (title?.trim()) card.title = title.trim();
    if (detail !== undefined) card.detail = detail.trim() || undefined;
    return card;
  });

async function give(view: View, card: Card) {
  const { chat } = await view.agent(`${card.title}${card.detail ? `\n\n${card.detail}` : ""}`, { name: card.title });
  change(view.project, (columns) => {
    const same = everyCard(columns).find((one) => one.id === card.id);
    if (!same) return;
    same.chat = chat;
    const doing = columns.find((one) => one.id === "doing");
    if (doing && !doing.cards.includes(same)) doing.cards.push(take(columns, card.id)!);
  });
  // A quick one may be done before we know what it is called, or before anyone hears that it began.
  if (view.state.done.has(chat)) return finished(view.project, chat);
  setTimeout(async () => {
    const now = (await view.blocks()).find((block) => block.id === chat);
    if (now?.state === "done") finished(view.project, chat);
  }, 5000);
}

/** An agent is done with a card: somebody has to look at it now. */
function finished(project: string, chat: string) {
  const columns = load(project);
  const [doing, review] = ["doing", "review"].map((id) => columns.find((one) => one.id === id));
  const card = doing?.cards.find((one) => one.chat === chat);
  if (card && review) move(project, card.id, review.id);
}

const STANDS = { working: { text: "Working", tone: "busy" }, waiting: { text: "Needs you", tone: "bad" }, failed: { text: "Broke off", tone: "bad" } } as const;

function shown(view: View, card: Card, columns: Column[]) {
  const { chat, ...about } = card;
  const how = chat ? view.state.chats[chat] : undefined;
  return {
    ...about,
    badge: STANDS[how as keyof typeof STANDS],
    menu: [
      { title: chat ? "Give it to another agent" : "Give it to an agent", icon: "sparkle", do: () => give(view, card) },
      { title: "Edit", icon: "edit", do: () => (view.state.editing = { id: card.id }) },
      { title: "Remove", icon: "trash", danger: true, do: () => change(view.project, (all) => void take(all, card.id)) },
    ],
  };
}

function editor(view: View, columns: Column[]) {
  const { id, column: to } = view.state.editing;
  const card = everyCard(columns).find((one) => one.id === id);
  if (id && !card) return null;
  const stop = () => (view.state.editing = undefined);
  return ui.form(
    {
      id: `edit-${id ?? to}`,
      submit: card ? "Save" : "Add",
      do: ({ title, detail }) => {
        if (card) edit(view.project, card.id, { title, detail });
        else if (title?.trim()) add(view.project, title, to, detail);
        stop();
      },
    },
    ui.heading(card ? "Card" : `New in ${column(columns, to).title}`),
    ui.input({ id: "title", label: "Title", value: card?.title ?? "", focus: true }),
    ui.input({ id: "detail", label: "More about it, for whoever does it", value: card?.detail ?? "", lines: 6 }),
  );
}

serve({
  async open(view) {
    Object.assign(view.state, { chats: {}, done: new Set<string>() });
    // Someone else may change it: an agent, git, or an editor.
    const folder = dirname(file(view.project));
    mkdirSync(folder, { recursive: true });
    view.state.watcher = watch(folder, () => view.update());
    view.follow(({ event, block }) => {
      if (block.kind !== "chat") return;
      const was = view.state.chats[block.id];
      view.state.chats[block.id] = event === "closed" ? undefined : block.state;
      if (event === "state" && was !== "done" && block.state === "done") {
        view.state.done.add(block.id);
        finished(view.project, block.id);
      } else if (block.state === "working") view.state.done.delete(block.id);
      view.update();
    });
    for (const block of await view.blocks()) if (block.kind === "chat") view.state.chats[block.id] = block.state;
  },
  close: (view) => view.state.watcher?.close(),
  render(view) {
    const columns = load(view.project);
    const open = columns.filter((one) => one.id !== "done").reduce((sum, one) => sum + one.cards.length, 0);
    view.note = open ? `${open} open` : "";
    const wanted = (view.state.find ?? "").toLowerCase();
    const fits = (card: Card) => `${card.title} ${card.detail ?? ""}`.toLowerCase().includes(wanted);
    const done = columns.find((one) => one.id === "done")?.cards.length ?? 0;
    view.menu = [
      { title: "Undo the last change", icon: "undo", do: () => undo(view.project) || view.toast("Nothing was changed here") },
      ...(done ? [{ title: "Take away what is done", icon: "trash", danger: true, confirm: `Really take away ${done}?`, do: () => change(view.project, (all) => void (column(all, "done").cards = [])) }] : []),
    ];
    view.keys = [
      { key: "cmd-z", title: "Undo", do: () => undo(view.project) },
      { key: "n", title: "New card", do: () => (view.state.editing = { column: columns[0].id }) },
    ];
    const board = ui.board({
      id: "board",
      grow: true,
      columns: columns.map(({ cards, ...about }) => ({ ...about, items: cards.filter(fits).map((card) => shown(view, card, columns)) })),
      do: (id) => (view.state.editing = { id }),
      // While some are hidden, a place among those in sight says little about all of them.
      move: ({ id, to, at }) => move(view.project, id, to, wanted ? undefined : at),
      add: (to) => (view.state.editing = { column: to }),
    });
    const isMany = columns.reduce((sum, one) => sum + one.cards.length, 0) > 8;
    return ui.column(
      { gap: "small" },
      (isMany || wanted) && ui.search({ id: "find", value: view.state.find, hint: "Find a card", do: (find) => (view.state.find = find) }),
      ui.split({ id: "split", grow: true, ratio: 0.7, list: board, detail: view.state.editing && editor(view, columns), back: () => (view.state.editing = undefined) }),
    );
  },
  methods: {
    list: (_, { project }) => load(project),
    add: ({ title, detail, column }, { project }) => add(project, title, column, detail),
    move: ({ id, to }, { project }) => move(project, id, to),
    edit: ({ id, title, detail }, { project }) => edit(project, id, { title, detail }),
    remove: ({ id }, { project }) => change(project, (columns) => void take(columns, id)),
  },
});
