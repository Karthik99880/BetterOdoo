use crate::components::{Button, CheckRow, Field, Panel, Variant};
use crate::input::{InputEvent, TextInput};
use crate::mcp::{self, Status, agents::Agent};
use crate::scale::px;
use crate::theme::*;
use gpui::{
    ClickEvent, ClipboardItem, Context, Entity, FontWeight, IntoElement, Render, SharedString,
    Window, div, prelude::*, rgb,
};
use std::time::Duration;

pub struct Agents {
    host: Entity<TextInput>,
    port: Entity<TextInput>,
    confirm_regenerate: bool,
    agents_open: bool,
    notice: Option<(SharedString, bool)>,
}

impl Agents {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cfg = mcp::config();
        let host = cx.new(|cx| TextInput::new(mcp::DEFAULT_HOST, cx));
        let port = cx.new(|cx| TextInput::new(mcp::DEFAULT_PORT.to_string(), cx));
        host.update(cx, |i, cx| i.set_text(&cfg.host, cx));
        port.update(cx, |i, cx| i.set_text(&cfg.port.to_string(), cx));
        for input in [&host, &port] {
            cx.subscribe_in(input, window, Self::on_input).detach();
        }
        Self {
            host,
            port,
            confirm_regenerate: false,
            agents_open: false,
            notice: None,
        }
    }

    fn on_input(
        &mut self,
        _: &Entity<TextInput>,
        ev: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(ev, InputEvent::Submit) {
            self.apply_address(cx);
        }
    }

    // The listener restarts in the background, so look at the status again shortly.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.confirm_regenerate = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    fn apply_address(&mut self, cx: &mut Context<Self>) {
        let host = self.host.read(cx).text().trim().to_string();
        let port = self.port.read(cx).text().trim().parse::<u16>().ok();
        let valid_host = !host.is_empty() && !host.contains(['/', ' ', '@']);
        let (true, Some(port)) = (valid_host, port.filter(|p| *p >= 1024)) else {
            self.notice = Some((
                "Enter a host or IP (no http://) and a port from 1024 to 65535.".into(),
                true,
            ));
            return cx.notify();
        };
        mcp::update_config(|c| {
            c.host = host;
            c.port = port;
        });
        self.notice = Some(("Address saved.".into(), false));
        self.changed(cx);
    }

    fn copy(&mut self, text: String, note: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notice = Some((note.to_string().into(), false));
        cx.notify();
    }

    fn agent_row(&self, cfg: &mcp::Config, cx: &mut Context<Self>) -> gpui::Div {
        self.row()
            .child(Self::labelled(
                "Your agent",
                "Click an agent to copy the command that adds this server to it.",
                MUTED,
            ))
            .children(Agent::ALL.into_iter().enumerate().map(|(i, agent)| {
                let command = agent.command(cfg);
                Button::new(("mcp-agent", i), agent.label())
                    .icon(agent.icon())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.copy(command.clone(), agent.copied(), cx)
                    }))
            }))
    }

    fn row(&self) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(18.))
            .py(px(14.))
            .border_b_1()
            .border_color(rgb(ROW_RULE))
    }

    fn labelled(title: &'static str, note: impl Into<SharedString>, color: u32) -> gpui::Div {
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
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(color))
                    .child(note.into()),
            )
    }
}

impl Render for Agents {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = mcp::config();
        let (status, status_color) = match mcp::status() {
            Status::Off if cfg.enabled => ("Starting…".to_string(), MUTED),
            Status::Off => ("Off. Nothing can connect.".to_string(), MUTED),
            Status::Listening(addr) => (format!("Listening on {addr}"), SUCCESS),
            Status::Failed(msg) => (msg, DANGER),
        };
        let writes_note = if cfg.writes {
            "On: agents can create and update tasks, complete them, and fill timesheets as you."
        } else {
            "Off: agents can only read. Turn on to let them create and change things."
        };
        let exposed = !cfg.is_loopback();
        let tail = cfg.token.chars().rev().take(4).collect::<String>();
        let tail: String = tail.chars().rev().collect();
        let (token, json) = (cfg.token.clone(), cfg.json_config());
        let open = self.agents_open;
        let agent_row = open.then(|| self.agent_row(&cfg, cx));
        Panel::new()
            .child(
                CheckRow::new("mcp-enabled", cfg.enabled, "Let coding agents connect", status)
                    .note_color(status_color)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        mcp::update_config(|c| c.enabled = !c.enabled);
                        this.changed(cx);
                    })),
            )
            .child(
                CheckRow::new(
                    "mcp-writes",
                    cfg.writes,
                    "Allow agents to make changes",
                    writes_note,
                )
                .note_color(if cfg.writes { DANGER } else { MUTED })
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    mcp::update_config(|c| c.writes = !c.writes);
                    this.changed(cx);
                })),
            )
            .child(
                self.row()
                    .child(Self::labelled(
                        "Address",
                        if exposed {
                            "Not local: anyone who can reach this address and has the token can read and change your Odoo tasks. The connection isn’t encrypted, so put it behind HTTPS first."
                        } else {
                            "Local only: just this computer can connect. Enter another IP or domain to listen elsewhere."
                        },
                        if exposed { DANGER } else { MUTED },
                    ))
                    .child(div().w(px(150.)).child(Field::new(&self.host)))
                    .child(div().w(px(80.)).child(Field::new(&self.port)))
                    .child(Button::new("mcp-apply", "Apply").on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| this.apply_address(cx),
                    ))),
            )
            .child(
                self.row()
                    .child(Self::labelled(
                        "Access token",
                        format!("Agents must send this. Ends in …{tail}"),
                        MUTED,
                    ))
                    .child(Button::new("mcp-copy-token", "Copy token").on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.copy(token.clone(), "Copied the token.", cx),
                    )))
                    .child(
                        Button::new(
                            "mcp-regen",
                            if self.confirm_regenerate {
                                "Confirm, disconnects agents"
                            } else {
                                "Regenerate"
                            },
                        )
                        .variant(Variant::Danger)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            if this.confirm_regenerate {
                                mcp::regenerate_token();
                                this.notice = Some(("New token created. Update your agents.".into(), false));
                                this.changed(cx);
                            } else {
                                this.confirm_regenerate = true;
                                cx.notify();
                            }
                        })),
                    ),
            )
            .child(
                self.row()
                    .child(Self::labelled(
                        "Connect an agent",
                        "Copy a ready-made setup. It includes the token, so don’t share it.",
                        MUTED,
                    ))
                    .child(
                        Button::new("mcp-agent-command", "Agent command")
                            .icon(if open { "chevron-down" } else { "chevron-right" })
                            .variant(Variant::Primary)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.agents_open = !this.agents_open;
                                cx.notify()
                            })),
                    )
                    .child(Button::new("mcp-copy-json", "Copy JSON config").on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.copy(json.clone(), "Copied the JSON config.", cx)
                        }),
                    )),
            )
            .children(agent_row)
            .children(self.notice.clone().map(|(msg, bad)| {
                div()
                    .px(px(18.))
                    .py(px(10.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if bad { DANGER } else { SUCCESS }))
                    .child(msg)
            }))
    }
}
