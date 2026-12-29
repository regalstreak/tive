import { draw, serve, ui } from "tive";

/** What lies on the board, by id. An arrow has only what it joins, so that it follows both. */
type Thing = { kind: string; at: number; path?: string; x?: number; y?: number; w?: number; h?: number; text?: string; color?: string; points?: number[]; from?: string; to?: string };
type Things = Record<string, Thing>;

const COLORS = ["yellow", "blue", "green", "pink", "orange", "purple", "grey"];
const SIZES = { note: [170, 120], box: [180, 90], circle: [130, 130] };
const TOOLS = [
  { id: "move", title: "Move", icon: "target" },
  { id: "pen", title: "Pen", icon: "edit" },
  { id: "rect", title: "Box", icon: "grid" },
  { id: "arrow", title: "Arrow", icon: "right" },
];

const thingsOf = (shared): Things => shared.things ?? {};
const made = () => Math.random().toString(36).slice(2, 8);
const middle = (one: Thing) => [one.x + one.w / 2, one.y + one.h / 2];

/** Where a line from the middle of a thing leaves it. */
const edge = (one: Thing, [x, y]) => {
  const [cx, cy] = middle(one);
  const [dx, dy] = [x - cx, y - cy];
  const out = Math.min(one.w / 2 / Math.max(Math.abs(dx), 0.01), one.h / 2 / Math.max(Math.abs(dy), 0.01), 1);
  return [cx + dx * out, cy + dy * out];
};

const free = (things: Things, w: number) => {
  const all = Object.values(things).filter((one) => one.w);
  if (!all.length) return { x: 0, y: 0 };
  const right = Math.max(...all.map((one) => one.x + one.w));
  const left = Math.min(...all.map((one) => one.x));
  const bottom = Math.max(...all.map((one) => one.y + one.h));
  return right - left + w < 900 ? { x: right + 30, y: Math.min(...all.map((one) => one.y)) } : { x: left, y: bottom + 30 };
};

const known = ({ x, y, w, h, text, color, from, to }: any) => {
  if (color && !COLORS.includes(color)) throw new Error(`there is no color “${color}”; there is ${COLORS.join(", ")}`);
  const numbers = Object.entries({ x, y, w, h }).filter(([, value]) => value !== undefined).map(([key, value]) => [key, Math.round(Number(value))]);
  if (numbers.some(([, value]) => !Number.isFinite(value))) throw new Error("x, y, w and h are numbers");
  const others = Object.entries({ text, color, from, to }).filter(([, value]) => value !== undefined);
  return Object.fromEntries([...numbers, ...others]);
};

function add(given, { shared, share }) {
  const things = thingsOf(shared), id = made(), kind = given.kind ?? "note";
  if (kind === "arrow") {
    if (!things[given.from] || !things[given.to]) throw new Error("an arrow needs `from` and `to`, the ids of two things");
  } else if (!SIZES[kind]) throw new Error("kind is note, box, circle or arrow");
  const [w, h] = SIZES[kind] ?? [];
  const thing = kind === "arrow" ? { kind, at: Date.now(), ...known(given) } : { kind, at: Date.now(), w, h, ...free(things, w), color: kind === "note" ? "yellow" : "blue", ...known(given) };
  share({ things: { ...things, [id]: thing } });
  return { id };
}

function change({ id, ...given }, { shared, share }, how = {}) {
  const things = thingsOf(shared);
  if (!things[id]) throw new Error("that is not on the board");
  share({ things: { ...things, [id]: { ...things[id], ...known(given) } } }, how);
}

function remove({ id }, { shared, share }) {
  if (id === "all") return share({ things: {} });
  share({ things: Object.fromEntries(Object.entries(thingsOf(shared)).filter(([key, one]) => key !== id && one.from !== id && one.to !== id)) });
}

function shape(id: string, one: Thing, things: Things, view) {
  const menu = [
    ...(one.color && !one.points ? COLORS.map((color) => ({ title: color[0].toUpperCase() + color.slice(1), icon: color === one.color ? "check" : "circle", do: () => change({ id, color }, view) })) : []),
    { title: "Remove", icon: "trash", danger: true, do: () => remove({ id }, view) },
  ];
  if (one.kind === "arrow") {
    const [from, to] = [things[one.from], things[one.to]];
    if (!from || !to) return null;
    return draw.line({ id, points: [...edge(from, middle(to)), ...edge(to, middle(from))], arrow: "end", line: "text", thick: 2, menu, name: "Arrow" });
  }
  if (one.points) return draw.line({ id, points: one.points, smooth: true, line: one.color ?? "text", thick: 3, menu, name: "Drawn by hand" });
  const about = { id, x: one.x, y: one.y, w: one.w, h: one.h, text: one.text, name: one.text || one.kind, fill: one.color, drag: true, resize: true, menu, do: () => choose(view, id) };
  if (one.kind === "picture") return draw.picture(one.path, { ...about, fill: undefined, round: 6, name: one.path.split("/").at(-1) });
  if (one.kind === "circle") return draw.circle({ ...about, soft: true, line: one.color });
  return draw.rect({ ...about, soft: true, line: one.kind === "box" ? one.color : "none", round: one.kind === "box" ? 12 : 4, size: 15 });
}

/** In the hand of the arrow a tap begins it, and the next one ends it. */
function choose(view, id: string) {
  const { tool, chosen } = view.state;
  if (tool === "arrow" && chosen && chosen !== id) {
    add({ kind: "arrow", from: chosen, to: id }, view);
    view.state.chosen = null;
  } else view.state.chosen = chosen === id && tool !== "arrow" ? null : id;
}

serve({
  open(view) {
    Object.assign(view.state, { tool: "move", color: "yellow", chosen: null });
  },
  render(view) {
    const { tool, color, chosen } = view.state;
    const things = thingsOf(view.shared);
    const all = Object.entries(things).sort(([, a], [, b]) => a.at - b.at);
    const one = things[chosen];
    view.note = all.length ? `${all.length} things` : "";
    view.keys = [
      { key: "backspace", title: "Remove what is chosen", do: () => one && remove({ id: chosen }, view) },
      { key: "n", title: "New note", do: () => (view.state.chosen = add({ kind: "note", color }, view).id) },
    ];
    view.menu = [
      { title: "Undo", icon: "undo", do: () => view.undo() },
      { title: "Clear the board", icon: "trash", danger: true, confirm: "Take everything off? Undo brings it back.", do: () => remove({ id: "all" }, view) },
    ];
    const board = ui.drawing({
      id: "board", grow: true, grid: "dots", name: "Whiteboard",
      tool: { pen: "pen", rect: "rect" }[tool],
      chosen: one ? [chosen] : [],
      do: ({ id }) => !id && (view.state.chosen = null),
      move: ({ id, x, y }) => change({ id, x, y }, view),
      size: ({ id, w, h }) => change({ id, w: Math.max(w, 44), h: Math.max(h, 44) }, view),
      drop: ({ paths, x, y }) => paths.filter((path) => /\.(png|jpe?g|gif|webp|svg|heic)$/i.test(path)).forEach((path, ix) => {
        view.share({ things: { ...thingsOf(view.shared), [made()]: { kind: "picture", at: Date.now(), path, x: x + ix * 30, y: y + ix * 30, w: 320, h: 220 } } });
      }),
      made: ({ tool: by, points, x, y, w, h }) => {
        if (by === "rect") view.state.chosen = add({ kind: "box", x, y, w: Math.max(w, 44), h: Math.max(h, 44), color: color === "yellow" ? "blue" : color }, view).id;
        else view.share({ things: { ...thingsOf(view.shared), [made()]: { kind: "stroke", at: Date.now(), points: points.map(Math.round), color: color === "yellow" ? "text" : color } } });
      },
      // Arrows lie below what they join.
      items: [...all.filter(([, thing]) => thing.kind === "arrow"), ...all.filter(([, thing]) => thing.kind !== "arrow")].map(([id, thing]) => shape(id, thing, things, view)),
    });
    return ui.column(
      ui.row(
        { wrap: true, align: "center" },
        ui.tabs({ options: view.wide ? TOOLS : TOOLS.map(({ id, title }) => ({ id, title })), value: tool, do: (id) => Object.assign(view.state, { tool: id, chosen: null }) }),
        ui.button("Note", () => (view.state.chosen = add({ kind: "note", color }, view).id), { icon: "plus" }),
        ui.choice({ options: COLORS.map((id) => ({ id, title: id[0].toUpperCase() + id.slice(1) })), value: one?.color ?? color, do: (id) => {
          view.state.color = id;
          if (one?.color && !one.points) change({ id: chosen, color: id }, view);
        } }),
      ),
      tool === "arrow" && ui.note(one ? "Now press where it leads" : "Press where the arrow begins"),
      one && tool !== "arrow" && one.color && ui.input({ id: `text ${chosen}`, value: one.text ?? "", hint: "What it says", change: (text) => change({ id: chosen, text }, view, { step: `text ${chosen}` }) }),
      board,
    );
  },
  methods: { read: (_, { shared }) => thingsOf(shared), add, change, remove },
});
