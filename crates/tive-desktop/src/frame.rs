//! What the system draws around windows on a Mac, and Windows and some desktops
//! on Linux leave to us: buttons, and edges to pull.

use gpui::{Div, MouseButton, Window, WindowControlArea, div, prelude::*, px};

use crate::keys::CloseWindow;
use crate::theme::Theme;
use crate::ui;

/// Room above the page for the buttons.
pub const ROOM: f32 = 36.;

pub fn is_ours(window: &Window) -> bool {
    match cfg!(target_os = "macos") {
        true => false,
        false => cfg!(windows) || matches!(window.window_decorations(), gpui::Decorations::Client { .. }),
    }
}

/// A strip to drag the window by, with the buttons at its end.
pub fn strip(left: f32, theme: &Theme) -> Div {
    let button = |id: &'static str, icon, area| {
        let hover = if id == "close-window" { gpui::rgb(0xe5484d).into() } else { theme.active };
        div()
            .id(id)
            .w(px(44.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Windows acts on these by itself.
            .window_control_area(area)
            .child(ui::icon(icon, theme).size(px(14.)).text_color(theme.muted))
    };
    let act = !cfg!(windows);
    let drag = div()
        .flex_1()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, crate::sidebar::drag_window);
    div()
        .absolute()
        .top_0()
        .right_0()
        .left(px(left))
        .h(px(ROOM - 4.))
        .flex()
        .child(drag)
        .child(
            button("minimize-window", "minimize", WindowControlArea::Min)
                .when(act, |d| d.on_click(|_, window, _| window.minimize_window())),
        )
        .child(
            button("maximize-window", "maximize", WindowControlArea::Max)
                .when(act, |d| d.on_click(|_, window, _| window.zoom_window())),
        )
        .child(
            button("close-window", "close", WindowControlArea::Close)
                .when(act, |d| d.on_click(|_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx))),
        )
}

/// Edges and corners that resize the window. Windows has its own.
#[cfg(not(target_os = "macos"))]
pub fn edges(window: &Window) -> Vec<Div> {
    use gpui::{CursorStyle, ResizeEdge};
    if cfg!(windows) || !is_ours(window) || window.is_maximized() {
        return Vec::new();
    }
    let edge = |edge: ResizeEdge, cursor| {
        let pull = move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut gpui::App| {
            window.start_window_resize(edge);
            cx.stop_propagation();
        };
        div().absolute().occlude().cursor(cursor).on_mouse_down(MouseButton::Left, pull)
    };
    let (thin, corner) = (px(5.), px(12.));
    let (across, along) = (CursorStyle::ResizeUpDown, CursorStyle::ResizeLeftRight);
    let (falling, rising) = (CursorStyle::ResizeUpLeftDownRight, CursorStyle::ResizeUpRightDownLeft);
    vec![
        edge(ResizeEdge::Top, across).top_0().left_0().right_0().h(thin),
        edge(ResizeEdge::Bottom, across).bottom_0().left_0().right_0().h(thin),
        edge(ResizeEdge::Left, along).left_0().top_0().bottom_0().w(thin),
        edge(ResizeEdge::Right, along).right_0().top_0().bottom_0().w(thin),
        edge(ResizeEdge::TopLeft, falling).top_0().left_0().size(corner),
        edge(ResizeEdge::BottomRight, falling).bottom_0().right_0().size(corner),
        edge(ResizeEdge::TopRight, rising).top_0().right_0().size(corner),
        edge(ResizeEdge::BottomLeft, rising).bottom_0().left_0().size(corner),
    ]
}

#[cfg(target_os = "macos")]
pub fn edges(_: &Window) -> Vec<Div> {
    Vec::new()
}
