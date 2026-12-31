use super::*;
use crate::update::{self, Failure, Release};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
enum Status {
    #[default]
    Idle,
    Checking,
    // Bytes received so far.
    Loading(Arc<AtomicU64>),
    Failed(Failure),
}

#[derive(Default)]
pub(crate) struct Updates {
    release: Option<Release>,
    status: Status,
}

impl Login {
    // At sign-in to Windows the app may start before the network does.
    pub(crate) fn check_updates_at_start(&mut self, cx: &mut Context<Self>) {
        self.check_updates(&[15, 60], cx);
    }

    // The delays in seconds before each repeated attempt.
    fn check_updates(&mut self, retries: &'static [u64], cx: &mut Context<Self>) {
        self.desktop.updates.status = Status::Checking;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let mut found = smol::unblock(update::find).await;
            for delay in retries {
                if found.is_ok() {
                    break;
                }
                smol::Timer::after(Duration::from_secs(*delay)).await;
                found = smol::unblock(update::find).await;
            }
            let _ = view.update(cx, |this, cx| {
                let updates = &mut this.desktop.updates;
                match found {
                    Ok(release) => {
                        updates.release = release;
                        updates.status = Status::Idle;
                    }
                    Err(failure) => updates.status = Status::Failed(failure),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let updates = &mut self.desktop.updates;
        let received = Arc::<AtomicU64>::default();
        updates.status = Status::Loading(received.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            // The found release may have been replaced since the app started.
            let found = smol::unblock(update::find).await;
            let fresh = view.update(cx, |this, cx| {
                let updates = &mut this.desktop.updates;
                match found {
                    Ok(release) => updates.release = release,
                    Err(failure) => {
                        updates.status = Status::Failed(failure);
                        cx.notify();
                        return None;
                    }
                }
                if updates.release.is_none() {
                    updates.status = Status::Idle;
                    cx.notify();
                }
                updates.release.clone()
            });
            let Ok(Some(release)) = fresh else { return };
            let install = smol::unblock(move || {
                let app = update::install(&release, &received)?;
                update::start(&app).map_err(|_| Failure::Restart)
            });
            let progress = async {
                loop {
                    smol::Timer::after(Duration::from_millis(200)).await;
                    let _ = view.update(cx, |_, cx| cx.notify());
                }
            };
            let result = smol::future::or(install, progress).await;
            let _ = view.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(failure) => {
                    this.desktop.updates.status = Status::Failed(failure);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

fn orange(t: Theme) -> Rgba {
    rgb(if t.dark { 0xffa940 } else { 0xc2620a })
}

impl Desktop {
    // The first item of the avatar menu, only when there is something to install.
    pub(super) fn update_item(
        &self,
        t: Theme,
        s: &Strings,
        cx: &Context<Login>,
    ) -> Option<gpui::Stateful<Div>> {
        let release = self.updates.release.as_ref()?;
        let color = orange(t);
        Some(
            div()
                .id("account-update")
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(36.))
                .px(px(14.))
                .rounded(px(4.))
                .cursor_pointer()
                .bg(color.opacity(0.14))
                .hover(move |d| d.bg(color.opacity(0.24)))
                .child(icon("\u{e783}", 16.).text_color(color))
                .child(
                    div()
                        .truncate()
                        .child(format!("{} {}", s.update_available, release.version)),
                )
                .on_click(cx.listener(|a, _, _, cx| {
                    a.show_page(Page::Settings, cx);
                    // The update is the last row of the settings.
                    let scroll = &a.desktop.nav.scroll.handle;
                    scroll.0.borrow().base_handle.scroll_to_bottom();
                })),
        )
    }

    pub(super) fn update_hint(&self, s: &Strings) -> &'static str {
        match (&self.updates.status, &self.updates.release) {
            (Status::Checking, _) => s.update_checking,
            (Status::Loading(_), _) => s.update_loading,
            (Status::Failed(Failure::Network), _) => s.update_network,
            (Status::Failed(Failure::Folder), _) => s.update_folder,
            (Status::Failed(Failure::Damaged), _) => s.update_damaged,
            (Status::Failed(Failure::Restart), _) => s.update_restart,
            (Status::Idle, Some(_)) => s.update_ready,
            (Status::Idle, None) => s.update_latest,
        }
    }

    // The right part of the row in the settings.
    pub(super) fn update_controls(&self, t: Theme, s: &Strings, cx: &Context<Login>) -> Div {
        let versions = match &self.updates.release {
            Some(release) => format!("{} → {}", update::VERSION, release.version),
            None => update::VERSION.to_owned(),
        };
        let controls = div().flex().items_center().gap(px(16.));
        match (&self.updates.status, &self.updates.release) {
            (Status::Checking | Status::Failed(Failure::Restart), _) => controls.child(versions),
            (Status::Loading(received), Some(release)) => {
                let received = received.load(Ordering::Relaxed);
                controls.child(format!("{}%", received * 100 / release.size.max(1)))
            }
            (Status::Failed(Failure::Folder), _) => controls.child(versions).child(
                t.button(s.update_page)
                    .id("update-page")
                    .on_click(|_, _, cx| cx.open_url(update::PAGE)),
            ),
            (_, Some(_)) => controls.child(versions).child(
                dialog::accent_button(t, s.update_install)
                    .id("update-install")
                    .on_click(cx.listener(|a, _, _, cx| a.install_update(cx))),
            ),
            (_, None) => controls.child(versions).child(
                t.button(s.update_check)
                    .id("update-check")
                    .on_click(cx.listener(|a, _, _, cx| a.check_updates(&[], cx))),
            ),
        }
    }
}
