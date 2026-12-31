use super::*;
use crate::{State, library::Change, renewal};
use std::collections::HashMap;

type Key = (i64, i64);

// Requests in flight by the original track, with the state they lead to.
#[derive(Default)]
pub(super) struct Likes {
    pending: HashMap<Key, bool>,
    error: Option<(Key, library::Error)>,
}

impl Login {
    // VK has no separate mark for tracks. A liked track is one kept in "My music".
    fn toggle_like(&mut self, cx: &mut Context<Self>) {
        let State::SignedIn(lib) = &self.state else {
            return;
        };
        let Some(track) = self.desktop.player.queue.current().cloned() else {
            return;
        };
        let (Some(origin), Some(session)) = (track.origin(), self.session.current().cloned())
        else {
            return;
        };
        // Editing a partly loaded list would shift the offsets of its next pages.
        if lib.next.is_some() || lib.tracks.is_err() {
            return;
        }
        let likes = &mut self.desktop.likes;
        if likes.pending.contains_key(&origin) {
            return;
        }
        let change = lib.toggle(&track, origin);
        likes
            .pending
            .insert(origin, !matches!(change, Change::Remove(_)));
        likes.error = None;
        let (client, user, lang) = (lib.client.clone(), lib.user_id, self.language.code());
        cx.spawn(async move |view, cx| {
            let copy = track.clone();
            let result = renewal::execute(
                session,
                move |session| library::change(&client, session, lang, user, change, &copy),
                |updated| {
                    view.update(cx, |this, cx| this.remember(updated, cx))
                        .map_err(|_| library::Error::Unavailable)
                },
            )
            .await;
            let Ok(true) = view.update(cx, |this, cx| {
                let State::SignedIn(lib) = &mut this.state else {
                    this.desktop.likes.pending.remove(&origin);
                    return false;
                };
                if lib.user_id != user {
                    return false;
                }
                let likes = &mut this.desktop.likes;
                // Without the ID of the copy the like stays shown as is. Another click
                // would add the track twice.
                if !matches!(result, Ok(None)) {
                    likes.pending.remove(&origin);
                }
                let failed = match result {
                    Ok(None) => false,
                    Ok(Some(id)) => {
                        lib.apply(change, id, &track);
                        Self::save_library(lib, cx);
                        false
                    }
                    Err(error) => {
                        likes.error = Some((origin, error));
                        true
                    }
                };
                cx.notify();
                failed
            }) else {
                return;
            };
            smol::Timer::after(Duration::from_secs(5)).await;
            let _ = view.update(cx, |this, cx| {
                let error = &mut this.desktop.likes.error;
                if error.take_if(|(key, _)| *key == origin).is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Desktop {
    pub(super) fn like_button(
        &self,
        lib: &Library,
        t: Theme,
        cx: &Context<Login>,
    ) -> Option<gpui::Stateful<Div>> {
        let track = self.player.queue.current()?;
        let pending = self.likes.pending.get(&track.origin()?).copied();
        let liked = pending.unwrap_or_else(|| lib.saved(track).is_some());
        let ready = lib.next.is_none() && lib.tracks.is_ok();
        let glyph = if liked { "\u{eb52}" } else { "\u{eb51}" };
        Some(
            player_ui::button("like", glyph, t, ready, liked).on_click(cx.listener(
                |a, _, _, cx| {
                    // The cover and the title around it open the full-screen player.
                    cx.stop_propagation();
                    a.toggle_like(cx);
                },
            )),
        )
    }

    pub(super) fn like_error(&self, track: &Track, s: &Strings) -> Option<String> {
        let (key, error) = self.likes.error?;
        (track.origin() == Some(key)).then(|| {
            let reason = match error {
                library::Error::Vk(code) => format!("VK {code}"),
                library::Error::InvalidToken => "VK 5".into(),
                library::Error::ExpiredToken => "VK 1117".into(),
                library::Error::Http(code) => format!("HTTP {code}"),
                library::Error::InvalidResponse => "JSON".into(),
                library::Error::Timeout => "timeout".into(),
                library::Error::Unavailable => "offline".into(),
            };
            format!("{} ({reason})", s.like_error)
        })
    }
}
