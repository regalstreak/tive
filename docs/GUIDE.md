# Using Tive

Tive runs your coding agents and shows them on your computer and your phone. This is how to get about in it. Every key and
setting is in `REFERENCE.md`, every command in `COMMANDS.md`, and what programs can ask for in `API.md`.

## Start

Open Tive. The first page shows which agents are on this computer and whether they are signed in, offers to bring over what
you have in Ghostty, iTerm, kitty or tmux, and lets you choose how it looks. **Set Tive up** in the list of commands opens it again.

Tive uses the agents as they are: with the sign-in, the settings and the skills they have in a terminal.

Three keys lead to all the rest (Ctrl instead of ⌘ on Windows and Linux):

| Key | What for |
|---|---|
| ⌘N | A new chat, in the folder of the one you look at |
| ⌘P | Go to anything: chats of all your computers, blocks, tabs, files, commands. With ⇧↩ a chat opens beside this one, also one of another computer |
| ⇧⌘P | All commands, with their keys |

## Chats

Choose the folder below “What should we build in” and say what you want. **Works in the project** becomes **Works in its own copy**
with a click: the agent then has a copy on a branch of its own, so that several do not get in each other's way.

- While an agent works, what you send steers it after the step it is on. `/queue` before a message lets it wait until the agent is
  done. The settings say which is usual.
- A question of an agent is shown in the chat, in a notice, and on your phone. ⌘J goes to the next chat that needs you.
- Edit an earlier message to say it in another way, or go back to before it, with the files as they were or without.
- **Give what is typed to several agents** starts each in a copy of its own. You keep the best one.

## Blocks and tabs

Whatever you look at is a block: a chat, a terminal, a web page, files, changes, or something an agent made. Drag a block by its
name to a side of another, onto its tabs, or let it float. A project can have several tabs, each with its own blocks.

| What | How |
|---|---|
| New tab for the project | ⌥⌘N |
| Fill the window with a block, and back | ⌥⌘Return, or spread two fingers |
| Go to the block beside this one | ⌥⌘ and an arrow |
| Bring back what was closed | ⇧⌘T |

The layout belongs to the project: it is the same after a restart, and on your other computers. **Save this tab as a layout** keeps one,
such as a server, its log and the tests, to use in any project.

## Terminals

⌃` shows one below the chat. Terminals go on when Tive is closed. ⌘ and a click opens a link or a file that a program printed, ⌘↑ goes
to the command before, and ⇧⌘C selects by keyboard, as in vi.

What an agent starts to keep running, such as a development server, is a terminal as well: you see it, and can stop it.

## Your phone and other computers

Settings, Devices, **Show code**: scan it with Tive on the phone, or paste the link on another computer. A computer you reach by `ssh`
needs only its address. Devices speak to each other directly where they can, and always encrypted. Whatever is connected can do
all that you can, unless you choose beside its name that it may only chat, or only look. So connect only what is yours.

With chats of two computers side by side, the menu of **Files** or **Changes** (right click on its name) has **Keep in sight beside other
computers**: then you see those of both. Click one to work in it.

## Make it yours

### Keys

Settings, Shortcuts: click one and press the new keys. For more there is a file, `~/.tivecode/keys.conf` (**Edit** opens it).
It counts as soon as it is saved, and mistakes are told with their line.

```conf
# Several keys in a row, as in tmux
ctrl-b c = project-tab
ctrl-b z = fill

# Actions that are told something
ctrl-b 1 = tab 1
ctrl-b t = run npm test
ctrl-b g = set sidebar-hidden toggle

# Only in a terminal, and taking keys away
ctrl-g = clear-terminal in terminal
cmd-k = none

# A mode is on until escape
ctrl-b r = mode resize
[resize]
h = resize -5
l = resize 5
[keys]
```

### Settings

Settings, Looks has colours, text size, language, movement and where things are. What should be the same everywhere goes into
`~/.tivecode/settings.conf`, before what is chosen in the app:

```conf
appearance = dark
text-size = 16
terminal-font = JetBrains Mono
block-gap = 8
tabs-at = left
```

**Your setup** under Shortcuts saves all of it to a file, to take along or give away. Before one is brought over, Tive shows what
in it would start programs.

### Colours

Bring a theme of Ghostty, iTerm or VS Code, or click the pencil beside one to change its colours. **Use them for all of Tive** gives them to
the whole app.

### Languages

The plus beside **Language** makes a file with all there is to say. Fill in what you like: what is empty stays English.

## From the command line

`tive` is there for you and for agents. Inside a terminal of Tive it knows the project.

```bash
tive run --name dev -- npm run dev        # a terminal of its own, which goes on
tive wait dev --for port                  # until it listens
tive agent --name "Fix the tests" --copy -- fix the failing test
tive block open files --side left         # arrange what is on the screen
tive action files                         # whatever a key can do
tive action set text-size 16
tive events                               # what happens, as it does
```

Tell Tive how a long script stands, and it shows at its tab and on your phone:

```bash
tive say working --progress 40 "Copying pictures"
tive notice "The backup is done"
```

Shortcuts on a Mac, and Siri by way of them, can run `tive action`, or open a link:

| Link | What it does |
|---|---|
| `tive://chat/ID` | Goes to that chat |
| `tive://new?text=Look%20at%20the%20tests` | A new chat with this in the message box. You send it |

## Without a mouse, or by ear

Tab goes through everything that can be pressed, and ⇧F10 opens what can be done to the chat. Tive tells screen readers what there
is, reads messages as a whole, and says questions and notices as they come. Text can be made large in Settings, Looks, and follows
into lists and settings. High contrast and less movement are there too; on a Mac they follow the system.

## When something is wrong

Settings, About, **Copy a report** has the versions, what runs, and the end of the log, without keys or anything from your chats.
Settings, Bridge restarts the service that runs your agents. Chats are kept.
