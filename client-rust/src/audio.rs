use crate::{
    audio_bands::{BANDS, FREQUENCIES, MAX_GAIN},
    growing,
    library::Track,
    media_cache::Location,
    player::Action,
};
use async_channel::Sender;
use std::path::Path;
use windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        Audio::{
            AudioDeviceOutputNode, AudioGraph, AudioGraphSettings, AudioSubmixNode, EqualizerBand,
            EqualizerEffectDefinition, MediaSourceAudioInputNode,
        },
        Core::MediaSource,
        Devices::{AudioDeviceRole, DefaultAudioRenderDeviceChangedEventArgs, MediaDevice},
        MediaPlaybackStatus, MediaPlaybackType,
        MediaProperties::AudioEncodingProperties,
        Playback::{MediaPlaybackSession, MediaPlayer, MediaPlayerFailedEventArgs},
        PlaybackPositionChangeRequestedEventArgs,
        Render::AudioRenderCategory,
        ShuffleEnabledChangeRequestedEventArgs,
        Streaming::Adaptive::AdaptiveMediaSource,
        SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    },
    Storage::{
        StorageFile,
        Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    },
    core::{HSTRING, IInspectable, Result},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Command(Action),
    Opened(u64),
    Ended(u64),
    Failed(u64, i32),
    DeviceChanged,
}

// Downloaded files play through this graph: track -> mix -> device.
// Effects for every track, such as the equalizer, belong on `mix`.
#[derive(Clone)]
pub struct Graph {
    graph: AudioGraph,
    mix: AudioSubmixNode,
    device: AudioDeviceOutputNode,
    bands: Vec<EqualizerBand>,
}

// One Windows equalizer has four bands, so several of them follow each other.
fn equalizer(graph: &AudioGraph, mix: &AudioSubmixNode) -> Result<Vec<EqualizerBand>> {
    let mut bands = Vec::new();
    for frequencies in FREQUENCIES.chunks(4) {
        let effect = EqualizerEffectDefinition::Create(graph)?;
        for (i, band) in effect.Bands()?.into_iter().enumerate() {
            band.SetGain(1.)?;
            // Wider bands overlap so much that raising all of them adds up to 50 dB.
            band.SetBandwidth(0.25)?;
            if let Some(frequency) = frequencies.get(i) {
                band.SetFrequencyCenter(*frequency)?;
                bands.push(band);
            }
        }
        mix.EffectDefinitions()?.Append(&effect)?;
    }
    Ok(bands)
}

impl Graph {
    async fn new(output: &Sender<Event>) -> Result<Self> {
        let settings = AudioGraphSettings::Create(AudioRenderCategory::Media)?;
        let graph = AudioGraph::CreateAsync(&settings)?.await?.Graph()?;
        let device = graph
            .CreateDeviceOutputNodeAsync()?
            .await?
            .DeviceOutputNode()?;
        let rate = graph.EncodingProperties()?.SampleRate()?;
        let format = AudioEncodingProperties::CreatePcm(rate, 2, 32)?;
        format.SetSubtype(&"Float".into())?;
        let mix = graph.CreateSubmixNodeWithFormat(&format)?;
        mix.AddOutgoingConnection(&device)?;
        let tx = output.clone();
        graph.UnrecoverableErrorOccurred(&TypedEventHandler::new(move |_, _| {
            let _ = tx.try_send(Event::DeviceChanged);
            Ok(())
        }))?;
        // Play without the equalizer if Windows cannot create it.
        let bands = equalizer(&graph, &mix).unwrap_or_default();
        Ok(Self {
            graph,
            mix,
            device,
            bands,
        })
    }
}

pub enum Media {
    File(Graph, MediaSourceAudioInputNode),
    Stream(MediaSource),
}

pub struct Engine {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    controls: Option<Controls>,
    graph: Option<Graph>,
    file: Option<MediaSourceAudioInputNode>,
    volume: f64,
    // The loudest output that boosted bands do not push into clipping.
    ceiling: f64,
    device_changed: Option<i64>,
    output: Sender<Event>,
    opened: Option<i64>,
    ended: Option<i64>,
    failed: Option<i64>,
}

fn seconds(t: TimeSpan) -> f64 {
    (t.Duration.max(0) as f64) / 10_000_000.
}

fn time(seconds: f64) -> TimeSpan {
    TimeSpan {
        Duration: (seconds.max(0.) * 10_000_000.) as i64,
    }
}

async fn local_file(path: &Path) -> Result<StorageFile> {
    StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.await
}

// The graph plays silence when a network source stalls, so only files use it.
// MediaPlayer buffers streams and also covers a graph that cannot be created.
pub async fn load(
    location: &Location,
    graph: Option<Graph>,
    output: &Sender<Event>,
) -> Result<Media> {
    if matches!(location, Location::File(_) | Location::Partial(_))
        && let Ok(media) = file(location, graph, output).await
    {
        return Ok(media);
    }
    source(location).await.map(Media::Stream)
}

async fn file(location: &Location, graph: Option<Graph>, output: &Sender<Event>) -> Result<Media> {
    let source = source(location).await?;
    let graph = match graph {
        Some(graph) => graph,
        None => Graph::new(output).await?,
    };
    let node = graph
        .graph
        .CreateMediaSourceAudioInputNodeAsync(&source)?
        .await?
        .Node()?;
    Ok(Media::File(graph, node))
}

async fn source(location: &Location) -> Result<MediaSource> {
    match location {
        Location::File(path) => MediaSource::CreateFromStorageFile(&local_file(path).await?),
        Location::Partial(download) => {
            let mime = match download.kind {
                "mp3" => "audio/mpeg".into(),
                "m4a" => "audio/mp4".into(),
                kind => format!("audio/{kind}"),
            };
            MediaSource::CreateFromStream(&growing::stream(download), &mime.into())
        }
        Location::Stream(url) => MediaSource::CreateFromUri(&Uri::CreateUri(&url.as_str().into())?),
        Location::Manifest { url, mime, bytes } => {
            let uri = Uri::CreateUri(&url.as_str().into())?;
            manifest(&uri, mime, bytes)
                .await
                .or_else(|_| MediaSource::CreateFromUri(&uri))
        }
    }
}

// Let Windows resolve the segments against the original URI, including when
// the server advertised the playlist itself as an MP3 or a generic binary file.
async fn manifest(uri: &Uri, mime: &str, bytes: &[u8]) -> Result<MediaSource> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.await?;
    writer.DetachStream()?;
    let result = AdaptiveMediaSource::CreateFromStreamAsync(
        &stream.GetInputStreamAt(0)?,
        uri,
        &mime.into(),
    )?
    .await?;
    MediaSource::CreateFromAdaptiveMediaSource(&result.MediaSource()?)
}

pub async fn thumbnail(path: &Path) -> Result<RandomAccessStreamReference> {
    RandomAccessStreamReference::CreateFromFile(&local_file(path).await?)
}

// WinRT callbacks run outside GPUI. Only the UI task owns and changes the queue.
fn system_controls(player: &MediaPlayer, events: &Sender<Event>) -> Result<Controls> {
    let controls = player.SystemMediaTransportControls()?;
    let tx = events.clone();
    controls.ButtonPressed(&TypedEventHandler::<
        Controls,
        SystemMediaTransportControlsButtonPressedEventArgs,
    >::new(move |_, args| {
        let action = match args.ok()?.Button()? {
            Button::Play => Action::Play,
            Button::Pause => Action::Pause,
            Button::Previous => Action::Previous,
            Button::Next => Action::Next,
            Button::Stop => Action::Stop,
            _ => return Ok(()),
        };
        let _ = tx.try_send(Event::Command(action));
        Ok(())
    }))?;
    let tx = events.clone();
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::<
        Controls,
        PlaybackPositionChangeRequestedEventArgs,
    >::new(move |_, args| {
        let pos = seconds(args.ok()?.RequestedPlaybackPosition()?);
        let _ = tx.try_send(Event::Command(Action::Seek(pos)));
        Ok(())
    }))?;
    let tx = events.clone();
    controls.ShuffleEnabledChangeRequested(&TypedEventHandler::<
        Controls,
        ShuffleEnabledChangeRequestedEventArgs,
    >::new(move |_, args| {
        let shuffle = args.ok()?.RequestedShuffleEnabled()?;
        let _ = tx.try_send(Event::Command(Action::Shuffle(shuffle)));
        Ok(())
    }))?;
    player.CommandManager()?.SetIsEnabled(false)?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsStopEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;
    controls.SetIsEnabled(true)?;
    Ok(controls)
}

impl Engine {
    pub fn new(output: Sender<Event>, volume: f64) -> Result<Self> {
        let player = MediaPlayer::new()?;
        player.SetAutoPlay(false)?;
        player.SetVolume(volume)?;
        let session = player.PlaybackSession()?;
        // A machine with system media controls disabled should still play audio locally.
        let controls = system_controls(&player, &output).ok();
        let tx = output.clone();
        let device_changed =
            MediaDevice::DefaultAudioRenderDeviceChanged(&TypedEventHandler::<
                IInspectable,
                DefaultAudioRenderDeviceChangedEventArgs,
            >::new(move |_, args| {
                if args.ok()?.Role()? == AudioDeviceRole::Default {
                    let _ = tx.try_send(Event::DeviceChanged);
                }
                Ok(())
            }))
            .ok();
        Ok(Self {
            player,
            session,
            controls,
            graph: None,
            file: None,
            volume,
            ceiling: 1.,
            device_changed,
            output,
            opened: None,
            ended: None,
            failed: None,
        })
    }

    pub fn reset(&mut self) {
        if let Some(token) = self.opened.take() {
            let _ = self.player.RemoveMediaOpened(token);
        }
        if let Some(token) = self.ended.take() {
            let _ = self.player.RemoveMediaEnded(token);
        }
        if let Some(token) = self.failed.take() {
            let _ = self.player.RemoveMediaFailed(token);
        }
        let _ = self.player.Pause();
        let _ = self.player.SetSource(None);
        // A stopped graph releases the audio device.
        if let Some(graph) = &self.graph {
            let _ = graph.graph.Stop();
        }
        if let Some(node) = self.file.take() {
            // Windows waits half a second for a read in progress.
            smol::unblock(move || node.Close()).detach();
        }
    }

    // Return true if a graph existed and has to be built for the new device.
    pub fn close_graph(&mut self) -> bool {
        let Some(graph) = &self.graph else {
            return false;
        };
        let graph = graph.graph.clone();
        if self.file.is_some() {
            self.reset();
        }
        self.graph = None;
        let _ = graph.Close();
        true
    }

    pub fn loader(&self) -> (Option<Graph>, Sender<Event>) {
        (self.graph.clone(), self.output.clone())
    }

    pub fn open(&mut self, media: Media, generation: u64) -> Result<()> {
        match media {
            Media::File(graph, node) => self.open_file(graph, node, generation),
            Media::Stream(source) => self.open_stream(&source, generation),
        }
    }

    fn open_file(
        &mut self,
        graph: Graph,
        node: MediaSourceAudioInputNode,
        generation: u64,
    ) -> Result<()> {
        graph
            .device
            .SetOutgoingGain(self.volume.min(self.ceiling))?;
        let tx = self.output.clone();
        node.MediaSourceCompleted(&TypedEventHandler::new(move |_, _| {
            let _ = tx.try_send(Event::Ended(generation));
            Ok(())
        }))?;
        node.AddOutgoingConnection(&graph.mix)?;
        self.graph = Some(graph);
        self.file = Some(node);
        let _ = self.output.try_send(Event::Opened(generation));
        Ok(())
    }

    fn open_stream(&mut self, source: &MediaSource, generation: u64) -> Result<()> {
        let tx = self.output.clone();
        self.opened = Some(
            self.player
                .MediaOpened(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.try_send(Event::Opened(generation));
                    Ok(())
                }))?,
        );
        let tx = self.output.clone();
        self.ended = Some(
            self.player
                .MediaEnded(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.try_send(Event::Ended(generation));
                    Ok(())
                }))?,
        );
        let tx = self.output.clone();
        self.failed = Some(self.player.MediaFailed(&TypedEventHandler::<
            MediaPlayer,
            MediaPlayerFailedEventArgs,
        >::new(move |_, args| {
            // ErrorMessage can contain the signed media URL. Keep only the HRESULT.
            let code = args
                .ok()
                .and_then(|a| a.ExtendedErrorCode())
                .map_or(0, |e| e.0);
            let _ = tx.try_send(Event::Failed(generation, code));
            Ok(())
        }))?);
        self.player.SetSource(source)
    }

    pub fn play(&self) -> Result<()> {
        match (&self.file, &self.graph) {
            (Some(_), Some(graph)) => graph.graph.Start(),
            _ => self.player.Play(),
        }
    }
    pub fn pause(&self) -> Result<()> {
        match (&self.file, &self.graph) {
            (Some(_), Some(graph)) => graph.graph.Stop(),
            _ => self.player.Pause(),
        }
    }
    pub fn volume(&mut self, value: f64) -> Result<()> {
        self.volume = value.clamp(0., 1.);
        if let Some(graph) = &self.graph {
            graph
                .device
                .SetOutgoingGain(self.volume.min(self.ceiling))?;
        }
        self.player.SetVolume(self.volume)
    }
    // Changes the sound of the current track at once. Streams bypass the graph.
    pub fn equalizer(&mut self, gains: &[f64; BANDS]) {
        let gains = gains.map(|gain| gain.clamp(-MAX_GAIN, MAX_GAIN));
        let factor = |gain: f64| 10f64.powf(gain / 20.);
        self.ceiling = factor(-gains.iter().copied().fold(0., f64::max));
        let Some(graph) = &self.graph else { return };
        for (band, gain) in graph.bands.iter().zip(gains) {
            let _ = band.SetGain(factor(gain));
        }
        let _ = self.volume(self.volume);
    }
    // The downloaded part of a stream, from 0 to 1.
    pub fn stream_loaded(&self) -> Option<f64> {
        let ranges = self.session.GetBufferedRanges().ok()?;
        let end = ranges
            .into_iter()
            .map(|range| seconds(range.End))
            .fold(0., f64::max);
        Some((end / self.duration()?).min(1.))
    }
    pub fn plays_file(&self) -> bool {
        self.file.is_some()
    }
    // The gain of the current track, separate from the volume chosen by the user.
    pub fn gain(&self, value: f64) {
        if let Some(node) = &self.file {
            let _ = node.SetOutgoingGain(value);
        }
    }
    pub fn position(&self) -> Option<f64> {
        match &self.file {
            Some(node) => node.Position(),
            None => self.session.Position(),
        }
        .ok()
        .map(seconds)
    }
    pub fn duration(&self) -> Option<f64> {
        match &self.file {
            Some(node) => node.Duration(),
            None => self.session.NaturalDuration(),
        }
        .ok()
        .map(seconds)
        .filter(|t| *t > 0.)
    }

    pub fn seek(&self, value: f64) -> bool {
        if let Some(node) = &self.file {
            return node.Seek(time(value)).is_ok();
        }
        self.session.CanSeek().unwrap_or(false) && self.session.SetPosition(time(value)).is_ok()
    }

    pub fn metadata(&self, track: &Track) -> Result<()> {
        let Some(controls) = &self.controls else {
            return Ok(());
        };
        let display = controls.DisplayUpdater()?;
        display.ClearAll()?;
        display.SetType(MediaPlaybackType::Music)?;
        let music = display.MusicProperties()?;
        music.SetTitle(&track.title.as_str().into())?;
        music.SetArtist(&track.artist.as_str().into())?;
        if let Some(album) = track.album.as_ref().and_then(|a| a.title.as_deref()) {
            music.SetAlbumTitle(&album.into())?;
        }
        display.Update()
    }

    pub fn cover(&self, reference: &RandomAccessStreamReference) -> Result<()> {
        let Some(controls) = &self.controls else {
            return Ok(());
        };
        let display = controls.DisplayUpdater()?;
        display.SetThumbnail(reference)?;
        display.Update()
    }

    pub fn status(&self, status: MediaPlaybackStatus, next: bool, shuffle: bool) {
        if let Some(c) = &self.controls {
            let _ = c.SetIsNextEnabled(next);
            let _ = c.SetShuffleEnabled(shuffle);
            let _ = c.SetPlaybackStatus(status);
        }
    }

    pub fn timeline(&self, position: f64, duration: f64) -> Result<()> {
        let Some(controls) = &self.controls else {
            return Ok(());
        };
        let line = Timeline::new()?;
        line.SetStartTime(time(0.))?;
        line.SetMinSeekTime(time(0.))?;
        line.SetMaxSeekTime(time(duration))?;
        line.SetEndTime(time(duration))?;
        line.SetPosition(time(position.min(duration)))?;
        controls.UpdateTimelineProperties(&line)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.reset();
        self.close_graph();
        if let Some(token) = self.device_changed {
            let _ = MediaDevice::RemoveDefaultAudioRenderDeviceChanged(token);
        }
        if let Some(controls) = &self.controls {
            let _ = controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
            let _ = controls.SetIsEnabled(false);
        }
        let _ = self.player.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    #[test]
    #[ignore = "Requires a Windows desktop with Media Foundation and an audio endpoint"]
    fn windows_opens_seeks_and_finishes_silent_pcm() -> Result<()> {
        let path = std::env::temp_dir().join(format!("musicx-{:016x}.wav", fastrand::u64(..)));
        // Two seconds of 8 kHz mono PCM, with both the samples and the player muted.
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(32036u32.to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(b"\x02\0\x10\0data");
        bytes.extend(32000u32.to_le_bytes());
        bytes.resize(32044, 0);
        fs::write(&path, bytes).unwrap();
        let result = exercise_file(&path);
        let _ = fs::remove_file(path);
        result
    }

    fn exercise_file(path: &Path) -> Result<()> {
        let (tx, rx) = async_channel::unbounded();
        let mut engine = Engine::new(tx, 0.)?;
        let event = || {
            smol::block_on(smol::future::or(async { rx.recv().await.ok() }, async {
                smol::Timer::after(Duration::from_secs(8)).await;
                None
            }))
        };
        let track: Track =
            serde_json::from_str(r#"{"title":"Silent PCM test","artist":"MusicX+"}"#).unwrap();
        engine.metadata(&track)?;
        engine.status(MediaPlaybackStatus::Changing, true, true);
        let controls = engine.controls.as_ref().expect("SMTC was not initialized");
        assert!(controls.IsEnabled()? && controls.IsNextEnabled()? && controls.ShuffleEnabled()?);
        let title = controls.DisplayUpdater()?.MusicProperties()?.Title()?;
        assert_eq!(title.to_string_lossy(), track.title);
        let location = Location::File(path.to_path_buf());
        let src = smol::block_on(source(&location))?;
        engine.open(Media::Stream(src), 1)?;
        assert_eq!(event(), Some(Event::Opened(1)));
        assert!(!engine.plays_file());
        assert!((engine.duration().unwrap() - 2.).abs() < 0.1);
        engine.play()?;
        engine.pause()?;
        assert!(engine.seek(1.));
        engine.timeline(1., 2.)?;
        engine.play()?;
        assert_eq!(event(), Some(Event::Ended(1)));

        let open = |engine: &mut Engine, generation| {
            engine.reset();
            let (graph, output) = engine.loader();
            engine.open(smol::block_on(load(&location, graph, &output))?, generation)?;
            assert!(engine.plays_file());
            assert_eq!(event(), Some(Event::Opened(generation)));
            Ok::<_, windows::core::Error>(())
        };
        open(&mut engine, 2)?;
        assert!((engine.duration().unwrap() - 2.).abs() < 0.1);
        engine.gain(0.5);
        let mut gains = [0.; BANDS];
        gains[9] = 6.;
        engine.volume(1.)?;
        engine.equalizer(&gains);
        let graph = engine.graph.as_ref().unwrap();
        assert_eq!(graph.bands.len(), BANDS);
        assert_eq!(graph.bands[9].FrequencyCenter()?, 16000.);
        assert!((graph.bands[9].Gain()? - 1.995).abs() < 0.001);
        // The boost takes its headroom from the output, a lower volume already has it.
        assert!((graph.device.OutgoingGain()? - 0.501).abs() < 0.001);
        engine.volume(0.3)?;
        assert_eq!(engine.graph.as_ref().unwrap().device.OutgoingGain()?, 0.3);
        engine.volume(0.)?;
        engine.play()?;
        std::thread::sleep(Duration::from_millis(400));
        engine.pause()?;
        std::thread::sleep(Duration::from_millis(100));
        let paused = engine.position().unwrap();
        assert!(paused > 0.1 && paused < 1., "{paused}");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(engine.position().unwrap(), paused);

        // Another audio device needs a new graph at the same position.
        assert!(engine.close_graph() && !engine.close_graph());
        open(&mut engine, 3)?;
        assert!(engine.seek(1.5));
        assert!((engine.position().unwrap() - 1.5).abs() < 0.1);
        engine.play()?;
        assert_eq!(event(), Some(Event::Ended(3)));
        Ok(())
    }
}
