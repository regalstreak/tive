# Backlog

Wanted, not started.

## Agents side by side in one chat

One chat should be able to run several agents in parallel. To be thought through and
researched before anything is built:

- What the user sees: one transcript with branches, a strip of agents, or splits as with
  terminals? How others do it: Rex, T3 Code, Paseo, Cursor, Conductor, Claude Code subagents.
- Who starts them: the user, the agent (through `tive`), or both.
- Whether each gets a worktree, and how the results come back together.
- How access, questions, stopping and cost work for several at once, also on a phone.

## Helpers in a group of their own

Runs that an agent started (`pi -p …` in the background) are listed like chats of the
user. They should be under the chat that started them, or in one closed group. Best
decided together with the above.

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
