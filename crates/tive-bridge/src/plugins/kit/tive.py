"""The kit for plugins of Tive in Python. See GUIDE.md.

It speaks JSON-RPC, one message a line, on stdin and stdout, and needs nothing but Python 3.8.
"""

import json
import queue
import sys
import threading
import traceback

_out = sys.stdout
# What a plugin prints is for its log. Only we speak to Tive.
sys.stdout = sys.stderr
_writing = threading.Lock()
_waiting = {}
_last = 0
_work = queue.Queue()


def _say(**frame):
    line = json.dumps({"jsonrpc": "2.0", **frame}, ensure_ascii=False, default=str)
    with _writing:
        _out.write(line + "\n")
        _out.flush()


def _ask(method, **params):
    """Asks Tive for something, and waits for the answer."""
    global _last
    with _writing:
        _last += 1
        number = _last
    answer = _waiting[number] = queue.Queue(1)
    _say(id=number, method=method, params=params)
    if threading.current_thread() is _reader:
        return None
    frame = answer.get()
    if frame.get("error"):
        raise RuntimeError(frame["error"].get("message"))
    return frame.get("result")


def _parts(children):
    for child in children:
        if isinstance(child, (list, tuple)):
            yield from _parts(child)
        elif child is not None and child is not False and child != "":
            yield child


class _Ui:
    """`ui.text("Hi")`, `ui.column(a, b, gap="large")`, `ui.button("Add", work)`, ..."""

    def __getattr__(self, kind):
        # list, table, board, input, search, toggle, choice, tabs, split, chart, ...: all by name.
        return lambda **props: {"type": kind, **props}

    def _holding(self, kind, children, props):
        return {"type": kind, **props, "children": list(_parts(children))}

    def column(self, *children, **props):
        return self._holding("column", children, props)

    def row(self, *children, **props):
        return self._holding("row", children, props)

    def card(self, *children, **props):
        return self._holding("card", children, props)

    def form(self, *children, **props):
        return self._holding("form", children, props)

    def section(self, title, *children, **props):
        return self._holding("section", children, {"title": title, **props})

    def text(self, text, **props):
        return {"type": "text", "text": str(text), **props}

    def title(self, text, **props):
        return self.text(text, size="title", **props)

    def heading(self, text, **props):
        return self.text(text, size="heading", **props)

    def note(self, text, **props):
        return self.text(text, **{"size": "small", "tone": "muted", **props})

    def markdown(self, text, **props):
        return {"type": "markdown", "text": str(text), **props}

    def code(self, text, language=None, **props):
        return {"type": "code", "text": str(text), "language": language, **props}

    def diff(self, text, **props):
        return {"type": "diff", "text": str(text), **props}

    def picture(self, path, **props):
        return {"type": "picture", "path": str(path), **props}

    def media(self, path, **props):
        return {"type": "media", "path": str(path), **props}

    def icon(self, name, **props):
        return {"type": "icon", "name": name, **props}

    def badge(self, text, tone=None, **props):
        return {"type": "badge", "text": str(text), "tone": tone, **props}

    def progress(self, value=None, **props):
        return {"type": "progress", "value": value, **props}

    def facts(self, items):
        if isinstance(items, dict):
            items = [{"label": label, "value": str(value)} for label, value in items.items()]
        return {"type": "facts", "items": items}

    def empty(self, title, detail=None, **props):
        return {"type": "empty", "title": title, "detail": detail, **props}

    def block(self, block, **props):
        return {"type": "block", "block": block, **props}

    def looks(self, looks, first=None, screen="look", **props):
        """The same thing in several ways, of which each screen shows one:
        `ui.looks([{"id": "list", "title": "List", "part": ..}, ..], first="map" if view.wide else "list")`."""
        options = [{key: value for key, value in one.items() if key != "part"} for one in looks]
        parts = [{"type": "text", "text": one["part"]} if isinstance(one["part"], str) else one["part"] for one in looks]
        if len(looks) == 1:
            return parts[0]
        choice = {"type": "tabs", "screen": screen, "value": first or looks[0]["id"], "options": options}
        shown = [{**part, "when": {screen: one["id"]}} for one, part in zip(looks, parts)]
        return {"type": "column", "grow": True, **props, "children": [choice, *shown]}

    def button(self, label, action, **props):
        return {"type": "button", "label": label, "do": action, **props}


ui = _Ui()


class _Draw:
    """What lies in a `ui.drawing`: `draw.rect(x=0, y=0, w=80, h=40, fill="blue")`."""

    def __getattr__(self, shape):
        # rect, circle and line, all by name.
        return lambda **props: {"shape": shape, **props}

    def text(self, text, **props):
        return {"shape": "text", "text": str(text), **props}

    def picture(self, path, **props):
        return {"shape": "picture", "path": str(path), **props}

    def icon(self, icon, **props):
        return {"shape": "icon", "icon": icon, **props}

    def block(self, block, **props):
        return {"shape": "block", "block": block, **props}


draw = _Draw()


_followers = []


def _named(block):
    return {**block, "block": f"{block['kind']}:{block['id']}"}


class Tive:
    """What can be asked of Tive, about a view if there is one."""

    id = None
    data = None

    def toast(self, text):
        return _ask("toast", view=self.id, text=str(text))

    def compose(self, text):
        return _ask("compose", view=self.id, text=text)

    def open_link(self, url):
        return _ask("link", view=self.id, url=url)

    def copy(self, text):
        return _ask("copy", view=self.id, text=text)

    def open_file(self, path, **options):
        return _ask("open_file", view=self.id, path=str(path), **options)

    def open_view(self, name=None, params=None, plugin=None, show=True):
        """`show` is "beside", "float", "tab" or "window". With `show=False` it is only made, to lie in this view as `ui.block("view:" + id)`."""
        return _ask("open_view", view=self.id, name=name, params=params or {}, plugin=plugin, show=show)

    def close(self):
        """Closes this view, as a window does once it has done its work."""
        return _ask("close_view", view=self.id)

    def tive(self, method, **params):
        """Whatever `tive api` lists, about this project: `view.tive("terminal_text", terminal=id)`."""
        return _ask("tive", view=self.id, method=method, params=params)

    def blocks(self):
        """What there is in this project. `block` is what `ui.block` and `draw.block` take."""
        return [_named(block) for block in self.tive("blocks")["blocks"]]

    def follow(self, work):
        """`work(event, block)` whenever a block is opened, renamed, closed, or has another state."""
        _followers.append((self, work))
        return _ask("follow", view=self.id)

    def agent(self, text, **options):
        return _ask("agent", view=self.id, text=text, **options)

    def run(self, command, **options):
        return _ask("run", view=self.id, command=command, **options)

    def call(self, plugin, method, **params):
        return _ask("call", view=self.id, plugin=plugin, method=method, params=params)

    def trash(self, path):
        return _ask("trash", path=str(path))


class Shared(Tive):
    """What all views of a project share, as Tive keeps it. Methods get it as their third argument."""

    _all, _sent = {}, 0

    def __init__(self, project):
        self.project, self.shared, self._mine = project, {}, {}

    @staticmethod
    def of(project):
        return Shared._all.setdefault(project, Shared(project))

    def share(self, _options=None, **values):
        """`share(turn="white")`; None takes a value away. For options: `share({"live": True}, pointer=[1, 2])`."""
        values = json.loads(json.dumps(values, default=str))
        Shared._sent += 1
        self._mine.update({name: Shared._sent for name in values})
        self._take(values)
        return _ask("share", project=self.project, set=values, **(_options or {}))

    def undo(self):
        Shared._sent += 1
        return _ask("undo", project=self.project)

    def redo(self):
        Shared._sent += 1
        return _ask("redo", project=self.project)

    def _hear(self, values, heard):
        self._take({name: value for name, value in values.items() if self._mine.get(name, 0) <= heard})

    def _take(self, values):
        # The same object, so that whoever has it sees what is new.
        self.shared.update(values)
        for name in [name for name, value in values.items() if value is None]:
            del self.shared[name]


class View(Tive):
    def __init__(self, about, plugin):
        self._plugin = plugin
        self._handlers, self._rows, self._closed = {}, {}, False
        # Of rows, which stay on screen over many a drawing.
        self._of_rows = {}
        self.id, self.name = about["view"], about.get("name")
        self.params, self.project, self.chat = about.get("params") or {}, about.get("project"), about.get("chat")
        self.kept, self.visible, self.wide = about.get("kept"), about.get("visible"), about.get("wide")
        self.title = self.icon = self.status = None
        self.note = ""
        # `[{"key": "cmd-n", "title": "New", "do": work}]`, and what the button in its head offers.
        self.keys = self.menu = None
        # Whatever the plugin wants to remember while it runs.
        self.state = {}

    @property
    def shared(self):
        """What all views of this plugin share in the project, by name. Changed with `share`."""
        return Shared.of(self.project).shared

    def share(self, _options=None, **values):
        done = Shared.of(self.project).share(_options, **values)
        _work.put(lambda: _redraw(self.project))
        return done

    def undo(self):
        return Shared.of(self.project).undo()

    def redo(self):
        return Shared.of(self.project).redo()

    def keep(self, value):
        """Remembers something small over restarts and changes of the code: as `kept`."""
        self.kept = value

    def update(self):
        """Draws again. Not needed at the end of what a part does."""
        _work.put(self._draw)

    def every(self, seconds, work):
        """Does something every so many seconds, while someone looks. Draws after it."""

        def again():
            if self._closed:
                return
            if self.visible:
                _work.put(lambda: self._run(work))
            timer = threading.Timer(seconds, again)
            timer.daemon = True
            timer.start()

        again()

    def _run(self, work, *given):
        try:
            return work(*given)
        except Exception as error:
            traceback.print_exc()
            _say(method="toast", params={"view": self.id, "text": str(error) or type(error).__name__})
        finally:
            self._draw()

    def _draw(self):
        if self._closed:
            return
        self._handlers, self._rows = {}, {}
        try:
            tree = self._plugin["render"](self)
            if isinstance(tree, (list, tuple)):
                tree = ui.column(*tree)
            tree = dict(tree or ui.empty("Nothing to show"))
            # Of the view as a whole.
            tree.update({name: value for name, value in (("keys", self.keys), ("menu", self.menu)) if value})
            tree = self._plain(tree, "")
        except Exception as error:
            traceback.print_exc()
            tree = ui.empty("This could not be drawn", str(error), icon="warning")
        about = {"view": self.id, "tree": tree, "note": self.note or "", "kept": self.kept}
        about.update({key: value for key, value in (("title", self.title), ("icon", self.icon), ("state", self.status)) if value})
        _say(method="show", params=about)

    def _plain(self, value, at):
        """Functions stay here, and are known by where they are. What has an `id` is known by that."""
        if callable(value):
            self._handlers[at] = value
            return at
        if isinstance(value, dict):
            plain = {}
            for name, one in value.items():
                if one is None:
                    continue
                if name == "rows" and callable(one):
                    plain["id"] = value.get("id", at)
                    self._rows[plain["id"]] = one
                    continue
                plain[name] = self._plain(one, f"{at}/{name}")
            return plain
        if isinstance(value, (list, tuple)):
            name = lambda ix, one: f"#{one['id']}" if isinstance(one, dict) and "id" in one else ix
            return [self._plain(one, f"{at}/{name(ix, one)}") for ix, one in enumerate(value)]
        return value


_opened = {}


def _redraw(project):
    for view in list(_opened.values()):
        if view.project == project:
            view._draw()


def _given(work, *values):
    """Handlers may leave out what they do not need."""
    try:
        code = work.__code__
        most = code.co_argcount - (1 if getattr(work, "__self__", None) is not None else 0)
        return work(*values) if code.co_flags & 4 else work(*values[:most])
    except AttributeError:
        return work(*values)


def serve(render=None, open=None, close=None, views=None, methods=None, start=None):
    """Runs the plugin.

    render(view) returns parts; open(view) gets ready for that. With several views, `views` has
    such functions for each by name. `methods` are for agents and other plugins, each called
    with (params, view).
    """
    everything, opened, tive = {"render": render, "open": open, "close": close}, _opened, Tive()
    kind = lambda name: (views or {}).get(name) or everything

    def on_initialize(about):
        tive.data = View.data = about.get("data")
        if start:
            start(tive)
        return {"protocol": 1}

    def on_open(about):
        if about["view"] in opened:
            opened[about["view"]]._closed = True
        view = opened[about["view"]] = View(about, kind(about.get("name")))
        work = kind(about.get("name")).get("open")
        view._run(work, view) if work else view._draw()

    def on_close(about):
        view = opened.pop(about["view"], None)
        if view:
            view._closed = True
            work = kind(view.name).get("close")
            work and work(view)

    def on_visible(about):
        view = opened.get(about["view"])
        if view:
            view.visible, view.wide = about.get("visible"), about.get("wide", view.wide)
            about.get("visible") and view._draw()

    def on_happened(about):
        _followers[:] = [(view, work) for view, work in _followers if not getattr(view, "_closed", False)]
        for view, work in list(_followers):
            if getattr(view, "project", None) in (None, about["project"]):
                run = getattr(view, "_run", lambda work, *given: work(*given))
                run(work, about["event"], _named(about["block"]))

    def on_shared(about):
        Shared.of(about["project"])._hear(about["set"], about.get("heard", 0))
        _redraw(about["project"])

    def on_event(about):
        view = opened.get(about["view"])
        action = about.get("action")
        work = view and (view._handlers.get(action) or view._of_rows.get(action))
        if work:
            view._run(_given, work, about.get("value"), view)

    def on_rows(about):
        view = opened.get(about["view"])
        work = view and view._rows.get(about.get("list"))
        if not work:
            return {"rows": []}
        start = about.get("from", 0)
        rows = list(work(start, about.get("count", 100)))
        if len(view._of_rows) > 50_000:
            view._of_rows.clear()
        drawn, view._handlers = view._handlers, view._of_rows
        try:
            return {"rows": view._plain(rows, f"{about.get('list')}/rows/{start}")}
        finally:
            view._handlers = drawn

    def on_call(about):
        work = (methods or {}).get(about["method"])
        if not work:
            raise ValueError(f"there is no method “{about['method']}”")
        result = _given(work, about.get("params") or {}, opened.get(about.get("view")), Shared.of(about.get("project")))
        for view in list(opened.values()):
            view._draw()
        return result

    known = {name[3:]: work for name, work in locals().items() if name.startswith("on_")}

    def answer(frame):
        try:
            work = known.get(frame["method"])
            result = work(frame.get("params") or {}) if work else None
            if "id" in frame:
                _say(id=frame["id"], result=result)
        except Exception as error:
            # A method that refuses is no fault of the program: one line. The rest is told whole.
            if frame["method"] == "call" and type(error) is Exception:
                print(f"{frame['params'].get('method')}: {error}", file=sys.stderr, flush=True)
            else:
                traceback.print_exc()
            if "id" in frame:
                _say(id=frame["id"], error={"code": -32000, "message": str(error) or type(error).__name__})

    def read():
        for line in sys.stdin:
            try:
                frame = json.loads(line)
            except ValueError:
                continue
            if "method" in frame:
                _work.put(lambda frame=frame: answer(frame))
            elif frame.get("id") in _waiting:
                _waiting.pop(frame["id"]).put(frame)
        # Tive is gone, and there is nobody to do anything for.
        _work.put(None)

    global _reader
    _reader = threading.Thread(target=read, daemon=True)
    _reader.start()
    while True:
        work = _work.get()
        if work is None:
            return
        work()


_reader = None
