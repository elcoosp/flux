//! The [`DevToolsRoot`] layout — the [`Render`](gpui::Render) impl that draws
//! the title bar (connection badge, theme switch, host picker), the six-pane
//! resizable workspace and the status bar. (FLUX-088 split: the layout lives
//! apart from the root's state/handler module, [`root`](super::root).)

use gpui::{Context, FontWeight, IntoElement, Render, Window, prelude::*, px};
use gpui_component::{
    IconName, Theme, ThemeMode, WindowExt as _,
    badge::Badge,
    notification::Notification,
    resizable::{h_resizable, resizable_panel, v_resizable},
    scroll::ScrollableElement as _,
    status_bar::StatusBar,
    switch::Switch,
};

use crate::state::PaneTarget;

use super::pane::devtools_pane;
use super::root::DevToolsRoot;

impl Render for DevToolsRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // Re-arm a paint only when something actually changed. Continuously
        // requesting an animation frame (every render) forced a 60fps full
        // re-render of every pane, which reset scroll positions to the top each
        // frame. Guarding on data/host change keeps the window live as telemetry
        // arrives without that churn. (macOS still repaints on focus/resize.)
        let len = self.state.timeline_len();
        let host = self.state.host_info();
        let changed = len != self.last_len || host != self.last_host;
        self.last_len = len;
        self.last_host = host.clone();
        if changed {
            window.request_animation_frame();
        }

        let host_label = self.host_label();
        let is_connected = host_label.is_some();

        // Fire a one-shot "host connected" notification when a host attaches
        // (so the developer notices a new device/connection without staring at
        // the status bar). Pushed from the main thread via `WindowExt`, before
        // the immutable `colors` borrow below so `cx` is free to be mutably
        // borrowed here.
        if is_connected && !self.connect_notified {
            self.connect_notified = true;
            let label = host_label.clone().unwrap_or_default();
            window.push_notification(
                Notification::new()
                    .title("Host connected")
                    .content(move |_, _, _| {
                        gpui::div()
                            .child(format!("Live session: {label}"))
                            .into_any_element()
                    }),
                cx,
            );
        }

        // Pre-compute before the Theme borrow takes an immutable &cx.
        let host_picker_el = self.host_picker(cx);

        let colors = cx.global::<Theme>();
        let host_badge = host.as_ref().map(|host| {
            gpui::div()
                .flex()
                .flex_row()
                .gap(px(4.))
                .items_center()
                .mr(px(12.))
                .child(
                    gpui::div()
                        .w(px(10.))
                        .h(px(10.))
                        .rounded(px(999.))
                        .bg(colors.primary),
                )
                .child(
                    gpui::div()
                        .text_xs()
                        .text_color(colors.foreground)
                        .child(host.label()),
                )
        });

        gpui::div()
            .flex()
            .flex_col()
            .size_full()
            .bg(colors.background)
            .text_color(colors.foreground)
            // ── Top bar: gpui-component TitleBar (auto-indents past macOS traffic
            //    lights) with app title + live host identity ──
            .child(
                gpui_component::TitleBar::new().child(
                    gpui::div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .flex_1()
                        .child(
                            gpui::div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    gpui::div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .child("Flux DevTools"),
                                )
                                .child(Badge::new().child(if is_connected {
                                    "connected"
                                } else {
                                    "no host"
                                })),
                        )
                        .child(
                            // Theme switch (light/dark) + a connecting spinner while
                            // no host is attached. Kept in the title bar so it's
                            // always reachable without stealing pane space.
                            gpui::div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    Switch::new("theme-switch")
                                        .checked(colors.mode == ThemeMode::Dark)
                                        .on_click(|checked, window, cx| {
                                            Theme::change(
                                                if *checked {
                                                    ThemeMode::Dark
                                                } else {
                                                    ThemeMode::Light
                                                },
                                                Some(window),
                                                cx,
                                            );
                                        }),
                                )
                                .when(!is_connected, |this| {
                                    this.child(gpui_component::spinner::Spinner::new())
                                }),
                        )
                        .child(host_picker_el)
                        .child(host_badge.unwrap_or_else(|| {
                            gpui::div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .pr(px(12.))
                                .child(
                                    gpui::div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child("awaiting host…"),
                                )
                        })),
                ),
            )
            // ── Body: six resizable panes. Two columns (left: Component Tree /
            //    Logs / Network; right: VM / Signals / Timeline) separated by a
            //    draggable vertical splitter, each column a vertical resizable
            //    stack of three panes. Users can now resize to prioritise what
            //    matters instead of a fixed 3×2 grid. Each pane gets a small
            //    margin so the workspace breathes (gap between panes). Panes can
            //    be hidden via keyboard shortcuts (roadmap §3); hidden panes are
            //    dropped from the layout so the remaining ones reclaim the space. ──
            .child(
                h_resizable("devtools-workspace")
                    .child(
                        resizable_panel().size(px(380.)).child(
                            v_resizable("devtools-left")
                                .when(self.state.is_pane_visible(PaneTarget::Tree), |this| {
                                    this.child(
                                        gpui::div()
                                            .m(px(8.))
                                            .flex_1()
                                            .min_h_0()
                                            .flex_col()
                                            .child(devtools_pane!(
                                                "Component Tree",
                                                IconName::PanelLeft,
                                                self.tree.clone(),
                                                colors
                                            ))
                                            .into_any_element(),
                                    )
                                })
                                .when(self.state.is_pane_visible(PaneTarget::Logs), |this| {
                                    this.child(
                                        gpui::div()
                                            .m(px(8.))
                                            .flex_1()
                                            .min_h_0()
                                            .flex_col()
                                            .child(devtools_pane!(
                                                "Logs",
                                                IconName::Inbox,
                                                self.logs.clone(),
                                                colors
                                            ))
                                            .into_any_element(),
                                    )
                                })
                                .when(self.state.is_pane_visible(PaneTarget::Network), |this| {
                                    this.child(
                                        gpui::div()
                                            .m(px(8.))
                                            .flex_1()
                                            .min_h_0()
                                            .flex_col()
                                            .child(devtools_pane!(
                                                "Network",
                                                IconName::ExternalLink,
                                                self.net.clone(),
                                                colors
                                            ))
                                            .into_any_element(),
                                    )
                                }),
                        ),
                    )
                    .child(
                        resizable_panel().child(
                            v_resizable("devtools-right")
                                .when(self.state.is_pane_visible(PaneTarget::Vm), |this| {
                                    this.child(
                                        gpui::div()
                                            .m(px(8.))
                                            .flex_1()
                                            .min_h_0()
                                            .flex_col()
                                            .child(devtools_pane!(
                                                "VM Inspector",
                                                IconName::Inspector,
                                                self.vm.clone(),
                                                colors
                                            ))
                                            .into_any_element(),
                                    )
                                })
                                .when(self.state.is_pane_visible(PaneTarget::Signals), |this| {
                                    this.child(
                                        gpui::div()
                                            .m(px(8.))
                                            .flex_1()
                                            .min_h_0()
                                            .flex_col()
                                            .child(devtools_pane!(
                                                "Signals",
                                                IconName::ChevronsUpDown,
                                                self.signals.clone(),
                                                colors
                                            ))
                                            .into_any_element(),
                                    )
                                })
                                .when(self.state.is_pane_visible(PaneTarget::Timeline), |this| {
                                    this.child(
                                        gpui::div()
                                            .m(px(8.))
                                            .flex_1()
                                            .min_h_0()
                                            .flex_col()
                                            .child(devtools_pane!(
                                                "Timeline",
                                                IconName::Calendar,
                                                self.timeline.clone(),
                                                colors
                                            ))
                                            .into_any_element(),
                                    )
                                }),
                        ),
                    ),
            )
            // ── Bottom status bar ──
            .child(
                StatusBar::new()
                    .left(gpui::div().text_xs().child(format!(
                        "host: {}",
                        host_label.unwrap_or_else(|| "—".into())
                    )))
                    .right(gpui::div().text_xs().child(format!("events: {len}"))),
            )
    }
}
