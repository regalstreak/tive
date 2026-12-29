//! Every command there is, in one table: the help, the completion and the tests
//! read it from here, so a new command cannot be missing one of them.

/// One command of `tive`.
pub struct Command {
    pub tool: &'static str,
    /// What a person wants to do, as a heading in the help.
    pub group: &'static str,
    /// One line: what it is for.
    pub about: &'static str,
    /// How it is written, without the `tive` in front.
    pub usage: &'static [&'static str],
    /// One real one, to go on from.
    pub example: &'static str,
    /// What is worth knowing before using it.
    pub more: &'static [&'static str],
    /// What can follow it, as in `tive browser open`.
    pub actions: &'static [&'static str],
}

/// Blocks of one's own were called plugins, and their files still are.
pub const OWN: &str = "plugin";

/// Whether `tive block ACTION` is about kinds of blocks, and not about where they are.
pub fn is_own(action: &str) -> bool {
    let has = |tool: &str| find(tool).is_some_and(|command| command.actions.contains(&action));
    has(OWN) && !has("block")
}

/// The commands, in the order of the help: by what one wants to do.
pub const COMMANDS: &[Command] = &[
    Command {
        tool: "run",
        group: "A command of its own",
        about: "Runs a command in a terminal the user can watch.",
        usage: &["run [--name NAME] [--again] [--key KEY] [--wait [--seconds N]] -- COMMAND..."],
        example: "tive run --name dev -- npm run dev",
        more: &[
            "It prints the id of the terminal; its output stays there when it has ended.",
            "--wait prints the end of the output and exits as the command did.",
            "--again starts it again after a restart of the computer: for servers, not for what must run once.",
        ],
        actions: &[],
    },
    Command {
        tool: "agent",
        group: "Other agents",
        about: "Has another agent do a part of the task; the user sees it work in this chat.",
        usage: &[
            "agent [--agent ID] [--model MODEL] [--thinking LEVEL] [--name NAME] [--copy] [--fresh] [--key KEY] [--wait [--seconds N]] -- TASK...",
        ],
        example: "tive agent --name \"Fix the login\" --copy --wait -- fix the failing test in auth.rs",
        more: &[
            "It knows what was said in this chat, and has the pictures of the last message, unless --fresh.",
            "--copy gives it a copy of the project on a branch of its own: use that if both of you change files.",
            "--agent pi, claude, codex, opencode, ...; the same as you unless given.",
            "--model by its name or a part of it, such as opus or gpt; a wrong one tells which there are.",
            "--wait prints its last words and the pictures it made once it is done. If that takes long, you are told",
            "later: go on, or end your turn. The same if you do not wait.",
        ],
        actions: &[],
    },
    Command {
        tool: "agents",
        group: "Other agents",
        about: "Every agent that needs the user, works, or is done and was not read, of all projects.",
        usage: &["agents [--needs] [--json]"],
        example: "tive agents --needs",
        more: &["An agent sees those of its own project."],
        actions: &[],
    },
    Command {
        tool: "show",
        group: "Files for the user",
        about: "Gives the user files in this chat, to open, save and share on whatever device they are.",
        usage: &["show FILE..."],
        example: "tive show report.pdf",
        more: &["Instead of saying where a file is. The user may be on a phone."],
        actions: &[],
    },
    Command {
        tool: "open",
        group: "Files for the user",
        about: "Shows the user a file beside the chat, an address in the browser, or a folder as a project.",
        usage: &["open FILE [--with PLUGIN]", "open ADDRESS", "open FOLDER"],
        example: "tive open docs/index.html",
        more: &["A file opens in whatever shows such files, a page of the project in the browser."],
        actions: &[],
    },
    Command {
        tool: "list",
        group: "What was started here",
        about: "What there is in this project, and how it stands.",
        usage: &["list [--json]"],
        example: "tive list",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "read",
        group: "What was started here",
        about: "The last words of an agent, or the end of the output of a command.",
        usage: &["read ID [--lines N]"],
        example: "tive read 1a2b --lines 40",
        more: &["ID is a block: the start of its id, or its name."],
        actions: &[],
    },
    Command {
        tool: "wait",
        group: "What was started here",
        about: "Waits until it is done, or until what you say is true.",
        usage: &["wait ID [--for done|waiting|idle|text TEXT|port] [--seconds N]"],
        example: "tive wait 1a2b --for text ready",
        more: &[
            "It exits as what it waited for did: 0 when it is done, or its code if it failed.",
            "--for waiting: until the agent asks the user something. --for idle: until it does nothing.",
            "--for text TEXT: until that shows up in a terminal. --for port: until it listens on a port.",
        ],
        actions: &[],
    },
    Command {
        tool: "tell",
        group: "What was started here",
        about: "Says more to an agent, or types a line into a terminal.",
        usage: &["tell ID [--wait] TEXT..."],
        example: "tive tell 1a2b also update the readme",
        more: &["--wait waits for the answer, as `tive wait` does."],
        actions: &[],
    },
    Command {
        tool: "call",
        group: "What was started here",
        about: "Has a block do something: every kind has methods of its own.",
        usage: &["call ID", "call ID METHOD [JSON]"],
        example: "tive call 1a2b read '{\"lines\": 20}'",
        more: &[
            "Without a method it lists what the block can do and what each takes.",
            "ID is a block, or files, changes, pull, chats, browser or plugins.",
        ],
        actions: &[],
    },
    Command {
        tool: "close",
        group: "What was started here",
        about: "Stops what works, or puts away what does not.",
        usage: &["close ID [--undo]"],
        example: "tive close 1a2b",
        more: &["--undo closes a terminal softly: it goes on for a minute and `tive undo` brings it back."],
        actions: &[],
    },
    Command {
        tool: "rename",
        group: "What was started here",
        about: "Gives a block a name of its own, which the user sees.",
        usage: &["rename ID NAME..."],
        example: "tive rename 1a2b Tests",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "selected",
        group: "Files for the user",
        about: "Which file the user looks at in the app, and the lines they chose: what “this” may mean.",
        usage: &["selected"],
        example: "tive selected",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "say",
        group: "What was started here",
        about: "Says how a script in a terminal stands: at its tab, for the user and for `tive wait`.",
        usage: &["say working|waiting|done|failed|none [--progress N] [MESSAGE...]"],
        example: "tive say working --progress 40 Copying pictures",
        more: &["It is about the terminal it runs in; --terminal ID says it of another one."],
        actions: &[],
    },
    Command {
        tool: "notice",
        group: "What was started here",
        about: "Tells the user something from a script in a terminal.",
        usage: &["notice [--title TITLE] TEXT..."],
        example: "tive notice The backup is done",
        more: &["The user is asked once whether programs may do that; until then only the app shows it."],
        actions: &[],
    },
    Command {
        tool: "undo",
        group: "What was started here",
        about: "Brings back the last terminal that was closed here, if that was within its minute.",
        usage: &["undo"],
        example: "tive undo",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "terminal",
        group: "Terminals",
        about: "The terminals of this project: start, type, read, wait, close.",
        usage: &[
            "terminal list                                     those of this project",
            "terminal new [--beside ID [--down]] [--key KEY]   starts one; --beside splits that one's room",
            "terminal attach ID                                in the terminal this is typed in, until Ctrl-]; new --attach at once",
            "terminal send ID TEXT...                          types a line and presses return (--no-enter: only types)",
            "terminal key ID KEY                               enter, tab, escape, up, down, left, right, backspace, ctrl-c, ...",
            "terminal read ID [--lines N | --all]              the last lines (100); --format text|ansi|html, --unwrap, --trim",
            "terminal wait ID TEXT [--seconds N]               until TEXT shows up (30)",
            "terminal clear ID [--reset]                       takes away what it showed; --reset also the mode it is in",
            "terminal close ID                                 ends what runs in it",
        ],
        example: "tive terminal new",
        more: &[
            "ID is the start of an id, or the name of a terminal.",
            "With --on COMPUTER, attach shows one of another computer; it goes on there when you leave.",
        ],
        actions: &["list", "new", "attach", "send", "key", "read", "wait", "close"],
    },
    Command {
        tool: "browser",
        group: "The browser",
        about: "The browser the user sees: open pages, read them, click and type.",
        usage: &[
            "browser open ADDRESS|FILE               in a new tab, or in --tab N: localhost:3000, example.com, docs/index.html",
            "browser tabs",
            "browser read [--find TEXT]              the text, and what can be used as [number] kind name",
            "browser click NUMBER",
            "browser type NUMBER TEXT... [--enter]",
            "browser key KEY                         Enter, Escape, ArrowDown, ...",
            "browser scroll up|down|top|bottom",
            "browser picture [FILE]                  saves what is in sight as PNG; prints where",
            "browser eval SCRIPT                     what a line of JavaScript says",
            "browser console [--errors]              what the page said since it loaded, and what went wrong in it",
            "browser network [--errors]              what it loaded, with the answers",
            "browser size phone|tablet|computer|WxH  shows it at that size",
            "browser back | reload | close",
        ],
        example: "tive browser open localhost:3000",
        more: &[
            "It acts on the tab in front, or on --tab N.",
            "Numbers are only good until the page changes: read it again after that.",
        ],
        actions: &[
            "open", "tabs", "read", "click", "type", "key", "scroll", "picture", "eval", "console", "network", "size",
            "back", "reload", "close",
        ],
    },
    Command {
        tool: "secret",
        group: "Keys and passwords of the user",
        about: "Uses a key of the user for a web service, without you or any log seeing it.",
        usage: &[
            "secret ask NAME --host HOST [--as bearer|basic:USER|header:NAME] [--why TEXT]   the user types it on a card",
            "secret request NAME [METHOD] URL [--header 'NAME: VALUE'] [--data TEXT|@FILE]    Tive makes the request with it",
            "secret request NAME URL --output FILE   saves what comes back, such as a picture or a sound",
            "secret list                             which there are for this project",
            "secret forget NAME",
        ],
        example: "tive secret ask STRIPE_KEY --host api.stripe.com --why \"to read the last payments\"",
        more: &[
            "It goes to that one host, by HTTPS, and nowhere else; in what comes back its name stands in place of it.",
            "The user is asked before a chat reads with it, and before it sends or changes something.",
            "Programs cannot have it, as they could show it. It is forgotten when the bridge stops: ask again then.",
        ],
        actions: &["ask", "request", "list", "forget"],
    },
    Command {
        tool: "block",
        group: "Tabs and blocks of the project",
        about: "Where things are on the screen of the user. It works whether or not an app is open.",
        usage: &[
            "block list                          what there is, and where",
            "block open BLOCK [WHERE]            WHERE: --beside BLOCK, --with BLOCK, --edge or --float; --side SIDE",
            "block move BLOCK [WHERE]            the same, for one that is there already",
            "block split BLOCK [--anchor BLOCK] [--side SIDE]",
            "block float BLOCK [--bounds X,Y,W,H]  above the others, in fractions of the window",
            "block fill BLOCK                    all of the window, or back beside the others",
            "block focus BLOCK                   its tab and stack in front",
            "block front BLOCK | back BLOCK      above the others that float, or below them",
            "block small BLOCK | all-small       what floats as a small name in the corner, or back",
            "block even                          the same room for all in this tab",
            "block only BLOCK                    takes all others out of this tab; what runs goes on",
            "block swap BLOCK OTHER",
            "block resize BLOCK PART             how much of its split it gets, 0.1 to 0.9",
            "block close BLOCK",
            "block tab new [--name NAME]",
            "block tab show N | close N | name N NAME | move FROM TO | move-block BLOCK --to N",
            "block save NAME      keeps the tab in front, with what its terminals run, to be used in any project",
            "block use NAME | forget NAME | saved",
        ],
        example: "tive block open terminal --beside files --side bottom",
        more: &[
            "SIDE is left, right, top or bottom. BLOCK is files, terminal, browser, changes, pull, chats, plugins,",
            "the id of a view, a terminal or a page, or the name of a kind of one's own.",
            "For kinds of one's own, such as `tive block kinds`, see: tive help plugin",
        ],
        actions: &[
            "list",
            "open",
            "move",
            "split",
            "float",
            "fill",
            "focus",
            "swap",
            "resize",
            "close",
            "tab",
            "save",
            "use",
            "forget",
            "saved",
            "front",
            "back",
            "small",
            "all-small",
            "even",
            "only",
        ],
    },
    Command {
        tool: "plugin",
        group: "Blocks of your own",
        about: "Kinds of blocks made by the user or by agents: what they can do, showing one, making one.",
        usage: &[
            "block kinds                            which there are, and what they can do",
            r#"block call NAME METHOD [JSON]          as in: call board add '{"title": "Fix the login"}'"#,
            "block open NAME [VIEW] [JSON]          shows a view of it to the user; prints its id",
            "block look NAME|ID                     what a view shows, in words",
            "block check NAME [JSON]                opens its views unseen, wide and narrow, and says what is wrong; fails if anything is",
            "block health [NAME]                    what each takes, and which are slow or broken",
            "block picture NAME|ID [VIEW] [JSON]    what it looks like: four files, wide and as on a phone, dark and light",
            "    [--wide | --phone] [--dark | --light] [--to FOLDER]   only these",
            "block state NAME [KEY]                 what its blocks share in this project, as JSON",
            "block set NAME KEY JSON                changes that; every device sees it at once",
            "block undo NAME [--redo]               takes the last change of it back",
            "block guide                            how to write one. Read it before you do",
            "block new NAME [--python] [--project]  makes a first one to go on from; prints where",
            r#"block new NAME --terminal "lazygit"     makes a program there is a block of its own [--icon NAME]"#,
            "block log NAME [--all]                 what it printed since it last changed, and what is wrong with it",
            "block restart NAME",
            "block find [WORDS]                     blocks one can get, from Tive and from your lists",
            "block add NAME|ADDRESS                 gets one: by its name there, from GitHub (ada/blocks/clock), any git",
            "    [--path FOLDER] [--as NAME]        address, a folder or a zip. It does not run until the user allows it",
            "block update [NAME] [--anyway]         takes what is newer; all of them, or one, also over your own changes",
            "block back NAME                        the one before the last update",
            "block remove NAME                      into the trash",
            "block pack NAME [--to FOLDER]          one zip file of it, for others to add",
            "block lists [--add URL] [--remove URL] lists of blocks that others keep, to find more in",
        ],
        example: "tive block kinds",
        more: &["`tive plugin ...` is the same, and `tive plugin list` is `tive block kinds`."],
        actions: &[
            "kinds", "call", "open", "look", "log", "new", "restart", "guide", "check", "health", "picture", "state",
            "set", "undo", "find", "add", "update", "back", "remove", "pack", "lists",
        ],
    },
    Command {
        tool: "app",
        group: "Files for the user",
        about: "The apps and phones that are connected right now, and asking one of them to show something.",
        usage: &[
            "app list",
            "app show NAME BLOCK          brings a block in front there",
            "app open NAME FILE|ADDRESS   opens it there",
            "app tell NAME TEXT...        a line for whoever is at it",
        ],
        example: "tive app open mini localhost:3000",
        more: &["NAME is that of the device or a part of it, or phone or computer if there is only one."],
        actions: &["list", "show", "open", "tell"],
    },
    Command {
        tool: "guest",
        group: "The bridge",
        about: "Apps of others, and web pages, that you let in. Each has a key of its own.",
        usage: &[
            "guest list",
            "guest add NAME [--page https://…] [--acts]   prints its key, once",
            "guest add NAME --project [--acts]           an agent or a cloud, by MCP, for this folder alone",
            "guest remove NAME|ID",
        ],
        example: "tive guest add Deck",
        more: &[
            "It sees your chats, terminals and files. With --acts it can use them as well, as you could.",
            "It never gets at your keys, your settings, or who may come in. Agents cannot let anyone in.",
        ],
        actions: &["list", "add", "remove"],
    },
    Command {
        tool: "computer",
        group: "Other computers",
        about: "The other computers this one knows, how each is reached, and whether it is.",
        usage: &[
            "computer list",
            "computer find                           those named in your settings of ssh, or in your Tailscale network",
            "computer add USER@HOST [--name NAME]    by ssh, with your own keys and settings",
            "computer add LINK                       one that shows a link: Settings, Devices, Show code",
            "computer setup USER@HOST [--name NAME] [--no-service] [--program FILE]    puts Tive there, or a newer one",
            "computer check [NAME]                   whether each is reached, how, and how fast",
            "computer rename NAME NEW",
            "computer remove NAME",
        ],
        example: "tive computer setup ann@mini.local",
        more: &[
            "--on NAME[:FOLDER] in any other command is about that computer: tive run --on mini -- cargo test",
            "Without a folder it is the same as here, seen from the home, if it is there.",
            "The list is that of the app. An agent has to ask the user before it uses another computer.",
        ],
        actions: &["list", "find", "add", "setup", "check", "rename", "remove"],
    },
    Command {
        tool: "copy",
        group: "Other computers",
        about: "Copies files and folders from one computer to another.",
        usage: &["copy [--over] FROM... TO"],
        example: "tive copy dist mini:~/site",
        more: &[
            "Each is a path here, or COMPUTER:PATH there. Both may be there, also on two different ones.",
            "Nothing is replaced without --over, and a folder over another adds to it.",
        ],
        actions: &[],
    },
    Command {
        tool: "move",
        group: "Other computers",
        about: "A chat goes on on another computer, with its project, and comes back the same way.",
        usage: &["move CHAT --to COMPUTER[:FOLDER]", "move CHAT --on COMPUTER --to here[:FOLDER]"],
        example: "tive move \"Fix the login\" --to mini",
        more: &[
            "All that is committed goes along, and what is not yet, but nothing that git ignores.",
            "If the project is there already, it goes on in a copy of it, on a branch of its own.",
            "Its agent has to be installed there. It begins anew, and is told what was said.",
        ],
        actions: &[],
    },
    Command {
        tool: "forward",
        group: "Other computers",
        about: "Makes a port of another computer one of this, or the other way round, until Ctrl-C.",
        usage: &[
            "forward PORT[:THERE] --on COMPUTER",
            "forward PORT[:THERE] --back --on COMPUTER",
            "forward ssh-agent --on COMPUTER",
        ],
        example: "tive forward 3000 --on mini",
        more: &[
            "--back gives the other computer a port of this one.",
            "With ssh-agent, the other one can use your ssh keys as long as this runs, without getting them.",
        ],
        actions: &[],
    },
    Command {
        tool: "pair",
        group: "Other computers",
        about: "Lets a phone or another computer connect to this one: shows a code to scan, and a link.",
        usage: &["pair"],
        example: "tive pair",
        more: &["The code works once, for five minutes. An agent cannot do this."],
        actions: &[],
    },
    Command {
        tool: "device",
        group: "Other computers",
        about: "The phones and computers that may connect to this one.",
        usage: &["device list", "device let NAME look | chat | all", "device remove NAME"],
        example: "tive device list",
        more: &[
            "One that is removed is cut off at once. One that may only look, or only chat, gets no terminals, files to change,",
            "ports or settings, and sees files of your projects alone. But whoever chats with an agent can have it do much.",
        ],
        actions: &["list", "let", "remove"],
    },
    Command {
        tool: "costs",
        group: "What was started here",
        about: "How much memory each chat and terminal takes, with all that it started.",
        usage: &["costs [--all]", "costs limit GB | off"],
        example: "tive costs",
        more: &[
            "--all is about every project. You are told of one that takes more than the limit, 8 GB unless you say so;",
            "nothing is ended for it.",
        ],
        actions: &["limit"],
    },
    Command {
        tool: "returns",
        group: "This computer",
        about: "What comes back after a restart of the computer, and why the rest does not.",
        usage: &[
            "returns                          what would come back now",
            "returns all | still | none       all that may; everything there but nothing started; or no terminals",
            "returns agents on | off          agents in terminals go on in the same conversation",
            "returns add COMMAND...           this may start again if it ran in a terminal, word for word",
            "returns remove COMMAND...",
        ],
        example: "tive returns add npm run dev",
        more: &["Only in folders that you trust. `tive run --again` and `tive again` do it for one terminal."],
        actions: &["all", "still", "none", "agents", "add", "remove"],
    },
    Command {
        tool: "again",
        group: "Terminals",
        about: "Says how what runs in this terminal starts again after a restart of the computer.",
        usage: &["again [--terminal ID] -- COMMAND...", "again [--terminal ID] --never"],
        example: "tive again -- ./server --resume 42",
        more: &["For programs and scripts. It holds for this terminal until --never."],
        actions: &[],
    },
    Command {
        tool: "update",
        group: "This computer",
        about: "Puts a newer Tive in place, where there is no app that does.",
        usage: &["update [--check] [--preview]", "update --back"],
        example: "tive update --check",
        more: &[
            "--check only says whether there is one.",
            "--preview gets what comes next, with more mistakes in it.",
            "--back puts the one before in place again.",
            "It takes only what is signed by a key that this one knows. Agents and terminals go on meanwhile.",
        ],
        actions: &[],
    },
    Command {
        tool: "service",
        group: "This computer",
        about: "Whether Tive runs here by itself, for a computer without the app.",
        usage: &["service status | install | restart | stop | remove"],
        example: "tive service install",
        more: &[],
        actions: &["status", "install", "restart", "stop", "remove"],
    },
    Command {
        tool: "events",
        group: "This computer",
        about: "A live stream of what happens: blocks opened, changed state, closed, renamed.",
        usage: &["events [--block ID] [--project] [--all] [--json]"],
        example: "tive events --project",
        more: &[
            "One line each, until Ctrl-C or the reader goes away.",
            "An agent hears of its own project only; --all is for a person at this computer.",
        ],
        actions: &[],
    },
    Command {
        tool: "action",
        group: "The window",
        about: "Does what a key or a menu of the app does, by its name.",
        usage: &["action list [WORDS]", "action NAME [WHAT]"],
        example: "tive action tab 2",
        more: &[
            "It happens in the window that was in front last. `tive action list` has the names, and their keys.",
            "Agents ask the user first, and cannot do what speaks for the user or changes what an agent may do.",
        ],
        actions: &["list"],
    },
    Command {
        tool: "status",
        group: "This computer",
        about: "The bridge: its version, how long it runs, who is connected, what works.",
        usage: &["status [--json]"],
        example: "tive status",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "report",
        group: "This computer",
        about: "What helps to find out what is wrong with Tive, as text to send to someone.",
        usage: &["report [--json]"],
        example: "tive report",
        more: &["Without keys, your name, and anything that was said in a chat. Read it before you send it."],
        actions: &[],
    },
    Command {
        tool: "usage",
        group: "This computer",
        about: "How much of its plan each agent has left, whether that lasts, and what the chats cost.",
        usage: &["usage [--agent ID] [--left PERCENT] [--json]"],
        example: "tive usage --agent claude --left 30",
        more: &[
            "--left PERCENT fails with exit code 1 once less than that is left: to stop long work in time.",
            "It is as the agent last said, which it does while it works.",
        ],
        actions: &[],
    },
    Command {
        tool: "setup",
        group: "This computer",
        about: "Tells agents of tive that were not started in Tive, by a skill of theirs.",
        usage: &["setup status", "setup add [AGENT...] [--hooks]", "setup remove [AGENT...]"],
        example: "tive setup add claude codex",
        more: &[
            "--hooks: Claude Code, Codex, Pi and OpenCode in a terminal of Tive also say there whether they work, wait or",
            "are done. That adds hooks to the settings of the first two; what those were is kept beside them. Codex uses them",
            "once you trust them: /hooks. Pi and OpenCode get a small file of ours, which they load when they start.",
            "Agents started in Tive know of it anyway. For the user, not for agents.",
        ],
        actions: &["status", "add", "remove"],
    },
    Command {
        tool: "logs",
        group: "This computer",
        about: "What the bridge itself wrote down, latest last.",
        usage: &["logs [--lines N] [--json]"],
        example: "tive logs --lines 50",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "api",
        group: "For programs",
        about: "Every method there is, and calling one: the same calls the app makes.",
        usage: &["api", "api METHOD [JSON | --help]"],
        example: r#"tive api terminal_new '{"run": "npm run dev"}'"#,
        more: &[
            "`tive api` lists them with what they take and what they answer.",
            "`tive api METHOD --help` shows one with an example.",
            "A method that is not listed cannot be called; those that act for the user ask first, as always.",
        ],
        actions: &[],
    },
    Command {
        tool: "completion",
        group: "For programs",
        about: "A completion script for your shell, with the words of this table.",
        usage: &["completion bash|zsh|fish|powershell|nu", "completion --install"],
        example: "tive completion zsh > ~/.zsh/completions/_tive",
        more: &["It completes ids and names by asking the bridge as you type."],
        actions: &[],
    },
    Command {
        tool: "ids",
        group: "For programs",
        about: "The ids and names of this project, one a line: for scripts and for completion.",
        usage: &["ids [blocks|terminals|plugins|views|pages]"],
        example: "tive ids blocks",
        more: &["A tab between the id and the name, so a pipeline can cut it in two."],
        actions: &[],
    },
    Command {
        tool: "words",
        group: "For programs",
        about: "The words that can follow a command, for a completion script.",
        usage: &["words TOOL"],
        example: "tive words browser",
        more: &[],
        actions: &[],
    },
    Command {
        tool: "help",
        group: "For programs",
        about: "This, or one command of it.",
        usage: &["help [TOOL [ACTION]]"],
        example: "tive help browser",
        more: &[],
        actions: &[],
    },
];

/// The first line of the help, and where the rest stands.
pub const INTRO: &str = "tive: the terminals, the browser and the blocks the user sees in Tive";

/// What a shell script sees, in the help and in docs/API.md.
pub const EXITS: &str = "\
Every command ends with a number: 0 when it worked, 1 when something else went wrong,
2 when it was asked wrong, 3 when there was no such thing, 4 when the user or the
settings do not allow it, 5 when it does not fit how things are (several fit, or it is
over), 6 when Tive is away, 7 when it took too long. A command that waits ends as what
it waited for did, and 130 is what a stop by Ctrl-C makes of anything.

--json gives one value on stdout, for a program: errors come as {code, message, next}
on stderr. Without it there are calm tables for people, in colour only on a terminal.";

impl Command {
    /// What can follow it, for a wrong word and for completion.
    pub fn all_actions(&self) -> Vec<&'static str> {
        let others = COMMANDS.iter().filter(|one| self.tool == "block" && one.tool == OWN);
        let others = others.flat_map(|one| one.actions).filter(|action| !self.actions.contains(action));
        self.actions.iter().chain(others).copied().collect()
    }
}

/// The command of that name, if there is one.
pub fn find(tool: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.tool == tool)
}

/// Every command there is, but `help`, which is always there anyway.
pub fn tools() -> Vec<&'static str> {
    COMMANDS.iter().map(|command| command.tool).filter(|tool| *tool != "help").collect()
}

/// What can follow a command, as in `tive browser open`.
pub fn actions(tool: &str) -> Vec<&'static str> {
    find(tool).map(Command::all_actions).unwrap_or_default()
}

/// The options of a command, taken from how it is written, so that there is one
/// place to add one: `[--name NAME] [--again]` is `--name` and `--again`.
pub fn options(tool: &str) -> Vec<String> {
    let Some(command) = find(tool) else { return Vec::new() };
    let mut all: Vec<String> = Vec::new();
    let lines = command.usage.iter().chain(command.more.iter().filter(|line| line.starts_with("--")));
    for word in lines.flat_map(|line| line.split_whitespace()) {
        let word = word.trim_matches(|c: char| "[](),.|…".contains(c));
        let word = word.split(['=', ',']).next().unwrap_or(word);
        if word.starts_with("--") && !all.iter().any(|one| one == word) {
            all.push(word.to_owned());
        }
    }
    all
}

/// What an option is for, from the line of the help that explains it.
pub fn option_about(tool: &str, option: &str) -> String {
    let Some(command) = find(tool) else { return String::new() };
    let line = command.more.iter().find(|line| line.trim_start().starts_with(option));
    line.map(|line| line.trim_start().trim_start_matches(option).trim_start_matches([':', ' ']).to_owned())
        .unwrap_or_default()
}

/// The help, by what one wants to do: a heading once, then what is under it.
pub fn all() -> String {
    let mut said = format!("{INTRO}\n");
    let mut group = "";
    for command in COMMANDS {
        if command.group != group {
            group = command.group;
            said += &format!("\n{group}\n");
        }
        said += &body(command);
    }
    said += &format!("\n{EXITS}\n");
    said
}

/// One command under its heading: how it is written, what it is for, and an example.
fn body(command: &Command) -> String {
    let mut said = String::new();
    for line in command.usage {
        said += &format!("  tive {line}\n");
    }
    if command.usage.is_empty() {
        said += &format!("  tive {}\n", command.tool);
    }
    said += &format!("      {}\n", command.about);
    for line in command.more {
        said += &format!("      {line}\n");
    }
    said += &format!("    as in: {}\n", command.example);
    said
}

/// The help of one command, with its heading.
pub fn one(command: &Command) -> String {
    format!("\n{}\n{}", command.group, body(command))
}

/// The same by its name.
pub fn on(tool: &str) -> String {
    find(tool).map_or_else(all, one)
}

/// `docs/COMMANDS.md`, made from the same table.
#[cfg(test)]
fn markdown() -> String {
    let mut said = String::from(
        "# The command `tive`\n\nMade from the table that `tive help` goes by; a test keeps it so. `--json` with any of them gives one value for a program.\n",
    );
    let mut groups: Vec<&str> = Vec::new();
    COMMANDS.iter().for_each(|one| {
        if !groups.contains(&one.group) {
            groups.push(one.group)
        }
    });
    for group in groups {
        said += &format!("\n## {group}\n");
        for one in COMMANDS.iter().filter(|one| one.group == group) {
            said += &format!("\n### `tive {}`\n\n{}\n\n```\n", one.tool, one.about);
            one.usage.iter().for_each(|line| said += &format!("tive {line}\n"));
            said += "```\n";
            if !one.more.is_empty() {
                said += "\n";
                one.more.iter().for_each(|line| said += &format!("{line}\n"));
            }
            said += &format!("\nAs in `{}`\n", one.example);
        }
    }
    said += &format!("\n## How it ends\n\n```\n{}\n```\n", EXITS.trim());
    said
}

/// How many letters are wrong, missing, too many or swapped with the next.
pub fn apart(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<_>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let is_same = a[i - 1] == b[j - 1];
            let mut least = (rows[i - 1][j] + 1).min(row[j - 1] + 1).min(rows[i - 1][j - 1] + usize::from(!is_same));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// What is said elsewhere for what we call something else.
const ELSEWHERE: [(&str, &str); 24] = [
    ("ls", "list"),
    ("ps", "list"),
    ("status", "status"),
    ("blocks", "list"),
    ("chats", "list"),
    ("logs", "logs"),
    ("log", "logs"),
    ("cat", "read"),
    ("snapshot", "read"),
    ("text", "read"),
    ("kill", "close"),
    ("stop", "close"),
    ("rm", "close"),
    ("exec", "run"),
    ("start", "run"),
    ("send", "tell"),
    ("goto", "open"),
    ("navigate", "open"),
    ("visit", "open"),
    ("screenshot", "picture"),
    ("js", "eval"),
    ("fill", "type"),
    ("press", "key"),
    ("web", "browser"),
];

/// What a word that is none of ours was probably meant to be.
pub fn meant(word: &str, all: &[&'static str]) -> Option<&'static str> {
    let word = word.to_lowercase();
    let known = ELSEWHERE.iter().find(|(theirs, ours)| *theirs == word && all.contains(ours)).map(|(_, ours)| *ours);
    let near = || {
        all.iter().map(|one| (apart(&word, one), *one)).min().filter(|(far, one)| *far <= 2 && *far * 2 <= one.len())
    };
    known.or_else(|| near().map(|(_, one)| one))
}

/// That there is no such thing, what was probably meant, and what there is.
pub fn no_such(tool: &str, action: &str) -> anyhow::Error {
    let (before, all) = match tool {
        "" => (String::new(), tools()),
        _ => (format!("{tool} "), actions(tool)),
    };
    let guess = meant(action, &all).map(|one| format!("; did you mean `tive {before}{one}`?")).unwrap_or_default();
    let more = if tool.is_empty() { "tive help".to_owned() } else { format!("tive help {tool}") };
    crate::failure::Failure::new(
        crate::failure::Code::BadRequest,
        format!("there is no `tive {before}{action}`{guess}\nThere is: {}\nSee: {more}", all.join(", ")),
    )
    .with_next(more)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_are_what_the_table_says() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/COMMANDS.md");
        if std::env::var_os("TIVE_WRITE_DOCS").is_some() {
            std::fs::write(&path, markdown()).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        assert!(
            have == markdown(),
            "docs/COMMANDS.md is old: TIVE_WRITE_DOCS=1 cargo test -p tive-bridge commands_are"
        );
    }

    #[test]
    fn each_action_says_how_it_is_written() {
        for command in COMMANDS {
            let usage = command.usage.join(" ");
            assert!(!command.usage.is_empty(), "{}", command.tool);
            let missing = command.actions.iter().find(|action| !usage.split(' ').any(|word| word == **action));
            assert_eq!(missing, None, "{}", command.tool);
        }
    }
}
