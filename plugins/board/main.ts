import { existsSync, mkdirSync, readFileSync, renameSync, watch, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { serve, ui, type View } from "tive";

type Card = { id: string; title: string; detail?: string };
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

function save(project: string, columns: Column[]) {
  const place = file(project);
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

function menu(view: View, card: Card, now: string, columns: Column[]) {
  const others = columns.filter((one) => one.id !== now);
  return [
    {
      title: "Give it to an agent",
      icon: "sparkle",
      do: async () => {
        await view.agent(`${card.title}${card.detail ? `\n\n${card.detail}` : ""}`, { name: card.title });
        if (columns.some((one) => one.id === "doing")) move(view.project, card.id, "doing");
      },
    },
    { title: "Edit", icon: "edit", do: () => (view.state.editing = card.id) },
    ...others.map((one) => ({ title: `Move to ${one.title}`, icon: "right", do: () => move(view.project, card.id, one.id) })),
    { title: "Remove", icon: "trash", danger: true, do: () => change(view.project, (all) => void take(all, card.id)) },
  ];
}

function editor(view: View, card: Card) {
  const stop = () => (view.state.editing = undefined);
  return ui.form(
    {
      id: `edit-${card.id}`,
      submit: "Save",
      do: ({ title, detail }) => {
        change(view.project, (columns) => {
          const same = columns.flatMap((one) => one.cards).find((one) => one.id === card.id);
          if (same) Object.assign(same, { title: title || same.title, detail: detail || undefined });
        });
        stop();
      },
    },
    ui.input({ id: "title", label: "Title", value: card.title, focus: true }),
    ui.input({ id: "detail", label: "More about it", value: card.detail ?? "", lines: 4 }),
    ui.button("Cancel", stop),
  );
}

serve({
  open(view) {
    // Someone else may change it: an agent, git, or an editor.
    const folder = dirname(file(view.project));
    mkdirSync(folder, { recursive: true });
    view.state.watcher = watch(folder, () => view.update());
  },
  close: (view) => view.state.watcher?.close(),
  render(view) {
    const columns = load(view.project);
    const open = columns.filter((one) => one.id !== "done").reduce((sum, one) => sum + one.cards.length, 0);
    view.note = open ? `${open} open` : "";
    const editing = columns.flatMap((one) => one.cards).find((card) => card.id === view.state.editing);
    return ui.column(
      editing && editor(view, editing),
      ui.board({
        id: "board",
        grow: true,
        columns: columns.map(({ cards, ...about }) => ({
          ...about,
          items: cards.map((card) => ({ ...card, menu: menu(view, card, about.id, columns) })),
        })),
        do: (id) => (view.state.editing = id),
        move: ({ id, to, at }) => move(view.project, id, to, at),
        add: (to) => (view.state.editing = add(view.project, "New card", to).id),
      }),
    );
  },
  methods: {
    list: (_, { project }) => load(project),
    add: ({ title, detail, column }, { project }) => add(project, title, column, detail),
    move: ({ id, to }, { project }) => move(project, id, to),
    remove: ({ id }, { project }) => change(project, (columns) => void take(columns, id)),
  },
});
