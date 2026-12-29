import os
import shutil
import threading

from tive import serve, ui

COLOURS = ["blue", "purple", "pink", "orange", "green", "sky"]

# What programs make again by themselves when it is needed, by the name of its folder.
AGAIN = {
    "node_modules": "npm install", "target": "a build", "dist": "a build", "build": "a build", ".next": "a build",
    ".gradle": "a build", "DerivedData": "a build", "__pycache__": "Python", ".venv": "installing", "venv": "installing",
    ".cache": "whoever needs it", "Caches": "whoever needs it", ".pytest_cache": "a test", ".turbo": "a build",
}


def human(size):
    for unit in ("bytes", "KB", "MB", "GB", "TB"):
        if size < 1000 or unit == "TB":
            return f"{size:.0f} {unit}" if unit == "bytes" or size >= 100 else f"{size:.1f} {unit}"
        size /= 1000


def measure(path, stopped=lambda: False):
    """All that is in something. Links are not followed, and what may not be read counts as nothing."""
    try:
        about = os.lstat(path)
    except OSError:
        return 0
    # What it takes on the disk, which is less than its size for files with holes.
    total = getattr(about, "st_blocks", about.st_size / 512) * 512
    if os.path.isdir(path) and not os.path.islink(path):
        try:
            with os.scandir(path) as entries:
                for entry in entries:
                    if stopped():
                        break
                    total += measure(entry.path, stopped)
        except OSError:
            pass
    return int(total)


def names(folder):
    try:
        return sorted(os.listdir(folder))
    except OSError:
        return []


def go(view, folder):
    """Measures a folder in the background, and shows more of it as it goes."""
    turn = view.state["turn"] = view.state.get("turn", 0) + 1
    view.state.update(folder=folder, sizes={}, left=len(names(folder)))
    view.kept = {"folder": folder}
    stopped = lambda: view.state["turn"] != turn

    def work():
        for name in names(folder):
            size = measure(os.path.join(folder, name), stopped)
            if stopped():
                return
            view.state["sizes"][name] = size
            view.state["left"] -= 1
            view.update()

    threading.Thread(target=work, daemon=True).start()


def item(view, name, size, most, tone):
    path = os.path.join(view.state["folder"], name)
    inside = os.path.isdir(path) and not os.path.islink(path)

    def throw_away():
        view.trash(path)
        view.state["sizes"].pop(name, None)

    return {
        "id": name, "title": name, "note": human(size), "tone": tone, "drag": path,
        **({"icon": "folder"} if inside else {"file": name}),
        "detail": f"{size / most * 100:.0f}%" if size > most / 200 else "",
        # Only that folder itself, as one of another kind may well have the same name.
        **({"badge": f"Usually made again by {AGAIN[name]}"} if inside and name in AGAIN and size > 1e6 else {}),
        "do": (lambda: go(view, path)) if inside else (lambda: view.open_file(path)),
        "menu": [
            {"title": "Show in Files", "icon": "folder-open", "do": lambda: view.open_file(path if inside else os.path.dirname(path))},
            {"title": "Copy its path", "icon": "clip", "do": lambda: view.copy(path)},
            {"title": "Move to the trash", "icon": "trash", "danger": True, "confirm": f"Really? {human(size)}", "do": throw_away},
        ],
    }


def render(view):
    folder, sizes, left = view.state["folder"], view.state["sizes"], view.state["left"]
    found = sorted(sizes.items(), key=lambda pair: -pair[1])
    whole = sum(sizes.values()) or 1
    disk = shutil.disk_usage(folder)
    view.note = human(whole)
    view.status = "working" if left > 0 else "open"
    # What is too thin to be seen is told by the list below.
    top = [pair for pair in found[: len(COLOURS)] if pair[1] > whole * 0.02]
    rest = whole - sum(size for _, size in top)
    unit, scale = next((pair for pair in (("GB", 1e9), ("MB", 1e6)) if whole >= pair[1]), ("KB", 1e3))
    slices = [(name, size, tone) for (name, size), tone in zip(top, COLOURS)] + ([("Everything else", rest, "grey")] if rest > 0 else [])
    view.keys = [{"key": "cmd-up", "title": "Up", "do": lambda: go(view, os.path.dirname(folder))},
                 {"key": "cmd-r", "title": "Measure again", "do": lambda: go(view, folder)}]
    view.menu = [{"title": "Measure again", "icon": "reload", "do": lambda: go(view, folder)},
                 {"title": "All of my files", "icon": "home", "do": lambda: go(view, os.path.expanduser("~"))},
                 {"title": "This project", "icon": "folder", "do": lambda: go(view, view.project)}]
    return ui.column(
        ui.row(
            ui.button("", lambda: go(view, os.path.dirname(folder)), icon="arrow-up", tone="muted", disabled=folder == os.path.dirname(folder)),
            ui.text(folder.replace(os.path.expanduser("~"), "~", 1), strong=True, lines=1),
            ui.space(),
            ui.badge(f"{human(disk.free)} of {human(disk.total)} free", "bad" if disk.free < disk.total * 0.05 else None),
            gap="small",
        ),
        ui.progress(1 - left / max(len(names(folder)), 1), label=f"{left} to go") if left > 0 else None,
        ui.chart(kind="pie", unit=unit, series=[{"name": name, "values": [round(size / scale, 2 if unit == "GB" else 1)], "tone": tone}
                                                for name, size, tone in slices]) if len(top) > 1 else None,
        ui.list(id="things", grow=True, empty="Measuring…" if left > 0 else "This folder is empty",
                items=[item(view, name, size, whole, COLOURS[ix] if ix < len(top) else "grey") for ix, (name, size) in enumerate(found[:300])]),
    )


def largest(params, view):
    folder = os.path.expanduser(params.get("path") or (view.project if view else "."))
    sizes = {name: measure(os.path.join(folder, name)) for name in names(folder)}
    return [{"name": name, "bytes": size} for name, size in sorted(sizes.items(), key=lambda pair: -pair[1])[:30]]


serve(
    open=lambda view: go(view, (view.kept or {}).get("folder") or view.project or os.path.expanduser("~")),
    render=render,
    methods={"largest": largest},
)
