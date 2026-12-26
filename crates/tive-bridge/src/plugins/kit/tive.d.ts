/** The kit for plugins of Tive. GUIDE.md beside this file explains it with examples. */
declare module "tive" {
  /** Colours mean the same everywhere: `good`, `bad` and `busy`, or one of a few by name. */
  type Tone = "muted" | "accent" | "good" | "bad" | "busy" | "blue" | "sky" | "green" | "yellow" | "orange" | "red" | "pink" | "purple" | "grey";
  type Do<T = void> = (value: T, view: View) => unknown;
  type Part = { type: string; id?: string | number; grow?: boolean } | string;
  type Child = Part | Child[] | null | undefined | false | "";
  interface Common { id?: string | number; /** Takes the room that is left. */ grow?: boolean }

  interface MenuItem { title: string; detail?: string; icon?: string; danger?: boolean; /** Asks this before it does it. */ confirm?: string; do: Do }
  interface Item extends Common {
    title: string;
    /** Below the title, or behind it where there is room. */
    detail?: string;
    /** At the right: a time, a size, a count. */
    note?: string;
    icon?: string;
    /** Gives it the icon of that kind of file. */
    file?: string;
    /** A small picture instead of an icon. */
    picture?: string;
    tone?: Tone;
    badge?: string | { text: string; tone?: Tone };
    /** How something is that runs. */
    state?: "working" | "waiting" | "done" | "failed";
    /** With a box to tick. */
    done?: boolean;
    onDone?: Do<boolean>;
    dim?: boolean;
    /** How far it is moved in, below what it belongs to. */
    depth?: number;
    /** Has something below it: `true` while that shows. */
    open?: boolean;
    /** What a tap does; or `do` of the list. */
    do?: Do;
    menu?: MenuItem[];
    /** Can be dragged into other apps as this file. */
    drag?: string;
  }
  type Cell = string | number | boolean | null | { text: string; tone?: Tone; icon?: string; strong?: boolean };
  type Row = Cell[] | { id?: string | number; cells: Cell[]; do?: Do; menu?: MenuItem[] };
  interface Column { title: string; /** At least so many letters wide; more if there is more in it. */ width?: number; align?: "end"; mono?: boolean; sorted?: "up" | "down"; id?: string }

  export const ui: {
    column(...children: Child[]): Part;
    column(props: Common & { gap?: "none" | "small" | "medium" | "large"; pad?: boolean }, ...children: Child[]): Part;
    row(...children: Child[]): Part;
    row(props: Common & { gap?: "none" | "small" | "medium" | "large"; align?: "start" | "center" | "end" | "between"; wrap?: boolean; pad?: boolean }, ...children: Child[]): Part;
    card(...children: Child[]): Part;
    card(props: Common & { title?: string; do?: Do }, ...children: Child[]): Part;
    section(title: string, ...children: Child[]): Part;
    /** Fields by their `id`; `do` gets all of their values at once. */
    form(props: Common & { submit?: string; do: Do<Record<string, any>> }, ...children: Child[]): Part;
    /** A list and what is chosen in it: side by side where there is room, and one after the other on a phone. */
    split(props: Common & { list: Part; detail?: Part | null; back?: Do; ratio?: number }): Part;
    tabs(props: Common & { options: { id: string; title: string; icon?: string; badge?: string | number }[]; value: string; do: Do<string> }): Part;
    divider(): Part;
    /** Pushes what follows to the end. */
    space(): Part;
    text(text: unknown, props?: Common & { size?: "small" | "body" | "heading" | "title" | "large"; tone?: Tone; strong?: boolean; mono?: boolean; lines?: number; align?: "center" | "end" }): Part;
    title(text: unknown, props?: object): Part;
    heading(text: unknown, props?: object): Part;
    note(text: unknown, props?: object): Part;
    markdown(text: unknown, props?: Common): Part;
    code(text: unknown, language?: string, props?: Common & { start?: number; /** Stays at the end, as for a log. */ follow?: boolean }): Part;
    /** A unified diff, as git prints it. */
    diff(text: unknown, props?: Common & { path?: string }): Part;
    /** A file of the computer. Photos of phones, PDFs and films get a picture as well. */
    picture(path: string, props?: Common & { entry?: string; alt?: string; height?: number; round?: boolean; side?: number; do?: Do }): Part;
    /** Plays a film or a sound. */
    media(path: string, props?: Common & { entry?: string }): Part;
    icon(name: string, props?: Common & { tone?: Tone; size?: number }): Part;
    badge(text: unknown, tone?: Tone, props?: Common & { icon?: string }): Part;
    /** From 0 to 1; without a value, it only moves. */
    progress(value?: number | null, props?: Common & { label?: string; tone?: Tone }): Part;
    chart(props: Common & { kind?: "line" | "bar" | "area"; series: { name?: string; values: (number | null)[]; tone?: Tone }[]; labels?: string[]; height?: number; unit?: string }): Part;
    facts(items: Record<string, unknown> | { label: string; value: string; tone?: Tone; mono?: boolean; do?: Do }[]): Part;
    empty(title: string, detail?: string, props?: Common & { icon?: string; action?: Part }): Part;
    button(label: string, action: Do, props?: Common & { icon?: string; primary?: boolean; tone?: Tone; /** Asks this before it does it. */ confirm?: string; disabled?: boolean }): Part;
    input(props: Common & { label?: string; value?: string; hint?: string; /** Of text, for something longer. */ lines?: number; secret?: boolean; /** With return, or when it is left. */ do?: Do<string>; /** With every letter. */ change?: Do<string>; focus?: boolean; disabled?: boolean }): Part;
    search(props: Common & { value?: string; hint?: string; do: Do<string>; focus?: boolean }): Part;
    toggle(props: Common & { label: string; detail?: string; value: boolean; do?: Do<boolean>; disabled?: boolean }): Part;
    choice(props: Common & { label?: string; options: (string | { id: string; title: string })[]; value?: string; do?: Do<string> }): Part;
    /** Give it `items`; or a `count` and `rows`, which is asked for those that come into sight. Change `version` when they are others. */
    list(props: Common & { items?: Item[]; count?: number; rows?: (asked: { from: number; count: number; view: View }) => Item[] | Promise<Item[]>; version?: string | number; chosen?: string | number | null; do?: Do<any>; /** Files that are dropped here, by path. */ drop?: Do<string[]>; empty?: string; large?: boolean }): Part;
    table(props: Common & { columns: (string | Column)[]; rows: Row[] | ((asked: { from: number; count: number; view: View }) => Row[] | Promise<Row[]>); count?: number; version?: string | number; chosen?: string | number | null; do?: Do<any>; sort?: Do<string>; empty?: string; wrap?: boolean }): Part;
    /** Cards in columns, which can be moved from one to another. */
    board(props: Common & { columns: { id: string; title: string; tone?: Tone; items: Item[] }[]; do?: Do<any>; move?: Do<{ id: any; to: string; at: number }>; add?: Do<string> }): Part;
  };

  export interface Tive {
    /** A folder for whatever the plugin wants to keep. */
    data: string;
    toast(text: string): Promise<unknown>;
    compose(text: string): Promise<unknown>;
    openLink(url: string): Promise<unknown>;
    copy(text: string): Promise<unknown>;
    openFile(path: string, options?: { with?: string }): Promise<{ with: string }>;
    openView(name?: string, params?: object, plugin?: string): Promise<{ view: string }>;
    agent(text: string, options?: { new?: boolean; name?: string; agent?: string; copy?: boolean; fresh?: boolean }): Promise<{ chat: string }>;
    run(command: string, options?: { name?: string }): Promise<{ terminal: string }>;
    call(plugin: string, method: string, params?: object): Promise<any>;
    trash(path: string): Promise<unknown>;
  }

  export interface View<State = any> extends Tive {
    id: string;
    name: string;
    params: any;
    project: string;
    chat?: string;
    kept: any;
    state: State;
    visible: boolean;
    wide: boolean;
    title?: string;
    icon?: string;
    /** How it stands, on its card. */
    status?: "open" | "working" | "waiting" | "done" | "failed";
    /** A few words under the title on its card. */
    note?: string;
    keep(value: unknown): void;
    update(): void;
    every(ms: number, work: () => unknown): void;
  }

  interface Kind<State = any> {
    open?(view: View<State>): unknown;
    render(view: View<State>): Part | Child[] | Promise<Part | Child[]>;
    close?(view: View<State>): unknown;
  }

  export interface Plugin extends Partial<Kind> {
    start?(tive: Tive): unknown;
    /** By the names in plugin.json, if there is more than one. */
    views?: Record<string, Kind>;
    methods?: Record<string, (params: any, about: { view?: View; project: string; tive: Tive }) => unknown>;
  }

  export function serve(plugin: Plugin): Tive;
}
