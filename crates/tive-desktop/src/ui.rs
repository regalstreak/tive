//! The controls every screen is made of.

use std::borrow::Cow;
use std::cell::Cell;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, AssetSource, ClickEvent, Context, Div, ElementId, Entity, FontWeight, Render,
    Result, ScrollHandle, SharedString, Stateful, Svg, Window, div, prelude::*, px, svg,
};

use crate::glass::{Glass, Material as _};
use crate::input::TextInput;
use crate::lang::tr;
use crate::theme::Theme;

/// Outline icons on a 24 point grid.
pub struct Icons;

const ICONS: &[(&str, &str)] = &[
    ("plus", "M12 5v14M5 12h14"),
    ("minus", "M5 12h14"),
    (
        "float",
        "M4 8a2 2 0 0 1 2-2h7a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zM18 10a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2",
    ),
    ("dock", "M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM14 4v16M17 9v6"),
    ("search", "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4"),
    ("clock", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7.5V12l3 2"),
    (
        "settings",
        "M4 7h9M19 7h1M4 17h1M11 17h9M16 4.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8 14.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z",
    ),
    ("sidebar", "M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM9 4v16"),
    (
        "copy",
        "M10 9h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2zM5 15H4a1 1 0 0 1-1-1V5a2 2 0 0 1 2-2h9a1 1 0 0 1 1 1v1",
    ),
    ("clip", "M20 11.5l-8.5 8.5a5 5 0 0 1-7-7L13 4.5a3.3 3.3 0 0 1 4.7 4.7L9.4 17.5a1.7 1.7 0 0 1-2.4-2.4L14.5 7.6"),
    ("down", "M6 9l6 6 6-6"),
    ("laptop", "M7 5h10a2 2 0 0 1 2 2v8H5V7a2 2 0 0 1 2-2zM2.5 19h19"),
    (
        "folder-open",
        "M3 17V7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V11M3.4 18.6 6 12.4A2 2 0 0 1 7.8 11H21a1 1 0 0 1 .9 1.4l-2.4 5.4A2 2 0 0 1 17.7 19H4.5a1 1 0 0 1-1.1-.4z",
    ),
    ("sliders", "M5 5v14M12 5v14M19 5v14M3 9h4M10 15h4M17 8h4"),
    ("command", "M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3"),
    ("spark", "M12 4v16M5.1 8l13.8 8M18.9 8L5.1 16"),
    ("question", "M8.5 9a3.5 3.5 0 1 1 5 3.2c-1 .5-1.5 1.2-1.5 2.3M12 18.5v.1"),
    (
        "folder-plus",
        "M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM12 10.5v5.5M9.2 13.2h5.6",
    ),
    ("right", "M9 6l6 6-6 6"),
    ("folder", "M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"),
    ("close", "M6 6l12 12M18 6L6 18"),
    ("check", "M5 12.5l4.5 4.5L19 7.5"),
    ("file", "M7 3h7l5 5v11a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM14 3v5h5"),
    ("download", "M12 4v11M7 10.5l5 5 5-5M5 20h14"),
    ("arrow-down", "M12 5v14M6 13l6 6 6-6"),
    ("arrow-up", "M12 19V5M6 11l6-6 6 6"),
    ("minimize", "M6 12h12"),
    ("maximize", "M7 7h10v10H7z"),
    (
        "compose",
        "M11 5H7a3 3 0 0 0-3 3v9a3 3 0 0 0 3 3h9a3 3 0 0 0 3-3v-4M18 3.6a1.7 1.7 0 0 1 2.4 2.4L12.5 14 9 15l1-3.5z",
    ),
    ("terminal", "M5 7l5 5-5 5M12 18h7"),
    ("stop", "M7 5h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z"),
    ("edit", "M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17zM14 8l3 3"),
    ("globe", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c5 5 5 13 0 18M12 3c-5 5-5 13 0 18"),
    ("tool", "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9"),
    ("thought", "M9.5 17.5h5M10.5 20.5h3M9 14.5c-1.8-1.1-3-3-3-5.1a6 6 0 0 1 12 0c0 2.1-1.2 4-3 5.1z"),
    ("code", "M8 7l-5 5 5 5M16 7l5 5-5 5"),
    ("home", "M4 11l8-7 8 7v8a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1zM10 20v-6h4v6"),
    ("chat", "M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-7l-4.5 3.5V17H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z"),
    ("chart", "M4 20h16M7 16v-5M12 16V6M17 16V9"),
    ("cart", "M3 4h2.5l2.2 11h9.8l2-8H6.3M9 19.5v.1M16.5 19.5v.1"),
    (
        "camera",
        "M4 8h3l1.5-2.5h7L17 8h3a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V9a1 1 0 0 1 1-1zM12 10a3.2 3.2 0 1 0 0 6.4 3.2 3.2 0 0 0 0-6.4z",
    ),
    ("music", "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM19 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z"),
    // Marks of agents, drawn by us.
    ("agent-pi", "M5 7h14M9 7v11M15.5 7v8.5a2.5 2.5 0 0 0 3 2.4"),
    ("agent-claude", "M12 3.5v17M3.5 12h17M6 6l12 12M18 6L6 18"),
    (
        "agent-codex",
        "M7 4h10a4 4 0 0 1 4 4v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V8a4 4 0 0 1 4-4zM8 9.5l2.5 2.5L8 14.5M13 15h3.5",
    ),
    ("agent-opencode", "M6 3.5h12v17H6zM10 8h4v8h-4z"),
    ("agent-cursor", "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9"),
    ("agent-gemini", "M12 3c.8 5.5 3.5 8.2 9 9-5.5.8-8.2 3.5-9 9-.8-5.5-3.5-8.2-9-9 5.5-.8 8.2-3.5 9-9z"),
    ("agent-antigravity", "M12 14V4M7.5 8.5L12 4l4.5 4.5M5 19h14"),
    ("agent-copilot", "M4 13a8 6 0 0 1 16 0v3a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3zM9.5 13.5v2.5M14.5 13.5v2.5"),
    ("changes", "M12 4.5v9M7.5 9h9M7.5 19.5h9"),
    (
        "branch",
        "M7 8.5v7M7 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM7 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM17 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM17 8.5c0 4-4 4.5-8 5",
    ),
    (
        "fork",
        "M7 8.5v7M7 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM7 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM9.5 6H14a3 3 0 0 1 3 3v6M13.5 12l3.5 3.5 3.5-3.5",
    ),
    ("send", "M12 19V5M6 11l6-6 6 6"),
    ("parallel", "M8 19V6M4.5 9.5L8 6l3.5 3.5M16.5 19V6M13 9.5L16.5 6 20 9.5"),
    ("mic", "M12 3.5a3 3 0 0 1 3 3V11a3 3 0 0 1-6 0V6.5a3 3 0 0 1 3-3zM5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21"),
    ("pin", "M9 3.5h6l-.8 6 3.3 3.5H6.5L9.8 9.5zM12 13v7.5"),
    ("archive", "M4 5h16v4H4zM5.5 9v9a1.5 1.5 0 0 0 1.5 1.5h10a1.5 1.5 0 0 0 1.5-1.5V9M10 13h4"),
    ("up", "M6 15l6-6 6 6"),
    ("phone", "M8.5 3h7a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM11 18h2"),
    ("play", "M8 5.5v13l10.5-6.5z"),
    ("trash", "M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 12.5h9L17.5 7M10.5 11v5M13.5 11v5"),
    (
        "keyboard",
        "M4.5 6h15a1.5 1.5 0 0 1 1.5 1.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 16.5v-9A1.5 1.5 0 0 1 4.5 6zM7 10h.1M10.3 10h.1M13.6 10h.1M17 10h.1M8 14h8",
    ),
    ("info", "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5M12 7.8v.1"),
    ("back", "M15 5l-7 7 7 7"),
    ("undo", "M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3"),
    ("open", "M10 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-4M14 4h6v6M20 4l-9 9"),
    ("shield", "M12 3l7.5 3v5.5c0 4.5-3 7.8-7.5 9.5-4.5-1.7-7.5-5-7.5-9.5V6z"),
    ("star", "M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9-5.2-2.8-5.2 2.8 1-5.9L3.5 9.7l5.9-.8z"),
    ("heart", "M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.2a4.3 4.3 0 0 1 7.5 2.6C19.5 15.4 12 20 12 20z"),
    ("bolt", "M13 3L5 13.5h6L10.5 21 19 10.5h-6z"),
    // Kinds of files, as in `tive_core::kind`. Drawn by us.
    (
        "file-rust",
        "M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM9.3 16.5v-9h3.4a2.6 2.6 0 0 1 0 5.2H9.3M12.4 12.7l3 3.8",
    ),
    (
        "file-ts",
        "M3.5 7.5h8M7.5 7.5V17M20 9.2c-.6-1.1-1.7-1.7-3-1.7-1.8 0-3 .9-3 2.3 0 3.1 6.4 1.6 6.4 4.8 0 1.5-1.4 2.4-3.3 2.4-1.6 0-2.9-.7-3.5-1.9",
    ),
    (
        "file-js",
        "M9.5 7.5v6.7a2.8 2.8 0 0 1-5.6 0M20 9.2c-.6-1.1-1.7-1.7-3-1.7-1.8 0-3 .9-3 2.3 0 3.1 6.4 1.6 6.4 4.8 0 1.5-1.4 2.4-3.3 2.4-1.6 0-2.9-.7-3.5-1.9",
    ),
    (
        "file-react",
        "M12 11.9v.2M12 8c5 0 9 1.8 9 4s-4 4-9 4-9-1.8-9-4 4-4 9-4zM8.5 10c2.5-4.3 6.1-6.9 8-5.8 1.9 1.1 1.4 5.5-1.1 9.8s-6.1 6.9-8 5.8C5.5 18.7 6 14.3 8.5 10zM15.5 10c2.5 4.3 3 8.7 1.1 9.8-1.9 1.1-5.5-1.5-8-5.8S5.6 5.3 7.5 4.2s5.5 1.5 8 5.8z",
    ),
    (
        "file-python",
        "M8 9V6.5C8 5 9.5 4 12 4s4 1 4 2.5V10a2 2 0 0 1-2 2h-4a2 2 0 0 0-2 2v3.5C8 19 9.5 20 12 20s4-1 4-2.5V15M12 9H6.5C5 9 4 10.2 4 12s1 3 2.5 3H8M12 15h5.5c1.5 0 2.5-1.2 2.5-3s-1-3-2.5-3H16M10.5 6.4v.1M13.5 17.5v.1",
    ),
    (
        "file-book",
        "M7 4h10a1.5 1.5 0 0 1 1.5 1.5v13A1.5 1.5 0 0 1 17 20H7a1.5 1.5 0 0 1-1.5-1.5v-13A1.5 1.5 0 0 1 7 4zM9 4v16M12 8.5h3.5M12 12h3.5",
    ),
    (
        "file-swift",
        "M3.5 15c4.5 4.5 10.5 5.5 14 3 1.2 0 2.2.6 3 1.8.4-2.2-.2-4-1.3-5.3.7-3.5-1.7-7.5-5.2-10 1.5 2.8 1.9 5.3 1.2 7.5-3.2-2-6-4.3-8.7-7 1.5 3 3.7 5.7 6.5 8.3-2.8 1.7-6 2.2-9.5 1.7z",
    ),
    ("file-kotlin", "M5 4.5h14L5 19.5zM12 12l7 7.5H5"),
    ("file-go", "M10.5 9.3A4 4 0 1 0 11 13H8M17.5 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z"),
    ("file-java", "M5 10h11v5a4 4 0 0 1-4 4H9a4 4 0 0 1-4-4zM16 11.5h1.5a2.2 2.2 0 0 1 0 4.4H16M8.5 4v3M12.5 4v3"),
    ("file-c", "M17.5 8.2a6.8 6.8 0 1 0 0 7.6"),
    ("file-cpp", "M12 8.5a5.5 5.5 0 1 0 0 7M14 12h3.5M15.7 10.2v3.6M19 12h3.5M20.7 10.2v3.6"),
    ("file-ruby", "M7.5 5h9l4.5 5-9 10L3 10zM3 10h18M9 10l3 10 3-10M9 10l3-5 3 5"),
    ("file-css", "M9.5 4.5l-2 15M16.5 4.5l-2 15M5 9h15M4 15h15"),
    (
        "file-data",
        "M9 4.5C7 4.5 6.5 5.5 6.5 7v2c0 1.5-.7 2.5-2.5 3 1.8.5 2.5 1.5 2.5 3v2c0 1.5.5 2.5 2.5 2.5M15 4.5c2 0 2.5 1 2.5 2.5v2c0 1.5.7 2.5 2.5 3-1.8.5-2.5 1.5-2.5 3v2c0 1.5-.5 2.5-2.5 2.5",
    ),
    ("file-markdown", "M3 17V7.5l4.5 5 4.5-5V17M18 7.5V16.5M14.8 13.5l3.2 3.3 3.2-3.3"),
    ("file-text", "M5 7h14M5 12h14M5 17h8"),
    ("file-page", "M7 3h7l5 5v11a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM14 3v5h5M9 13h6M9 16.5h4"),
    (
        "file-table",
        "M5.5 5h13A1.5 1.5 0 0 1 20 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 17.5v-11A1.5 1.5 0 0 1 5.5 5zM4 9.7h16M4 14.4h16M10 5v14",
    ),
    (
        "file-database",
        "M12 4c4.2 0 7.5 1.2 7.5 2.8S16.2 9.6 12 9.6 4.5 8.4 4.5 6.8 7.8 4 12 4zM4.5 6.8v10.4C4.5 18.8 7.8 20 12 20s7.5-1.2 7.5-2.8V6.8M4.5 12c0 1.6 3.3 2.8 7.5 2.8s7.5-1.2 7.5-2.8",
    ),
    (
        "file-docker",
        "M2.5 12.5h16c1.3 0 2.3-.6 3-1.7-.3 5.2-4 8.2-9.5 8.2-5.2 0-8.7-2-9.5-6.5zM5.5 12.5V9h3.5v3.5M9 9h3.5v3.5M12.5 12.5V9H16v3.5M9 9V5.5h3.5V9",
    ),
    (
        "file-lock",
        "M7 11h10a1.5 1.5 0 0 1 1.5 1.5V18.5A1.5 1.5 0 0 1 17 20H7a1.5 1.5 0 0 1-1.5-1.5V12.5A1.5 1.5 0 0 1 7 11zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
    ),
    ("file-key", "M8 11.5a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM11 12.5L19.5 4M16 7.5l3 3"),
    (
        "file-video",
        "M5.5 5h13A1.5 1.5 0 0 1 20 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 17.5v-11A1.5 1.5 0 0 1 5.5 5zM10 9l5 3-5 3z",
    ),
    ("file-font", "M4.5 19l5.5-14h1.5L17 19M6.7 13.5h8M17 19h3"),
    // Only on phones.
    (
        "image",
        "M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM4 16l4.5-4.5 8 8M13.5 15.5l2.5-2.5 4 4M15.5 8v.1",
    ),
    ("at", "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM16 8v5a2.5 2.5 0 0 0 5 0v-1a9 9 0 1 0-3.5 7.1"),
    ("panel", "M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM15 4v16"),
    ("split-right", "M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM12 4v16"),
    ("split-down", "M6 4h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3zM3 12h18"),
    ("grow", "M14 5h5v5M10 19H5v-5M19 5l-6 6M5 19l6-6"),
    ("shrink", "M19 10h-5V5M5 14h5v5M14 10l6-6M10 14l-6 6"),
    ("reload", "M19.5 12a7.5 7.5 0 1 1-2.2-5.3L20 9.4M20 4.5v4.9h-4.9"),
    ("pause", "M9 5v14M15 5v14"),
    (
        "share",
        "M12 15V4M8 7.5L12 3.5l4 4M6 11.5H5.5A1.5 1.5 0 0 0 4 13v6.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V13a1.5 1.5 0 0 0-1.5-1.5H18",
    ),
    (
        "puzzle",
        "M10 4.5a2 2 0 0 1 4 0V6h3.5A1.5 1.5 0 0 1 19 7.5V11h-1.5a2 2 0 0 0 0 4H19v3.5a1.5 1.5 0 0 1-1.5 1.5H14v-1.5a2 2 0 0 0-4 0V20H6.5A1.5 1.5 0 0 1 5 18.5V7.5A1.5 1.5 0 0 1 6.5 6H10z",
    ),
    ("more", "M5.5 12h.01M12 12h.01M18.5 12h.01"),
    ("filter", "M4 6h16M7 12h10M10 18h4"),
    ("sort", "M7 5v14M4 16l3 3 3-3M17 19V5M14 8l3-3 3 3"),
    ("eye", "M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z"),
    (
        "eye-off",
        "M4 4l16 16M10 5.7a9 9 0 0 1 2-.2c6 0 9.5 6.5 9.5 6.5a16 16 0 0 1-3 3.7M6.5 7.2A15.5 15.5 0 0 0 2.5 12s3.5 6.5 9.5 6.5a9 9 0 0 0 4-.9M10 10a3 3 0 0 0 4 4",
    ),
    ("user", "M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4.5 20.5a7.5 7.5 0 0 1 15 0"),
    (
        "users",
        "M9 12a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM2.5 20a6.5 6.5 0 0 1 13 0M16 5.3a3.5 3.5 0 0 1 0 6.4M18 14a6.5 6.5 0 0 1 3.5 6",
    ),
    (
        "calendar",
        "M5.5 5h13A1.5 1.5 0 0 1 20 6.5v12a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-12A1.5 1.5 0 0 1 5.5 5zM4 10h16M8 3v4M16 3v4",
    ),
    ("tag", "M4 4.5V11l9 9 7-7-9-9H4.5zM8 8h.01"),
    ("flag", "M5.5 21V4M5.5 4.5h12l-2.5 4 2.5 4h-12"),
    ("bell", "M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15zM10 21h4"),
    (
        "mail",
        "M5 5.5h14a1.5 1.5 0 0 1 1.5 1.5v10a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 17V7A1.5 1.5 0 0 1 5 5.5zM4 7l8 6 8-6",
    ),
    ("cloud", "M7 18.5a4.5 4.5 0 0 1-.5-9 6 6 0 0 1 11.5 1.5 3.8 3.8 0 0 1-.5 7.5z"),
    ("cpu", "M7 7h10v10H7zM10 3.5V7M14 3.5V7M10 17v3.5M14 17v3.5M3.5 10H7M3.5 14H7M17 10h3.5M17 14h3.5"),
    (
        "bug",
        "M8 9a4 4 0 0 1 8 0v5a4 4 0 0 1-8 0zM8 9h8M12 9v9M4 8l4 2M4 13.5h4M4.5 19l3.7-2.5M20 8l-4 2M20 13.5h-4M19.5 19l-3.7-2.5M9.5 5L8 3M14.5 5L16 3",
    ),
    ("board", "M4 4.5h4.5v15H4zM9.8 4.5h4.5V14H9.8zM15.5 4.5H20v11.5h-4.5z"),
    (
        "pull",
        "M6.5 8.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM6.5 20.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM17.5 20.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM6.5 8.5v7M17.5 15.5V9a3 3 0 0 0-3-3H11M13.5 3.5L11 6l2.5 2.5",
    ),
    (
        "link",
        "M10 14a4 4 0 0 0 5.7 0l3.2-3.2a4 4 0 0 0-5.7-5.7L12 6.3M14 10a4 4 0 0 0-5.7 0l-3.2 3.2a4 4 0 0 0 5.7 5.7L12 17.7",
    ),
    (
        "move",
        "M12 3.5v17M3.5 12h17M9.5 6L12 3.5 14.5 6M9.5 18l2.5 2.5 2.5-2.5M6 9.5L3.5 12 6 14.5M18 9.5l2.5 2.5-2.5 2.5",
    ),
    ("rotate", "M4.5 12a7.5 7.5 0 1 0 2.5-5.6M4.5 4v4.5H9"),
    ("volume", "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM15.5 9a4 4 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11"),
    ("mute", "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM16 10l4 4M20 10l-4 4"),
    ("skip-back", "M11 7l-6 5 6 5zM19 7l-6 5 6 5z"),
    ("skip-forward", "M13 7l6 5-6 5zM5 7l6 5-6 5z"),
    ("circle", "M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16z"),
    ("check-circle", "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM8.5 12.2l2.4 2.4 4.6-5"),
    ("warning", "M12 4L2.8 19.5h18.4zM12 10v4M12 17h.01"),
    ("pie", "M12 3.5V12h8.5A8.5 8.5 0 1 1 12 3.5zM15.5 4.2a8.5 8.5 0 0 1 4.3 4.3h-4.3z"),
    ("list", "M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01"),
    ("grid", "M4.5 4.5H10V10H4.5zM14 4.5h5.5V10H14zM4.5 14H10v5.5H4.5zM14 14h5.5v5.5H14z"),
    ("percent", "M18.5 5.5l-13 13M7.5 9.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM16.5 18.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"),
    (
        "money",
        "M12 3.5v17M16 7.5c-.7-1.2-2.2-2-4-2-2.3 0-4 1.2-4 3 0 4.2 8.3 2.3 8.3 6.5 0 1.9-1.9 3.2-4.3 3.2-2 0-3.7-.9-4.5-2.3",
    ),
    ("map", "M9 4.5L3.5 7v12.5L9 17l6 2.5 5.5-2.5V4.5L15 7zM9 4.5V17M15 7v12.5"),
    ("key", "M8 16.5a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9zM12.5 12H21v3.5M17 12v2.5"),
    ("target", "M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM12 12h.01"),
    ("sparkle", "M12 3.5l2 6.5 6.5 2-6.5 2-2 6.5-2-6.5-6.5-2 6.5-2z"),
    ("coffee", "M5 9h12v6a4 4 0 0 1-4 4H9a4 4 0 0 1-4-4zM17 10.5h1.5a2.5 2.5 0 0 1 0 5H17M9 3v2.5M13 3v2.5"),
];

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let icon = ICONS.iter().find(|(name, _)| *name == path);
        Ok(icon.map(|(_, d)| {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{d}"/></svg>"#
            );
            Cow::Owned(svg.into_bytes())
        }))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub fn app_icon() -> std::sync::Arc<gpui::Image> {
    let bytes = include_bytes!("../assets/app-icon.png").to_vec();
    static ICON: std::sync::OnceLock<std::sync::Arc<gpui::Image>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes).into()).clone()
}

/// The mark of an agent.
pub fn agent_icon(id: &str, theme: &Theme) -> Svg {
    let name = ICONS.iter().map(|(name, _)| *name).find(|name| name.strip_prefix("agent-") == Some(id));
    icon(name.unwrap_or("terminal"), theme)
}

pub fn icon(name: &'static str, theme: &Theme) -> Svg {
    svg().path(name).flex_none().size(px(15.)).text_color(theme.muted)
}

/// The icon a plugin names. One there is not looks like a plugin.
pub fn known_icon(name: &str) -> &'static str {
    ICONS.iter().find(|(known, _)| *known == name).map_or("puzzle", |(known, _)| known)
}

/// The icon of a kind of file, in its color.
pub fn file_icon(path: &str, theme: &Theme) -> Svg {
    let (name, tint) = tive_core::kind::kind(path);
    icon(name, theme).text_color(theme.tint(tint))
}

/// Points to the right, or down once open, and turns from one to the other.
pub fn turning_arrow(id: impl Into<ElementId>, open: bool, theme: &Theme) -> gpui::AnyElement {
    let arrow = icon("right", theme).size(px(11.)).text_color(theme.faint);
    arrow
        .with_spring(id, crate::motion::spring().to(if open { 90. } else { 0. }), |arrow, turn| {
            arrow.with_transformation(gpui::Transformation::rotate(gpui::radians(turn.to_radians())))
        })
        .into_any_element()
}

/// Can be pressed: with a hand for a cursor, or got to with the Tab key, which
/// a ring shows. Return and space press it.
/// How much larger than usual the user wants to read, in thousandths.
static SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);

/// From the text size of the settings, of which 14 is usual. Beyond this, rows would not hold it.
pub fn set_text_size(size: f32) {
    let scale = (size / 14.).clamp(0.85, 1.5);
    SCALE.store((scale * 1000.) as u32, std::sync::atomic::Ordering::Relaxed);
}

pub fn scale() -> f32 {
    SCALE.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.
}

/// The size of words, which grows with what the user chose.
pub fn words(size: f32) -> gpui::Pixels {
    px((size * scale() * 2.).round() / 2.)
}

/// The height of a row of words. Small ones stay as they are, as there is room around them.
pub fn row(height: f32) -> gpui::Pixels {
    px((height * (1. + (scale() - 1.).max(0.) * 0.7)).round())
}

/// A few words that show while the mouse rests on it, and that a screen reader says after its name.
pub trait Hinted: StatefulInteractiveElement + Sized {
    fn hint(self, text: impl Into<SharedString>) -> Self {
        let text = tr(text);
        self.aria_description(text.clone()).tooltip(tip_of(text))
    }
}

impl<T: StatefulInteractiveElement + Sized> Hinted for T {}

/// What a button is called that has only an icon.
fn said(icon: &str) -> &str {
    match icon {
        "plus" => "Add",
        "minus" | "minimize" => "Less",
        "close" => "Close",
        "down" | "arrow-down" => "Down",
        "up" => "Up",
        "back" | "left" => "Back",
        "right" => "Forward",
        "compose" => "New chat",
        "sidebar" => "List of chats",
        "panel" => "Side panel",
        "clip" => "Attach",
        "mic" => "Dictate",
        "changes" => "Changes",
        "grow" => "Fill the window",
        "shrink" => "Back to its size",
        "float" => "Let it float",
        "dock" => "Put it back",
        "split-right" => "Split to the right",
        "split-down" => "Split downwards",
        // The others are words already.
        other => other,
    }
}

/// Every one of these is a button to a screen reader, named by the words in it.
pub trait Reachable: InteractiveElement + StatefulInteractiveElement + Styled + Sized {
    fn reachable(self, theme: &Theme) -> Self {
        let accent = theme.accent;
        self.role(gpui::Role::Button).cursor_pointer().tab_index(0).focus_visible(move |s| {
            s.shadow(vec![gpui::BoxShadow {
                color: accent.opacity(0.9),
                offset: gpui::point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.5),
                // Within, or it would shine through what has no fill.
                inset: true,
            }])
        })
    }
}

impl<T: InteractiveElement + StatefulInteractiveElement + Styled + Sized> Reachable for T {}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let (hover, pressed) = (theme.active, theme.pressed);
    plain_button(id, label)
        .reachable(theme)
        .glass(Glass::Button, 9., theme)
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
}

pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let accent = theme.accent;
    plain_button(id, label)
        .reachable(theme)
        .glass_of(accent, 9.)
        .text_color(gpui::white())
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(accent.opacity(0.85)))
        .active(move |s| s.bg(accent.opacity(0.72)))
}

fn plain_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = tr(label);
    div()
        .id(id)
        .when(!label.is_empty(), |d| d.aria_label(label.clone()))
        .flex_none()
        .px_3()
        .h(row(28.))
        .flex()
        .items_center()
        .text_size(words(12.5))
        .cursor_pointer()
        // One with an icon in front has its words from whoever makes it.
        .children(Some(label).filter(|label: &SharedString| !label.is_empty()))
}

pub fn icon_button(id: impl Into<ElementId>, name: &'static str, theme: &Theme) -> Stateful<Div> {
    let (hover, pressed) = (theme.hover, theme.pressed);
    div()
        .id(id)
        .reachable(theme)
        .aria_label(tr(said(name).to_owned()))
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .child(icon(name, theme))
}

/// An icon in the window's frame, which otherwise moves the window. Its name
/// shows on hover.
pub fn tool(id: &'static str, name: &'static str, tip: String, active: bool, theme: &Theme) -> Stateful<Div> {
    icon_button(id, name, theme)
        .aria_label(tip.clone())
        .size(px(30.))
        .when(active, |d| d.glass(Glass::Row, 9., theme))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone().into())).into())
}

/// For `tooltip`: a few words that show on hover.
pub fn tip_of(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        div()
            .px_2()
            .py(px(3.))
            .glass(Glass::Card, 7., &theme)
            .font_family(crate::theme::SANS)
            .text_size(words(12.))
            .text_color(theme.soft)
            .child(self.0.clone())
    }
}

/// The button that sends, which `bead.rs` draws.
pub fn bead() -> std::sync::Arc<gpui::Image> {
    static BEAD: std::sync::OnceLock<std::sync::Arc<gpui::Image>> = std::sync::OnceLock::new();
    let load = || gpui::Image::from_bytes(gpui::ImageFormat::Png, crate::bead::png().to_vec()).into();
    BEAD.get_or_init(load).clone()
}

/// How something is, in one color: a small lamp, lit from above like all else.
pub fn dot(color: gpui::Hsla) -> Div {
    let top = color.blend(gpui::white().opacity(0.32));
    let bottom = color.blend(gpui::black().opacity(0.2));
    let stop = gpui::linear_color_stop;
    div().flex_none().size(px(7.)).rounded_full().bg(gpui::linear_gradient(180., stop(top, 0.), stop(bottom, 1.)))
}

/// Something is happening: three dots that light up in turn.
pub fn working<I: Into<ElementId>>(id: I, theme: &Theme) -> impl IntoElement + use<I> {
    let id = id.into();
    const STEPS: usize = 12;
    let color = theme.text;
    // Every step redraws the window, for as long as an agent works.
    let wave = Animation::new(Duration::from_millis(1200)).repeat_synced().with_steps(STEPS);
    div().flex_none().flex().items_center().gap(px(3.)).with_animation(id, wave, move |dots, t| {
        dots.children([0., 0.16, 0.32].map(|delay| {
            let height = ((t - delay) * std::f32::consts::TAU).sin().max(0.);
            div().size(px(4.)).rounded_full().bg(color.opacity(0.28 + 0.62 * height))
        }))
    })
}

pub fn toggle(id: impl Into<ElementId>, on: bool, theme: &Theme) -> Stateful<Div> {
    let (accent, pressed) = (theme.accent, theme.pressed);
    let id = id.into();
    // The knob glides rather than jumps, as everything else here does.
    let knob = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "knob".into());
    div()
        .id(id)
        .reachable(theme)
        .role(gpui::Role::Switch)
        .aria_toggled(if on { gpui::Toggled::True } else { gpui::Toggled::False })
        .flex_none()
        .w(px(38.))
        .h(row(22.))
        .p(px(2.))
        .flex()
        .rounded_full()
        .cursor_pointer()
        .bg(if on { accent } else { theme.active })
        .hover(move |s| s.bg(if on { accent.opacity(0.85) } else { pressed }))
        .active(move |s| s.bg(if on { accent.opacity(0.75) } else { pressed }))
        .child(div().size(px(18.)).rounded_full().bg(gpui::white()).with_spring(
            knob,
            crate::motion::spring().to(px(if on { 16. } else { 0. })),
            |knob, x| knob.ml(x),
        ))
}

pub fn field(input: &Entity<TextInput>, theme: &Theme) -> Div {
    div()
        .w_full()
        .px_3()
        .py(px(7.))
        .well(input, 10., theme)
        .text_size(words(13.))
        .line_height(words(20.))
        .child(input.clone())
}

/// What a page is written in.
pub fn column(theme: &Theme) -> Div {
    div().w_full().max_w(px(640.)).mx_auto().px_6().pb_8().text_size(words(13.)).text_color(theme.text)
}

/// A page that takes the place of the transcript.
pub fn page(title: &'static str, theme: &Theme) -> Div {
    column(theme).child(
        div()
            .pt_2()
            .pb_4()
            .text_size(words(22.))
            .line_height(words(30.))
            .font_weight(FontWeight::SEMIBOLD)
            .id(title)
            .aria_label(tr(title))
            .role(gpui::Role::Heading)
            .aria_level(1)
            .child(tr(title)),
    )
}

pub fn section(title: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .mt_6()
        .mb_2()
        .text_size(words(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted)
        .id(title)
        .aria_label(tr(title))
        .role(gpui::Role::Heading)
        .aria_level(2)
        .child(tr(title))
}

/// A rounded box holding rows separated by lines.
pub fn card(rows: impl IntoIterator<Item = gpui::AnyElement>, theme: &Theme) -> Div {
    let theme = *theme;
    div().glass(Glass::Card, 14., &theme).children(
        rows.into_iter()
            .enumerate()
            .map(move |(ix, row)| div().when(ix > 0, |d| d.border_t_1().border_color(theme.hairline)).child(row)),
    )
}

pub fn setting(label: &'static str, detail: Option<String>, control: impl IntoElement, theme: &Theme) -> Stateful<Div> {
    let (name, label, detail) = (label, tr(label), detail.map(tr));
    // What is in it is announced with these words, as a switch has none of its own.
    div()
        .id(ElementId::Name(format!("setting {name}").into()))
        .role(gpui::Role::Group)
        .aria_label(label.clone())
        .when_some(detail.clone(), |d, detail| d.aria_description(detail))
        .px_4()
        .py(px(10.))
        .min_h(px(48.))
        .flex()
        .items_center()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(label)
                .children(detail.map(|detail| div().text_size(words(12.)).text_color(theme.muted).child(detail))),
        )
        .child(control)
}

/// Where a row of tabs is scrolled to.
#[derive(Default)]
pub struct Strip {
    scroll: ScrollHandle,
    /// The chosen tab and how many there were, when it last came into sight.
    seen: Cell<(usize, usize)>,
    slide: Slide,
}

/// A row of tabs that scrolls when there are more than fit, to the chosen one
/// whenever that is another. The mark behind that glides over to it.
pub fn tabs<V: 'static>(
    id: &'static str,
    strip: &Strip,
    chosen: usize,
    tabs: Vec<Stateful<Div>>,
    theme: &Theme,
    window: &Window,
    cx: &gpui::Context<V>,
) -> Stateful<Div> {
    let now = (chosen, tabs.len());
    if strip.seen.replace(now) != now {
        // The mark is the first of them.
        strip.scroll.scroll_to_item(chosen + 1);
    }
    let view = cx.entity_id();
    let tabs = tabs.into_iter().enumerate();
    let tabs = tabs.map(|(ix, tab)| tab.relative().when(ix == chosen, |d| d.child(strip.slide.chosen(view))));
    div()
        .id(id)
        .relative()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(2.))
        .overflow_x_scroll()
        .track_scroll(&strip.scroll)
        .child(strip.slide.mark(theme, window, cx))
        .children(tabs)
}

/// One of several things to choose from within a tool. Only words, as the tool
/// itself is chosen among tabs with a mark.
pub fn tab(id: impl Into<ElementId>, name: impl Into<SharedString>, chosen: bool, theme: &Theme) -> Stateful<Div> {
    let (text, hover, pressed) = (theme.text, theme.hover, theme.pressed);
    let name = name.into();
    div()
        .id(id)
        .reachable(theme)
        .when(!name.is_empty(), |d| d.aria_label(name.clone()))
        .role(gpui::Role::Tab)
        .aria_selected(chosen)
        .group("tab")
        .flex_none()
        .h(row(24.))
        .max_w(px(170.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(3.))
        .rounded(px(7.))
        .cursor_pointer()
        .text_color(if chosen { text } else { theme.muted })
        .when(chosen, |d| d.font_weight(FontWeight::MEDIUM))
        .when(!chosen, |d| d.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)))
        .children(
            Some(name)
                .filter(|name: &SharedString| !name.is_empty())
                .map(|name| div().min_w_0().truncate().child(name)),
        )
}

/// The tab of a project: what is in it as an icon, its name, and how it stands.
pub fn project_tab(
    id: impl Into<ElementId>,
    (icon_name, name): (&'static str, String),
    chosen: bool,
    mark: Option<gpui::AnyElement>,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    theme: &Theme,
) -> Stateful<Div> {
    let close = icon_button("close-tab", "close", theme).size(px(18.)).rounded(px(5.));
    let close = close.hint("Close this tab").on_click(on_close);
    let color = if chosen { theme.text } else { theme.muted };
    tab(id, "", chosen, theme)
        .when(chosen, |d| d.relative().child(chosen_here("project-tabs")))
        .aria_label(name.clone())
        .pr(px(3.))
        .gap(px(6.))
        .child(icon(icon_name, theme).size(px(13.)).text_color(color))
        .child(div().min_w_0().truncate().child(name))
        .children(mark)
        .child(div().flex_none().when(!chosen, |d| d.invisible().group_hover("tab", |s| s.visible())).child(close))
}

/// The mark behind the chosen one of a few tabs, which glides over to the next.
/// The row they are in is `relative`, and so is each tab.
#[derive(Default)]
pub struct Slide {
    /// What is below the tabs, which comes from the side its tab is at.
    pub turn: std::cell::RefCell<crate::motion::Turn>,
    mark: std::cell::RefCell<[crate::motion::Glide; 2]>,
    /// Where the chosen tab is in its row, as it was drawn.
    tab: std::rc::Rc<std::cell::Cell<Option<(f32, f32)>>>,
    row: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

impl Slide {
    /// Goes into the row before its tabs.
    pub fn mark(&self, theme: &Theme, window: &Window, cx: &App) -> Div {
        let row = self.row.clone();
        let measure = gpui::canvas(move |bounds, _, _| row.set(bounds), |_, (), _, _| {});
        let mark = self.tab.get().map(|(left, width)| {
            let mut mark = self.mark.borrow_mut();
            let (left, width) = (mark[0].to(left, window, cx), mark[1].to(width, window, cx));
            div().absolute().top_0().bottom_0().left(px(left)).w(px(width)).glass(Glass::Row, 8., theme)
        });
        div().absolute().inset_0().child(measure.absolute().inset_0()).children(mark)
    }

    /// Goes into the chosen tab; `view` is what draws them.
    pub fn chosen(&self, view: gpui::EntityId) -> impl IntoElement + use<> {
        let (tab, row) = (self.tab.clone(), self.row.clone());
        let measure = move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, _: &mut App| {
            let at = (f32::from(bounds.origin.x - row.get().origin.x), f32::from(bounds.size.width));
            if tab.replace(Some(at)) != Some(at) {
                window.on_next_frame(move |_, cx| cx.notify(view));
            }
        };
        gpui::canvas(measure, |_, (), _, _| {}).absolute().inset_0()
    }
}

/// Where the chosen one of a few things is, and where the mark behind it is on its way there.
#[derive(Clone, Default)]
struct Mark {
    glides: std::rc::Rc<std::cell::RefCell<[crate::motion::Glide; 4]>>,
    chosen: std::rc::Rc<std::cell::Cell<Option<[f32; 4]>>>,
    row: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
}

/// Each window has its own, as rooms differ.
fn mark_named(key: &SharedString, window: &Window) -> Mark {
    type Marks = std::collections::HashMap<(gpui::WindowId, SharedString), Mark>;
    thread_local!(static MARKS: std::cell::RefCell<Marks> = Default::default());
    let key = (window.window_handle().window_id(), key.clone());
    MARKS.with_borrow_mut(|marks| marks.entry(key).or_default().clone())
}

/// The mark that glides to the chosen one of a few things. It goes first into what holds
/// them, which is `relative`; `chosen_here` of the same name goes into the chosen one.
pub fn gliding(
    key: impl Into<SharedString>,
    glass: Glass,
    radius: f32,
    theme: &Theme,
) -> gpui::Canvas<Option<gpui::AnyElement>> {
    let (key, theme) = (key.into(), *theme);
    let place = move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, cx: &mut App| {
        let mark = mark_named(&key, window);
        mark.row.set(bounds);
        let to = mark.chosen.get()?;
        let mut glides = mark.glides.borrow_mut();
        let [x, y, w, h] = std::array::from_fn(|ix| glides[ix].to(to[ix], window, cx));
        let mut drawn = div().w(px(w)).h(px(h)).glass(glass, radius, &theme).into_any_element();
        let room = gpui::size(px(w).into(), px(h).into());
        drawn.layout_as_root(room, window, cx);
        drawn.prepaint_at(bounds.origin + gpui::point(px(x), px(y)), window, cx);
        Some(drawn)
    };
    let paint = |_, drawn: Option<gpui::AnyElement>, window: &mut Window, cx: &mut App| {
        if let Some(mut drawn) = drawn {
            drawn.paint(window, cx);
        }
    };
    gpui::canvas(place, paint).absolute().inset_0()
}

/// Goes into the chosen one, which is `relative`.
pub fn chosen_here(key: impl Into<SharedString>) -> gpui::Canvas<()> {
    let key = key.into();
    let measure = move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, _: &mut App| {
        let mark = mark_named(&key, window);
        let from = mark.row.get().origin;
        let at = [bounds.origin.x - from.x, bounds.origin.y - from.y, bounds.size.width, bounds.size.height];
        let at = at.map(f32::from);
        let is_same = |old: [f32; 4]| old.iter().zip(&at).all(|(old, new)| (old - new).abs() < 0.3);
        if !mark.chosen.get().is_some_and(is_same) {
            mark.chosen.set(Some(at));
            window.on_next_frame(|window, _| window.refresh());
        }
    };
    gpui::canvas(measure, |_, (), _, _| {}).absolute().inset_0()
}

/// Holds a few choices, side by side. Its options are `ui::choice`.
pub fn choices(key: impl Into<SharedString>, theme: &Theme) -> Div {
    div().flex_none().p(px(2.)).flex().relative().glass(Glass::Card, 10., theme).child(gliding(
        key,
        Glass::Chosen,
        8.,
        theme,
    ))
}
