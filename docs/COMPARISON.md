# Tive and the others: who has what, and what to build next

Checked on 24 December 2026. Paseo 0.22.4 (`056fcc0`) and T3 Code 0.1.17 (`ed2a3a7b`)
were read as source code. The others were read as docs, sites and reviews. Tive was
audited at `e1742a7`. **?** means that nobody could confirm it, not that it is missing.

## In short

- **Tive is good where it matters to one person with a phone:** native apps, private
  connections, terminals shared by all devices, a browser on the phone that reaches the
  computer's ports, and going on with a chat in another agent.
- **It lacks three things that most rivals have:** comments on lines of a diff, CI
  checks, and live progress on the lock screen. (Windows and Linux came on 25 December.)
- **Answering from a notification is open ground.** Neither Paseo nor T3 Code does it.
  Moshi does, on the Apple Watch, and makes it a headline.
- **Agents that start other agents** is where the big ones put their work now.
- T3 Code is far ahead in breadth, with some 19,000 commits in 90 days. Racing it
  feature for feature is lost from the start. Being the best remote control is not.

## Against Paseo and T3 Code

| | Tive | Paseo | T3 Code |
|---|---|---|---|
| **Runs on** | | | |
| Mac | native | Electron | Electron |
| Windows, Linux | yes, new; no browser in the app | yes | yes |
| Android, iPhone | native; iPhone not on a real phone yet | yes | yes |
| In a web browser | no | yes, also self-hosted | yes |
| Server without a screen | bridge only, no installer | yes, and Docker | yes |
| Updates itself | no; the Mac app says that there is one | yes | yes |
| **Agents** | | | |
| Built in | 7 | 11, and 37 or more over ACP | 9, and the ACP registry |
| Go on in another agent | yes | by forking | yes |
| Attach to pi in a terminal | **yes, live** | import | import |
| **Reaching it from away** | | | |
| End-to-end encrypted | **yes, always** | yes, over its relay | no; TLS through Cloudflare |
| Needs an account | **no** | no | yes, for T3 Connect |
| Several computers | phones only, one at a time | yes | yes, also linked |
| **Chats** | | | |
| Several at once, search, pin, archive, branch | yes | yes | yes |
| Side by side | yes, Mac | yes | pop-out windows, beta |
| Queue and steer | yes | yes | yes |
| Same task to several models | no | through its tools | **yes** |
| Saved prompts | no | plugins | **yes** |
| **Git** | | | |
| Own copy of the project per chat | yes | yes | yes |
| Commit, push, open a PR | yes | yes | yes |
| Undo a turn's files | yes | yes | yes |
| Comments on lines of a diff | **no** | yes | yes |
| CI checks, merge a PR | **no** | yes | yes, and it watches PRs |
| Other than GitHub | no | GitLab, Gitea, Forgejo | those, Bitbucket, Azure and more |
| Issues | no | through Hub | GitHub, Linear, Jira and more |
| **Tools** | | | |
| Terminal | tabs and splits, shared by all devices | yes | yes |
| Files | browse, edit, download | yes | yes, more previews |
| Browser for agents | Mac | desktop | yes, also streamed |
| Point at a thing on a page | no | ? | **yes** |
| Phone simulators for agents | no | no | **yes** |
| **Away from the desk** | | | |
| Push when done or waiting | Android; iPhone for half a minute | yes | yes |
| Allow or deny in the notification | **no** | **no** | **no** |
| Live progress on the lock screen | no | not found | **yes, both** |
| Widgets | no | not found | yes |
| Voice | dictation: Gemini, or on the computer | dictation and voice mode | dictation, reads aloud |
| **By itself** | | | |
| Schedules | yes | yes | yes |
| Start on a webhook, issue or message | no | **yes** | yes |
| Agents that start agents | **no** | yes | yes |
| MCP servers in one place | no | yes | yes |
| Plugins | no | **yes, many** | no such thing found |
| **Rest** | | | |
| Cost | per chat | sources and overview | **all agents, limits included** |
| App lock on the phone | **yes** | ? | ? |
| Telemetry | none | none | minimal unless turned off |
| Price | – | free | free; more than 3 hosts needs paid T3 Chat |
| GitHub stars | private | 28,800 | 110,700 |

## The others

| App | Best at | Weak at | Price |
|---|---|---|---|
| **Moshi** | Live Activities; allow or deny on the watch | closed; a terminal at heart | $14.99 a month |
| **Happy** | end-to-end encrypted, agents in a sandbox | questions shown as raw JSON, by a review | free, MIT; voice paid |
| **Codex app** | cloud tasks, uses the computer | only Codex | in ChatGPT plans |
| **Claude Code** | Remote Control; fixes failing checks by itself | only Claude; transcript on their servers | in Claude plans |
| **Grok Build** (was Cursor) | local, cloud and SSH in one window; voice | limits; sandbox off by default | from free to $200 |
| **OpenCode** | one server for terminal, desktop, web and phone; `/undo` | no worktrees of its own | free, MIT |
| **Paradev** (was Superset) | worktrees, PRs, events from GitHub, Slack, Linear | Windows only planned; phone needs Pro | free; Pro $20 |
| **Conductor** | polished, one workspace per task | Mac only; future unclear under Meta | not published |
| **Nimbalyst** (was Crystal) | documents and drawings beside agents | few agents; phone app only for iPhone | free; teams $20 |
| **Herdr** | terminals that know what agents do | no diffs, no worktrees | free |
| **Omnara** | now a platform for running agents | no longer the phone app it was | free, hosting metered |
| **Vibe Kanban** | the first board of agents | company closed in April 2026 | free |

Orca (free; Mac, Windows, Linux) came up often and deserves a look of its own.

## What their users complain about

- **T3 Code:** linking computers is the most voted issue (#26840); agents on linked
  computers go missing (#27004); the first turn after a pause takes 20 to 60 seconds
  (#42123).
- **Paseo:** the diff view freezes the app (#4476); memory runs out in long chats (#6522,
  #4408); sessions disappear (#2574).
- **Everywhere:** phone apps that can watch but not work, Mac-only apps, agents without
  limits, unclear quotas, and products that shut down.

So speed, calm and not losing anything are worth more than one more feature.

## What to build next

**First: be there for everyone**
1. Windows and Linux: done, but for a browser inside the app and real use.
2. iPhone on real phones, with real notifications.
3. Updates that install themselves.

**Then: the best remote control there is**
4. Allow, deny and reply in the notification. Nobody big has it.
5. Live progress on the lock screen.
6. One inbox: what needs you, what runs, what is done.
7. Comments on lines of a diff, sent to the agent.
8. CI checks, "fix what fails", and merging.

**Later: more agents at once**
9. The same task to several agents, and keep the best.
10. Agents that start agents, through the `tive` command they already know.
11. Start on a webhook or an issue.
12. Several computers in the desktop app: done.

**Small and worth it any time:** saved prompts, pictures in full screen, cost across all
chats, pointing at a thing on a page, labels for screen readers on the Mac.

**Not now:** teams, plugins, cloud machines, documents and drawings. Others have a long
lead there, and none of it makes the remote control better.

## Sources

- Paseo: `docs/`, `public-docs/`, `packages/app/src/{git,review}` in
  <https://github.com/getpaseo/paseo>. No notification category or action in its code.
- T3 Code: `docs/user/`, `docs/internals/`, `apps/mobile-nitro` in
  <https://github.com/pingdotgg/t3code>. `T3AppEvents.swift:225` takes only the plain tap.
- Moshi <https://getmoshi.app/llms.txt>, Happy <https://happy.engineering/docs/>,
  Codex <https://learn.chatgpt.com/docs>, Claude Code <https://code.claude.com/docs>,
  Grok Build <https://docs.grok.com/build>, OpenCode <https://opencode.ai/docs>,
  Paradev <https://docs.paradev.com/overview>, Conductor <https://www.conductor.build/docs>,
  Nimbalyst <https://nimbalyst.com/docs>, Herdr <https://herdr.dev/docs>,
  Omnara <https://docs.omnara.com/llms.txt>, Vibe Kanban <https://vibekanban.com/>,
  Orca <https://orca.dev/>.
