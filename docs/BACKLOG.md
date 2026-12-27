# Backlog

Wanted, not started.

## Plugins, further

They are there (`PLUGINS.md`). What could follow:

- An area to draw in, and perhaps a web page for what needs one (3D, maps).
- A place to find those of others. Not before they can be held to limits: today, one can do
  whatever its user can.
- What is built in (changes, terminal, browser) as plugins as well.
- They are not polished enough for `main` yet. The one for pull requests goes once the app has
  them itself.

## Pull requests, as part of the app

A list and a page for each, with its checks, reviews and changes, on every device. A chat can be
tied to one and watch it: when a check fails, someone reviews or it no longer merges, its agent
is told and goes on.

## Usage and pace

What is left of the plans of Claude Code and Codex, and whether that is more or less than the time
that has passed. Both tell it for free (`get_usage`, `account/rateLimits/read`). Agents can ask as
well, so that "stop at 30%" and "go on until you are on pace" work.

## Accounts, secrets, and Tive for other agents

Put off on 2026-12-27, as each is a lot of work. What was thought of so far:

- **Accounts.** A folder for each (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`), in which the agent signs in by
  itself; checked that both then have a login of their own. Tive sees no password. One is the
  default of a project, a chat or `tive agent --account` can take another. History, skills and
  settings are shared, unless an account is to be kept apart. Never switched by itself when one
  runs out, as that may be against the rules of the provider.
- **Secrets.** The agent asks, a private card shows up, and `tive run --secret NAME -- COMMAND` runs
  with it while its value is taken out of what the agent reads. Allowed once for each project
  and exact command. Kept in a private file or 1Password, not the Keychain. It stops accidents, not
  an agent that means harm: that could print it in disguise.
- **For other agents (MCP).** Those in a cloud need a public address with OAuth. Our server would pass
  the bytes on still encrypted, and only the bridge has the certificate. One approves it in Tive,
  for some projects, to read or to start chats as well. Those never have full access unless the
  user says so, and only the user answers what they ask: such a bot reads things written by others.

## Agents that make pictures, sounds and music

One agent asks another that can, as with any other task, and what it made shows in the chat.

## Everyday things

- Chats without a project, and moving one into a project later.
- Putting a chat away until a time, or until something happens in it.
- One button that updates all agents, on all computers.
- Words of one's own for dictation, and a model for each device.
- Choosing the model of an agent that another one starts.
- Moving a chat to another computer.

## Cloud agents

After parallel agents, whose cards and states it needs. Tasks in the clouds of Claude Code,
Codex and Cursor as chats in the same list, marked as such, paid by the user's own plans.

- Moving work between the computer and a cloud is what would make it worth having.
- Start with Claude Code (`claude --cloud`, `--teleport`) or Codex (`codex exec --cloud`), and
  find out first how much of a running task they let others see, and whether it can be stopped.

## A name

Tive is taken by a company that tracks shipments. Siskin was turned down. Needed before
the release.

## An app icon

Something joyful, like Arc or Dia. Waits for a way to
generate pictures.
