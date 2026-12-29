import { draw, serve, ui } from "tive";

type Place = { x: number; y: number; w: number; h: number; title?: string };
type Places = Record<string, Place>;

const GAP = 40;
const SIZE = { w: 520, h: 380 };
const icons = { chat: "chat", terminal: "terminal", page: "globe", view: "puzzle", file: "file" };
const kindOf = (block: string) => block.split(":")[0];
const placesOf = (shared): Places => shared.places ?? {};

/** Right of what is there, in rows about as wide as they are high. */
const free = (places: Places) => {
  const all = Object.values(places);
  if (!all.length) return { x: 0, y: 0 };
  const across = Math.ceil(Math.sqrt(all.length + 1));
  const meets = (x, y) => all.some((one) => x < one.x + one.w + GAP && one.x < x + SIZE.w + GAP && y < one.y + one.h + GAP && one.y < y + SIZE.h + GAP);
  const left = Math.min(...all.map((one) => one.x)), top = Math.min(...all.map((one) => one.y));
  for (let row = 0; ; row++) {
    for (let column = 0; column < across; column++) {
      const [x, y] = [left + column * (SIZE.w + GAP), top + row * (SIZE.h + GAP)];
      if (!meets(x, y)) return { x, y };
    }
  }
};

const put = ({ block, title, ...at }, { shared, share }) => {
  if (!icons[kindOf(String(block))]) throw new Error("say which block, such as terminal:ID; see: tive block list");
  const places = placesOf(shared);
  const sides = Object.fromEntries(Object.entries(at).filter(([key, value]) => key in SIZE || key === "x" || key === "y").map(([key, value]) => [key, Number(value)]));
  const place = { ...SIZE, ...(places[block] ?? free(places)), ...sides, title: title ?? places[block]?.title };
  share({ places: { ...places, [block]: place } });
  return place;
};

const take = ({ block }, { shared, share }) => {
  const { [block]: gone, ...places } = placesOf(shared);
  share({ places });
};

const tidy = (_, { shared, share }) => {
  const all = Object.entries(placesOf(shared)).sort(([, a], [, b]) => a.y - b.y || a.x - b.x);
  const across = Math.ceil(Math.sqrt(all.length));
  const places: Places = {};
  let [x, y, high] = [0, 0, 0];
  all.forEach(([block, place], at) => {
    if (at && at % across === 0) [x, y, high] = [0, y + high + GAP, 0];
    places[block] = { ...place, x, y };
    [x, high] = [x + place.w + GAP, Math.max(high, place.h)];
  });
  share({ places });
};

const nameOf = (view, block: string) =>
  view.state.known?.find((one) => one.block === block)?.title ?? placesOf(view.shared)[block]?.title ?? (kindOf(block) === "file" ? block.slice("file:".length).split("/").at(-1) : kindOf(block));

async function look(view) {
  view.state.known = (await view.blocks()).filter((one) => icons[one.kind] && one.id !== view.id);
}

const adding = { adding: "yes" };
const done = { screen: "adding", value: "no" };

/** What could lie here and does not, and what could be made for it. */
function offers(view) {
  const places = placesOf(view.shared);
  const known = (view.state.known ?? []).filter((one) => !places[one.block] && one.plugin !== "canvas" && one.agent !== "canvas");
  const make = async (made) => {
    const { block, title } = await made;
    put({ block, title }, view);
    await look(view);
  };
  return ui.card(
    { title: "Lay on the canvas", when: adding, do: null },
    ui.row(
      ui.button("New terminal", () => make(view.tive("block_open", { kind: "terminal", hidden: true }).then((one) => ({ block: `terminal:${one.block ?? one.terminal}` }))), { icon: "terminal" }),
      ui.space(),
      ui.button("Done", null, done),
    ),
    ui.input({ hint: "A new chat: what is it to do?", do: (task) => task.trim() && make(view.agent(task, { new: true }).then((one) => ({ block: `chat:${one.chat}`, title: task }))) }),
    ui.input({
      hint: "A web address, or a file such as src/main.rs",
      do: (where) => {
        const text = where.trim();
        if (!text) return;
        const isPage = /^https?:|^localhost|^[\w-]+(\.[\w-]+)*:\d+/.test(text);
        if (!isPage) return put({ block: `file:${text}` }, view);
        return make(view.tive("block_open", { kind: "page", address: text.startsWith("http") ? text : `http://${text}`, hidden: true }).then((one) => ({ block: `page:${one.block ?? one.page}`, title: text })));
      },
    }),
    ui.list({
      empty: "All that runs in this project lies here already",
      items: known.map((one) => ({ id: one.block, title: one.title || one.kind, icon: icons[one.kind], state: one.state, detail: one.activity || one.kind, do: () => put({ block: one.block, title: one.title }, view) })),
    }),
  );
}

serve({
  async open(view) {
    view.follow(async () => {
      await look(view);
      view.update();
    });
    await look(view);
  },
  render(view) {
    const places = placesOf(view.shared);
    const all = Object.entries(places);
    view.note = all.length ? `${all.length} blocks` : "";
    view.menu = [
      { title: "Tidy", icon: "grid", do: () => tidy(null, view) },
      { title: "Undo", icon: "undo", do: () => view.undo() },
    ];
    const ground = ui.drawing({
      grow: true, grid: "dots", name: "Canvas", id: "ground",
      move: ({ id, x, y }) => put({ block: id, x, y }, view),
      size: ({ id, w, h }) => put({ block: id, w, h }, view),
      drop: ({ paths, x, y }) => {
        const own = paths.filter((path) => path.startsWith(`${view.project}/`));
        if (!own.length) throw new Error("Only files of this project can lie here");
        own.forEach((path, ix) => put({ block: `file:${path.slice(view.project.length + 1)}`, x: x + ix * GAP, y: y + ix * GAP }, view));
      },
      items: all.map(([block, { x, y, w, h }]) =>
        draw.block(block, {
          id: block, x, y, w, h, title: nameOf(view, block), drag: true, resize: true,
          menu: [{ title: "Take it off the canvas", icon: "close", do: () => take({ block }, view) }],
        })),
    });
    return ui.column(
      ui.row(
        ui.button("Add", null, { icon: "plus", primary: !all.length, screen: "adding", value: "yes" }),
        all.length > 1 && ui.button("Tidy", () => tidy(null, view), { icon: "grid" }),
      ),
      offers(view),
      all.length ? ground : ui.empty("Nothing lies here yet", "Add chats, terminals, pages and files, and lay them out as you think of them", { icon: "map" }),
    );
  },
  methods: { list: (_, { shared }) => placesOf(shared), put, take, tidy },
});
