use crate::{
    Login, State,
    audio::{self, Action, Engine, Event},
    library::{self, Track},
    media_cache::{self, Location, Source},
    queue::Queue,
    renewal,
};
use gpui::{Context, Task};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use windows::Media::MediaPlaybackStatus;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Finished,
    Unavailable(Failure),
    DeviceError,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    NoSource,
    Restricted,
    Request(library::Error),
    Windows(i32),
}

enum Attempt {
    Disk,
    Link(Source),
    Refresh,
}

pub struct Player {
    pub queue: Queue,
    pub phase: Phase,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub unmuted: f64,
    want_play: bool,
    engine: Option<Engine>,
    events: Option<Task<()>>,
    clock: Option<Task<()>>,
    loading: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    generation: u64,
    attempts: VecDeque<Attempt>,
    page: Arc<Vec<Track>>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            queue: Queue::default(),
            phase: Phase::Idle,
            position: 0.,
            duration: 0.,
            volume: 0.75,
            unmuted: 0.75,
            want_play: false,
            engine: None,
            events: None,
            clock: None,
            loading: None,
            cancel: Arc::default(),
            generation: 0,
            attempts: VecDeque::new(),
            page: Arc::default(),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Player {
    pub fn large_artwork(&self) -> Option<&str> {
        let track = self.queue.current()?;
        let refreshed = matching_track(&self.page, track);
        refreshed
            .and_then(|t| t.large_thumb.as_deref())
            .or(track.large_thumb.as_deref())
            .or_else(|| refreshed.and_then(Track::artwork))
            .or_else(|| track.artwork())
    }

    fn ensure_engine(&mut self, cx: &mut Context<Login>) -> windows::core::Result<()> {
        if self.engine.is_some() {
            return Ok(());
        }
        let (tx, rx) = async_channel::unbounded();
        self.engine = Some(Engine::new(tx, self.volume)?);
        self.events = Some(cx.spawn(async move |view, cx| {
            while let Ok(event) = rx.recv().await {
                if view
                    .update(cx, |this, cx| this.player_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        Ok(())
    }

    fn cancel_attempt(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.loading = None;
        self.clock = None;
        self.generation += 1;
        if let Some(engine) = &mut self.engine {
            engine.reset();
        }
    }

    fn sync(&self) {
        let Some(engine) = &self.engine else { return };
        let status = match self.phase {
            Phase::Playing => MediaPlaybackStatus::Playing,
            Phase::Paused => MediaPlaybackStatus::Paused,
            Phase::Loading => MediaPlaybackStatus::Changing,
            _ => MediaPlaybackStatus::Stopped,
        };
        engine.status(status, self.queue.has_next(), self.queue.shuffled);
        let _ = engine.timeline(self.position, self.duration);
    }

    pub fn extend_queue(&mut self, source: &library::TrackSource, tracks: &Arc<Vec<Track>>) {
        let next = self.queue.has_next();
        self.queue.extend(source, tracks);
        if !next && self.queue.has_next() {
            self.sync();
        }
    }

    fn begin(&mut self) {
        let track = self.queue.current().unwrap();
        self.position = 0.;
        self.duration = track.duration.unwrap_or(0) as f64;
        self.phase = Phase::Loading;
        self.want_play = true;
        self.attempts.clear();
        self.attempts.push_back(Attempt::Disk);
        // A refreshed page can offer fewer formats than the original list.
        let fresh = matching_track(&self.page, track).map_or(&[][..], |t| t.sources.as_slice());
        self.attempts.extend(
            fresh
                .iter()
                .chain(track.sources.iter().filter(|s| !fresh.contains(s)))
                .cloned()
                .map(Attempt::Link),
        );
        if track.key().is_some() {
            self.attempts.push_back(Attempt::Refresh);
        }
        if let Some(engine) = &self.engine {
            let _ = engine.metadata(track);
        }
        self.sync();
    }

    fn set_playing(&mut self, play: bool, cx: &mut Context<Login>) {
        self.want_play = play;
        let Some(engine) = &self.engine else { return };
        if self.phase == Phase::Loading {
            return;
        }
        self.clock = None;
        if (if play { engine.play() } else { engine.pause() }).is_err() {
            self.phase = Phase::DeviceError;
            self.want_play = false;
        } else if play {
            self.phase = Phase::Playing;
            self.clock = Some(cx.spawn(async move |view, cx| {
                loop {
                    smol::Timer::after(Duration::from_millis(250)).await;
                    if view
                        .update(cx, |this, cx| {
                            let player = &mut this.desktop.player;
                            if let Some(engine) = &player.engine
                                && let Some(pos) = engine.position()
                            {
                                let previous = player.position;
                                player.position = pos;
                                player.duration = engine.duration().unwrap_or(player.duration);
                                if previous as u64 != pos as u64 {
                                    let _ = engine.timeline(pos, player.duration);
                                }
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        } else {
            self.phase = Phase::Paused;
            self.position = engine.position().unwrap_or(self.position);
        }
        self.sync();
    }

    fn stop(&mut self, phase: Phase) {
        self.cancel_attempt();
        self.want_play = false;
        self.position = 0.;
        self.phase = phase;
        self.attempts.clear();
        self.sync();
    }

    pub fn playing(&self) -> bool {
        self.phase == Phase::Playing || (self.phase == Phase::Loading && self.want_play)
    }

    fn seek(&mut self, seconds: f64) {
        let seconds = seconds.clamp(0., self.duration);
        if matches!(self.phase, Phase::Playing | Phase::Paused)
            && self
                .engine
                .as_ref()
                .is_some_and(|engine| engine.seek(seconds))
        {
            self.position = seconds;
            self.sync();
        }
    }
}

fn matching_track<'a>(page: &'a [Track], track: &Track) -> Option<&'a Track> {
    let key = track.key()?;
    page.iter()
        .filter(|t| t.key() == Some(key))
        .max_by_key(|t| !t.sources.is_empty())
}

impl Login {
    pub fn play_current(&mut self, cx: &mut Context<Self>) {
        let player = &mut self.desktop.player;
        if player.queue.current().is_none() {
            return;
        }
        if player.ensure_engine(cx).is_err() {
            player.phase = Phase::DeviceError;
            cx.notify();
            return;
        }
        player.begin();
        self.desktop.cancel_seek();
        self.desktop.reveal_queue_track();
        self.sync_player_cover(cx);
        self.attempt_source(Failure::NoSource, cx);
    }

    pub fn sync_player_cover(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self
            .desktop
            .player
            .queue
            .current()
            .and_then(Track::artwork)
            .map(str::to_owned)
        else {
            return;
        };
        cx.spawn(async move |view, cx| {
            let address = url.clone();
            let Some(path) = smol::unblock(move || media_cache::cover_file(&address)).await else {
                return;
            };
            let Ok(image) = audio::thumbnail(&path).await else {
                return;
            };
            let _ = view.update(cx, |this, _| {
                let player = &this.desktop.player;
                if player.queue.current().and_then(Track::artwork) == Some(&url)
                    && let Some(engine) = &player.engine
                {
                    let _ = engine.cover(&image);
                }
            });
        })
        .detach();
    }

    fn attempt_source(&mut self, previous: Failure, cx: &mut Context<Self>) {
        let p = &mut self.desktop.player;
        p.cancel_attempt();
        let (Some(attempt), State::SignedIn(lib)) = (p.attempts.pop_front(), &self.state) else {
            p.stop(Phase::Unavailable(previous));
            cx.notify();
            return;
        };
        let generation = p.generation;
        p.phase = Phase::Loading;
        p.cancel = Arc::default();
        let cancel = p.cancel.clone();
        let account = lib.user_id;
        let track = p.queue.current().unwrap().clone();
        let index = p.queue.order[p.queue.cursor];
        let client = lib.client.clone();
        let refresh = if matches!(attempt, Attempt::Refresh) {
            let offset = index.saturating_sub(library::PAGE_SIZE / 2);
            self.session.current().cloned().map(|session| {
                (
                    session,
                    lib.page_request(self.language.code(), p.queue.source.clone(), offset),
                )
            })
        } else {
            None
        };
        p.loading = Some(cx.spawn(async move |view, cx| {
            if let Some((session, fetch)) = refresh {
                let page = renewal::execute(session, fetch, |updated| {
                    view.update(cx, |this, _| this.remember(updated))
                        .map_err(|_| library::Error::Unavailable)
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    let p = &mut this.desktop.player;
                    if p.generation != generation {
                        return;
                    }
                    match page {
                        Ok(page) => {
                            let mut reason = previous;
                            if let Some(fresh) = matching_track(&page, &track) {
                                if fresh.restricted {
                                    reason = Failure::Restricted;
                                }
                                p.attempts
                                    .extend(fresh.sources.iter().cloned().map(Attempt::Link));
                                p.page = page;
                            }
                            this.attempt_source(reason, cx);
                        }
                        Err(error) => this.attempt_source(Failure::Request(error), cx),
                    }
                });
                return;
            }
            let location = smol::unblock(move || match attempt {
                Attempt::Disk => media_cache::track_file(account, &track)
                    .map(Location::File)
                    .ok_or(previous),
                Attempt::Link(source) => {
                    media_cache::open(&client, account, &track, &source, &cancel)
                        .map_err(Failure::Request)
                }
                Attempt::Refresh => Err(previous),
            })
            .await;
            let source = match location {
                Ok(loc) => {
                    smol::future::or(
                        async {
                            audio::source(&loc)
                                .await
                                .map_err(|e| Failure::Windows(e.code().0))
                        },
                        async {
                            smol::Timer::after(Duration::from_secs(30)).await;
                            Err(Failure::Request(library::Error::Timeout))
                        },
                    )
                    .await
                }
                Err(reason) => Err(reason),
            };
            let Ok(true) = view.update(cx, |this, cx| {
                let p = &mut this.desktop.player;
                if p.generation != generation {
                    return false;
                }
                let Some(engine) = &mut p.engine else {
                    return false;
                };
                match source.and_then(|source| {
                    engine
                        .open(&source, generation)
                        .map_err(|e| Failure::Windows(e.code().0))
                }) {
                    Ok(()) => true,
                    Err(reason) => {
                        this.attempt_source(reason, cx);
                        false
                    }
                }
            }) else {
                return;
            };
            // A stalled native manifest must not leave the controls in Loading forever.
            smol::Timer::after(Duration::from_secs(30)).await;
            let _ = view.update(cx, |this, cx| {
                if this.desktop.player.generation == generation
                    && this.desktop.player.phase == Phase::Loading
                {
                    this.attempt_source(Failure::Request(library::Error::Timeout), cx);
                }
            });
        }));
        cx.notify();
    }

    fn player_event(&mut self, event: Event, cx: &mut Context<Self>) {
        let p = &mut self.desktop.player;
        match event {
            Event::Command(action) => self.control(action, cx),
            Event::Opened(g) if g == p.generation && p.phase == Phase::Loading => {
                p.loading = None;
                p.duration = p
                    .engine
                    .as_ref()
                    .and_then(Engine::duration)
                    .unwrap_or(p.duration);
                p.phase = Phase::Paused;
                p.set_playing(p.want_play, cx);
            }
            Event::Ended(g) if g == p.generation => {
                if p.queue.has_next() {
                    p.queue.cursor += 1;
                    self.play_current(cx);
                } else {
                    p.stop(Phase::Finished);
                }
            }
            Event::Failed(g, code) if g == p.generation => {
                self.attempt_source(Failure::Windows(code), cx)
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn control(&mut self, action: Action, cx: &mut Context<Self>) {
        let p = &mut self.desktop.player;
        match action {
            Action::Toggle | Action::Play if p.queue.current().is_none() => self.play_first(cx),
            Action::Toggle | Action::Play | Action::Pause => {
                let play = action == Action::Play || (action == Action::Toggle && !p.playing());
                if matches!(p.phase, Phase::Loading | Phase::Playing | Phase::Paused) {
                    p.set_playing(play, cx);
                } else if play {
                    self.play_current(cx);
                }
            }
            Action::Stop => p.stop(Phase::Finished),
            Action::Next if p.queue.has_next() => {
                p.queue.cursor += 1;
                self.play_current(cx);
            }
            Action::Previous if p.queue.current().is_some() => {
                if p.position > 3. || p.queue.cursor == 0 {
                    if matches!(p.phase, Phase::Playing | Phase::Paused) {
                        p.seek(0.);
                    } else {
                        self.play_current(cx);
                    }
                } else {
                    p.queue.cursor -= 1;
                    self.play_current(cx);
                }
            }
            Action::Shuffle(on) => {
                p.queue.shuffle(on);
                p.sync();
                self.desktop.reveal_queue_track();
            }
            Action::Volume(volume) => {
                p.volume = volume.clamp(0., 1.);
                if p.volume > 0. {
                    p.unmuted = p.volume;
                }
                if let Some(e) = &p.engine {
                    let _ = e.volume(p.volume);
                }
            }
            Action::Seek(position) => p.seek(position),
            _ => return,
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_refresh_matches_owner_and_track_not_title_or_position() {
        let page: Vec<Track> = serde_json::from_str(
            r#"[
            {"owner_id":4,"id":7,"artist":"A","title":"B"},
            {"owner_id":5,"id":8,"artist":"A","title":"B"},
            {"owner_id":5,"id":7,"artist":"A","title":"Updated"}
        ]"#,
        )
        .unwrap();
        let mut track = page[0].clone();
        track.owner_id = Some(5);
        assert_eq!(matching_track(&page, &track).unwrap().title, "Updated");
        assert!(matching_track(&page[..2], &track).is_none());
        track.owner_id = None;
        assert!(matching_track(&page, &track).is_none());
    }

    #[test]
    fn a_refreshed_page_does_not_hide_the_tracks_other_sources() {
        let mut track: Track =
            serde_json::from_str(r#"{"owner_id":4,"id":7,"artist":"A","title":"B"}"#).unwrap();
        track.sources = media_cache::sources(&serde_json::json!({
            "url":"https://cdn.vk.com/a.mp3",
            "audio_streams":[{"type":"hls_ts","url":"https://cdn.vk.com/a.m3u8"}]
        }));
        let mut other = track.clone();
        other.sources.truncate(1);
        let mut p = Player::default();
        p.queue.start(
            Arc::new(vec![track]),
            library::TrackSource::Library,
            vec![0],
            Some(0),
            true,
        );
        p.page = Arc::new(vec![other]);
        p.begin();
        assert!(matches!(
            p.attempts.make_contiguous(),
            [
                Attempt::Disk,
                Attempt::Link(_),
                Attempt::Link(_),
                Attempt::Refresh
            ]
        ));
    }

    #[test]
    fn sqlite_track_tries_disk_then_refresh_and_reuses_resolved_page() {
        let track: Track =
            serde_json::from_str(r#"{"owner_id":4,"id":7,"artist":"A","title":"B"}"#).unwrap();
        let mut p = Player::default();
        p.queue.start(
            Arc::new(vec![track.clone()]),
            library::TrackSource::Library,
            vec![0],
            Some(0),
            true,
        );
        p.begin();
        assert!(matches!(
            p.attempts.make_contiguous(),
            [Attempt::Disk, Attempt::Refresh]
        ));
        let mut fresh = track;
        fresh.sources =
            media_cache::sources(&serde_json::json!({"url":"https://example.vk.com/song.mp3"}));
        p.page = Arc::new(vec![fresh]);
        p.begin();
        assert!(matches!(
            p.attempts.make_contiguous(),
            [Attempt::Disk, Attempt::Link(_), Attempt::Refresh]
        ));
        let cancel = p.cancel.clone();
        let generation = p.generation;
        p.stop(Phase::Finished);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(p.generation > generation && p.attempts.is_empty() && !p.playing());
    }
}
