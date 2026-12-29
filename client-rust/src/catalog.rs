use super::*;
use crate::{
    State,
    auth::Session,
    library::{Error, Playlist, TrackSource},
    renewal,
};
use std::{sync::Arc, time::Duration};

pub(super) struct Feed<T> {
    pub items: Arc<Vec<T>>,
    pub error: Option<Error>,
    next: Option<usize>,
    task: Option<gpui::Task<()>>,
}

impl<T> Default for Feed<T> {
    fn default() -> Self {
        Self {
            items: Arc::default(),
            error: None,
            next: Some(0),
            task: None,
        }
    }
}

impl<T: Clone> Feed<T> {
    pub fn loading(&self) -> bool {
        self.task.is_some()
    }

    fn append(&mut self, result: Result<library::Page<T>, Error>) -> bool {
        match result {
            Ok((items, next)) => {
                Arc::make_mut(&mut self.items).extend(items);
                self.next = next;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        self.next.is_some() && self.error.is_none()
    }
}

#[derive(Default)]
pub(super) struct Catalog {
    pub playlists: Feed<Playlist>,
    pub selection: Feed<Track>,
    pub source: TrackSource,
    pub based_on: String,
}

impl Catalog {
    pub fn close_selection(&mut self) {
        // Dropping the task cancels updates from the previously opened collection.
        self.selection = Feed::default();
        self.source = TrackSource::Library;
        self.based_on.clear();
    }
}

impl Desktop {
    pub(super) fn remote_tracks(&self) -> bool {
        self.nav.page != Page::Queue
            && self.catalog.source != TrackSource::Library
            && !(self.nav.tab == Tab::Albums
                && self.catalog.selection.items.is_empty()
                && !self.catalog.selection.loading())
    }

    pub(super) fn current_list<'a>(
        &'a self,
        lib: &'a Library,
    ) -> Option<(&'a Arc<Vec<Track>>, TrackSource)> {
        if self.nav.page == Page::Queue {
            return Some((&self.player.queue.tracks, self.player.queue.source.clone()));
        }
        if self.remote_tracks() {
            return Some((&self.catalog.selection.items, self.catalog.source.clone()));
        }
        lib.tracks
            .as_ref()
            .ok()
            .map(|tracks| (tracks, TrackSource::Library))
    }
}

impl Login {
    pub(super) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let returning = self
            .desktop
            .before_queue
            .as_ref()
            .is_some_and(|n| n.page == page);
        self.desktop.navigate(page);
        if page == Page::ForYou
            && !returning
            && let State::SignedIn(lib) = &self.state
        {
            let current = self.desktop.player.queue.current();
            let seed = current.filter(|t| t.key().is_some()).or_else(|| {
                lib.tracks
                    .as_ref()
                    .ok()?
                    .iter()
                    .find(|t| t.key().is_some() && !t.restricted)
            });
            if let Some(track) = seed
                && let Some((owner, id)) = track.key()
            {
                self.desktop.catalog.based_on = format!("{} · {}", track.artist, track.title);
                self.desktop.catalog.source = TrackSource::Similar(owner, id);
                self.fetch_selection(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn fetch_playlists(&mut self, cx: &mut Context<Self>) {
        self.load_feed(|c| &mut c.playlists, library::playlist_page, |_| {}, cx);
    }

    pub(super) fn fetch_selection(&mut self, cx: &mut Context<Self>) {
        let source = self.desktop.catalog.source.clone();
        self.load_feed(
            |c| &mut c.selection,
            move |client, session, lang, user, offset| {
                library::track_page(client, session, lang, user, &source, offset)
            },
            |desktop| {
                desktop
                    .player
                    .extend_queue(&desktop.catalog.source, &desktop.catalog.selection.items)
            },
            cx,
        );
    }

    fn load_feed<T: Clone + Send + Sync + 'static>(
        &mut self,
        feed: fn(&mut Catalog) -> &mut Feed<T>,
        fetch: impl Fn(
            &reqwest::blocking::Client,
            &Session,
            &str,
            u64,
            usize,
        ) -> Result<library::Page<T>, Error>
        + Clone
        + Send
        + 'static,
        updated: fn(&mut Desktop),
        cx: &mut Context<Self>,
    ) {
        let State::SignedIn(lib) = &self.state else {
            return;
        };
        let target = feed(&mut self.desktop.catalog);
        if target.next.is_none() || target.loading() {
            return;
        }
        let (lang, user, client) = (self.language.code(), lib.user_id, lib.client.clone());
        target.error = None;
        target.task = Some(cx.spawn(async move |view, cx| {
            loop {
                let Ok(Some((session, offset))) = view.update(cx, |this, cx| {
                    let target = feed(&mut this.desktop.catalog);
                    let Some(session) = this.session.current() else {
                        target.error = Some(Error::InvalidToken);
                        target.task = None;
                        cx.notify();
                        return None;
                    };
                    Some((session.clone(), target.next?))
                }) else {
                    break;
                };
                let (fetch, client) = (fetch.clone(), client.clone());
                let result = renewal::execute(
                    session,
                    move |session| fetch(&client, session, lang, user, offset),
                    |updated| {
                        view.update(cx, |this, _| this.remember(updated))
                            .map_err(|_| Error::Unavailable)
                    },
                )
                .await;
                let Ok(true) = view.update(cx, |this, cx| {
                    let target = feed(&mut this.desktop.catalog);
                    let more = target.append(result);
                    if !more {
                        target.task = None;
                    }
                    updated(&mut this.desktop);
                    cx.notify();
                    more
                }) else {
                    break;
                };
                smol::Timer::after(Duration::from_millis(450)).await;
            }
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_pages_resume_without_replacing_the_previous_snapshot() {
        let mut feed = Feed::default();
        assert!(feed.append(Ok((vec![3, 2], Some(2)))));
        let snapshot = feed.items.clone();
        assert!(!feed.append(Err(Error::Timeout)));
        assert_eq!(feed.next, Some(2));
        assert!(!feed.append(Ok((vec![1], None))));
        assert_eq!(*snapshot, [3, 2]);
        assert_eq!(*feed.items, [3, 2, 1]);
        assert_eq!(feed.error, None);
    }

    #[test]
    fn whole_album_uses_its_own_tracks_and_falls_back_to_saved_songs() {
        let mut desktop = Desktop::default();
        desktop.select_tab(Tab::Albums);
        desktop.nav.group = Some(("3/1".into(), "Album".into()));
        desktop.catalog.source = TrackSource::Playlist(library::PlaylistId {
            owner_id: 3,
            id: 1,
            access_key: None,
        });
        let tracks = serde_json::from_str::<Vec<Track>>(
            r#"[
            {"artist":"A","title":"One","album":{"title":"Album","owner_id":3,"id":1}},
            {"artist":"B","title":"Two"}
        ]"#,
        )
        .unwrap();
        desktop.catalog.selection.append(Err(Error::Timeout));
        assert_eq!(desktop.rows(&tracks).len(), 1);
        desktop.catalog.selection.append(Ok((tracks.clone(), None)));
        assert_eq!(desktop.rows(&tracks).len(), 2);
        desktop.toggle_queue();
        desktop.toggle_queue();
        assert_eq!(desktop.collect_rows(&tracks, false).len(), 2);
        desktop.close_group();
        assert_eq!(desktop.rows(&tracks).len(), 1);
        assert!(desktop.catalog.selection.items.is_empty());
    }
}
