use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Confirm {
    Logout,
    Quit,
}

impl Login {
    pub(crate) fn ask(&mut self, confirm: Confirm, cx: &mut Context<Self>) {
        let d = &mut self.desktop;
        d.account_menu = false;
        d.nav.menu = None;
        d.nav.end_drag();
        d.nav.search.active = false;
        d.confirm = Some(confirm);
        cx.notify();
    }

    pub(crate) fn accept(&mut self, cx: &mut Context<Self>) {
        match self.desktop.confirm.take() {
            Some(Confirm::Logout) => self.logout(cx),
            Some(Confirm::Quit) => cx.quit(),
            None => {}
        }
    }
}

impl Desktop {
    pub fn confirming(&self) -> bool {
        self.confirm.is_some()
    }

    pub fn dismiss_confirm(&mut self, cx: &mut Context<Login>) {
        self.confirm = None;
        cx.notify();
    }

    pub fn confirm_dialog(
        &self,
        t: Theme,
        s: &Strings,
        cx: &Context<Login>,
    ) -> Option<gpui::Stateful<Div>> {
        let (heading, body, accept) = match self.confirm? {
            Confirm::Logout => (s.logout_question, s.logout_details, s.logout),
            Confirm::Quit => (s.quit_question, s.quit_details, s.close_window),
        };
        Some(modal(
            "confirm-modal",
            t,
            heading,
            div().child(body),
            div()
                .flex()
                .gap(px(8.))
                .child(
                    accent_button(t, accept)
                        .id("confirm-accept")
                        .flex_1()
                        .on_click(cx.listener(|a, _, _, cx| a.accept(cx))),
                )
                .child(
                    t.button(s.cancel)
                        .id("confirm-cancel")
                        .flex_1()
                        .on_click(cx.listener(|a, _, _, cx| a.desktop.dismiss_confirm(cx))),
                ),
            Desktop::dismiss_confirm,
            cx,
        ))
    }
}

pub(super) fn accent_button(t: Theme, caption: &'static str) -> Div {
    div()
        .h(px(32.))
        .px(px(14.))
        .border_1()
        .border_color(t.accent)
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(t.accent)
        .text_color(rgb(if t.dark { 0x101010 } else { 0xffffff }))
        .hover(move |d| d.bg(t.accent.opacity(0.88)))
        .child(t.label(caption))
}

pub(super) fn modal(
    id: &'static str,
    t: Theme,
    heading: &str,
    content: Div,
    actions: impl IntoElement,
    dismiss: fn(&mut Desktop, &mut Context<Login>),
    cx: &Context<Login>,
) -> gpui::Stateful<Div> {
    let card = div()
        .id("modal-card")
        .w(px(424_f32.min(t.width - 32.)))
        .rounded(px(8.))
        .shadow_xl()
        .overflow_hidden()
        .border_1()
        .border_color(t.edge)
        .bg(rgb(if t.dark { 0x2b2b2b } else { 0xffffff }))
        .text_color(t.ink)
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .p(px(24.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(26.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading.to_owned()),
                )
                .child(content),
        )
        .child(
            div()
                .p(px(24.))
                .border_t_1()
                .border_color(t.edge)
                .bg(rgb(if t.dark { 0x202020 } else { 0xf3f3f3 }))
                .child(actions),
        );
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000060))
        .on_click(cx.listener(move |a, _, _, cx| dismiss(&mut a.desktop, cx)))
        .child(card)
}
