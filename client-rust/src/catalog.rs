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
    // A playing list may still have pages in flight after its view was closed.
    pub playing: Option<(TrackSource, Feed<Track>)>,
}

impl Catalog {
    pub fn close_selection(&mut self, queue: &crate::queue::Queue) {
        let old = std::mem::take(&mut self.selection);
        let source = std::mem::take(&mut self.source);
        if old.loading() && queue.follows(&source) {
            self.playing = Some((source, old));
        }
        self.based_on.clear();
    }

    fn feed_for(&mut self, source: &TrackSource) -> Option<&mut Feed<Track>> {
        if *source == self.source {
            return Some(&mut self.selection);
        }
        self.playing
            .as_mut()
            .filter(|(id, _)| id == source)
            .map(|(_, feed)| feed)
    }
}

impl Desktop {
    fn open_search(&mut self) -> bool {
        let query = self.nav.search.text.trim().to_owned();
        if !self.nav.search.active || query.is_empty() {
            return false;
        }
        let mut search = std::mem::take(&mut self.nav.search);
        search.active = false;
        search.selecting = false;
        // The queue may have been opened from an older search. Do not return to it.
        self.before_queue = None;
        self.navigate(Page::Search);
        self.nav.search = search;
        self.catalog.based_on = query.clone();
        self.catalog.source = TrackSource::Search(query);
        true
    }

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
        if self.nav.page == Page::Queue && self.player.queue.current().is_some() {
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

    // Typing filters the open page. Enter searches all of VK from any page.
    pub(crate) fn search_vk(&mut self, cx: &mut Context<Self>) {
        if self.desktop.open_search() {
            self.fetch_selection(cx);
        }
    }

    pub(super) fn fetch_playlists(&mut self, cx: &mut Context<Self>) {
        self.load_feed(
            |c| Some(&mut c.playlists),
            library::playlist_page,
            |_, _| false,
            cx,
        );
    }

    pub(super) fn fetch_selection(&mut self, cx: &mut Context<Self>) {
        let catalog = &mut self.desktop.catalog;
        if let Some((_, feed)) = catalog.playing.take_if(|(key, _)| *key == catalog.source) {
            catalog.selection = feed;
        }
        let source = catalog.source.clone();
        let target = source.clone();
        let origin = source.clone();
        self.load_feed(
            move |c| c.feed_for(&target),
            move |client, session, lang, user, offset| {
                library::track_page(client, session, lang, user, &source, offset)
            },
            move |player, items| player.extend_queue(&origin, items),
            cx,
        );
    }

    fn load_feed<T: Clone + Send + Sync + 'static>(
        &mut self,
        feed: impl Fn(&mut Catalog) -> Option<&mut Feed<T>> + 'static,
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
        resume_queue: impl Fn(&mut crate::player::Player, &Arc<Vec<T>>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) {
        let State::SignedIn(lib) = &self.state else {
            return;
        };
        let Some(target) = feed(&mut self.desktop.catalog) else {
            return;
        };
        if target.next.is_none() || target.loading() {
            return;
        }
        let (lang, user, client) = (self.language.code(), lib.user_id, lib.client.clone());
        target.error = None;
        target.task = Some(cx.spawn(async move |view, cx| {
            loop {
                let Ok(Some((session, offset))) = view.update(cx, |this, cx| {
                    let target = feed(&mut this.desktop.catalog)?;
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
                        view.update(cx, |this, cx| this.remember(updated, cx))
                            .map_err(|_| Error::Unavailable)
                    },
                )
                .await;
                let Ok(true) = view.update(cx, |this, cx| {
                    let Some(target) = feed(&mut this.desktop.catalog) else {
                        return false;
                    };
                    let more = target.append(result);
                    if !more {
                        target.task = None;
                    }
                    if resume_queue(&mut this.desktop.player, &target.items) {
                        this.play_current(crate::player::PlayFrom::Next, cx);
                    }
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
    fn a_pending_page_follows_its_playing_queue_after_navigation() {
        let mut d = Desktop::default();
        let source = TrackSource::Similar(-1, 7);
        let track: Track = serde_json::from_str(r#"{"artist":"A","title":"One"}"#).unwrap();
        d.catalog.source = source.clone();
        d.catalog
            .selection
            .append(Ok((vec![track.clone()], Some(1))));
        d.catalog.selection.task = Some(gpui::Task::ready(()));
        d.player.queue.start(
            d.catalog.selection.items.clone(),
            source.clone(),
            vec![0],
            Some(0),
            true,
        );
        d.navigate(Page::Profile);
        d.catalog.source = TrackSource::Similar(-1, 8);
        let feed = d.catalog.feed_for(&source).unwrap();
        feed.append(Ok((vec![track], None)));
        d.player.extend_queue(&source, &feed.items);
        assert_eq!(d.player.queue.order, [0, 1]);
        assert!(d.catalog.selection.items.is_empty());
        d.reset();
        assert!(d.catalog.feed_for(&source).is_none());
    }

    #[test]
    fn enter_opens_vk_results_from_any_page_and_replaces_older_ones() {
        let mut d = Desktop::default();
        assert!(!d.open_search());
        for page in [Page::Music, Page::Settings, Page::Search, Page::Queue] {
            d.navigate(page);
            let query = format!("query {}", page as usize);
            d.nav.search.text = format!(" {query} ");
            assert!(!d.open_search());
            d.nav.search.active = true;
            assert!(d.open_search());
            assert!(d.nav.page == Page::Search && d.before_queue.is_none());
            assert!(d.catalog.source == TrackSource::Search(query) && d.remote_tracks());
            assert!(!d.nav.search.active && d.nav.search.text.starts_with(" query"));
        }
        let shown = d.catalog.source.clone();
        d.toggle_queue();
        d.toggle_queue();
        assert!(d.nav.page == Page::Search && d.catalog.source == shown);
        d.navigate(Page::Music);
        assert!(d.catalog.source == TrackSource::Library && d.nav.search.text.is_empty());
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
