/** The kit for plugins of Tive. GUIDE.md beside this file explains it with examples. */
declare module "tive" {
  /** Colours mean the same everywhere: `good`, `bad` and `busy`, or one of a few by name. */
  type Tone = "muted" | "accent" | "good" | "bad" | "busy" | "blue" | "sky" | "green" | "yellow" | "orange" | "red" | "pink" | "purple" | "grey";
  type Do<T = void> = (value: T, view: View) => unknown;
  type Part = { type: string; id?: string | number; grow?: boolean } | string;
  type Child = Part | Child[] | null | undefined | false | "";
  interface Common {
    /** Only there while this is chosen on this screen, by a part with that `screen`: `{ tab: "log" }`. */
    when?: Record<string, unknown>;
    id?: string | number; /** Takes the room that is left. */ grow?: boolean }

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
  interface Branch extends Item {
    children?: Branch[];
    /** For what is in it only once it is unfolded: load it here, and give it as `children`. */
    more?: Do;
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
    /** Parts beside or below each other, whose edges the user can move. Tabs where there is no room. */
    panes(props: Common & { items: { title?: string; icon?: string; part: Part; /** Of the room, against the others. Usually 1. */ share?: number }[]; column?: boolean }): Part;
    /** With `screen: "tab"` it is chosen on each screen by itself, and parts with `when: { tab: "log" }` follow, at once. */
    tabs(props: Common & { screen?: string; options: { id: string; title: string; icon?: string; badge?: string | number }[]; value?: string; do?: Do<string> }): Part;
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
    media(path: string, props?: Common & { entry?: string; title?: string; height?: number; loop?: boolean; /** When it has come to its end. */ ended?: Do }): Part;
    icon(name: string, props?: Common & { tone?: Tone; size?: number }): Part;
    badge(text: unknown, tone?: Tone, props?: Common & { icon?: string }): Part;
    /** From 0 to 1; without a value, it only moves. */
    progress(value?: number | null, props?: Common & { label?: string; tone?: Tone }): Part;
/** `dots` take pairs as values, and each series of a `pie` is a slice. */
    chart(props: Common & {
      kind?: "line" | "bar" | "area" | "dots" | "pie";
      series: { name?: string; values: (number | null)[] | [number, number][]; tone?: Tone }[];
      labels?: string[]; unit?: string; height?: number;
      /** Bars and areas on each other. */
      stacked?: boolean;
      /** Where the scale starts and ends, if not by what is in it. */
      low?: number; high?: number;
      /** Lines across, such as a goal. */
      marks?: { value: number; label?: string; tone?: Tone }[];
      /** Only what is drawn, small, without scale and names. */
      plain?: boolean;
      /** Gets which of the values was pressed, from 0. */
      do?: Do<number>;
    }): Part;
    facts(items: Record<string, unknown> | { label: string; value: string; tone?: Tone; mono?: boolean; do?: Do }[]): Part;
    empty(title: string, detail?: string, props?: Common & { icon?: string; action?: Part }): Part;
    button(label: string, action?: Do | null, props?: Common & { /** Sets this to `value` on this screen only. */ screen?: string; value?: unknown; icon?: string; primary?: boolean; tone?: Tone; /** Asks this before it does it. */ confirm?: string; disabled?: boolean }): Part;
    input(props: Common & { label?: string; value?: string; hint?: string; /** Of text, for something longer. */ lines?: number; secret?: boolean; /** With return, or when it is left. */ do?: Do<string>; /** With every letter. */ change?: Do<string>; focus?: boolean; disabled?: boolean }): Part;
    search(props: Common & { value?: string; hint?: string; do: Do<string>; focus?: boolean }): Part;
    toggle(props: Common & { screen?: string; label: string; detail?: string; value: boolean; do?: Do<boolean>; disabled?: boolean }): Part;
    choice(props: Common & { screen?: string; label?: string; options: (string | { id: string; title: string })[]; value?: string; do?: Do<string> }): Part;
    /** Give it `items`; or a `count` and `rows`, which is asked for those that come into sight. Change `version` when they are others. */
    list(props: Common & { items?: Item[]; count?: number; rows?: (asked: { from: number; count: number; view: View }) => Item[] | Promise<Item[]>; version?: string | number; chosen?: string | number | null; do?: Do<any>; /** Files that are dropped here, by path. */ drop?: Do<string[]>; empty?: string; large?: boolean }): Part;
    /** Rows that unfold, on each screen by itself. `open`: how many levels are open at first, or `true` for all. */
    tree(props: Common & { items: Branch[]; open?: boolean | number; chosen?: string | number | null; do?: Do<any>; drop?: Do<string[]>; empty?: string; large?: boolean }): Part;
    table(props: Common & { columns: (string | Column)[]; rows: Row[] | ((asked: { from: number; count: number; view: View }) => Row[] | Promise<Row[]>); count?: number; version?: string | number; chosen?: string | number | null; do?: Do<any>; sort?: Do<string>; empty?: string; wrap?: boolean }): Part;
    /** Another block of the project, alive: `chat:ID`, `terminal:ID`, `page:ID`, `view:ID` or `file:PATH`. See `view.blocks()`. */
    block(block: string, props?: Common & { title?: string; height?: number }): Part;
    /** The same thing in several ways, of which each screen shows one. */
    looks(looks: { id: string; title: string; icon?: string; part: Part | string }[], options?: Common & { first?: string; screen?: string }): Part;
    /** Free drawing, on ground that the app moves and zooms by itself. See `draw` for what can lie in it. */
    drawing(props: Common & {
      /** Those at the end lie above the others. */
      items: (Shape | null | undefined | false)[];
      /** What is to be seen at first: x, y, width, height. Otherwise all there is. */
      view?: [number, number, number, number];
      /** Whether one can move the ground and zoom; as said by `grow` unless given. */
      moves?: boolean;
      grid?: "dots" | "lines";
      /** What dragging over empty ground makes. `made` gets it once it is done. */
      tool?: "pen" | "line" | "rect" | null;
      /** Files that are let go on it, and where. */
      drop?: Do<{ paths: string[]; x: number; y: number }>;
      made?: Do<{ tool: string; points?: number[]; x?: number; y?: number; w?: number; h?: number }>;
      /** A tap on the ground, or on a shape with an `id` that does nothing by itself. */
      do?: Do<{ x: number; y: number; id?: any }>;
      /** A shape with `drag` was let go: where it is now, and the `id` of what it lies on. */
      move?: Do<{ id: any; x: number; y: number; on: any }>;
      /** A shape with `resize` is that large now. */
      size?: Do<{ id: any; x: number; y: number; w: number; h: number }>;
      /** The ids of what is chosen, which is marked. */
      chosen?: any;
      menu?: MenuItem[];
      height?: number;
      name?: string;
    }): Part;
    /** Cards in columns, which can be moved from one to another. */
    board(props: Common & { columns: { id: string; title: string; tone?: Tone; items: Item[] }[]; do?: Do<any>; move?: Do<{ id: any; to: string; at: number }>; add?: Do<string> }): Part;
  };

  type Ink = Tone | "none" | "text" | "line" | "raised" | "page" | "white" | "black";
  interface Shape {
    shape: string;
    /** By which it stays the same one: it glides when it moves. */
    id?: string | number;
    /** What it is, for whoever cannot see it. Needed if it does something and has no text. */
    name?: string;
    do?: Do<any>;
    menu?: MenuItem[];
    /** Can be taken along; `move` of the drawing says where to. */
    drag?: boolean;
    /** From 0, all there, to 1, not to be seen. */
    fade?: number;
  }
  interface Box { x?: number; y?: number; w?: number; h?: number; /** Has a corner to make it larger. */ resize?: boolean }
  interface Words { size?: number; tone?: Ink; strong?: boolean; mono?: boolean; align?: "start" | "center" | "end" }
  interface Look { fill?: Ink; /** The fill lets the ground through. */ soft?: boolean; line?: Ink; thick?: number }
  type Rest = Omit<Shape, "shape">;

  export const draw: {
    rect(props: Rest & Box & Look & Words & { round?: number; /** In its middle. */ text?: string }): Shape;
    circle(props: Rest & Box & Look & Words & { text?: string }): Shape;
    /** `points` is x, y, x, y, ... from `x` and `y` of the line, which are 0 unless given. */
    line(props: Rest & Look & { x?: number; y?: number; points: number[]; smooth?: boolean; closed?: boolean; dash?: boolean; arrow?: "start" | "end" | "both" }): Shape;
    /** Lines are broken at `w`, if there is one. */
    text(text: unknown, props?: Rest & Box & Words): Shape;
    /** A picture of a file. It covers its room. */
    picture(path: string, props?: Rest & Box & { entry?: string; round?: number }): Shape;
    icon(icon: string, props?: Rest & { x?: number; y?: number; size?: number; tone?: Ink }): Shape;
    /** Another block, alive: `chat:ID`, `terminal:ID`, `page:ID`, `view:ID` or `file:PATH`. */
    block(block: string, props?: Rest & Box & { title?: string }): Shape;
  };

  export interface Block { block: string; id: string; kind: "chat" | "terminal" | "page" | "view"; title: string; state: string; folder: string; by?: string }

  export interface Tive {
    /** A folder for whatever the plugin wants to keep. */
    data: string;
    toast(text: string): Promise<unknown>;
    compose(text: string): Promise<unknown>;
    openLink(url: string): Promise<unknown>;
    copy(text: string): Promise<unknown>;
    openFile(path: string, options?: { with?: string }): Promise<{ with: string }>;
    /** Where it shows; a phone makes a page of all of them. With `show: false` it is only made, to lie in this view as `ui.block("view:" + id)`. */
    openView(name?: string, params?: object, plugin?: string, options?: { show?: false | "beside" | "float" | "tab" | "window" }): Promise<{ view: string }>;
    /** Closes this view, as a window does once it has done its work. */
    close(): Promise<unknown>;
    /** Whatever `tive api` lists, about this project: `view.tive("terminal_text", { terminal: id })`. */
    tive(method: string, params?: object): Promise<any>;
    /** What there is in this project. `block` is what `ui.block` and `draw.block` take. */
    blocks(): Promise<Block[]>;
    /** Calls `work` whenever a block of the project is opened, renamed, closed, or has another state. */
    follow(work: (what: { event: "opened" | "state" | "renamed" | "closed"; block: Block }) => unknown): Promise<unknown>;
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
    /** Keys that work while the view has the keyboard: `cmd` is Ctrl where there is no such key. */
    keys?: { key: string; title: string; do: Do }[];
    /** What a button in its head offers, for all of the view. */
    menu?: MenuItem[];
    keep(value: unknown): void;
    /** What all views of this plugin share in the project, by name: on every device, and with agents. */
    readonly shared: Record<string, any>;
    share: Share;
    /** Takes the last thing back that was shared. */
    undo(): Promise<unknown>;
    redo(): Promise<unknown>;
    update(): void;
    every(ms: number, work: () => unknown): void;
  }

  /** Changes shared values by name; null takes one away. Or a function that is given what there is. */
  type Share = (set: Record<string, unknown> | ((shared: Record<string, any>) => Record<string, unknown>), options?: {
    /** Only while Tive runs, and never undone: a pointer, who looks. */
    live?: boolean;
    /** `false` for what nobody would undo. */
    undo?: boolean;
    /** Changes with the same step, one after the other, are undone as one. */
    step?: string;
  }) => Promise<unknown>;

  interface Kind<State = any> {
    open?(view: View<State>): unknown;
    render(view: View<State>): Part | Child[] | Promise<Part | Child[]>;
    close?(view: View<State>): unknown;
  }

  export interface Plugin extends Partial<Kind> {
    start?(tive: Tive): unknown;
    /** By the names in plugin.json, if there is more than one. */
    views?: Record<string, Kind>;
    methods?: Record<string, (params: any, about: { view?: View; project: string; tive: Tive; shared: Record<string, any>; share: Share }) => unknown>;
  }

  export function serve(plugin: Plugin): Tive;
}
