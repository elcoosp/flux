//! The DevTools pane chrome — the `devtools_pane!` macro that wraps each
//! debugger view in a themed, titled, scrollable surface. (FLUX-088 split:
//! the pane chrome lives apart from the root view's layout and handlers.)
//!
//! Every item path inside the macro body is fully qualified (`gpui::px`,
//! `gpui_component::Icon`, …): a `macro_rules!` body resolves free paths at
//! the *invocation* site, and qualification makes the expansion independent
//! of the caller's imports. The one exception is the
//! `overflow_y_scrollbar()` method call, whose
//! [`gpui_component::scroll::ScrollableElement`] trait must be in scope at
//! the invocation site — the render module imports it for its own layout
//! code, so the requirement is satisfied there.

/// A single DevTools pane: a themed, titled, scrollable surface — a plain
/// `v_flex` with a flush, bold title bar and a vertically scrollable body.
///
/// **Why a macro (not a function):** gpui-component's `Scrollable` keys its
/// `ScrollHandle` by `caller_id()` (the source location of the
/// `overflow_y_scrollbar()` call). If all six panes called a shared `pane()`
/// function, they would share ONE scroll handle — scrolling the VM pane would
/// move the Component Tree pane, and vice-versa. A `macro_rules!` expands each
/// invocation at a DISTINCT source location, so each pane gets its own handle.
///
/// The body is given `flex_1()` so the scroll viewport has a real height and a
/// visible vertical scrollbar renders. The title bar sits flush at the top (no
/// top margin/padding) so adjacent panes never overflow into each other. Each
/// pane also renders a `gpui_component::Icon` (passed as `$icon`) before its
/// title text for quick visual identification.
macro_rules! devtools_pane {
    ($title:expr, $icon:expr, $view:expr, $colors:expr) => {{
        let title: &'static str = $title;
        let icon: gpui_component::IconName = $icon;
        // A plain titled surface: flush title bar (no top margin/padding) +
        // a scrollable body. Deliberately NOT a `GroupBox` — `GroupBox::Normal`
        // injects an internal `gap_4()` that leaves dead space above the title
        // and lets adjacent panes' content overflow across the boundary.
        gpui::div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(
                gpui::div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(gpui::px(34.))
                    .pl(gpui::px(12.))
                    .pr(gpui::px(12.))
                    .border_b_1()
                    .border_color($colors.border)
                    .bg($colors.background.opacity(0.5))
                    .child(
                        gpui::div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(gpui::px(8.))
                            .child(
                                gpui_component::Icon::new(icon)
                                    .size_4()
                                    .text_color($colors.muted_foreground),
                            )
                            .child(
                                gpui::div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color($colors.foreground)
                                    .child(title.to_string()),
                            ),
                    ),
            )
            .child(
                gpui::div()
                    .id(gpui::ElementId::from(title))
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_x_hidden()
                    .overflow_y_scrollbar()
                    .child($view),
            )
            .into_any_element()
    }};
}

pub(crate) use devtools_pane;
