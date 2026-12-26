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
