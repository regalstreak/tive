//! Keyboard shortcuts and the menu bar, which shows them.

use gpui::{
    Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, Menu, MenuItem, OperatingSystem, OsAction, actions,
};

use crate::lang::tr;
use crate::prefs::Prefs;

actions!(
    tive,
    [
        Quit,
        Hide,
        Minimize,
        Copy,
        Cut,
        Paste,
        SelectAll,
        Undo,
        Redo,
        NewChat,
        SearchChats,
        CommandPalette,
        AddToMessage,
        ToggleChanges,
        ToggleTerminal,
        TogglePanel,
        ShowFiles,
        ShowBrowser,
        ShowTerminalPanel,
        ShowPlugins,
        SaveFile,
        CloseWindow,
        ReloadPage,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        NewTab,
        SplitRight,
        SplitDown,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        NewWindow,
        ChatBeside,
        ChatRight,
        ChatLeft,
        Dictate,
        FindInChat,
        NextWaiting,
        ChooseModel,
        ChooseThinking,
        ChooseAccess,
        ChooseAccount,
        ChooseFolder,
        ShowIssues,
        CopyMode,
        SeeAllTabs,
        FullScreen,
        ListAsBlock,
        ChatMenu,
        Welcome,
        TabMenu,
        ClearTerminal,
        CopyColored,
        ResetTerminal,
        TypeInAll,
        OwnLogins,
        InsertPath,
        QuickLook,
        OpenWith,
        PullAsBlock,
        ReplaceInFile,
        GoAnywhere,
        SaveLayout,
        UseLayout,
        LargerText,
        SmallerText,
        UsualText,
        CompareAgents,
        ChooseComputer,
        InParallel,
        FocusNext,
        FocusPrevious,
        RenameChat,
        CompactChat,
        ReadAloud,
        TalkWithAgent,
        AttachFiles,
        Stop,
        FocusComposer,
        NextChat,
        PreviousChat,
        ToggleSidebar,
        OpenSchedules,
        OpenAgents,
        OpenSettings,
        Dismiss,
        Send,
    ]
);

/// Opens the nth chat in the sidebar.
#[derive(Clone, PartialEq, Debug, serde::Deserialize, gpui::Action)]
#[action(namespace = tive, no_json)]
pub struct OpenChat(pub usize);

/// Goes to the nth tab of the project.
#[derive(Clone, PartialEq, Debug, serde::Deserialize, gpui::Action)]
#[action(namespace = tive, no_json)]
pub struct OpenTab(pub usize);

/// What one can do to the block in use, and to the tabs of the project.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize)]
pub enum BlockAction {
    AddTab,
    CloseTab,
    NextTab,
    PreviousTab,
    ToNewTab,
    UndoClose,
    WentBack,
    WentForward,
    Fill,
    Float,
    Back,
    Front,
    Small,
    AllSmall,
    FloatNew,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    ToNextTab,
    ToPreviousTab,
    ToWindow,
    Even,
    Only,
    Wider,
    Narrower,
    GoUp,
    GoDown,
    SwapLeft,
    SwapRight,
    SwapUp,
    SwapDown,
    ShellBeside,
}

#[derive(Clone, PartialEq, Debug, serde::Deserialize, gpui::Action)]
#[action(namespace = tive, no_json)]
pub struct OnBlock(pub BlockAction);

pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    keys: &'static str,
    /// What typing `/name` in the composer calls it.
    pub slash: Option<&'static str>,
    pub action: fn() -> Box<dyn Action>,
}

macro_rules! shortcuts {
    ($($id:literal, $label:literal, $keys:literal, $slash:expr, $action:expr;)*) => {
        pub const SHORTCUTS: &[Shortcut] = &[$(Shortcut {
            id: $id, label: $label, keys: $keys, slash: $slash, action: || Box::new($action),
        }),*];
    };
}

shortcuts! {
    "new-chat", "New chat", "cmd-n", Some("new"), NewChat;
    "new-window", "New window", "cmd-shift-n", None, NewWindow;
    "beside", "New chat beside this one", "cmd-\\", Some("split"), ChatBeside;
    "chat-right", "Go to what is at the right", "alt-cmd-right", None, ChatRight;
    "chat-left", "Go to what is at the left", "alt-cmd-left", None, ChatLeft;
    "search", "Search chats", "cmd-k", Some("resume"), SearchChats;
    "find", "Find in the chat or terminal", "cmd-f", Some("find"), FindInChat;
    "waiting", "Next chat that needs you", "cmd-j", Some("next"), NextWaiting;
    "anywhere", "Go to anything", "cmd-p", Some("go"), GoAnywhere;
    "commands", "All commands", "cmd-shift-p", None, CommandPalette;
    "add", "Add files, skills and commands", "cmd-/", None, AddToMessage;
    "model", "Choose model", "cmd-shift-m", Some("model"), ChooseModel;
    "thinking", "Choose thinking level", "", Some("thinking"), ChooseThinking;
    "access", "Choose what the agent may do", "cmd-shift-a", Some("access"), ChooseAccess;
    "account", "Choose account", "", Some("account"), ChooseAccount;
    "parallel", "Do what is typed in parallel", "cmd-shift-enter", None, InParallel;
    "folder", "Choose folder", "cmd-o", Some("folder"), ChooseFolder;
    "compare", "Give what is typed to several agents", "", Some("compare"), CompareAgents;
    "save-layout", "Save this tab as a layout", "", None, SaveLayout;
    "use-layout", "Open a saved layout", "", None, UseLayout;
    "copy-mode", "Select in the terminal by keyboard", "cmd-shift-c", None, CopyMode;
    "clear-terminal", "Clear the terminal", "cmd-shift-k", None, ClearTerminal;
    "copy-colored", "Copy from the terminal with its colours", "", None, CopyColored;
    "reset-terminal", "Reset the terminal", "", None, ResetTerminal;
    "type-in-all", "Type in all terminals of this tab", "alt-cmd-i", None, TypeInAll;
    "terminal-larger", "Larger text in the terminal", "", None, LargerText;
    "terminal-smaller", "Smaller text in the terminal", "", None, SmallerText;
    "terminal-usual", "Usual text size in the terminal", "", None, UsualText;
    "overview", "See all tabs at once", "cmd-shift-\\", None, SeeAllTabs;
    "full-screen", "Full screen", "ctrl-cmd-f", None, FullScreen;
    "list-block", "List of chats as a block", "", None, ListAsBlock;
    "pull-block", "Pull request as a block", "", None, PullAsBlock;
    "chat-menu", "What can be done to this chat", "shift-f10", None, ChatMenu;
    "tab-menu", "What can be done to this tab", "", None, TabMenu;
    "welcome", "Set Tive up", "", None, Welcome;
    "issues", "Work on an issue", "", Some("issues"), ShowIssues;
    "attach", "Attach files", "cmd-u", None, AttachFiles;
    "computer", "Switch computer", "", Some("computer"), ChooseComputer;
    "changes", "Show changes", "cmd-shift-g", Some("changes"), ToggleChanges;
    "panel", "Show or hide the side panel", "cmd-b", None, TogglePanel;
    "insert-path", "Insert a path", "cmd-shift-o", Some("path"), InsertPath;
    "quick-look", "Quick look at a file", "cmd-y", None, QuickLook;
    "open-with", "Open a file with…", "", None, OpenWith;
    "replace", "Replace in the file", "", None, ReplaceInFile;
    "files", "Show files", "cmd-shift-e", Some("files"), ShowFiles;
    "browser", "Show browser", "cmd-shift-l", Some("browser"), ShowBrowser;
    "own-logins", "Sign-ins of its own for this project's pages, or the shared ones", "", None, OwnLogins;
    "plugins", "Open a block", "cmd-shift-x", Some("plugins"), ShowPlugins;
    "new-tab", "New browser or terminal tab", "cmd-t", None, NewTab;
    "terminal-panel", "Show terminal beside the chat", "ctrl-shift-`", None, ShowTerminalPanel;
    "terminal", "Show terminal", "ctrl-`", Some("terminal"), ToggleTerminal;
    "split-right", "Split terminal to the right", "cmd-d", None, SplitRight;
    "split-down", "Split terminal downwards", "cmd-shift-d", None, SplitDown;
    "go-up", "Go to what is above", "alt-cmd-up", None, OnBlock(BlockAction::GoUp);
    "go-down", "Go to what is below", "alt-cmd-down", None, OnBlock(BlockAction::GoDown);
    "back", "Back to where I was", "cmd-[", None, OnBlock(BlockAction::WentBack);
    "forward", "Forward again", "cmd-]", None, OnBlock(BlockAction::WentForward);
    "undo-close", "Bring back what was closed", "cmd-shift-t", None, OnBlock(BlockAction::UndoClose);
    "project-tab", "New tab for this project", "alt-cmd-n", None, OnBlock(BlockAction::AddTab);
    "close-project-tab", "Close this tab of the project", "", None, OnBlock(BlockAction::CloseTab);
    "next-tab", "Next tab of the project", "cmd-shift-]", None, OnBlock(BlockAction::NextTab);
    "previous-tab", "Previous tab of the project", "cmd-shift-[", None, OnBlock(BlockAction::PreviousTab);
    "to-new-tab", "Move this block to a new tab", "", None, OnBlock(BlockAction::ToNewTab);
    "terminal-block", "Terminal as a block of its own", "", None, OnBlock(BlockAction::ShellBeside);
    "fill", "Fill the window with this block", "alt-cmd-enter", None, OnBlock(BlockAction::Fill);
    "float", "Let this block float, or put it back", "", None, OnBlock(BlockAction::Float);
    "send-back", "Send this block behind the others", "", None, OnBlock(BlockAction::Back);
    "bring-front", "Bring this block to the front", "", None, OnBlock(BlockAction::Front);
    "float-new", "New terminal that floats", "", None, OnBlock(BlockAction::FloatNew);
    "small", "Make this floating block small", "", None, OnBlock(BlockAction::Small);
    "all-small", "Make all that floats small, or bring it back", "", None, OnBlock(BlockAction::AllSmall);
    "move-left", "Move this block to the left", "", None, OnBlock(BlockAction::MoveLeft);
    "move-right", "Move this block to the right", "", None, OnBlock(BlockAction::MoveRight);
    "move-up", "Move this block up", "", None, OnBlock(BlockAction::MoveUp);
    "move-down", "Move this block down", "", None, OnBlock(BlockAction::MoveDown);
    "to-next-tab", "Move this block to the next tab", "", None, OnBlock(BlockAction::ToNextTab);
    "to-previous-tab", "Move this block to the previous tab", "", None, OnBlock(BlockAction::ToPreviousTab);
    "to-window", "Move this block to another window", "", None, OnBlock(BlockAction::ToWindow);
    "even", "Give all blocks the same room", "alt-cmd-=", None, OnBlock(BlockAction::Even);
    "only", "Close all other blocks of this tab", "", None, OnBlock(BlockAction::Only);
    "larger", "Make this block larger", "", None, OnBlock(BlockAction::Wider);
    "smaller", "Make this block smaller", "", None, OnBlock(BlockAction::Narrower);
    "swap-left", "Swap this block with the one at the left", "", None, OnBlock(BlockAction::SwapLeft);
    "swap-right", "Swap this block with the one at the right", "", None, OnBlock(BlockAction::SwapRight);
    "swap-up", "Swap this block with the one above", "", None, OnBlock(BlockAction::SwapUp);
    "swap-down", "Swap this block with the one below", "", None, OnBlock(BlockAction::SwapDown);
    "voice", "Dictate", "cmd-shift-v", None, Dictate;
    "stop", "Stop the agent", "cmd-.", Some("stop"), Stop;
    "talk", "Talk back and forth, or stop", "", Some("talk"), TalkWithAgent;
    "aloud", "Read the last answer aloud, or stop", "", Some("aloud"), ReadAloud;
    "compact", "Compact conversation", "", Some("compact"), CompactChat;
    "rename", "Rename chat", "cmd-shift-r", Some("name"), RenameChat;
    "composer", "Go to message box", "cmd-l", None, FocusComposer;
    "next", "Next chat", "ctrl-tab", None, NextChat;
    "previous", "Previous chat", "ctrl-shift-tab", None, PreviousChat;
    "sidebar", "Show or hide sidebar", "cmd-s", None, ToggleSidebar;
    "agents", "All agents", "cmd-shift-i", Some("agents"), OpenAgents;
    "schedules", "Schedules", "cmd-shift-s", Some("schedules"), OpenSchedules;
    "settings", "Settings", "cmd-,", Some("settings"), OpenSettings;
}

#[cfg(mac)]
pub const HERE: OperatingSystem = OperatingSystem::Mac;
#[cfg(windows)]
pub const HERE: OperatingSystem = OperatingSystem::Windows;
#[cfg(not(any(mac, windows)))]
pub const HERE: OperatingSystem = OperatingSystem::Linux;

/// Keys as this system has them: what is ⌘ on a Mac is Ctrl elsewhere.
fn here(keys: &str) -> String {
    if cfg!(mac) || keys.is_empty() {
        return keys.to_owned();
    }
    let keys = with_ctrl(keys);
    Keystroke::parse_with_os(&keys, HERE).map_or(keys, |keystroke| keystroke.unparse(HERE))
}

/// The keys of a Mac for a keyboard without ⌘.
fn with_ctrl(keys: &str) -> String {
    match keys {
        // As everywhere there. With Ctrl for both, it would take the search.
        "ctrl-cmd-f" => "f11".to_owned(),
        // Ctrl and D ends what runs in a terminal, and Shift alone leaves too little.
        "cmd-d" => "ctrl-alt-d".to_owned(),
        "cmd-shift-d" => "ctrl-alt-shift-d".to_owned(),
        // Pastes in terminals.
        "cmd-shift-v" => "ctrl-alt-v".to_owned(),
        keys => keys.replace("cmd", "ctrl"),
    }
}

/// `⇧⌘K` on a Mac, `Ctrl+Shift+K` elsewhere.
pub fn printed(keystroke: &Keystroke) -> String {
    if cfg!(mac) {
        return keystroke.display(HERE).to_string();
    }
    let m = keystroke.modifiers;
    let held = [(m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift"), (m.platform, "Super")];
    let held = held.into_iter().filter(|(is_held, _)| *is_held).map(|(_, name)| name.to_owned());
    let mut key = keystroke.key.clone();
    if let Some(first) = key.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    held.chain([key]).collect::<Vec<_>>().join("+")
}

fn bind(keys: &str, action: impl Action, place: Option<&str>, cx: &App) -> KeyBinding {
    let place = place.map(|place| KeyBindingContextPredicate::parse(place).expect("places are written right").into());
    KeyBinding::load(&here(keys), Box::new(action), place, false, None, cx).expect("keys are written right")
}

/// Shortcuts the system or text editing owns.
const FIXED: &[&str] = &[
    "cmd-q",
    "cmd-h",
    "cmd-w",
    "cmd-m",
    "cmd-c",
    "cmd-x",
    "cmd-v",
    "cmd-a",
    "cmd-z",
    "cmd-shift-z",
    "cmd-enter",
    "cmd-r",
    "cmd-=",
    "cmd--",
    "cmd-0",
    "cmd-1",
    "cmd-2",
    "cmd-3",
    "cmd-4",
    "cmd-5",
    "cmd-6",
    "cmd-7",
    "cmd-8",
    "cmd-9",
    "alt-left",
    "alt-right",
    "alt-shift-left",
    "alt-shift-right",
    "cmd-left",
    "cmd-right",
    "cmd-up",
    "cmd-down",
    "cmd-shift-left",
    "cmd-shift-right",
    "cmd-shift-up",
    "cmd-shift-down",
    "alt-backspace",
    "cmd-backspace",
];

impl Shortcut {
    /// The keys it has unless someone chose others, as on a Mac.
    #[cfg(test)]
    pub fn usual(&self) -> &'static str {
        self.keys
    }

    pub fn icon(&self) -> &'static str {
        match self.id {
            "new-chat" | "beside" => "compose",
            "parallel" | "compare" => "parallel",
            "search" => "search",
            "model" | "thinking" => "sliders",
            "folder" => "folder",
            "issues" => "target",
            "computer" => "laptop",
            "attach" => "clip",
            "access" => "shield",
            "find" | "anywhere" => "search",
            "waiting" => "question",
            "voice" | "talk" => "mic",
            "changes" => "changes",
            "panel" => "panel",
            "files" | "insert-path" => "folder",
            "quick-look" => "eye",
            "browser" => "globe",
            "plugins" => "puzzle",
            "terminal-panel" => "terminal",
            "add" | "new-tab" => "plus",
            "stop" => "close",
            "rename" => "edit",
            "next" | "previous" => "right",
            "sidebar" => "sidebar",
            "schedules" => "clock",
            "settings" => "settings",
            "overview" | "full-screen" => "grow",
            "list-block" => "sidebar",
            _ => "command",
        }
    }

    pub fn keys(&self, prefs: &Prefs) -> String {
        prefs.keys.get(self.id).cloned().unwrap_or_else(|| here(self.keys))
    }

    /// The keys as printed on the keyboard.
    pub fn display(&self, prefs: &Prefs) -> String {
        let keys = self.keys(prefs);
        let parsed = Keystroke::parse_with_os(&keys, HERE);
        parsed.map(|keystroke| printed(&keystroke)).unwrap_or_default()
    }
}

pub fn find(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.id == id)
}

/// Gives a shortcut new keys. Returns what to tell the user, if anything.
pub fn assign(id: &'static str, keystroke: &Keystroke, cx: &mut App) -> Result<Option<String>, String> {
    let m = keystroke.modifiers;
    let is_function_key = keystroke.key.len() > 1 && keystroke.key.starts_with('f');
    if !(m.platform || m.control || m.alt || is_function_key) {
        let held = if cfg!(mac) { "⌘, ⌃ or ⌥" } else { "Ctrl or Alt" };
        return Err(format!("Use {held} with a key"));
    }
    let keys = keystroke.unparse(HERE);
    if FIXED.iter().any(|fixed| here(fixed) == keys) {
        return Err(format!("{} belongs to the system", printed(keystroke)));
    }
    let prefs = cx.global::<Prefs>();
    let taken = SHORTCUTS.iter().find(|s| s.id != id && s.keys(prefs) == keys);
    Prefs::change(cx, |prefs| {
        if let Some(other) = taken {
            prefs.keys.insert(other.id.into(), String::new());
        }
        prefs.keys.insert(id.into(), keys);
    });
    apply(cx);
    Ok(taken.map(|other| format!("“{}” no longer has a shortcut", other.label)))
}

pub fn reset(id: &'static str, cx: &mut App) -> Option<String> {
    let default = here(find(id)?.keys);
    let prefs = cx.global::<Prefs>();
    let taken = SHORTCUTS.iter().find(|s| s.id != id && !default.is_empty() && s.keys(prefs) == default);
    Prefs::change(cx, |prefs| {
        if let Some(other) = taken {
            prefs.keys.insert(other.id.into(), String::new());
        }
        prefs.keys.remove(id);
    });
    apply(cx);
    taken.map(|other| format!("“{}” no longer has a shortcut", other.label))
}

/// Binds every shortcut as configured and rebuilds the menus to match.
pub fn apply(cx: &mut App) {
    cx.clear_key_bindings();
    cx.bind_keys([
        bind("cmd-q", Quit, None, cx),
        bind("cmd-w", CloseWindow, None, cx),
        bind("cmd-c", Copy, None, cx),
        bind("cmd-x", Cut, None, cx),
        bind("cmd-v", Paste, None, cx),
        bind("cmd-a", SelectAll, None, cx),
        bind("cmd-z", Undo, None, cx),
        bind("cmd-shift-z", Redo, None, cx),
        bind("cmd-r", ReloadPage, None, cx),
        bind("cmd-=", ZoomIn, None, cx),
        bind("cmd-+", ZoomIn, None, cx),
        bind("cmd--", ZoomOut, None, cx),
        bind("cmd-0", ZoomReset, None, cx),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
        bind("cmd-enter", Send, None, cx),
    ]);
    let numbers = ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9"];
    let numbers: Vec<_> =
        numbers.into_iter().enumerate().map(|(ix, keys)| bind(keys, OpenChat(ix), None, cx)).collect();
    cx.bind_keys(numbers);
    // Option types letters on a Mac, and Ctrl is taken elsewhere.
    let held = if cfg!(mac) { "ctrl" } else { "alt" };
    let tabs: Vec<_> = (0..9).map(|ix| bind(&format!("{held}-{}", ix + 1), OpenTab(ix), None, cx)).collect();
    cx.bind_keys(tabs);
    #[cfg(mac)]
    cx.bind_keys([KeyBinding::new("cmd-h", Hide, None), KeyBinding::new("cmd-m", Minimize, None)]);
    crate::input::bind_keys(cx);
    let prefs = cx.global::<Prefs>().clone();
    let bindings: Vec<_> = SHORTCUTS
        .iter()
        .filter(|s| !s.keys(&prefs).is_empty())
        .filter_map(|s| KeyBinding::load(&s.keys(&prefs), (s.action)(), None, false, None, cx).ok())
        .collect();
    cx.bind_keys(bindings);
    // Last, as those go first.
    cx.bind_keys([
        // Programs in the terminal need it more.
        KeyBinding::new("escape", gpui::NoAction, Some("Terminal")),
        KeyBinding::new("tab", gpui::NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", gpui::NoAction, Some("Terminal")),
        KeyBinding::new("tab", gpui::NoAction, Some("Page")),
        KeyBinding::new("shift-tab", gpui::NoAction, Some("Page")),
        bind("cmd-=", LargerText, Some("Terminal"), cx),
        bind("cmd-+", LargerText, Some("Terminal"), cx),
        bind("cmd--", SmallerText, Some("Terminal"), cx),
        bind("cmd-0", UsualText, Some("Terminal"), cx),
        bind("cmd-alt-left", FocusLeft, Some("Terminal"), cx),
        bind("cmd-alt-right", FocusRight, Some("Terminal"), cx),
        bind("cmd-alt-up", FocusUp, Some("Terminal"), cx),
        bind("cmd-alt-down", FocusDown, Some("Terminal"), cx),
    ]);
    #[cfg(not(mac))]
    {
        // Ctrl and a letter belongs to what runs there.
        let letters = ('a'..='z').map(|letter| format!("ctrl-{letter}")).chain(["ctrl-\\".into(), "ctrl-/".into()]);
        let letters: Vec<_> = letters.map(|keys| bind(&keys, gpui::NoAction, Some("Terminal"), cx)).collect();
        cx.bind_keys(letters);
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-c", Copy, Some("Terminal")),
            KeyBinding::new("ctrl-shift-v", Paste, Some("Terminal")),
        ]);
    }
    crate::key_file::bind(cx);
    cx.set_menus([
        Menu::new(tr("Tive")).items([
            MenuItem::action(tr("Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(tr("Hide Tive"), Hide),
            MenuItem::action(tr("Quit Tive"), Quit),
        ]),
        Menu::new(tr("Chat")).items([
            MenuItem::action(tr("New Chat"), NewChat),
            MenuItem::action(tr("New Chat Beside"), ChatBeside),
            MenuItem::action(tr("New Window"), NewWindow),
            MenuItem::action(tr("Search Chats…"), SearchChats),
            MenuItem::action(tr("All Commands…"), CommandPalette),
            MenuItem::separator(),
            MenuItem::action(tr("Add to Message…"), AddToMessage),
            MenuItem::action(tr("Choose Model…"), ChooseModel),
            MenuItem::action(tr("Choose Thinking Level…"), ChooseThinking),
            MenuItem::action(tr("Choose Folder…"), ChooseFolder),
            MenuItem::action(tr("Choose Access…"), ChooseAccess),
            MenuItem::action(tr("Attach Files…"), AttachFiles),
            MenuItem::action(tr("Dictate"), Dictate),
            MenuItem::separator(),
            MenuItem::action(tr("Rename…"), RenameChat),
            MenuItem::action(tr("Compact Conversation"), CompactChat),
            MenuItem::action(tr("Stop"), Stop),
        ]),
        Menu::new(tr("Edit")).items([
            MenuItem::action(tr("Undo"), Undo),
            MenuItem::action(tr("Redo"), Redo),
            MenuItem::separator(),
            MenuItem::os_action(tr("Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(tr("Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(tr("Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(tr("Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(tr("Save File"), SaveFile),
            MenuItem::action(tr("Find in Chat…"), FindInChat),
        ]),
        Menu::new(tr("View")).items([
            MenuItem::action(tr("Show or Hide Sidebar"), ToggleSidebar),
            MenuItem::action(tr("Show or Hide Side Panel"), TogglePanel),
            MenuItem::action(tr("See All Tabs"), SeeAllTabs),
            MenuItem::action(tr("Full Screen"), FullScreen),
            MenuItem::separator(),
            MenuItem::action(tr("Changes"), ToggleChanges),
            MenuItem::action(tr("Files"), ShowFiles),
            MenuItem::action(tr("Browser"), ShowBrowser),
            MenuItem::action(tr("Terminal Beside the Chat"), ShowTerminalPanel),
            MenuItem::action(tr("Terminal"), ToggleTerminal),
            MenuItem::action(tr("New Tab"), NewTab),
            MenuItem::separator(),
            MenuItem::action(tr("Reload Page"), ReloadPage),
            MenuItem::action(tr("Zoom Page In"), ZoomIn),
            MenuItem::action(tr("Zoom Page Out"), ZoomOut),
            MenuItem::action(tr("Actual Page Size"), ZoomReset),
            MenuItem::separator(),
            MenuItem::action(tr("Next Chat That Needs You"), NextWaiting),
            MenuItem::action(tr("Next Chat"), NextChat),
            MenuItem::action(tr("Previous Chat"), PreviousChat),
            MenuItem::action(tr("Go to Message Box"), FocusComposer),
            MenuItem::separator(),
            MenuItem::action(tr("All Agents"), OpenAgents),
            MenuItem::action(tr("Schedules"), OpenSchedules),
        ]),
        Menu::new(tr("Window"))
            .items([MenuItem::action(tr("Minimize"), Minimize), MenuItem::action(tr("Close"), CloseWindow)]),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_do_not_collide() {
        let prefs = Prefs::default();
        let mut seen: Vec<&str> = FIXED.to_vec();
        for shortcut in SHORTCUTS.iter().filter(|s| !s.keys.is_empty()) {
            assert!(!shortcut.display(&prefs).is_empty(), "{} does not parse", shortcut.id);
            let parsed = Keystroke::parse_with_os(shortcut.keys, OperatingSystem::Mac).unwrap();
            // What recording these keys would store.
            assert_eq!(parsed.unparse(OperatingSystem::Mac), shortcut.keys);
            assert!(!seen.contains(&shortcut.keys), "{} is taken", shortcut.keys);
            seen.push(shortcut.keys);
        }
    }

    #[test]
    fn nor_do_they_where_ctrl_stands_for_command() {
        let mut seen: Vec<(gpui::Modifiers, String, &str)> = Vec::new();
        for (id, keys) in FIXED.iter().map(|keys| ("fixed", *keys)).chain(SHORTCUTS.iter().map(|s| (s.id, s.keys))) {
            let keys = with_ctrl(keys);
            if keys.is_empty() {
                continue;
            }
            assert!(keys.matches("ctrl").count() < 2, "{id} has Ctrl twice");
            let keys = Keystroke::parse_with_os(&keys, OperatingSystem::Linux).unwrap();
            let taken = seen.iter().find(|(held, key, _)| (*held, key) == (keys.modifiers, &keys.key));
            assert!(taken.is_none(), "{id} has the keys of {}", taken.unwrap().2);
            seen.push((keys.modifiers, keys.key, id));
        }
    }
}
