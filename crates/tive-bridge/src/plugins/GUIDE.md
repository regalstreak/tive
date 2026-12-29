# Making blocks for Tive

What is beside the chat are blocks: terminals, files, web pages, and kinds of your own. A kind of your own is a *plugin*:
a small program on the computer that says *what* to show. Tive draws it with real
buttons, lists and tables of the app: on the Mac, Windows, Linux, Android and the iPhone, all from
the same code. It can show views, open kinds of files, add commands to the search, and have
methods that agents call.

## The quickest way

    tive block new todo            # makes ~/.tivecode/plugins/todo (--python, --project)
    tive block open todo           # shows it to the user, who is asked once whether it may run
    tive block look todo           # what it shows, in words
    tive block log todo            # what it printed, and what is wrong with it
    tive block check todo          # opens all its views unseen, wide and narrow, and says what is wrong
    tive block picture todo        # four pictures: wide and as on a phone, dark and light. Look at them

Nothing of a plugin runs before the user has allowed it, also with `"may": []`, and not for `check`, `picture` or a method either.
`open` asks them, in the app. When a command says that it waits for the user, tell them so and wait. Only they can allow it: never try to do it for them.

Save a file and what is on screen changes: the plugin starts again, and what it had `keep` is there
again. So write a little, `look`, read the `log`, and go on. Nothing has to be built. Before you say that it is done,
let `check` find nothing and look at the pictures, as the user will: is anything cut off, crowded, or hard to read?
`check` also says which words and shapes of a drawing vanish in the dark or in the light, in what it shows at first. What is crowded, cut off
or part of a picture it does not see: look for that yourself. For `picture` the app has to be open on the computer; `check` and `look` need no app.

`main.ts` and `main.mjs` are run by the Node of the computer (or Bun) and `main.py` by its Python 3, as the user:
`node:fs`, `node:os`, `node:child_process`, `fetch` and all the rest are there. The kits are found by themselves. Packages
of others work once installed in the plugin's folder, but a plugin without any is easier to share. `look` shows a view as
it is on screen right now: narrow while a phone or a narrow panel has it open, and else wide.

## All of one

`plugin.json`

    {"name": "Todo", "description": "What is left to do in this project", "icon": "check-circle",
     "by": "Ada", "run": "main.ts", "may": ["agents"],
     "methods": [
       {"name": "add", "description": "Adds something to do", "params": {"title": "what it is"}},
       {"name": "list", "description": "All there is to do", "reads": true}]}

`main.ts`

    import { serve, ui } from "tive";

    const todos = (view) => view.kept ?? [];
    const add = (view, title) => title.trim() && view.keep([...todos(view), { id: Date.now(), title, done: false }]);

    serve({
      render(view) {
        const left = todos(view).filter((todo) => !todo.done).length;
        view.note = `${left} left`;
        return ui.column(
          ui.input({ hint: "What is to be done?", do: (title) => add(view, title) }),
          ui.list({
            empty: "Nothing to do",
            items: todos(view).map((todo) => ({
              ...todo,
              onDone: (done) => view.keep(todos(view).map((one) => (one.id === todo.id ? { ...one, done } : one))),
              menu: [
                { title: "Give it to an agent", icon: "sparkle", do: () => view.agent(todo.title) },
                { title: "Remove", danger: true, do: () => view.keep(todos(view).filter((one) => one.id !== todo.id)) },
              ],
            })),
          }),
        );
      },
      methods: {
        add: ({ title }, { view }) => add(view, title),
        list: (_, { view }) => todos(view),
      },
    });

- `render` returns everything as it should look *now*, and is called again after whatever a part
  does. Do not change parts afterwards. Tive sends only what is different.
- Give what is in lists an `id`, so that a row stays the same row.
- Functions in parts just work, and may be `async`. An error in one shows as a toast and is in the log.
- To refuse, a method throws: `throw new Error("e1e3 is not a legal move. Legal from there: e1f1 e1e2")`, in Python `raise Exception("..")`. Whoever called
  gets these words, and `tive block call` fails.
- `print` and `console.log` go to the log.

In Python it is the same: `from tive import ui, serve`, `serve(render=.., open=.., methods={..})`,
parts as `ui.list(items=[{"id": 1, "title": "One", "do": lambda: ..}])`. Methods and what parts do may
leave out arguments they do not need.

## Whole ones to read

In `~/.tivecode/kit/examples` lie the plugins that come with Tive. Look at the one that is nearest to what you make:

| | |
|---|---|
| `board` | Cards in columns, kept in a file of the project that is watched, and handed to agents |
| `database` | Opens files, tables of any length, a split of list and detail |
| `pulls` | Runs a program (`gh`), loads slowly and says so, asks before it does something for good |
| `space` | Python; a tree of folders, a chart, throwing away |
| `whiteboard` | Free drawing: tools, a pen, dragging, arrows, one step to undo while someone types |
| `canvas` | Living blocks on ground that is zoomed: chats, terminals, pages and files |
| `chess` | A game for two devices or an agent: rules apart from looks, shared state, both sides of a board |

## How it looks and feels

Tive is quiet: near black or white, one accent, and much room. Colours mean something or tell things apart, and never
decorate. What you make lies beside terminals and chats, often 400 points wide, so:

- **The thing itself, at once.** No title of what the tab says already, no welcome, no words on how to use it. What
  one came for fills the page (`grow`); what one does to it is one row above or below.
- **One thing stands out.** One `primary` button at most, for what one does next. What is rare goes into `view.menu` or the
  `menu` of a row. What cannot be undone is `danger` and has a `confirm`; what can be undone does not ask.
- **Say what is, in few words.** `Black to move`, `3 left`, `Checks failed`: sentence case, no exclamation marks, no emoji for icons.
  Numbers with their unit. Errors say what to do.
- **Nothing is ever just empty.** `ui.empty` says what will be here and has the button that makes the first one. While
  something loads, what was there stays, or `ui.progress()`.
- **Read it at arm's length.** `size: "small"` is for what one may miss. Details are `muted`, and no text is coloured only to be pretty.
- **Both lights, both widths.** Use tones and never think of a colour: they change with light and dark. On a phone a row of
  five buttons is too much: `wrap`, or leave out by `view.wide`. What is tapped is 44 points large.
- **It answers.** Change what is on screen first and do the slow part after it. Give things an `id`, and they glide.
- **What a hand does, a method does.** Whatever can be pressed that matters, an agent can call, with words for values and answers that say
  what came of it. An error lists what would have been right.

| Rather not | But |
|---|---|
| `ui.title("Todo App")`, then `ui.text("Welcome! Here you can..")` | The list, and `view.note = "3 left"` on its card |
| A card around every row | `ui.list`, with `detail`, `badge` and `menu` |
| Buttons `Edit`, `Delete`, `Share` in each row | `do` opens it, the rest is in its `menu` |
| `ui.text("Error!", { tone: "bad" })` | `ui.empty("GitHub cannot be asked", "Sign in with: gh auth login")` |
| A drawing of boxes with words | `ui.board` or `ui.table`, which people know how to use |
| A page that says it is only for wide screens | `ui.looks`, with a list for narrow ones |

**Several looks.** The same thing can be a drawing, a list and plain words, and each screen shows one of them, as whoever looks at it likes:

    ui.looks([
      { id: "map", title: "Map", icon: "map", part: ui.drawing({ grow: true, items }) },
      { id: "list", title: "List", icon: "list", part: ui.list({ items: rows }) },
    ], { first: view.wide ? "map" : "list" })

## plugin.json

| | |
|---|---|
| `name`, `description`, `icon`, `by`, `version` | How it is introduced |
| `run` | `main.ts`, `main.mjs`, `main.py`, a program in the folder, or `["program", "argument"]` |
| `views` | `[{"name": "main", "title", "icon", "single": true, "hidden": true}]`. Only needed for more than one. `single`: opening it again shows the new thing in the same place. `hidden`: only opened by others |
| `opens` | `["csv", "tsv"]`: files it can show. A view `file`, or else the first, is opened with `params.path` |
| `methods` | `[{"name", "description", "params": {"name": "what it is"}, "reads": true}]`. Only those named here can be called, by agents and by other plugins. `params` is for them to read, and is not checked. With `reads`, agents need not ask before |
| `commands` | `[{"method": "refresh", "title": "Refresh the board", "icon"}]`: for the search of the app |
| `may` | What it may do, as the next part says. `[]` for one that only shows things |
| `terminal`, `install` | Instead of `run`: a program that runs in a terminal, see below, and how to get it |
| `background` | `true` if it has to go on while nobody looks. Otherwise it ends a minute and a half after |

Its folder is its name: small letters, digits and `-`. In `~/.tivecode/plugins` it is there for every
project, in `.tive/plugins` of a project for whoever works on that.

## What it may do

The user reads it before they agree, so ask for little. They are asked for every plugin, also for one that wants nothing, but that one is easy to allow.

| `"may": [..]` | |
|---|---|
| `project` | Read and change the files of the projects it is opened in |
| `files` | The same with all files of the user |
| `network` | Use the internet and the network, `view.openLink` |
| `terminals` | `view.run`, and typing into terminals: whoever may do that may do everything |
| `agents` | `view.agent`, and telling chats something |
| `blocks` | `view.blocks`, `view.follow` and what `view.tive` can do with blocks: see, open, name and close them |
| `others` | `view.call` and views of other plugins |

It is held to that, with whatever it starts: the rest is refused, by Tive and on a Mac and most Linux computers by the system
(`EPERM`, or a file that is not there). It always reads its own folder and the system, and has `tive.data` and `os.tmpdir()` to write to;
its environment has no keys of the user. With `project` it starts again when it is opened in
another project, so `keep` or `share` what must not be lost. **Without `may` it can do all that the user can**, and that is what they are told. Some things
need that: programs with sign-ins of their own such as `gh`, Docker, the clipboard, other apps. If it wants more than before, the user is asked again.

### A program there is already

What runs in a terminal can be a block without any code: `tive block new "Git" --terminal lazygit`, or a `plugin.json` like this.

    {"name": "Git", "description": "Branches and commits, with the keyboard", "icon": "branch",
     "terminal": "lazygit", "install": "brew install lazygit"}

The user opens it at + the first time, and allows it there. It opens as other blocks do, once in each project, and in the project's folder. It goes away when the program ends well, and stays
to be read when it fails. `install` is told to those who lack the program. To show files with it, name them and say where the
path goes: `"opens": ["md"], "terminal": "glow -p {file}"`. Such a block has no methods and shares nothing: agents use the program itself.

## A view

`view.params` what it was opened with · `view.project` the folder of the project ·
`view.state` an object of your own while it runs · `view.kept` and `view.keep(value)` something small
that survives restarts and changes of the code · `view.title`, `view.icon`,
`view.status` (`working`, `waiting`, `done`, `failed`) and `view.note` how it appears on its card ·
`view.wide` false on a phone or in a narrow panel · `view.update()` draws again after something that
happened by itself · `view.keys = [{key: "cmd-n", title: "New", do}]` keys that work while it has the keyboard (`cmd` is Ctrl
elsewhere) · `view.menu = [{title, icon, do}]` what a button in its head offers · `view.every(5000, load)` does something regularly while someone looks, and draws after it
(seconds in Python).

`open(view)` runs before the first `render`; it may be `async`, and what `render` returns meanwhile is
shown. Load slowly there: set `view.state.loading = true`, start loading, and draw `ui.progress()`.

**What several look at:** `view.kept` belongs to one view. What all views of a project have in common, on every
device and with agents, is *shared*: `view.shared.cards` reads it, `view.share({ cards })` changes it, and everything
that shows it is drawn again. Tive keeps it over restarts, up to 4 MB for each project.

    view.share({ turn: "black" });                                    // null takes a value away
    view.share(({ n = 0 }) => ({ n: n + 1 }));                        // from what is there
    view.share({ pointer: [x, y] }, { live: true });                  // not kept, and not undone
    view.share({ shapes }, { step: "drag" });                         // many in a row, undone as one
    view.undo(); view.redo();                                         // the last change, whoever made it

Methods get the same as their second argument: `add: (card, { shared, share }) => share({ cards: [...shared.cards, card] })`.
After `await share(..)`, `shared` has the new values, so a method can answer with what came of it.
In Python: `view.share(turn="black")`, `view.share({"live": True}, pointer=[x, y])`, and a method's third argument has
`shared` and `share`. Agents read and change it without a method, too: `tive block state NAME`, `tive block set NAME KEY
JSON`, `tive block undo NAME`. So give things names and shapes that explain themselves, such as `{"e4": "white pawn"}`.

What can be asked of Tive, all of it `await`able:

| | |
|---|---|
| `view.toast(text)` | A few words for a moment |
| `view.compose(text)` | Puts text into the message box, for the user to send |
| `view.agent(task, {new, name, agent, copy, fresh})` | Starts an agent on it, beside the chat or with `new` in one of its own |
| `view.run(command, {name})` | A command in a terminal the user can watch |
| `view.openFile(path, {with})` | Shows a file in whatever shows such files |
| `view.openView(name, params, plugin, {show})` | Another view, also of another plugin. `show` is `"beside"`, `"float"` above the others, `"tab"`, or `"window"` for one of its own; a phone makes a page of each. With `show: false` it is only made, to lie in this one |
| `view.close()` | Closes this one, as a window does when it is done |
| `view.blocks()` | What there is in the project: chats, terminals, pages and views, each with `block`, `kind`, `title`, `state` |
| `view.follow(({event, block}) => ..)` | Hears when one is `opened`, `renamed`, `closed` or has another `state` |
| `view.tive(method, params)` | Whatever `tive api` lists, about this project: `view.tive("terminal_text", {terminal: id})` |
| `view.call(plugin, method, params)` | A method of another plugin |
| `view.openLink(url)`, `view.copy(text)`, `view.trash(path)` | |

In Python: `open_file`, `open_view(.., show=False)`, `open_link`, `view.tive("terminal_text", terminal=id)`,
and `follow` is given `(event, block)`. For data of its own there is the folder `tive.data`
(given to `start(tive)`, and in `TIVE_DATA`). Data that belongs to a project is best kept in a file of it,
where agents and git see it too.

Something live, whole:

    import os from "node:os";
    import { serve, ui } from "tive";

    serve({
      open(view) {
        view.state.load = [];
        view.every(2000, () => {
          view.state.load = [...view.state.load, os.loadavg()[0]].slice(-60);
          view.note = `Load ${view.state.load.at(-1).toFixed(1)}`;
        });
      },
      render: ({ state }) => ui.chart({ kind: "area", series: [{ name: "Load", values: state.load }] }),
    });

A plugin does things to a computer that somebody works on. What only looks can run unseen (`execFile`); what the
user should be able to follow goes into a terminal with `view.run`. Before anything that cannot be undone, ask with
`confirm`.

## Parts

Plain text is a part too, and `null` and `false` are left out. Any part can have `id` and `grow: true`
(takes the room that is left; a list, table or `code` that grows fills the page and scrolls by itself, and within a card
it is as high as it needs, up to a point). Do not nest `card` in `card`. Prefer a `list` over many cards, and
one `primary` button over several.

**To arrange:** `ui.column(..)`, `ui.row(..)`, each also with `{gap: "none"|"small"|"medium"|"large", pad}` first, and
`align: "start"|"center"|"end"|"between"`, `wrap` for a row · `ui.card({title, do}, ..)` ·
`ui.section(title, {detail, action, folded}, ..)` · `ui.divider()` · `ui.space()` pushes the rest to the end ·
`ui.tabs({options: [{id, title, icon, badge}], value, do})` ·
`ui.split({list, detail, back, ratio})` a list and what was chosen in it: side by side, or on a phone one
after the other. Without a `detail` only the list shows; `back` has to take the choice away ·
`ui.panes({column, items: [{title, icon, part, share}]})` parts beside each other, or with `column` below each other: a log beside
a plan, an editor above its result. `share` is how much room each gets against the others. On a phone they are tabs. The user can move the
edges of both, and Tive remembers where.

**To read:** `ui.title`, `ui.heading`, `ui.text(text, {size: "small"|"body"|"heading"|"title"|"large", tone, strong, mono, lines, align})`,
`ui.note` small and quiet · `ui.markdown(text)` · `ui.code(text, "ts", {start, follow})` · `ui.diff(text, {path})` ·
`ui.picture(path, {height, round, alt, do})` with a file of the computer ·
`ui.media(path, {title, height, loop, ended})` plays a film or a sound of the computer; `ended` is called at its end, for the next one ·
`ui.icon(name, {tone, size})` · `ui.badge(text, tone)` · `ui.progress(0.4, {label})`, without a value it just moves ·
`ui.chart(..)`, see below · `ui.facts({Size: "3 MB"})` · `ui.empty(title, detail, {icon, action})` for when there is nothing: say what to do.

**To use:** `ui.button(label, work, {icon, primary, tone, confirm, disabled})`; `confirm` asks that question first ·
`ui.input({label, value, hint, lines, secret, do, change})`: `do` with return or when it is left, `change` with every
letter · `ui.search({value, hint, do})`: `do` a moment after each letter · `ui.toggle({label, detail, value, do})` · `ui.choice({label, options, value, do})` ·
`ui.form({submit: "Create", do: (values) => ..}, fields with an id each)` sends all values at once.

**Lists:** `ui.list({items, chosen, do, empty, drop})`. An item: `{id, title, detail, note, icon, file, picture, tone, badge,
state, done, onDone, dim, depth, open, do, menu: [{title, detail, icon, danger, confirm, do}], drag}`. `do` of the list gets the `id`.
A `confirm` in a menu is asked first, as with buttons: `{title: "End it", danger: true, confirm: "Really end it?", do}`.
`file: "a.ts"` gives it the icon of such a file, `drag: "/path"` lets it be dragged into other apps, and `drop` gets the
paths of files that are dropped on the list. 

**Trees:** `ui.tree({items: [{id, title, children: [..]}], open, chosen, do})`. Its items are those of a list, with `children`. It
unfolds by itself, on each screen as one likes, without your program; `open: 1` shows the first level at first, `true` all. If it takes time
to know what is in an item, leave out its `children` and give it `more: async () => ..`, which is called when it is first unfolded:
load them, and draw the item with its `children` from then on.

**Charts:** `ui.chart({kind, series: [{name, values, tone}], labels, unit})` with `kind`:

- `line`, `area` and `bar`: `values` are numbers, as many in each series, and `null` leaves a gap. `labels` stand below them.
  `stacked: true` puts areas or bars on each other. The scale starts at 0.
- `dots`: `values` are pairs, `[[x, y], ..]`, and `unit` is that of `y`.
- `pie`: each series is a slice, as large as the sum of its `values`. With more than six, make one of the rest.

`low` and `high` set the ends of the scale (`low: 0, high: 100` for percent), and `marks: [{value, label, tone}]` draws lines across, such as a goal or a limit.
`plain: true` is a small one without scale and names, for a row or a card, 32 points high unless `height` says so. The app shows
the exact values where one points; `do` gets which of the values was pressed, from 0. Give all the values there are, even
thousands: the app leaves out what does not fit, but never a peak. Say what a chart shows in a `heading` above it.

**Tables:** `ui.table({columns: ["Name", {title: "Size", align: "end", mono: true, id: "size", sorted: "up"}], rows,
do, sort})`. A row is a list of cells, or `{id, cells, do, menu}`; a cell is a text, a number, or `{text, tone, icon, strong}`.
Columns are as wide as what is in them. `sort` gets the `id` of the column whose title was pressed; you decide on the direction,
sort the rows, and say so with `sorted` on that column. For numbers, `align: "end"` and `mono` look best.

**A lot of rows:** up to some hundreds, just give them all. For more, give a `count` and make `rows` a function: `ui.table({columns, count: 150000, version, rows: ({from, count}) => ..})`.
Only what comes into sight is asked for. Change `version` when the rows are others, as after sorting. Lists can do the same.

**Boards:** `ui.board({columns: [{id, title, tone, items}], move: ({id, to, at}) => .., add: (column) => .., do})`.
With `move`, cards can be dragged, and their menu offers the other columns by itself.

**Drawings:** where no part fits, draw: a plan, a board game, a whiteboard, a map of things. `import { draw, serve, ui } from "tive"`.

    ui.drawing({
      grow: true, grid: "dots", name: "Plan",
      move: ({ id, x, y, on }) => put(id, x, y),
      items: [
        draw.line({ points: [110, 40, 200, 40], arrow: "end" }),
        ...boxes.map((box) => draw.rect({ ...box, w: 110, h: 60, round: 10, fill: "blue", soft: true, text: box.name, drag: true })),
      ],
    })

`items` lie on ground measured in points, where `y` goes down; those at the end lie above the others. The app shows all of it
at first (or `view: [x, y, w, h]`), and one moves the ground and zooms it without you hearing of it. A small drawing is not made larger by itself: to fill the room, say `view`. Say where things are,
never how to get there: with an `id`, a shape glides to its new place.

- `draw.rect({x, y, w, h, round, text})`, `draw.circle({x, y, w, h, text})`, `draw.text(text, {x, y, w, size, align})` broken at `w`,
  `draw.line({points: [x, y, x, y, ..], smooth, closed, dash, arrow: "end"|"start"|"both"})`, `draw.picture(path, {x, y, w, h, round})`,
  `draw.icon(name, {x, y, size})`.
- How they look: `fill` and `line` are tones, or `text`, `line`, `raised`, `page`, `white`, `black`, `none`; `soft` lets the ground through;
  `thick`, `fade` from 0 to 1, and for words `size`, `tone`, `strong`, `mono`. Words in a filled shape get a colour that can be read by themselves.
  `white` and `black` are the same in dark and light, also as the `tone` of words, while `soft`, `page` and `raised` change. So white or black words straight on
  the ground vanish in one of the two: put them in a filled shape.
- `draw.picture` takes SVG as well, for pieces and signs of your own. What is clear in it stays clear, so think of both lights there too.
- What they do: `do`, `menu`, `drag: true` with `move` of the drawing (`on` is the `id` of what it was let go on, or null),
  `resize: true` with `size` of the drawing. Give what does something a `name` or a text, for whoever cannot see it.
- Of shapes that lie on each other the top one gets the tap, if it has an `id` or does something. Without a `do` of its own that of the drawing is called
  with its `id`, never that of the shape below: so give a piece the same `do` as its square. What has neither, as a mark, lets the tap through.
- The drawing: `do({x, y, id})` for a tap elsewhere, `drop({paths, x, y})` for files that are let go on it, `tool: "pen"|"line"|"rect"` with `made({tool, points | x, y, w, h})` for what is drawn
  by hand, `chosen: [ids]` marks some, `grid: "dots"|"lines"`, `moves: false` keeps it still, `height` if it does not `grow`.

Up to 5000 shapes stay quick. A drawing is seen on phones as well: make what is tapped 44 points large when all of it is in sight.

**Other blocks in yours:** `ui.block("terminal:ID", {title, height})`, or `draw.block("view:ID", {x, y, w, h, drag, resize})` in a drawing.
They are alive at any size, also when the drawing is zoomed: one types in a terminal, writes in a `chat:ID`, uses a `page:ID`, presses the buttons
of a `view:ID`, and changes and saves a `file:PATH` of the project. `view.blocks()` says which there are, and `view.openView(.., {show: false})`,
`view.tive("block_open", {kind: "terminal", hidden: true})` and `view.agent(task, {new: true})` make new ones. You do not see what is in them.
On a phone only views are alive in there; the others open when they are tapped. Which of
them lie where is best shared, so that every device shows the same.

**On this screen only:** which tab is chosen need not go through your program, nor to the other devices.
`ui.tabs({screen: "tab", options})` keeps it on the screen, and any part with `when: {tab: "log"}` is only there while that is chosen
(`["a", "b"]` for one of several). `choice`, `toggle` and `ui.button("Back", null, {screen: "tab", value: "all"})` can do the same. It is instant.

**Tones** have a meaning: `good`, `bad`, `busy`, `accent`, `muted`. For telling things apart there are `blue`, `sky`, `green`,
`yellow`, `orange`, `red`, `pink`, `purple`, `grey`. No other colours, so that it looks right in the dark and in the light.

**Icons:** plus search clock settings copy clip down right folder folder-open folder-plus sliders command spark question
close check check-circle circle file download arrow-down arrow-up terminal stop edit globe tool thought code home chat
chart pie cart camera music changes branch pull fork send mic pin archive phone play pause trash keyboard info warning back
undo open share shield star heart bolt image at laptop reload rotate link filter sort eye eye-off user users calendar tag
flag bell mail cloud cpu bug board list grid percent money map key target sparkle coffee move volume puzzle.

## For agents

What a plugin can do for the user, it can do for you: `tive block kinds` says which there are,
`tive block call NAME METHOD '{"title": "Fix the login"}'` calls a method and prints what it returns, and
`tive open FILE` shows a file to the user. Do not read a view with `look` for data that a method gives.

## Giving it to others

Put its folder into a git repository, by itself or beside others, and tell them `tive block add ada/blocks/clock` (GitHub), or any git address with
`--path clock`. `tive block pack clock` makes a zip that can be added as well. They are told what it `may` do, and allow it once. When you push
something newer, their Tive offers it. So raise `version`, say what it needs in `description`, and ask for as little in `may` as it can do with.
What a person has from others: `tive block find`, `add`, `update`, `back` and `remove`.

## Without a kit

A program in any language gets lines of JSON-RPC 2.0 on stdin and writes some to stdout. stderr is the log.

    → {"id": 0, "method": "initialize", "params": {"protocol": 1, "plugin", "data", "tive", "system"}}
    → {"method": "open", "params": {"view", "name", "params", "project", "chat", "kept", "wide", "visible"}}
    ← {"method": "show", "params": {"view", "tree", "title", "icon", "state", "note", "kept"}}
    → {"method": "event", "params": {"view", "action", "value"}}
    → {"id": 5, "method": "rows", "params": {"view", "list", "from", "count"}}      ← {"id": 5, "result": {"rows": [..]}}
    → {"id": 6, "method": "call", "params": {"method", "params", "view", "project"}}  ← {"id": 6, "result": ..}
    → {"method": "visible", "params": {"view", "visible", "wide"}}
    → {"method": "close", "params": {"view"}}
    ← {"id": 1, "method": "agent", "params": {"view", "text"}}                         → {"id": 1, "result": {"chat"}}

`tree` is a part: `{"type": "list", "items": [..]}`. Where the kits take a function, put any value: it comes back as the
`action` of an `event`. The list or table with `rows` of its own has a `count` and an `id`, and no `rows`. What can be asked of
Tive is called `toast`, `compose`, `link`, `copy`, `open_file`, `open_view`, `agent`, `run`, `call`, `trash`, `close_view`,
`share` (`{view | project, set, live, undo, step}`), `undo`, `redo`, `tive` (`{method, params}`) and `follow`. What is shared comes as
`shared {project, set, heard}`, where `heard` is how many of your own `share` were counted in it, and what happens to blocks as `happened {event, block, project}`.
