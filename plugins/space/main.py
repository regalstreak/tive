import os
import shutil
import threading

from tive import serve, ui

COLOURS = ["blue", "purple", "pink", "orange", "yellow", "green", "sky", "grey"]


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
        "do": (lambda: go(view, path)) if inside else (lambda: view.open_file(path)),
        "menu": [{"title": "Move to the trash", "icon": "trash", "danger": True, "do": throw_away}],
    }


def render(view):
    folder, sizes, left = view.state["folder"], view.state["sizes"], view.state["left"]
    found = sorted(sizes.items(), key=lambda pair: -pair[1])
    whole = sum(sizes.values()) or 1
    disk = shutil.disk_usage(folder)
    view.note = human(whole)
    view.status = "working" if left > 0 else "open"
    top = found[: len(COLOURS)]
    units = (("GB", 1e9), ("MB", 1e6), ("KB", 1e3))
    unit, scale = next((pair for pair in units if top and top[0][1] >= pair[1]), units[-1])
    return ui.column(
        ui.row(
            ui.button("", lambda: go(view, os.path.dirname(folder)), icon="arrow-up", tone="muted", disabled=folder == os.path.dirname(folder)),
            ui.text(folder.replace(os.path.expanduser("~"), "~", 1), strong=True, lines=1),
            ui.space(),
            ui.badge(f"{human(disk.free)} free", "bad" if disk.free < disk.total * 0.05 else None),
            gap="small",
        ),
        ui.progress(1 - left / max(len(names(folder)), 1), label=f"{left} to go") if left > 0 else None,
        ui.chart(kind="bar", height=150, labels=[name[:10] for name, _ in top], unit=unit,
                 series=[{"name": "Size", "values": [round(size / scale, 2) for _, size in top], "tone": "accent"}]) if len(top) > 1 else None,
        ui.list(id="things", grow=True, empty="This folder is empty",
                items=[item(view, name, size, whole, COLOURS[min(ix, 7)]) for ix, (name, size) in enumerate(found[:300])]),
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
