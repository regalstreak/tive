import { DatabaseSync } from "node:sqlite";
import { serve, ui, type View } from "tive";

const PAGE = 1000;
const quoted = (name: string) => `"${name.replaceAll('"', '""')}"`;

function open(path?: string) {
  if (!path) throw new Error("say which file, as `path`");
  return new DatabaseSync(path, { readOnly: true });
}

function tables(db: DatabaseSync) {
  const all = db.prepare("SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name").all() as { name: string; type: string }[];
  return all.map(({ name, type }) => ({ name, type, columns: db.prepare(`PRAGMA table_info(${quoted(name)})`).all() as { name: string; type: string; pk: number }[] }));
}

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
  view.state.typed = sql;
  if (!text) return;
  const statement = view.state.db.prepare(text);
  view.state.query = text;
  view.state.columns = statement.columns().map((column) => ({ name: column.name }));
  changed(view);
}

serve({
  open(view) {
    const db = open(view.params.path);
    Object.assign(view.state, { db, tables: tables(db), way: "tables" });
    if (view.state.tables.length) choose(view, view.kept?.table && view.state.tables.some((one) => one.name === view.kept.table) ? view.kept.table : view.state.tables[0].name);
  },
  close: (view) => view.state.db?.close(),
  render(view) {
    const { tables, table, sort: sorted, query, way } = view.state;
    view.title = view.params.path.split(/[\\/]/).pop();
    if (!tables) return ui.empty("This is no database that can be read", view.params.path, { icon: "file-database" });
    view.note = `${tables.length} tables`;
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
      ui.tabs({ value: way, options: [{ id: "tables", title: "Tables", icon: "file-table" }, { id: "query", title: "Query", icon: "code" }], do: (next) => {
        view.state.way = next;
        if (next === "tables" && query && table) choose(view, table.name);
      } }),
      way === "query"
        ? ui.input({ id: "sql", value: view.state.typed ?? `SELECT * FROM ${quoted(table?.name ?? "table")} LIMIT 100`, lines: 4, hint: "SELECT …", do: (sql) => ask(view, sql) })
        : ui.row(
            ui.choice({ id: "table", value: table?.name, options: tables.map((one) => ({ id: one.name, title: one.name })), do: (name) => { choose(view, name); view.keep({ table: name }); } }),
            ui.search({ id: "find", grow: true, value: view.state.find, hint: "Find in all columns", do: (find) => { view.state.find = find; changed(view); } }),
          ),
      (way === "tables" || query) && ui.note(`${(view.state.count ?? 0).toLocaleString("en")} rows`),
      (way === "tables" || query) && grid && ui.split({
        id: "split", grow: true, ratio: 0.66, list: grid, back: () => (view.state.row = undefined),
        detail: view.state.row && ui.section(`Row ${view.state.row.at + 1}`, ui.facts(Object.entries(view.state.row.value).map(([label, value]) => ({ label, value: String(value ?? "NULL"), mono: true })))),
      }),
    );
  },
  methods: {
    tables: ({ path }, { view }) => tables(path ? open(path) : view?.state.db),
    query: ({ sql, path }, { view }) => (path ? open(path) : view?.state.db ?? open()).prepare(sql).all().slice(0, 500),
  },
});
