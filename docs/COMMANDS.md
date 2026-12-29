# The command `tive`

Made from the table that `tive help` goes by; a test keeps it so. `--json` with any of them gives one value for a program.

## A command of its own

### `tive run`

Runs a command in a terminal the user can watch.

```
tive run [--name NAME] [--again] [--key KEY] [--wait [--seconds N]] -- COMMAND...
```

It prints the id of the terminal; its output stays there when it has ended.
--wait prints the end of the output and exits as the command did.
--again starts it again after a restart of the computer: for servers, not for what must run once.

As in `tive run --name dev -- npm run dev`

## Other agents

### `tive agent`

Has another agent do a part of the task; the user sees it work in this chat.

```
tive agent [--agent ID] [--model MODEL] [--thinking LEVEL] [--name NAME] [--copy] [--fresh] [--key KEY] [--wait [--seconds N]] -- TASK...
```

It knows what was said in this chat, and has the pictures of the last message, unless --fresh.
--copy gives it a copy of the project on a branch of its own: use that if both of you change files.
--agent pi, claude, codex, opencode, ...; the same as you unless given.
--model by its name or a part of it, such as opus or gpt; a wrong one tells which there are.
--wait prints its last words and the pictures it made once it is done. If that takes long, you are told
later: go on, or end your turn. The same if you do not wait.

As in `tive agent --name "Fix the login" --copy --wait -- fix the failing test in auth.rs`

### `tive agents`

Every agent that needs the user, works, or is done and was not read, of all projects.

```
tive agents [--needs] [--json]
```

An agent sees those of its own project.

As in `tive agents --needs`

## Files for the user

### `tive show`

Gives the user files in this chat, to open, save and share on whatever device they are.

```
tive show FILE...
```

Instead of saying where a file is. The user may be on a phone.

As in `tive show report.pdf`

### `tive open`

Shows the user a file beside the chat, an address in the browser, or a folder as a project.

```
tive open FILE [--with PLUGIN]
tive open ADDRESS
tive open FOLDER
```

A file opens in whatever shows such files, a page of the project in the browser.

As in `tive open docs/index.html`

### `tive selected`

Which file the user looks at in the app, and the lines they chose: what “this” may mean.

```
tive selected
```

As in `tive selected`

### `tive app`

The apps and phones that are connected right now, and asking one of them to show something.

```
tive app list
tive app show NAME BLOCK          brings a block in front there
tive app open NAME FILE|ADDRESS   opens it there
tive app tell NAME TEXT...        a line for whoever is at it
```

NAME is that of the device or a part of it, or phone or computer if there is only one.

As in `tive app open mini localhost:3000`

## What was started here

### `tive list`

What there is in this project, and how it stands.

```
tive list [--json]
```

As in `tive list`

### `tive read`

The last words of an agent, or the end of the output of a command.

```
tive read ID [--lines N]
```

ID is a block: the start of its id, or its name.

As in `tive read 1a2b --lines 40`

### `tive wait`

Waits until it is done, or until what you say is true.

```
tive wait ID [--for done|waiting|idle|text TEXT|port] [--seconds N]
```

It exits as what it waited for did: 0 when it is done, or its code if it failed.
--for waiting: until the agent asks the user something. --for idle: until it does nothing.
--for text TEXT: until that shows up in a terminal. --for port: until it listens on a port.

As in `tive wait 1a2b --for text ready`

### `tive tell`

Says more to an agent, or types a line into a terminal.

```
tive tell ID [--wait] TEXT...
```

--wait waits for the answer, as `tive wait` does.

As in `tive tell 1a2b also update the readme`

### `tive call`

Has a block do something: every kind has methods of its own.

```
tive call ID
tive call ID METHOD [JSON]
```

Without a method it lists what the block can do and what each takes.
ID is a block, or files, changes, pull, chats, browser or plugins.

As in `tive call 1a2b read '{"lines": 20}'`

### `tive close`

Stops what works, or puts away what does not.

```
tive close ID [--undo]
```

--undo closes a terminal softly: it goes on for a minute and `tive undo` brings it back.

As in `tive close 1a2b`

### `tive rename`

Gives a block a name of its own, which the user sees.

```
tive rename ID NAME...
```

As in `tive rename 1a2b Tests`

### `tive say`

Says how a script in a terminal stands: at its tab, for the user and for `tive wait`.

```
tive say working|waiting|done|failed|none [--progress N] [MESSAGE...]
```

It is about the terminal it runs in; --terminal ID says it of another one.

As in `tive say working --progress 40 Copying pictures`

### `tive notice`

Tells the user something from a script in a terminal.

```
tive notice [--title TITLE] TEXT...
```

The user is asked once whether programs may do that; until then only the app shows it.

As in `tive notice The backup is done`

### `tive undo`

Brings back the last terminal that was closed here, if that was within its minute.

```
tive undo
```

As in `tive undo`

### `tive costs`

How much memory each chat and terminal takes, with all that it started.

```
tive costs [--all]
tive costs limit GB | off
```

--all is about every project. You are told of one that takes more than the limit, 8 GB unless you say so;
nothing is ended for it.

As in `tive costs`

## Terminals

### `tive terminal`

The terminals of this project: start, type, read, wait, close.

```
tive terminal list                                     those of this project
tive terminal new [--beside ID [--down]] [--key KEY]   starts one; --beside splits that one's room
tive terminal attach ID                                in the terminal this is typed in, until Ctrl-]; new --attach at once
tive terminal send ID TEXT...                          types a line and presses return (--no-enter: only types)
tive terminal key ID KEY                               enter, tab, escape, up, down, left, right, backspace, ctrl-c, ...
tive terminal read ID [--lines N | --all]              the last lines (100); --format text|ansi|html, --unwrap, --trim
tive terminal wait ID TEXT [--seconds N]               until TEXT shows up (30)
tive terminal clear ID [--reset]                       takes away what it showed; --reset also the mode it is in
tive terminal close ID                                 ends what runs in it
```

ID is the start of an id, or the name of a terminal.
With --on COMPUTER, attach shows one of another computer; it goes on there when you leave.

As in `tive terminal new`

### `tive again`

Says how what runs in this terminal starts again after a restart of the computer.

```
tive again [--terminal ID] -- COMMAND...
tive again [--terminal ID] --never
```

For programs and scripts. It holds for this terminal until --never.

As in `tive again -- ./server --resume 42`

## The browser

### `tive browser`

The browser the user sees: open pages, read them, click and type.

```
tive browser open ADDRESS|FILE               in a new tab, or in --tab N: localhost:3000, example.com, docs/index.html
tive browser tabs
tive browser read [--find TEXT]              the text, and what can be used as [number] kind name
tive browser click NUMBER
tive browser type NUMBER TEXT... [--enter]
tive browser key KEY                         Enter, Escape, ArrowDown, ...
tive browser scroll up|down|top|bottom
tive browser picture [FILE]                  saves what is in sight as PNG; prints where
tive browser eval SCRIPT                     what a line of JavaScript says
tive browser console [--errors]              what the page said since it loaded, and what went wrong in it
tive browser network [--errors]              what it loaded, with the answers
tive browser size phone|tablet|computer|WxH  shows it at that size
tive browser back | reload | close
```

It acts on the tab in front, or on --tab N.
Numbers are only good until the page changes: read it again after that.

As in `tive browser open localhost:3000`

## Keys and passwords of the user

### `tive secret`

Uses a key of the user for a web service, without you or any log seeing it.

```
tive secret ask NAME --host HOST [--as bearer|basic:USER|header:NAME] [--why TEXT]   the user types it on a card
tive secret request NAME [METHOD] URL [--header 'NAME: VALUE'] [--data TEXT|@FILE]    Tive makes the request with it
tive secret request NAME URL --output FILE   saves what comes back, such as a picture or a sound
tive secret list                             which there are for this project
tive secret forget NAME
```

It goes to that one host, by HTTPS, and nowhere else; in what comes back its name stands in place of it.
The user is asked before a chat reads with it, and before it sends or changes something.
Programs cannot have it, as they could show it. It is forgotten when the bridge stops: ask again then.

As in `tive secret ask STRIPE_KEY --host api.stripe.com --why "to read the last payments"`

## Tabs and blocks of the project

### `tive block`

Where things are on the screen of the user. It works whether or not an app is open.

```
tive block list                          what there is, and where
tive block open BLOCK [WHERE]            WHERE: --beside BLOCK, --with BLOCK, --edge or --float; --side SIDE
tive block move BLOCK [WHERE]            the same, for one that is there already
tive block split BLOCK [--anchor BLOCK] [--side SIDE]
tive block float BLOCK [--bounds X,Y,W,H]  above the others, in fractions of the window
tive block fill BLOCK                    all of the window, or back beside the others
tive block focus BLOCK                   its tab and stack in front
tive block front BLOCK | back BLOCK      above the others that float, or below them
tive block small BLOCK | all-small       what floats as a small name in the corner, or back
tive block even                          the same room for all in this tab
tive block only BLOCK                    takes all others out of this tab; what runs goes on
tive block swap BLOCK OTHER
tive block resize BLOCK PART             how much of its split it gets, 0.1 to 0.9
tive block close BLOCK
tive block tab new [--name NAME]
tive block tab show N | close N | name N NAME | move FROM TO | move-block BLOCK --to N
tive block save NAME      keeps the tab in front, with what its terminals run, to be used in any project
tive block use NAME | forget NAME | saved
```

SIDE is left, right, top or bottom. BLOCK is files, terminal, browser, changes, pull, chats, plugins,
the id of a view, a terminal or a page, or the name of a kind of one's own.
For kinds of one's own, such as `tive block kinds`, see: tive help plugin

As in `tive block open terminal --beside files --side bottom`

## Blocks of your own

### `tive plugin`

Kinds of blocks made by the user or by agents: what they can do, showing one, making one.

```
tive block kinds                            which there are, and what they can do
tive block call NAME METHOD [JSON]          as in: call board add '{"title": "Fix the login"}'
tive block open NAME [VIEW] [JSON]          shows a view of it to the user; prints its id
tive block look NAME|ID                     what a view shows, in words
tive block check NAME [JSON]                opens its views unseen, wide and narrow, and says what is wrong; fails if anything is
tive block health [NAME]                    what each takes, and which are slow or broken
tive block picture NAME|ID [VIEW] [JSON]    what it looks like: four files, wide and as on a phone, dark and light
tive     [--wide | --phone] [--dark | --light] [--to FOLDER]   only these
tive block state NAME [KEY]                 what its blocks share in this project, as JSON
tive block set NAME KEY JSON                changes that; every device sees it at once
tive block undo NAME [--redo]               takes the last change of it back
tive block guide                            how to write one. Read it before you do
tive block new NAME [--python] [--project]  makes a first one to go on from; prints where
tive block new NAME --terminal "lazygit"     makes a program there is a block of its own [--icon NAME]
tive block log NAME [--all]                 what it printed since it last changed, and what is wrong with it
tive block restart NAME
tive block find [WORDS]                     blocks one can get, from Tive and from your lists
tive block add NAME|ADDRESS                 gets one: by its name there, from GitHub (ada/blocks/clock), any git
tive     [--path FOLDER] [--as NAME]        address, a folder or a zip. It does not run until the user allows it
tive block update [NAME] [--anyway]         takes what is newer; all of them, or one, also over your own changes
tive block back NAME                        the one before the last update
tive block remove NAME                      into the trash
tive block pack NAME [--to FOLDER]          one zip file of it, for others to add
tive block lists [--add URL] [--remove URL] lists of blocks that others keep, to find more in
```

`tive plugin ...` is the same, and `tive plugin list` is `tive block kinds`.

As in `tive block kinds`

## The bridge

### `tive guest`

Apps of others, and web pages, that you let in. Each has a key of its own.

```
tive guest list
tive guest add NAME [--page https://…] [--acts]   prints its key, once
tive guest add NAME --project [--acts]           an agent or a cloud, by MCP, for this folder alone
tive guest remove NAME|ID
```

It sees your chats, terminals and files. With --acts it can use them as well, as you could.
It never gets at your keys, your settings, or who may come in. Agents cannot let anyone in.

As in `tive guest add Deck`

## Other computers

### `tive computer`

The other computers this one knows, how each is reached, and whether it is.

```
tive computer list
tive computer find                           those named in your settings of ssh, or in your Tailscale network
tive computer add USER@HOST [--name NAME]    by ssh, with your own keys and settings
tive computer add LINK                       one that shows a link: Settings, Devices, Show code
tive computer setup USER@HOST [--name NAME] [--no-service] [--program FILE]    puts Tive there, or a newer one
tive computer check [NAME]                   whether each is reached, how, and how fast
tive computer rename NAME NEW
tive computer remove NAME
```

--on NAME[:FOLDER] in any other command is about that computer: tive run --on mini -- cargo test
Without a folder it is the same as here, seen from the home, if it is there.
The list is that of the app. An agent has to ask the user before it uses another computer.

As in `tive computer setup ann@mini.local`

### `tive copy`

Copies files and folders from one computer to another.

```
tive copy [--over] FROM... TO
```

Each is a path here, or COMPUTER:PATH there. Both may be there, also on two different ones.
Nothing is replaced without --over, and a folder over another adds to it.

As in `tive copy dist mini:~/site`

### `tive move`

A chat goes on on another computer, with its project, and comes back the same way.

```
tive move CHAT --to COMPUTER[:FOLDER]
tive move CHAT --on COMPUTER --to here[:FOLDER]
```

All that is committed goes along, and what is not yet, but nothing that git ignores.
If the project is there already, it goes on in a copy of it, on a branch of its own.
Its agent has to be installed there. It begins anew, and is told what was said.

As in `tive move "Fix the login" --to mini`

### `tive forward`

Makes a port of another computer one of this, or the other way round, until Ctrl-C.

```
tive forward PORT[:THERE] --on COMPUTER
tive forward PORT[:THERE] --back --on COMPUTER
tive forward ssh-agent --on COMPUTER
```

--back gives the other computer a port of this one.
With ssh-agent, the other one can use your ssh keys as long as this runs, without getting them.

As in `tive forward 3000 --on mini`

### `tive pair`

Lets a phone or another computer connect to this one: shows a code to scan, and a link.

```
tive pair
```

The code works once, for five minutes. An agent cannot do this.

As in `tive pair`

### `tive device`

The phones and computers that may connect to this one.

```
tive device list
tive device let NAME look | chat | all
tive device remove NAME
```

One that is removed is cut off at once. One that may only look, or only chat, gets no terminals, files to change,
ports or settings, and sees files of your projects alone. But whoever chats with an agent can have it do much.

As in `tive device list`

## This computer

### `tive returns`

What comes back after a restart of the computer, and why the rest does not.

```
tive returns                          what would come back now
tive returns all | still | none       all that may; everything there but nothing started; or no terminals
tive returns agents on | off          agents in terminals go on in the same conversation
tive returns add COMMAND...           this may start again if it ran in a terminal, word for word
tive returns remove COMMAND...
```

Only in folders that you trust. `tive run --again` and `tive again` do it for one terminal.

As in `tive returns add npm run dev`

### `tive update`

Puts a newer Tive in place, where there is no app that does.

```
tive update [--check] [--preview]
tive update --back
```

--check only says whether there is one.
--preview gets what comes next, with more mistakes in it.
--back puts the one before in place again.
It takes only what is signed by a key that this one knows. Agents and terminals go on meanwhile.

As in `tive update --check`

### `tive service`

Whether Tive runs here by itself, for a computer without the app.

```
tive service status | install | restart | stop | remove
```

As in `tive service install`

### `tive events`

A live stream of what happens: blocks opened, changed state, closed, renamed.

```
tive events [--block ID] [--project] [--all] [--json]
```

One line each, until Ctrl-C or the reader goes away.
An agent hears of its own project only; --all is for a person at this computer.

As in `tive events --project`

### `tive status`

The bridge: its version, how long it runs, who is connected, what works.

```
tive status [--json]
```

As in `tive status`

### `tive report`

What helps to find out what is wrong with Tive, as text to send to someone.

```
tive report [--json]
```

Without keys, your name, and anything that was said in a chat. Read it before you send it.

As in `tive report`

### `tive usage`

How much of its plan each agent has left, whether that lasts, and what the chats cost.

```
tive usage [--agent ID] [--left PERCENT] [--json]
```

--left PERCENT fails with exit code 1 once less than that is left: to stop long work in time.
It is as the agent last said, which it does while it works.

As in `tive usage --agent claude --left 30`

### `tive setup`

Tells agents of tive that were not started in Tive, by a skill of theirs.

```
tive setup status
tive setup add [AGENT...] [--hooks]
tive setup remove [AGENT...]
```

--hooks: Claude Code, Codex, Pi and OpenCode in a terminal of Tive also say there whether they work, wait or
are done. That adds hooks to the settings of the first two; what those were is kept beside them. Codex uses them
once you trust them: /hooks. Pi and OpenCode get a small file of ours, which they load when they start.
Agents started in Tive know of it anyway. For the user, not for agents.

As in `tive setup add claude codex`

### `tive logs`

What the bridge itself wrote down, latest last.

```
tive logs [--lines N] [--json]
```

As in `tive logs --lines 50`

## The window

### `tive action`

Does what a key or a menu of the app does, by its name.

```
tive action list [WORDS]
tive action NAME [WHAT]
```

It happens in the window that was in front last. `tive action list` has the names, and their keys.
Agents ask the user first, and cannot do what speaks for the user or changes what an agent may do.

As in `tive action tab 2`

## For programs

### `tive api`

Every method there is, and calling one: the same calls the app makes.

```
tive api
tive api METHOD [JSON | --help]
```

`tive api` lists them with what they take and what they answer.
`tive api METHOD --help` shows one with an example.
A method that is not listed cannot be called; those that act for the user ask first, as always.

As in `tive api terminal_new '{"run": "npm run dev"}'`

### `tive completion`

A completion script for your shell, with the words of this table.

```
tive completion bash|zsh|fish|powershell|nu
tive completion --install
```

It completes ids and names by asking the bridge as you type.

As in `tive completion zsh > ~/.zsh/completions/_tive`

### `tive ids`

The ids and names of this project, one a line: for scripts and for completion.

```
tive ids [blocks|terminals|plugins|views|pages]
```

A tab between the id and the name, so a pipeline can cut it in two.

As in `tive ids blocks`

### `tive words`

The words that can follow a command, for a completion script.

```
tive words TOOL
```

As in `tive words browser`

### `tive help`

This, or one command of it.

```
tive help [TOOL [ACTION]]
```

As in `tive help browser`

## How it ends

```
Every command ends with a number: 0 when it worked, 1 when something else went wrong,
2 when it was asked wrong, 3 when there was no such thing, 4 when the user or the
settings do not allow it, 5 when it does not fit how things are (several fit, or it is
over), 6 when Tive is away, 7 when it took too long. A command that waits ends as what
it waited for did, and 130 is what a stop by Ctrl-C makes of anything.

--json gives one value on stdout, for a program: errors come as {code, message, next}
on stderr. Without it there are calm tables for people, in colour only on a terminal.
```
