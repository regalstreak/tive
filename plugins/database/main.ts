import { statSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { serve, ui, type View } from "tive";

const PAGE = 1000;
const quoted = (name: string) => `"${name.replaceAll('"', '""')}"`;

function open(path?: string) {
  if (!path) throw new Error("say which file, as `path`");
  return new DatabaseSync(path, { readOnly: true });
}

type Column = { name: string; type: string; pk: number; notnull: number; dflt_value: string | null };
type Table = { name: string; type: string; columns: Column[]; leads: Record<string, string>; indexes: string[] };

function tables(db: DatabaseSync): Table[] {
  const all = db.prepare("SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name").all() as { name: string; type: string }[];
  return all.map(({ name, type }) => {
    const about = (what: string) => db.prepare(`PRAGMA ${what}(${quoted(name)})`).all() as Record<string, any>[];
    return {
      name,
      type,
      columns: about("table_info") as Column[],
      leads: Object.fromEntries(about("foreign_key_list").map((key) => [key.from, `${key.table}.${key.to ?? "id"}`])),
      indexes: about("index_list").filter((index) => index.origin === "c").map((index) => index.name),
    };
  });
}

const rowsIn = (db: DatabaseSync, name: string) => Number((db.prepare(`SELECT COUNT(*) AS count FROM ${quoted(name)}`).get() as { count: number }).count);

const cell = (value: unknown) =>
  value === null ? { text: "NULL", tone: "muted" as const } : value instanceof Uint8Array ? { text: `${value.length} bytes`, tone: "muted" as const } : typeof value === "bigint" ? String(value) : (value as string | number);

/** Something that has rows: a table, sorted or searched, or what a query says. */
function rowsOf(view: View) {
  const { db, table, sort, find, query } = view.state;
  if (query) return { sql: query, given: [] };
  const columns = table.columns.map((column) => column.name);
  const where = find ? ` WHERE ${columns.map((name) => `CAST(${quoted(name)} AS TEXT) LIKE ?`).join(" OR ")}` : "";
  const order = sort ? ` ORDER BY ${quoted(sort.column)} ${sort.down ? "DESC" : "ASC"}` : "";
  return { sql: `SELECT * FROM ${quoted(table.name)}${where}${order}`, given: find ? columns.map(() => `%${find}%`) : [] };
}

function count(view: View) {
  const { sql, given } = rowsOf(view);
  return Number((view.state.db.prepare(`SELECT COUNT(*) AS count FROM (${sql})`).get(...given) as { count: number }).count);
}

/** Asks anew how many there are, as after a search. */
function changed(view: View) {
  view.state.version = (view.state.version ?? 0) + 1;
  view.state.row = undefined;
  view.state.count = count(view);
}

/** When the file was written last. Newer changes may lie beside it for a while. */
function written(path: string) {
  return ["", "-wal"].map((end) => statSync(path + end, { throwIfNoEntry: false })?.mtimeMs ?? 0).join(" ");
}

/** What is in sight, as a spreadsheet takes it. */
function csv(view: View, most = 10_000) {
  const { sql, given } = rowsOf(view);
  const rows = view.state.db.prepare(`SELECT * FROM (${sql}) LIMIT ${most}`).all(...given) as Record<string, unknown>[];
  const names = (view.state.query ? view.state.columns : view.state.table.columns).map((column) => column.name);
  const one = (value: unknown) => {
    const text = value === null || value === undefined ? "" : value instanceof Uint8Array ? Buffer.from(value).toString("hex") : String(value);
    return /[",\n\r]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
  };
  view.copy([names, ...rows.map((row) => Object.values(row))].map((row) => row.map(one).join(",")).join("\n"));
  view.toast(rows.length < most ? `${rows.length} rows copied` : `The first ${most} rows copied`);
}

function choose(view: View, name: string) {
  Object.assign(view.state, { table: view.state.tables.find((one) => one.name === name), sort: undefined, find: "", query: undefined });
  changed(view);
}

function sort(view: View, column: string) {
  const now = view.state.sort;
  view.state.sort = now?.column !== column ? { column, down: false } : now.down ? undefined : { column, down: true };
  changed(view);
}

function ask(view: View, sql: string) {
  const text = sql.trim().replace(/;$/, "");
  Object.assign(view.state, { typed: sql, wrong: undefined });
  if (!text) return;
  try {
    const statement = view.state.db.prepare(text);
    view.state.columns = statement.columns().map((column) => ({ name: column.name }));
    view.state.query = text;
    changed(view);
    const asked = [text, ...(view.kept?.asked ?? []).filter((one) => one !== text)].slice(0, 20);
    view.keep({ ...view.kept, asked });
  } catch (error) {
    // Beside what was typed, where one mends it.
    Object.assign(view.state, { query: undefined, wrong: (error as Error).message });
  }
}

/** What a table is made of. */
function structure(view: View) {
  const { tables, db } = view.state as { tables: Table[]; db: DatabaseSync };
  view.state.sizes ??= Object.fromEntries(tables.map((table) => [table.name, table.type === "table" ? rowsIn(db, table.name) : undefined]));
  return ui.tree({
    id: "structure", grow: true, open: tables.length < 4 ? 1 : 0, empty: "There is nothing in it yet",
    items: tables.map((table) => ({
      id: table.name, title: table.name, icon: table.type === "view" ? "eye" : "file-table",
      note: view.state.sizes[table.name] === undefined ? "view" : `${view.state.sizes[table.name].toLocaleString("en")} rows`,
      menu: [{ title: "Show its rows", icon: "file-table", do: () => { view.state.way = "tables"; choose(view, table.name); } }],
      children: [
        ...table.columns.map((column) => ({
          id: `${table.name}.${column.name}`, title: column.name, icon: column.pk ? "key" : table.leads[column.name] ? "link" : undefined,
          detail: [column.type.toLowerCase(), column.notnull && !column.pk && "always there", column.dflt_value !== null && `else ${column.dflt_value}`, table.leads[column.name] && `leads to ${table.leads[column.name]}`].filter(Boolean).join(" · "),
        })),
        ...table.indexes.map((index) => ({ id: `${table.name}/${index}`, title: index, icon: "bolt", detail: "index", dim: true })),
      ],
    })),
  });
}

serve({
  open(view) {
    const db = open(view.params.path);
    Object.assign(view.state, { db, tables: tables(db), way: "tables" });
    view.state.written = written(view.params.path);
    // Whatever works with it goes on meanwhile.
    view.every(2000, () => {
      const now = written(view.params.path);
      if (now === view.state.written) return;
      Object.assign(view.state, { written: now, tables: tables(db), sizes: undefined });
      const { table, query, row } = view.state;
      view.state.table = view.state.tables.find((one) => one.name === table?.name) ?? view.state.tables[0];
      if (view.state.table || query) changed(view);
      view.state.row = row;
    });
    if (view.state.tables.length) choose(view, view.kept?.table && view.state.tables.some((one) => one.name === view.kept.table) ? view.kept.table : view.state.tables[0].name);
  },
  close: (view) => view.state.db?.close(),
  render(view) {
    const { tables, table, sort: sorted, query, way, wrong } = view.state;
    view.title = view.params.path.split(/[\\/]/).pop();
    if (!tables) return ui.empty("This is no database that can be read", view.params.path, { icon: "file-database" });
    view.note = tables.length === 1 ? "1 table" : `${tables.length} tables`;
    const shows = way !== "structure" && (way === "tables" ? table : query);
    view.menu = shows ? [{ title: "Copy as CSV", icon: "clip", do: () => csv(view) }] : [];
    const columns = query ? view.state.columns : table?.columns ?? [];
    const show = (rows: Record<string, unknown>[], from: number) => rows.map((row, ix) => ({ id: from + ix, cells: Object.values(row).map(cell) }));
    const grid = (table || query) && ui.table({
      id: "rows", grow: true, count: view.state.count, version: view.state.version, chosen: view.state.row?.at ?? null,
      columns: columns.map((column) => ({
        id: column.name, title: column.name, align: /INT|REAL|NUM/i.test(column.type ?? "") ? "end" : undefined, mono: /INT|REAL|NUM/i.test(column.type ?? ""),
        sorted: sorted?.column === column.name ? (sorted.down ? "down" : "up") : undefined,
      })),
      rows: ({ from, count }) => {
        const { sql, given } = rowsOf(view);
        return show(view.state.db.prepare(`SELECT * FROM (${sql}) LIMIT ? OFFSET ?`).all(...given, Math.min(count, PAGE), from) as Record<string, unknown>[], from);
      },
      sort: query ? undefined : (column) => sort(view, column),
      do: (at) => {
        const { sql, given } = rowsOf(view);
        view.state.row = { at, value: view.state.db.prepare(`SELECT * FROM (${sql}) LIMIT 1 OFFSET ?`).get(...given, at) };
      },
      empty: "No rows",
    });
    return ui.column(
      { gap: "small" },
      ui.tabs({ value: way, options: [{ id: "tables", title: "Tables", icon: "file-table" }, { id: "query", title: "Query", icon: "code" }, { id: "structure", title: "Structure", icon: "branch" }], do: (next) => {
        view.state.way = next;
        if (next !== "query" && query && table) choose(view, table.name);
      } }),
      way === "query"
        ? ui.column(
            { gap: "small" },
            ui.input({ id: "sql", value: view.state.typed ?? `SELECT * FROM ${quoted(table?.name ?? "table")} LIMIT 100`, lines: 4, hint: "SELECT …", change: (sql) => void (view.state.typed = sql) }),
            ui.row(
              { gap: "small" },
              ui.button("Run", () => ask(view, view.state.typed ?? `SELECT * FROM ${quoted(table?.name ?? "table")} LIMIT 100`), { icon: "play", primary: true }),
              view.kept?.asked?.length > 1 && ui.choice({ id: "asked", value: "", options: [{ id: "", title: "Asked before" }, ...view.kept.asked.map((one) => ({ id: one, title: one.replace(/\s+/g, " ").slice(0, 60) }))], do: (one) => one && ask(view, one) }),
            ),
            wrong && ui.text(wrong, { tone: "bad" }),
          )
        : way === "structure" ? structure(view)
        : ui.row(
            ui.choice({ id: "table", value: table?.name, options: tables.map((one) => ({ id: one.name, title: one.name })), do: (name) => { choose(view, name); view.keep({ ...view.kept, table: name }); } }),
            ui.search({ id: "find", grow: true, value: view.state.find, hint: "Find in all columns", do: (find) => { view.state.find = find; changed(view); } }),
          ),
      shows && ui.note(`${(view.state.count ?? 0).toLocaleString("en")} rows`),
      shows && grid && ui.split({
        id: "split", grow: true, ratio: 0.66, list: grid, back: () => (view.state.row = undefined),
        detail: view.state.row && ui.section(`Row ${view.state.row.at + 1}`, { action: ui.button("Copy", () => view.copy(JSON.stringify(view.state.row.value, (_, value) => (typeof value === "bigint" ? String(value) : value), 2)), { icon: "clip" }) }, ui.facts(Object.entries(view.state.row.value).map(([label, value]) => ({ label, value: String(value ?? "NULL"), mono: true })))),
      }),
    );
  },
  methods: {
    tables: ({ path }, { view }) => {
      const db = path ? open(path) : view?.state.db ?? open();
      return tables(db).map((table) => ({ ...table, ...(table.type === "table" ? { rows: rowsIn(db, table.name) } : {}) }));
    },
    query: ({ sql, path }, { view }) => (path ? open(path) : view?.state.db ?? open()).prepare(sql).all().slice(0, 500),
  },
});
