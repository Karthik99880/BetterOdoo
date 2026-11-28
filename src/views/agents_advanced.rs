use crate::components::{Button, CheckRow, Panel, icon};
use crate::mcp::{self, tools};
use crate::scale::px;
use crate::theme::*;
use gpui::{ClickEvent, Context, FontWeight, IntoElement, Render, Window, div, prelude::*, rgb};

pub struct AgentsAdvanced {
    open: bool,
}

impl AgentsAdvanced {
    pub fn new() -> Self {
        Self { open: false }
    }
}

fn toggle_tool(name: &'static str) {
    mcp::update_config(|c| match c.disabled.iter().position(|d| d == name) {
        Some(i) => {
            c.disabled.remove(i);
        }
        None => c.disabled.push(name.to_string()),
    });
}

impl Render for AgentsAdvanced {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = mcp::config();
        let catalogue = tools::catalogue();
        let writes: Vec<&'static str> = catalogue
            .iter()
            .filter(|t| t.write)
            .map(|t| t.name)
            .collect();
        let open = self.open;
        let allowed = catalogue
            .iter()
            .filter(|t| cfg.tool_enabled(t.name))
            .count();
        Panel::new()
            .child(
                CheckRow::new(
                    "mcp-hide-people",
                    cfg.hide_people,
                    "Hide people’s details from agents",
                    "Names, logins and emails of colleagues and customers are swapped for stable ids like user-3fa91c2b. Agents can still use those ids to ask about the same person.",
                )
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    mcp::update_config(|c| c.hide_people = !c.hide_people);
                    cx.notify()
                })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(18.))
                    .py(px(14.))
                    .border_b_1()
                    .border_color(rgb(ROW_RULE))
                    .child(
                        div()
                            .id("mcp-tools-toggle")
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .cursor_pointer()
                            .child(icon(
                                if open { "chevron-down" } else { "chevron-right" },
                                14.,
                                MUTED,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(TEXT))
                                            .child("Tools agents may call"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgb(MUTED))
                                            .child(format!(
                                                "{allowed} of {} on. Turned-off tools are hidden from agents and refused if called.",
                                                catalogue.len()
                                            )),
                                    ),
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.open = !this.open;
                                cx.notify()
                            })),
                    )
                    .when(open, |d| {
                        d.child(Button::new("mcp-tools-reads", "Reads only").on_click(cx.listener(
                        move |_, _: &ClickEvent, _, cx| {
                            let writes = writes.clone();
                            mcp::update_config(|c| c.disabled = writes.iter().map(|w| w.to_string()).collect());
                            cx.notify()
                        },
                        )))
                        .child(Button::new("mcp-tools-all", "Allow all").on_click(cx.listener(
                            |_, _: &ClickEvent, _, cx| {
                                mcp::update_config(|c| c.disabled.clear());
                                cx.notify()
                            },
                        )))
                    }),
            )
            .children(open.then(|| catalogue).into_iter().flatten().enumerate().map(|(i, t)| {
                let name = t.name;
                CheckRow::new(("mcp-tool", i), cfg.tool_enabled(name), name, t.summary)
                    .badge(if t.write { "Changes data" } else { "Reads only" })
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        toggle_tool(name);
                        cx.notify()
                    }))
            }))
    }
}
