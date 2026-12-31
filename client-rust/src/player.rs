#[cfg(any(windows, test))]
use crate::media_cache;
use crate::{
    Login,
    library::{self, Track, matching_track},
    media_cache::Source,
    queue::Queue,
};
#[cfg(windows)]
use crate::{
    State,
    audio::{self, Engine, Event},
    audio_bands::BANDS,
    cache,
    download::Download,
    loudness::{self, Loudness},
    media_cache::Location,
    renewal,
};
use gpui::{Context, Task};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[cfg(windows)]
use std::{path::PathBuf, time::Duration};
#[cfg(windows)]
use windows::Media::MediaPlaybackStatus;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    #[cfg(windows)]
    Play,
    #[cfg(windows)]
    Pause,
    Toggle,
    #[cfg(windows)]
    Stop,
    Previous,
    Next,
    Seek(f64),
    Shuffle(bool),
    Volume(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "No macOS audio engine yet")
)]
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
#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "No macOS audio engine yet")
)]
pub enum Failure {
    NoSource,
    Request(library::Error),
    #[cfg(windows)]
    Windows(i32),
    #[cfg(target_os = "macos")]
    NoEngine,
}

#[derive(Clone, Copy, PartialEq)]
pub enum PlayFrom {
    Click,
    Previous,
    Next,
}

#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "No macOS audio engine yet")
)]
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
    pub origin: PlayFrom,
    #[cfg(windows)]
    engine: Option<Engine>,
    #[cfg(windows)]
    events: Option<Task<()>>,
    clock: Option<Task<()>>,
    loading: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    generation: u64,
    attempts: VecDeque<Attempt>,
    page: Arc<Vec<Track>>,
    // Where to continue after the audio device changes.
    #[cfg(windows)]
    resume: f64,
    #[cfg(windows)]
    file: Option<PathBuf>,
    // The current track while its file is still arriving.
    #[cfg(windows)]
    download: Option<Arc<Download>>,
    #[cfg(windows)]
    feeding: Option<Task<()>>,
    // Playback waits for the network. The phase stays as the user left it.
    pub buffering: bool,
    // Where to continue after the wait. Windows blocks on a seek to a missing part.
    #[cfg(windows)]
    target: Option<f64>,
    // Where the last download broke, to give up on the second failure there.
    #[cfg(windows)]
    broken: Option<f64>,
    // The downloaded part of the timeline, from 0 to 1.
    pub loaded: f64,
    #[cfg(windows)]
    loudness: Option<Loudness>,
    #[cfg(windows)]
    measuring: Option<Task<()>>,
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
            origin: PlayFrom::Next,
            #[cfg(windows)]
            engine: None,
            #[cfg(windows)]
            events: None,
            clock: None,
            loading: None,
            cancel: Arc::default(),
            generation: 0,
            attempts: VecDeque::new(),
            page: Arc::default(),
            #[cfg(windows)]
            resume: 0.,
            #[cfg(windows)]
            file: None,
            #[cfg(windows)]
            download: None,
            #[cfg(windows)]
            feeding: None,
            buffering: false,
            #[cfg(windows)]
            target: None,
            #[cfg(windows)]
            broken: None,
            loaded: 0.,
            #[cfg(windows)]
            loudness: None,
            #[cfg(windows)]
            measuring: None,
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
        let refreshed = matching_track(&self.page, track.key());
        refreshed
            .and_then(|t| t.large_thumb.as_deref())
            .or(track.large_thumb.as_deref())
            .or_else(|| refreshed.and_then(Track::artwork))
            .or_else(|| track.artwork())
    }

    // False for a stream, which goes past the equalizer.
    #[cfg(windows)]
    pub fn plays_file(&self) -> bool {
        self.file.is_some() || self.download.is_some()
    }

    // Pause before the sound catches up with the download and go on once there is enough.
    #[cfg(windows)]
    fn feed(&mut self) {
        let Some(download) = &self.download else {
            return;
        };
        self.loaded = download.loaded();
        let Some(engine) = &self.engine else { return };
        let position = self.target.or_else(|| engine.position()).unwrap_or(0.);
        let ahead = download.playable() * self.duration - position;
        if self.buffering && (ahead > 3. || download.playable().is_infinite()) {
            self.buffering = false;
            if let Some(target) = self.target.take() {
                engine.seek(target);
            }
            if self.phase == Phase::Playing && engine.play().is_err() {
                self.phase = Phase::DeviceError;
                self.want_play = false;
            }
        } else if !self.buffering && self.phase == Phase::Playing && ahead < 1. {
            self.buffering = true;
            let _ = engine.pause();
        }
    }

    #[cfg(windows)]
    pub fn equalize(&mut self, gains: &[f64; BANDS]) {
        if let Some(engine) = &mut self.engine {
            engine.equalizer(gains);
        }
    }

    #[cfg(windows)]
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
        self.buffering = false;
        self.loaded = 0.;
        #[cfg(windows)]
        {
            self.file = None;
            self.download = None;
            self.feeding = None;
            self.target = None;
            self.loudness = None;
            self.measuring = None;
            if let Some(engine) = &mut self.engine {
                engine.reset();
            }
        }
    }

    fn sync(&self) {
        #[cfg(windows)]
        {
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
    }

    // Return true only if a newly blocked current track needs an immediate successor.
    pub fn extend_queue(
        &mut self,
        source: &library::TrackSource,
        tracks: &Arc<Vec<Track>>,
    ) -> bool {
        if source != &self.queue.source || self.queue.tracks.is_empty() {
            return false;
        }
        let had_next = self.queue.has_next();
        self.queue.extend(source, tracks);
        // A reopened playlist may have the same size, a different order or
        // only its first page. Match those updates by owner and track ID.
        if !Arc::ptr_eq(&self.queue.tracks, tracks) {
            library::sync_restrictions(&mut self.queue.tracks, tracks);
        }
        let removed = self.queue.current().is_some_and(|t| t.restricted);
        let successor = self.queue.prune_restricted(false);
        if removed {
            if successor && self.playing() {
                return true;
            }
            self.stop_after_skip();
        } else if had_next != self.queue.has_next() {
            self.sync();
        }
        false
    }

    // Show the last played track after a restart without starting it.
    pub fn restore(&mut self, track: Track, library: Option<&Arc<Vec<Track>>>) {
        let found = library.and_then(|tracks| {
            let index = tracks.iter().position(|t| t.key() == track.key())?;
            Some((tracks.clone(), index))
        });
        if let Some((tracks, index)) = found {
            let order = (0..tracks.len()).collect();
            self.queue.start(
                tracks,
                library::TrackSource::Library,
                order,
                Some(index),
                true,
            );
        } else {
            // Links are not stored. A search by name returns a fresh one for the same ID.
            let query = format!("{} {}", track.artist, track.title);
            self.queue.start(
                Arc::new(vec![track]),
                library::TrackSource::Search(query),
                vec![0],
                Some(0),
                false,
            );
        }
        self.duration = self.queue.current().and_then(|t| t.duration).unwrap_or(0) as f64;
    }

    #[cfg(any(windows, test))]
    fn begin(&mut self) {
        let track = self.queue.current().unwrap();
        self.position = 0.;
        #[cfg(windows)]
        {
            self.resume = 0.;
        }
        self.duration = track.duration.unwrap_or(0) as f64;
        self.phase = Phase::Loading;
        self.want_play = true;
        self.attempts.clear();
        self.attempts.push_back(Attempt::Disk);
        // A refreshed page can offer fewer formats than the original list.
        let fresh =
            matching_track(&self.page, track.key()).map_or(&[][..], |t| t.sources.as_slice());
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
        #[cfg(windows)]
        if let Some(engine) = &self.engine {
            let _ = engine.metadata(track);
        }
        self.sync();
    }

    #[cfg(windows)]
    fn set_playing(&mut self, play: bool, cx: &mut Context<Login>) {
        self.want_play = play;
        let Some(engine) = &self.engine else { return };
        if self.phase == Phase::Loading {
            return;
        }
        self.clock = None;
        let started = play && !self.buffering;
        if (if started {
            engine.play()
        } else {
            engine.pause()
        })
        .is_err()
        {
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
                                && player.target.is_none()
                                && let Some(pos) = engine.position()
                            {
                                if !engine.plays_file() {
                                    player.loaded = engine.stream_loaded().unwrap_or(0.);
                                }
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
            let position = self.target.or_else(|| engine.position());
            self.position = position.unwrap_or(self.position);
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

    fn stop_after_skip(&mut self) {
        let current = self.queue.current();
        self.duration = current.and_then(|t| t.duration).unwrap_or(0) as f64;
        #[cfg(windows)]
        if let Some(track) = current {
            if let Some(engine) = &self.engine {
                let _ = engine.metadata(track);
            }
        } else {
            self.engine = None;
            self.events = None;
        }
        self.stop(Phase::Finished);
    }

    pub fn playing(&self) -> bool {
        self.phase == Phase::Playing || (self.phase == Phase::Loading && self.want_play)
    }

    pub fn window_title(&self) -> String {
        match self.queue.current() {
            Some(track) if self.playing() => format!("{} — {}", track.title, track.artist),
            _ => "MusicX+".into(),
        }
    }

    #[cfg(windows)]
    fn seek(&mut self, seconds: f64) {
        let seconds = seconds.clamp(0., self.duration);
        if matches!(self.phase, Phase::Playing | Phase::Paused)
            && let (Some(download), Some(engine)) = (&self.download, &self.engine)
        {
            self.target = None;
            if download.playable() * self.duration < seconds + 1. {
                self.target = Some(seconds);
                self.buffering = true;
                let _ = engine.pause();
            } else {
                engine.seek(seconds);
            }
            self.position = seconds;
            self.feed();
            self.sync();
            return;
        }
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

#[cfg(windows)]
impl Login {
    pub fn play_current(&mut self, origin: PlayFrom, cx: &mut Context<Self>) {
        let player = &mut self.desktop.player;
        if player.queue.current().is_none() {
            return;
        }
        if player.ensure_engine(cx).is_err() {
            player.phase = Phase::DeviceError;
            cx.notify();
            return;
        }
        player.origin = origin;
        player.broken = None;
        player.begin();
        self.desktop.cancel_seek();
        if origin == PlayFrom::Click {
            self.desktop.rewind_queue();
        }
        self.sync_player_cover(cx);
        self.attempt_source(Failure::NoSource, cx);
    }

    // Rebuild the playback of the same track for another audio device.
    fn reopen(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.desktop.player;
        let (position, want_play) = (p.position, p.want_play);
        p.begin();
        p.position = position;
        p.resume = position;
        p.want_play = want_play;
        self.sync_player_cover(cx);
        self.attempt_source(Failure::NoSource, cx);
    }

    pub fn apply_normalization(&mut self, cx: &mut Context<Self>) {
        let on = self.desktop.normalization();
        let p = &mut self.desktop.player;
        p.measuring = None;
        let Some(engine) = &p.engine else { return };
        let gain = match p.loudness {
            _ if !on => 1.,
            Some(loudness) => loudness.gain(),
            None if p.download.is_some() => loudness::USUAL_GAIN,
            None => 1.,
        };
        engine.gain(gain);
        if !on || p.loudness.is_some() {
            return;
        }
        self.measure(gain, cx);
    }

    // The whole file is needed to measure it, so the volume changes after the start.
    fn measure(&mut self, from: f64, cx: &mut Context<Self>) {
        let p = &mut self.desktop.player;
        let Some(path) = p.file.clone() else { return };
        p.measuring = Some(cx.spawn(async move |view, cx| {
            let loudness = smol::unblock(move || loudness::measure(&path)).await;
            let to = loudness.map_or(1., Loudness::gain);
            const STEPS: i32 = 40;
            for step in 1..=STEPS {
                let gain = from * (to / from).powf(f64::from(step) / f64::from(STEPS));
                let _ = view.update(cx, |this, _| {
                    let p = &mut this.desktop.player;
                    p.loudness = loudness;
                    if let Some(engine) = &p.engine {
                        engine.gain(gain);
                    }
                });
                smol::Timer::after(Duration::from_millis(50)).await;
            }
        }));
    }

    fn follow_download(&mut self, cx: &mut Context<Self>) {
        self.desktop.player.feeding = Some(cx.spawn(async move |view, cx| {
            while let Ok(true) = view.update(cx, |this, cx| this.download_step(cx)) {
                smol::Timer::after(Duration::from_millis(100)).await;
            }
        }));
    }

    // Return false after the download is over.
    fn download_step(&mut self, cx: &mut Context<Self>) -> bool {
        let p = &mut self.desktop.player;
        let opened = matches!(p.phase, Phase::Playing | Phase::Paused);
        let Some(end) = p.download.as_ref().filter(|_| opened).map(|d| d.finished()) else {
            return p.phase == Phase::Loading;
        };
        p.feed();
        cx.notify();
        match end {
            None => true,
            Some(Ok(path)) => {
                p.file = Some(path);
                p.download = None;
                if self.desktop.normalization() {
                    self.measure(loudness::USUAL_GAIN, cx);
                }
                false
            }
            // Play what has arrived, then ask for the track again from that place.
            Some(Err(())) if !p.buffering => true,
            Some(Err(())) => {
                if p.broken.is_some_and(|place| p.position < place + 1.) {
                    p.stop(Phase::Unavailable(Failure::Request(
                        library::Error::Unavailable,
                    )));
                } else {
                    p.broken = Some(p.position);
                    self.reopen(cx);
                }
                false
            }
        }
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

    fn refreshed_sources(
        &mut self,
        page: Arc<Vec<Track>>,
        track: &Track,
        index: usize,
        previous: Failure,
        cx: &mut Context<Self>,
    ) {
        self.sync_restrictions(&page, cx);
        let p = &mut self.desktop.player;
        let origin = p.origin;
        let can_continue = p.queue.prune_restricted(origin == PlayFrom::Previous);
        let Some(fresh) = matching_track(&page, track.key()) else {
            return self.attempt_source(previous, cx);
        };
        p.page = page.clone();
        if !fresh.restricted {
            p.attempts
                .extend(fresh.sources.iter().cloned().map(Attempt::Link));
            return self.attempt_source(previous, cx);
        }
        if origin != PlayFrom::Click && can_continue && p.want_play {
            return self.play_current(origin, cx);
        }
        p.stop_after_skip();
        if origin == PlayFrom::Click {
            let source = p.queue.source.clone();
            self.show_restriction(fresh.clone(), source, index, cx);
        }
        self.sync_player_cover(cx);
        cx.notify();
    }

    fn attempt_source(&mut self, previous: Failure, cx: &mut Context<Self>) {
        let normalize = self.desktop.normalization();
        let p = &mut self.desktop.player;
        p.cancel_attempt();
        let (Some(attempt), State::SignedIn(lib)) = (p.attempts.pop_front(), &self.state) else {
            p.stop(Phase::Unavailable(previous));
            cx.notify();
            return;
        };
        let Some((graph, events)) = p.engine.as_ref().map(Engine::loader) else {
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
                    view.update(cx, |this, cx| this.remember(updated, cx))
                        .map_err(|_| library::Error::Unavailable)
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    let p = &mut this.desktop.player;
                    if p.generation != generation {
                        return;
                    }
                    match page {
                        Ok(page) => this.refreshed_sources(page, &track, index, previous, cx),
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
            let file = match &location {
                Ok(Location::File(path)) => Some(path.clone()),
                _ => None,
            };
            let download = match &location {
                Ok(Location::Partial(download)) => Some(download.clone()),
                _ => None,
            };
            // Measure a complete file first, so the volume does not change after the start.
            let loudness = match file.clone().filter(|_| normalize) {
                Some(path) => smol::unblock(move || loudness::measure(&path)).await,
                None => None,
            };
            let media = match location {
                Ok(loc) => {
                    smol::future::or(
                        async {
                            audio::load(&loc, graph, &events)
                                .await
                                .map_err(|e| Failure::Windows(e.code().0))
                        },
                        async {
                            // Without range requests an MP3 opens only after the download.
                            let limit = if download.is_some() { 90 } else { 30 };
                            for _ in 0..limit * 5 {
                                smol::Timer::after(Duration::from_millis(200)).await;
                                if download.as_ref().is_some_and(|d| d.failed()) {
                                    return Err(Failure::Request(library::Error::Unavailable));
                                }
                            }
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
                match media.and_then(|media| {
                    engine
                        .open(media, generation)
                        .map_err(|e| Failure::Windows(e.code().0))
                }) {
                    Ok(()) => {
                        p.file = file.filter(|_| engine.plays_file());
                        p.loudness = loudness;
                        p.loaded = if p.file.is_some() { 1. } else { 0. };
                        if engine.plays_file()
                            && let Some(download) = download
                        {
                            p.download = Some(download);
                            p.buffering = true;
                            this.follow_download(cx);
                        }
                        this.apply_normalization(cx);
                        this.desktop.apply_equalizer();
                        true
                    }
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
                if p.resume > 0. {
                    p.seek(p.resume);
                }
                p.feed();
                p.set_playing(p.want_play, cx);
                if let (State::SignedIn(lib), Some(track)) = (&self.state, p.queue.current())
                    && track.key().is_some()
                {
                    let (user, track) = (lib.user_id, track.clone());
                    smol::unblock(move || cache::save_last_track(user, &track)).detach();
                }
            }
            Event::Ended(g) if g == p.generation => {
                if p.queue.has_next() {
                    p.queue.cursor += 1;
                    self.play_current(PlayFrom::Next, cx);
                } else {
                    p.stop(Phase::Finished);
                }
            }
            Event::Failed(g, code) if g == p.generation => {
                self.attempt_source(Failure::Windows(code), cx)
            }
            Event::DeviceChanged => {
                let closed = p.engine.as_mut().is_some_and(Engine::close_graph);
                // A load in progress may already have built a graph for the old device.
                if p.phase != Phase::Loading && !(closed && p.plays_file()) {
                    return;
                }
                self.reopen(cx);
            }
            _ => return,
        }
        cx.notify();
    }
}

#[cfg(target_os = "macos")]
impl Player {
    // Keep selection and queue navigation usable without opening or downloading audio.
    fn select_silent(&mut self, origin: PlayFrom) {
        self.stop(Phase::Unavailable(Failure::NoEngine));
        self.origin = origin;
        self.duration = self.queue.current().and_then(|t| t.duration).unwrap_or(0) as f64;
    }
}

impl Login {
    #[cfg(target_os = "macos")]
    pub fn play_current(&mut self, origin: PlayFrom, cx: &mut Context<Self>) {
        self.desktop.player.select_silent(origin);
        self.desktop.cancel_seek();
        if origin == PlayFrom::Click {
            self.desktop.rewind_queue();
        }
        cx.notify();
    }

    pub fn control(&mut self, action: Action, cx: &mut Context<Self>) {
        let p = &mut self.desktop.player;
        match action {
            #[cfg(windows)]
            Action::Toggle | Action::Play if p.queue.current().is_none() => self.play_first(cx),
            #[cfg(windows)]
            Action::Toggle | Action::Play | Action::Pause => {
                let play = action == Action::Play || (action == Action::Toggle && !p.playing());
                if matches!(p.phase, Phase::Loading | Phase::Playing | Phase::Paused) {
                    p.set_playing(play, cx);
                } else if play {
                    self.play_current(PlayFrom::Next, cx);
                }
            }
            #[cfg(windows)]
            Action::Stop => p.stop(Phase::Finished),
            Action::Next if p.queue.has_next() => {
                p.queue.cursor += 1;
                self.play_current(PlayFrom::Next, cx);
            }
            Action::Previous if p.queue.current().is_some() => {
                if p.position > 3. || p.queue.cursor == 0 {
                    #[cfg(windows)]
                    if matches!(p.phase, Phase::Playing | Phase::Paused) {
                        p.seek(0.);
                    } else {
                        self.play_current(PlayFrom::Previous, cx);
                    }
                } else {
                    p.queue.cursor -= 1;
                    self.play_current(PlayFrom::Previous, cx);
                }
            }
            Action::Shuffle(on) => {
                p.queue.shuffle(on);
                p.sync();
                self.desktop.rewind_queue();
            }
            Action::Volume(volume) => {
                p.volume = volume.clamp(0., 1.);
                if p.volume > 0. {
                    p.unmuted = p.volume;
                }
                #[cfg(windows)]
                if let Some(e) = &mut p.engine {
                    let _ = e.volume(p.volume);
                }
                self.remember_volume(cx);
            }
            #[cfg(windows)]
            Action::Seek(position) => p.seek(position),
            _ => return,
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_selection_keeps_queue_without_starting_a_source_or_clock() {
        let tracks = serde_json::from_str(
            r#"[{"artist":"A","title":"One"},{"artist":"B","title":"Two","duration":83}]"#,
        )
        .unwrap();
        let mut p = Player::default();
        assert!(p.queue.start(
            Arc::new(tracks),
            library::TrackSource::Library,
            vec![0, 1],
            Some(1),
            true
        ));
        p.select_silent(PlayFrom::Click);
        assert_eq!(p.queue.current().unwrap().title, "Two");
        assert_eq!(p.duration, 83.);
        assert_eq!(p.phase, Phase::Unavailable(Failure::NoEngine));
        assert!(!p.playing() && p.attempts.is_empty() && p.loading.is_none() && p.clock.is_none());
        assert_eq!(p.window_title(), "MusicX+");
    }

    #[test]
    fn reopening_a_list_prunes_new_blocks_without_restarting_the_current_track() {
        let mut rows = Arc::new(
            serde_json::from_str::<Vec<Track>>(
                r#"[
            {"owner_id":1,"id":1,"artist":"A","title":"One"},
            {"owner_id":1,"id":2,"artist":"A","title":"Two"},
            {"owner_id":1,"id":3,"artist":"A","title":"Three"},
            {"owner_id":1,"id":4,"artist":"A","title":"Four"}
        ]"#,
            )
            .unwrap(),
        );
        let source = library::TrackSource::Similar(2, 1);
        let mut p = Player::default();
        p.queue.start(
            rows.clone(),
            source.clone(),
            vec![0, 1, 2, 3],
            Some(1),
            true,
        );
        p.phase = Phase::Playing;
        p.position = 31.;
        Arc::make_mut(&mut rows)[0].restricted = true;
        Arc::make_mut(&mut rows)[2].restricted = true;
        assert!(!p.extend_queue(&source, &rows));
        assert_eq!(p.queue.order, [1, 3]);
        assert_eq!(p.queue.cursor, 0);
        assert!(p.playing());
        assert_eq!(p.position, 31.);
        let mut reordered = rows.as_ref().clone();
        reordered[1].restricted = true;
        reordered.swap(0, 1);
        reordered.push(rows[0].clone());
        assert!(p.extend_queue(&source, &Arc::new(reordered)));
        assert_eq!(p.queue.order, [3]);
        assert_eq!(p.queue.current().unwrap().id, Some(4));
        Arc::make_mut(&mut rows)[3].restricted = true;
        assert!(!p.extend_queue(&source, &rows));
        assert!(p.queue.current().is_none() && !p.playing());
    }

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
        assert_eq!(matching_track(&page, track.key()).unwrap().title, "Updated");
        assert!(matching_track(&page[..2], track.key()).is_none());
        track.owner_id = None;
        assert!(matching_track(&page, track.key()).is_none());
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
    fn restored_track_is_shown_without_playing() {
        let rows: Vec<Track> = serde_json::from_str(
            r#"[
            {"owner_id":1,"id":1,"artist":"A","title":"One","duration":10},
            {"owner_id":1,"id":2,"artist":"A","title":"Two","duration":20},
            {"owner_id":1,"id":3,"artist":"A","title":"Three","duration":30}
        ]"#,
        )
        .unwrap();
        let library = Arc::new(rows[..2].to_vec());
        let mut p = Player::default();
        p.restore(rows[1].clone(), Some(&library));
        assert_eq!((p.queue.order.as_slice(), p.queue.cursor), (&[0, 1][..], 1));
        assert!(p.queue.follows(&library::TrackSource::Library));
        assert!(p.phase == Phase::Idle && !p.playing() && p.duration == 20.);
        assert_eq!(p.window_title(), "MusicX+");

        let mut p = Player::default();
        p.restore(rows[2].clone(), Some(&library));
        assert!(p.queue.current() == Some(&rows[2]) && p.queue.order.len() == 1);
        assert!(p.queue.source == library::TrackSource::Search("A Three".into()));
        assert_eq!(p.duration, 30.);
    }

    #[test]
    fn window_title_names_the_track_only_while_it_plays() {
        let track: Track = serde_json::from_str(r#"{"artist":"A","title":"B"}"#).unwrap();
        let mut p = Player::default();
        assert_eq!(p.window_title(), "MusicX+");
        p.queue.start(
            Arc::new(vec![track]),
            library::TrackSource::Library,
            vec![0],
            Some(0),
            true,
        );
        p.begin();
        assert_eq!(p.window_title(), "B — A");
        p.phase = Phase::Paused;
        assert_eq!(p.window_title(), "MusicX+");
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
