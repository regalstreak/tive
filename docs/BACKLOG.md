# Backlog

Wanted, not started.

## Several tasks at once, from one chat

Researched, not decided. What the others have in common: a task gets a chat and a copy of
the project (worktree) of its own, and the list shows which one waits for you.

- The user and the agent can both choose for each task: the same folder, or a copy. A copy
  shares what was built, so it costs about 1 GB here and not 30 (5h of the architecture).
- Send while an agent works: next to waiting in line, "do it in parallel". It starts a chat
  below this one, in a copy of its own, that knows what was said so far.
- The agent can split work the same way, through `tive`.
- The chat it came from shows a card for each: what it does, its questions, stop, merge.
  When one is done, a summary comes back.
- State lives in the bridge, so that phones see the same. A limit on how many run at once.
- Runs an agent starts by itself (`pi -p ...`) belong under the chat that started them.

## Plugins

After blocks, parallel agents and the browser as a block, all of which are built with this in
mind. The point is to ask for a small app and have it appear: "make me a board for these
bugs", written by any agent, beside the chat and on the phone.

- A plugin is a program on the computer, in any language, that talks JSON with the bridge. It
  describes what to show and each app draws that with its own parts; no web pages, and
  nothing of it is installed on a phone. A kit for TypeScript comes first.
- Parts: lists, text, code, changes of files, forms, buttons, progress, tables, pictures,
  simple charts. Later an area to draw in, and perhaps a web page for what needs one (3D).
- It shows up as a block, a card in a chat or a command in the search, and cannot restyle or
  move what is Tive's. Its actions are commands of `tive` too, so agents can use it.
- It keeps data of its own, and changes in place when an agent rewrites it.
- It can do whatever its user can, so ask before it first runs and say who made it. No store
  until plugins can be held to limits.
- First two of our own: pull requests, and local servers. The format is published once those
  are good. Later, what is built in (files, changes, ...) may become plugins as well.

## Cloud agents

After parallel agents, whose cards and states it needs. Tasks in the clouds of Claude Code,
Codex and Cursor as chats in the same list, marked as such, paid by the user's own plans.

- Moving work between the computer and a cloud is what would make it worth having.
- Start with Claude Code (`claude --cloud`, `--teleport`) or Codex (`codex exec --cloud`), and
  find out first how much of a running task they let others see, and whether it can be stopped.

## OpenCode in the holder

It ends with the bridge, as one process has many chats (`shared.rs`). The process, the
switch and all translators have to be marked as one.

## Polish that is left

From a review of every screen on 2026-12-26: moving through the Mac app by keyboard alone
(focus rings, activation), swiping chats in the list on iPhone, and what is worth little.

## Background tasks of Codex and pi

Shown and stopped as those of Claude Code are (section 5i of the architecture).

- Codex: show and stop its own background terminals, if its protocol proves to have them.
- pi: `bg_start` runs in tmux, which can be shown and stopped.

## A name

Tive is taken by a company that tracks shipments. Siskin was turned down. Needed before
the release.

## An app icon

Something joyful, like Arc or Dia. Waits for a way to
generate pictures.

## Smooth streaming for less power

Sliding needs 60 frames a second, which costs more than the 30 from before.

- On a computer, slide at 30 while the system saves power (Low Power Mode on a Mac), and at
  60 otherwise.
- On Android and iPhone, measure on real phones first; only an emulator and a simulator
  were tried. Then the same there: battery saver, and drawing only what is in sight.
