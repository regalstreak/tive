# Backlog

Wanted, not started.

## Several tasks at once, from one chat

Researched, not decided. What the others have in common: a task gets a chat and a copy of
the project (worktree) of its own, and the list shows which one waits for you.

- Send while an agent works: next to waiting in line, "do it in parallel". It starts a chat
  below this one, in a copy of its own, that knows what was said so far.
- The agent can split work the same way, through `tive`.
- The chat it came from shows a card for each: what it does, its questions, stop, merge.
  When one is done, a summary comes back.
- State lives in the bridge, so that phones see the same. A limit on how many run at once.
- Runs an agent starts by itself (`pi -p ...`) belong under the chat that started them.

## Terminals and the browser of the app first

Agents should run what keeps running where the user can see it. Researched, not decided.

- `terminal` and `browser` as real tools (MCP) for all agents. OpenCode, Cursor, Gemini and
  Copilot are told nothing of `tive` today. They go through the same consent as `tive`.
- Codex: show and stop its own background terminals, if its protocol proves to have them.
- Claude Code: its background commands say where they write, but maybe not live, and give
  no way to stop them. Try it, or send them to a terminal of the app instead.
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
