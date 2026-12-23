//! A player for one media element, on top of a media engine of Windows, which
//! decodes, keeps sound and picture together and plays the sound.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use malloc_size_of::{MallocSizeOf, MallocSizeOfOps};
use servo_base::generic_channel::GenericCallback;
use servo_media::MediaInstanceError;
use servo_media_player::metadata::Metadata;
use servo_media_player::video::{Buffer, VideoFrame, VideoFrameData, VideoFrameRenderer};
use servo_media_player::{PlaybackState, Player, PlayerError, PlayerEvent};
use servo_media_streams::registry::MediaStreamId;
use servo_media_traits::MediaInstance;
use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{BSTR, Interface, Result, implement};

use crate::engine::{self, Shared};
use crate::source::{Extension, MediaSource};
use crate::stream::{Download, Stream};
use crate::types;

/// Sends events to the media element.
#[derive(Clone)]
pub struct Events(Arc<Mutex<GenericCallback<PlayerEvent>>>);

impl Events {
    pub fn new(callback: GenericCallback<PlayerEvent>) -> Self {
        Self(Arc::new(Mutex::new(callback)))
    }

    pub fn send(&self, event: PlayerEvent) {
        let callback = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Err(error) = callback.send(event) {
            log::warn!("Could not send a media event: {error:?}");
        }
    }
}

/// A media engine. It can be used from every thread.
struct Engine(IMFMediaEngineEx);

// SAFETY: media engines are free-threaded.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    fn playback_state(&self, playing: bool) -> PlaybackState {
        let ended = unsafe { self.0.IsEnded() }.as_bool();
        if playing && !ended { PlaybackState::Playing } else { PlaybackState::Paused }
    }
}

/// What script asked for. It is applied when there is an engine.
struct Wanted {
    playing: bool,
    muted: bool,
    /// Silenced from outside of the page.
    tab_muted: bool,
    volume: f64,
    rate: f64,
    seek: Option<f64>,
    /// Whether to look for a frame although nothing plays.
    frame_until: Option<Instant>,
    /// Whether there are enough bytes to tell what kind of file it is.
    has_start: Option<&'static str>,
    closed: bool,
}

pub enum Source {
    Download(Arc<Download>),
    MediaSource(MediaSource),
}

struct Inner {
    id: usize,
    engine: OnceLock<Engine>,
    events: Events,
    source: Source,
    renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

pub struct WindowsPlayer(Arc<Inner>);

impl WindowsPlayer {
    pub fn new(
        events: Events,
        source: Source,
        renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
    ) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
        let inner = Arc::new(Inner {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            engine: OnceLock::new(),
            events,
            source,
            renderer,
            wanted: Mutex::new(Wanted {
                playing: false,
                muted: false,
                tab_muted: false,
                volume: 1.,
                rate: 1.,
                seek: None,
                frame_until: None,
                has_start: None,
                closed: false,
            }),
            changed: Condvar::new(),
        });
        let thread = inner.clone();
        // Setting up an engine takes long enough to be noticed, so it is not
        // done while script waits.
        let spawned = std::thread::Builder::new()
            .name(format!("Media{}", inner.id))
            .spawn(move || thread.run());
        if let Err(error) = spawned {
            log::error!("Could not start a media thread: {error}");
        }
        Self(inner)
    }

    fn close(&self) {
        self.0.wanted().closed = true;
        self.0.changed.notify_all();
        if let Source::Download(download) = &self.0.source {
            download.close();
        }
    }
}

impl Drop for WindowsPlayer {
    fn drop(&mut self) {
        self.close();
    }
}

impl Inner {
    fn wanted(&self) -> MutexGuard<'_, Wanted> {
        self.wanted.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn fail(&self, error: impl std::fmt::Display) {
        self.events.send(PlayerEvent::Error(error.to_string()));
    }

    /// The media thread: sets the engine up, then passes its frames on.
    fn run(self: Arc<Self>) {
        let Some(shared) = engine::shared() else {
            return self.fail("Windows has no media support");
        };
        let extension = {
            let mut wanted = self.wanted();
            if matches!(self.source, Source::Download(_)) {
                while wanted.has_start.is_none() && !wanted.closed {
                    wanted = self.changed.wait(wanted).unwrap_or_else(|error| error.into_inner());
                }
            }
            if wanted.closed {
                return;
            }
            wanted.has_start.unwrap_or_default()
        };
        match unsafe { self.open(shared, extension) } {
            Ok(engine) => {
                let result = unsafe { self.present(shared, &engine) };
                if let Err(error) = result {
                    log::warn!("Could not show a video: {error}");
                    self.fail(error);
                }
                unsafe {
                    let _ = engine.Shutdown();
                }
            },
            Err(error) => self.fail(error),
        }
    }

    unsafe fn open(self: &Arc<Self>, shared: &Shared, extension: &str) -> Result<IMFMediaEngineEx> {
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 5)?;
            let attributes: IMFAttributes =
                attributes.ok_or_else(windows::core::Error::empty)?;
            let notify: IMFMediaEngineNotify = Notify(Arc::downgrade(self)).into();
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &shared.manager)?;
            attributes.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
            )?;
            if let Source::MediaSource(source) = &self.source {
                let extension: IMFMediaEngineExtension = Extension(source.clone()).into();
                attributes.SetUnknown(&MF_MEDIA_ENGINE_EXTENSION, &extension)?;
            }
            let flags = match self.renderer {
                Some(_) => 0,
                None => MF_MEDIA_ENGINE_AUDIOONLY.0 as u32,
            };
            let engine: IMFMediaEngineEx =
                shared.factory.CreateInstance(flags, &attributes)?.cast()?;
            {
                // From here on, wishes go to the engine itself.
                let wanted = self.wanted();
                engine.SetMuted(wanted.muted || wanted.tab_muted)?;
                engine.SetVolume(wanted.volume)?;
                engine.SetDefaultPlaybackRate(wanted.rate)?;
                engine.SetPlaybackRate(wanted.rate)?;
                if self.engine.set(Engine(engine.clone())).is_err() {
                    log::error!("A player has two engines");
                }
            }
            match &self.source {
                Source::Download(download) => {
                    engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
                    let stream: IMFByteStream = Stream(download.clone()).into();
                    let name = BSTR::from(format!("zro-media://file/media.{extension}"));
                    engine.SetSourceFromByteStream(&stream, &name)?;
                },
                Source::MediaSource(_) => {
                    engine.SetSource(&BSTR::from("zro-media://source"))?;
                    engine.Load()?;
                },
            }
            if self.wanted().playing {
                engine.Play()?;
            }
            Ok(engine)
        }
    }

    /// Passes frames and the position on until the player is closed.
    unsafe fn present(&self, shared: &Shared, engine: &IMFMediaEngineEx) -> Result<()> {
        let mut frames = Frames::default();
        let mut position = f64::NAN;
        let mut position_sent = Instant::now();
        loop {
            let playing = {
                let mut wanted = self.wanted();
                loop {
                    if wanted.closed {
                        return Ok(());
                    }
                    let looks_for_frame = wanted
                        .frame_until
                        .is_some_and(|until| Instant::now() < until);
                    if wanted.playing || looks_for_frame {
                        break;
                    }
                    wanted.frame_until = None;
                    wanted = self.changed.wait(wanted).unwrap_or_else(|error| error.into_inner());
                }
                wanted.playing
            };

            let mut pause = Duration::from_millis(20);
            if let Some(renderer) = &self.renderer {
                let mut time = 0;
                // The wrapper of this call hides whether there is a new frame.
                let result = unsafe {
                    (Interface::vtable(engine).base__.OnVideoStreamTick)(
                        engine.as_raw(),
                        &mut time,
                    )
                };
                if result == S_OK && unsafe { engine.HasVideo() }.as_bool() {
                    if let Some(frame) = unsafe { frames.next(shared, engine) }? {
                        renderer
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .render(frame);
                        self.events.send(PlayerEvent::VideoFrameUpdated);
                    }
                    self.wanted().frame_until = None;
                    pause = Duration::from_millis(8);
                } else {
                    pause = Duration::from_millis(4);
                }
            }

            if playing && position_sent.elapsed() >= Duration::from_millis(40) {
                let now = unsafe { engine.GetCurrentTime() };
                if now != position && !unsafe { engine.IsSeeking() }.as_bool() {
                    position = now;
                    self.events.send(PlayerEvent::PositionChanged(now));
                }
                position_sent = Instant::now();
            }
            let wanted = self.wanted();
            if !wanted.closed {
                drop(self.changed.wait_timeout(wanted, pause));
            }
        }
    }

    fn look_for_frame(&self) {
        self.wanted().frame_until = Some(Instant::now() + Duration::from_secs(2));
        self.changed.notify_all();
    }

    fn duration(&self, engine: &Engine) -> Option<Duration> {
        let duration = unsafe { engine.0.GetDuration() };
        Duration::try_from_secs_f64(duration).ok()
    }

    fn handle(&self, event: MF_MEDIA_ENGINE_EVENT, parameter: usize, code: u32) {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR {
            return self.fail(format_args!("media engine error {parameter}, {code:#010x}"));
        }
        let Some(engine) = self.engine.get() else {
            return;
        };
        match event {
            MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => {
                let (mut width, mut height) = (0, 0);
                let (has_video, has_audio) = unsafe {
                    let _ = engine.0.GetNativeVideoSize(Some(&mut width), Some(&mut height));
                    (engine.0.HasVideo().as_bool(), engine.0.HasAudio().as_bool())
                };
                let duration = self.duration(engine);
                self.events.send(PlayerEvent::MetadataUpdated(Metadata {
                    duration,
                    width,
                    height,
                    format: String::new(),
                    is_seekable: true,
                    video_tracks: vec![String::new(); has_video as usize],
                    audio_tracks: vec![String::new(); has_audio as usize],
                    is_live: duration.is_none(),
                    title: None,
                }));
                self.events.send(PlayerEvent::DurationChanged(duration));
                let seek = self.wanted().seek;
                if let Some(time) = seek {
                    let _ = unsafe { engine.0.SetCurrentTime(time) };
                }
            },
            MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE => {
                if unsafe { engine.0.GetReadyState() } > 0 {
                    self.events
                        .send(PlayerEvent::DurationChanged(self.duration(engine)));
                }
            },
            MF_MEDIA_ENGINE_EVENT_LOADEDDATA |
            MF_MEDIA_ENGINE_EVENT_CANPLAY |
            MF_MEDIA_ENGINE_EVENT_CANPLAYTHROUGH |
            MF_MEDIA_ENGINE_EVENT_PLAYING |
            MF_MEDIA_ENGINE_EVENT_BUFFERINGENDED => {
                self.look_for_frame();
                // Below this it can not go on with playing.
                if unsafe { engine.0.GetReadyState() } >=
                    MF_MEDIA_ENGINE_READY_HAVE_FUTURE_DATA.0 as u16
                {
                    let playing = self.wanted().playing;
                    self.events
                        .send(PlayerEvent::StateChanged(engine.playback_state(playing)));
                }
            },
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY | MF_MEDIA_ENGINE_EVENT_FORMATCHANGE => {
                self.look_for_frame();
            },
            MF_MEDIA_ENGINE_EVENT_WAITING => {
                self.events
                    .send(PlayerEvent::StateChanged(PlaybackState::Buffering));
            },
            MF_MEDIA_ENGINE_EVENT_SEEKED => {
                self.look_for_frame();
                let (time, playing) = {
                    let mut wanted = self.wanted();
                    (wanted.seek.take(), wanted.playing)
                };
                let time = time.unwrap_or_else(|| unsafe { engine.0.GetCurrentTime() });
                self.events.send(PlayerEvent::SeekDone(time));
                // An engine that reached the end stops by itself.
                if playing && unsafe { engine.0.IsPaused() }.as_bool() {
                    let _ = unsafe { engine.0.Play() };
                }
            },
            MF_MEDIA_ENGINE_EVENT_ENDED => {
                let end = unsafe { engine.0.GetDuration() };
                if end.is_finite() {
                    self.events.send(PlayerEvent::PositionChanged(end));
                }
                self.events.send(PlayerEvent::EndOfStream);
            },
            _ => {},
        }
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Weak<Inner>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, parameter: usize, code: u32) -> Result<()> {
        if let Some(inner) = self.0.upgrade() {
            inner.handle(MF_MEDIA_ENGINE_EVENT(event as i32), parameter, code);
        }
        Ok(())
    }
}

/// The pixels of a frame. They are used again when nothing shows them.
struct Pixels(Arc<Vec<u8>>);

impl MallocSizeOf for Pixels {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        self.0.capacity()
    }
}

impl Buffer for Pixels {
    fn to_vec(&self) -> Option<VideoFrameData> {
        Some(VideoFrameData::Raw(self.0.clone()))
    }
}

/// Reads decoded frames from the graphics card.
#[derive(Default)]
struct Frames {
    size: (u32, u32),
    textures: Option<(ID3D11Texture2D, ID3D11Texture2D)>,
    pool: Vec<Arc<Vec<u8>>>,
}

impl Frames {
    unsafe fn next(
        &mut self,
        shared: &Shared,
        engine: &IMFMediaEngineEx,
    ) -> Result<Option<VideoFrame>> {
        unsafe {
            let (mut width, mut height) = (0, 0);
            engine.GetNativeVideoSize(Some(&mut width), Some(&mut height))?;
            if width == 0 || height == 0 {
                return Ok(None);
            }
            if self.size != (width, height) {
                self.size = (width, height);
                self.textures = None;
                self.pool.clear();
            }
            let (drawn, readable) = match &self.textures {
                Some(textures) => textures,
                None => self.textures.insert(create_textures(shared, width, height)?),
            };
            let whole = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            engine.TransferVideoFrame(drawn, None, &whole, None)?;
            shared.context.CopyResource(readable, drawn);

            let row = width as usize * 4;
            let mut pixels = match self.pool.iter().position(|used| Arc::strong_count(used) == 1) {
                Some(index) => self.pool.swap_remove(index),
                None => Arc::new(vec![0; row * height as usize]),
            };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            shared
                .context
                .Map(readable, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            if let Some(pixels) = Arc::get_mut(&mut pixels) {
                for (y, into) in pixels.chunks_exact_mut(row).enumerate() {
                    let from = (mapped.pData as *const u8).add(y * mapped.RowPitch as usize);
                    std::ptr::copy_nonoverlapping(from, into.as_mut_ptr(), row);
                }
            }
            shared.context.Unmap(readable, 0);

            if self.pool.len() < 4 {
                self.pool.push(pixels.clone());
            }
            Ok(VideoFrame::new(width as i32, height as i32, Arc::new(Pixels(pixels))))
        }
    }
}

unsafe fn create_textures(
    shared: &Shared,
    width: u32,
    height: u32,
) -> Result<(ID3D11Texture2D, ID3D11Texture2D)> {
    let mut description = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let create = |description: &D3D11_TEXTURE2D_DESC| {
        let mut texture = None;
        unsafe { shared.device.CreateTexture2D(description, None, Some(&mut texture))? };
        texture.ok_or_else(windows::core::Error::empty)
    };
    let drawn = create(&description)?;
    description.Usage = D3D11_USAGE_STAGING;
    description.BindFlags = 0;
    description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    Ok((drawn, create(&description)?))
}

pub fn ranges(times: Result<IMFMediaTimeRange>) -> Vec<Range<f64>> {
    let Ok(times) = times else {
        return Vec::new();
    };
    unsafe {
        (0..times.GetLength())
            .filter_map(|index| Some(times.GetStart(index).ok()?..times.GetEnd(index).ok()?))
            .collect()
    }
}

fn backend(error: windows::core::Error) -> PlayerError {
    PlayerError::Backend(error.to_string())
}

impl MallocSizeOf for WindowsPlayer {
    fn size_of(&self, _: &mut MallocSizeOfOps) -> usize {
        match &self.0.source {
            Source::Download(download) => download.update(|bytes| bytes.held() as usize),
            Source::MediaSource(_) => 0,
        }
    }
}

impl Player for WindowsPlayer {
    fn play(&self) -> std::result::Result<(), PlayerError> {
        self.0.wanted().playing = true;
        self.0.changed.notify_all();
        if let Source::Download(download) = &self.0.source {
            download.update(|bytes| bytes.played = true);
        }
        match self.0.engine.get() {
            Some(engine) => unsafe { engine.0.Play() }.map_err(backend),
            None => Ok(()),
        }
    }

    fn pause(&self) -> std::result::Result<(), PlayerError> {
        self.0.wanted().playing = false;
        match self.0.engine.get() {
            Some(engine) => unsafe { engine.0.Pause() }.map_err(backend),
            None => Ok(()),
        }
    }

    fn paused(&self) -> bool {
        !self.0.wanted().playing
    }

    fn can_resume(&self) -> bool {
        true
    }

    fn stop(&self) -> std::result::Result<(), PlayerError> {
        self.close();
        Ok(())
    }

    fn seek(&self, time: f64) -> std::result::Result<(), PlayerError> {
        self.0.wanted().seek = Some(time);
        match self.0.engine.get() {
            // Before that, the engine seeks when it knows the file.
            Some(engine) if unsafe { engine.0.GetReadyState() } > 0 => {
                unsafe { engine.0.SetCurrentTime(time) }.map_err(backend)
            },
            _ => Ok(()),
        }
    }

    fn seekable(&self) -> Vec<Range<f64>> {
        let Some(engine) = self.0.engine.get() else {
            return Vec::new();
        };
        let duration = unsafe { engine.0.GetDuration() };
        if duration.is_finite() && duration > 0. {
            return vec![0.0..duration];
        }
        ranges(unsafe { engine.0.GetSeekable() })
    }

    fn set_mute(&self, muted: bool) -> std::result::Result<(), PlayerError> {
        let mut wanted = self.0.wanted();
        wanted.muted = muted;
        let muted = muted || wanted.tab_muted;
        drop(wanted);
        match self.0.engine.get() {
            Some(engine) => unsafe { engine.0.SetMuted(muted) }.map_err(backend),
            None => Ok(()),
        }
    }

    fn muted(&self) -> bool {
        self.0.wanted().muted
    }

    fn set_volume(&self, volume: f64) -> std::result::Result<(), PlayerError> {
        self.0.wanted().volume = volume;
        match self.0.engine.get() {
            Some(engine) => unsafe { engine.0.SetVolume(volume) }.map_err(backend),
            None => Ok(()),
        }
    }

    fn volume(&self) -> f64 {
        self.0.wanted().volume
    }

    fn set_input_size(&self, size: u64) -> std::result::Result<(), PlayerError> {
        if let Source::Download(download) = &self.0.source {
            download.update(|bytes| bytes.length = Some(size));
        }
        Ok(())
    }

    fn set_seekable(&self, seekable: bool) -> std::result::Result<(), PlayerError> {
        if let Source::Download(download) = &self.0.source {
            download.update(|bytes| bytes.seekable = seekable);
            // This is said at the start of every response. Its data is held
            // back until the player asks for it.
            self.0.events.send(PlayerEvent::NeedData);
        }
        Ok(())
    }

    fn set_download_buffering_enabled(&self, _: bool) -> std::result::Result<(), PlayerError> {
        Ok(())
    }

    fn set_playback_rate(&self, rate: f64) -> std::result::Result<(), PlayerError> {
        self.0.wanted().rate = rate;
        match self.0.engine.get() {
            Some(engine) => unsafe { engine.0.SetPlaybackRate(rate) }.map_err(backend),
            None => Ok(()),
        }
    }

    fn playback_rate(&self) -> f64 {
        self.0.wanted().rate
    }

    fn push_data(&self, data: Vec<u8>) -> std::result::Result<(), PlayerError> {
        let Source::Download(download) = &self.0.source else {
            return Err(PlayerError::BufferPushFailed);
        };
        let (start, enough) = download.update(|bytes| {
            bytes.push(&data);
            let mut start = [0; 16];
            let start = (bytes.read(0, &mut start) == Some(16)).then_some(start);
            let enough = bytes.has_enough();
            bytes.paused = enough;
            (start, enough)
        });
        if let Some(start) = start {
            self.0.start(types::extension(&start));
        }
        if enough { Err(PlayerError::EnoughData) } else { Ok(()) }
    }

    fn end_of_stream(&self) -> std::result::Result<(), PlayerError> {
        if let Source::Download(download) = &self.0.source {
            download.update(|bytes| bytes.finish());
        }
        self.0.start("mp4");
        Ok(())
    }

    fn buffered(&self) -> Vec<Range<f64>> {
        match self.0.engine.get() {
            Some(engine) => ranges(unsafe { engine.0.GetBuffered() }),
            None => Vec::new(),
        }
    }

    fn set_stream(&self, _: &MediaStreamId, _: bool) -> std::result::Result<(), PlayerError> {
        Err(PlayerError::SetStreamFailed)
    }

    fn render_use_gl(&self) -> bool {
        false
    }

    fn set_audio_track(&self, _: i32, _: bool) -> std::result::Result<(), PlayerError> {
        Ok(())
    }

    fn set_video_track(&self, _: i32, _: bool) -> std::result::Result<(), PlayerError> {
        Ok(())
    }
}

impl Inner {
    /// Tells the media thread that it can open the file.
    fn start(&self, extension: &'static str) {
        let mut wanted = self.wanted();
        if wanted.has_start.is_none() {
            wanted.has_start = Some(extension);
            self.changed.notify_all();
        }
    }
}

impl MediaInstance for WindowsPlayer {
    fn get_id(&self) -> usize {
        self.0.id
    }

    fn mute(&self, muted: bool) -> std::result::Result<(), MediaInstanceError> {
        let mut wanted = self.0.wanted();
        wanted.tab_muted = muted;
        let muted = muted || wanted.muted;
        drop(wanted);
        if let Some(engine) = self.0.engine.get() {
            unsafe { engine.0.SetMuted(muted) }.map_err(|_| MediaInstanceError)?;
        }
        Ok(())
    }

    fn suspend(&self) -> std::result::Result<(), MediaInstanceError> {
        if let Some(engine) = self.0.engine.get() {
            unsafe { engine.0.Pause() }.map_err(|_| MediaInstanceError)?;
        }
        Ok(())
    }

    fn resume(&self) -> std::result::Result<(), MediaInstanceError> {
        if let Some(engine) = self.0.engine.get() &&
            self.0.wanted().playing
        {
            unsafe { engine.0.Play() }.map_err(|_| MediaInstanceError)?;
        }
        Ok(())
    }
}
