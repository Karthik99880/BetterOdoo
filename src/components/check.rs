use super::{OnClick, icon};
use crate::scale::px;
use crate::theme::*;
use gpui::{
    App, ClickEvent, ElementId, FontWeight, IntoElement, RenderOnce, SharedString, Window, div,
    prelude::*, rgb,
};

#[derive(IntoElement)]
pub struct Checkbox {
    on: bool,
}

impl Checkbox {
    pub fn new(on: bool) -> Self {
        Self { on }
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex_none()
            .size(px(18.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .when(self.on, |d| {
                d.bg(rgb(CHECK)).child(icon("check", 12., 0xffffff))
            })
            .when(!self.on, |d| {
                d.border_1().border_color(rgb(BORDER_STRONG)).bg(rgb(PAGE))
            })
    }
}

#[derive(IntoElement)]
pub struct Radio {
    on: bool,
}

impl Radio {
    pub fn new(on: bool) -> Self {
        Self { on }
    }
}

impl RenderOnce for Radio {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let colour = if self.on { PURPLE.fg } else { MUTED };
        div()
            .flex_none()
            .size(px(16.))
            .rounded_full()
            .border_1()
            .border_color(rgb(colour))
            .flex()
            .items_center()
            .justify_center()
            .when(self.on, |d| {
                d.child(div().size(px(8.)).rounded_full().bg(rgb(colour)))
            })
    }
}

#[derive(IntoElement)]
pub struct CheckRow {
    id: ElementId,
    on: bool,
    title: SharedString,
    note: SharedString,
    note_color: u32,
    badge: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl CheckRow {
    pub fn new(
        id: impl Into<ElementId>,
        on: bool,
        title: impl Into<SharedString>,
        note: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            on,
            title: title.into(),
            note: note.into(),
            note_color: MUTED,
            badge: None,
            on_click: None,
        }
    }

    pub fn note_color(mut self, color: u32) -> Self {
        self.note_color = color;
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for CheckRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let click = self.on_click;
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(18.))
            .py(px(14.))
            .border_b_1()
            .border_color(rgb(ROW_RULE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(Checkbox::new(self.on))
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
                            .child(self.title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(self.note_color))
                            .child(self.note),
                    ),
            )
            .children(self.badge.map(|b| {
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(b)
            }))
            .when_some(click, |d, f| {
                d.on_click(move |ev, window, cx| f(ev, window, cx))
            })
    }
}
