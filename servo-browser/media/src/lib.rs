/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Media playback for Servo with the decoders that Windows comes with, instead
//! of GStreamer, which would have to be shipped with the browser.
//!
//! What is not about playing files or media sources (web audio, WebRTC, capture
//! devices) goes to Servo's placeholder.

#![cfg(windows)]

mod bytes;
mod engine;
mod player;
pub mod source;
mod stream;
pub mod types;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use servo_base::generic_channel::GenericCallback;
use servo_media::{Backend, ServoMedia, SupportsMediaType};
use servo_media_audio::context::{AudioContext, AudioContextOptions};
use servo_media_audio::sink::AudioSinkError;
use servo_media_dummy::DummyBackend;
use servo_media_player::audio::AudioRenderer;
use servo_media_player::context::PlayerGLContext;
use servo_media_player::video::VideoFrameRenderer;
use servo_media_player::{Player, PlayerEvent, StreamType};
use servo_media_streams::capture::MediaTrackConstraintSet;
use servo_media_streams::device_monitor::MediaDeviceMonitor;
use servo_media_streams::registry::MediaStreamId;
use servo_media_streams::{MediaOutput, MediaSocket, MediaStreamType};
use servo_media_traits::ClientContextId;
use servo_media_webrtc::{WebRtcController, WebRtcSignaller};

use crate::player::{Events, Source, WindowsPlayer};
use crate::source::MediaSource;
use crate::stream::Download;

type Players = HashMap<ClientContextId, Vec<Weak<Mutex<WindowsPlayer>>>>;

/// The players of each page, to silence or stop them from outside.
static PLAYERS: Mutex<Option<Players>> = Mutex::new(None);

/// Makes this the media backend. Has to be called before Servo starts, which
/// keeps the first backend it gets.
pub fn init() {
    ServoMedia::init_with_backend(|| Box::new(WindowsBackend));
    ServoMedia::get();
}

pub fn can_play_type(mime: &str) -> types::Support {
    types::support(mime, engine::optional_codecs())
}

/// The types that a media source takes: complete ones that name their codecs.
pub fn is_source_type_supported(mime: &str) -> bool {
    let (essence, _) = types::split(mime);
    let takes = matches!(
        essence.as_str(),
        "video/mp4" | "audio/mp4" | "video/webm" | "audio/webm"
    );
    // The first question about media is a good time to get ready for it.
    static WARM: std::sync::Once = std::sync::Once::new();
    WARM.call_once(|| {
        std::thread::spawn(engine::shared);
    });
    takes && can_play_type(mime) != types::Support::No
}

fn register(id: &ClientContextId, player: WindowsPlayer) -> Arc<Mutex<dyn Player>> {
    let player = Arc::new(Mutex::new(player));
    let mut players = PLAYERS.lock().unwrap_or_else(|error| error.into_inner());
    let players = players.get_or_insert_default();
    players.retain(|_, players| {
        players.retain(|player| player.strong_count() > 0);
        !players.is_empty()
    });
    players.entry(*id).or_default().push(Arc::downgrade(&player));
    player
}

fn with_players(id: &ClientContextId, act: impl Fn(&WindowsPlayer)) {
    let players: Vec<_> = PLAYERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .flat_map(|players| players.get(id))
        .flatten()
        .filter_map(Weak::upgrade)
        .collect();
    for player in players {
        act(&player.lock().unwrap_or_else(|error| error.into_inner()));
    }
}

/// A player for what script appends to the buffers of `source`.
pub fn create_source_player(
    id: &ClientContextId,
    source: MediaSource,
    events: GenericCallback<PlayerEvent>,
    video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
) -> Arc<Mutex<dyn Player>> {
    register(
        id,
        WindowsPlayer::new(Events::new(events), Source::MediaSource(source), video_renderer),
    )
}

struct WindowsBackend;

impl Backend for WindowsBackend {
    fn create_player(
        &self,
        id: &ClientContextId,
        stream_type: StreamType,
        sender: GenericCallback<PlayerEvent>,
        video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
        audio_renderer: Option<Arc<Mutex<dyn AudioRenderer>>>,
        gl_context: Box<dyn PlayerGLContext>,
    ) -> Arc<Mutex<dyn Player>> {
        if stream_type == StreamType::Stream {
            return DummyBackend.create_player(
                id,
                stream_type,
                sender,
                video_renderer,
                audio_renderer,
                gl_context,
            );
        }
        let events = Events::new(sender);
        let download = Download::new(events.clone());
        register(
            id,
            WindowsPlayer::new(events, Source::Download(download), video_renderer),
        )
    }

    fn create_audiostream(&self) -> MediaStreamId {
        DummyBackend.create_audiostream()
    }

    fn create_videostream(&self) -> MediaStreamId {
        DummyBackend.create_videostream()
    }

    fn create_stream_output(&self) -> Box<dyn MediaOutput> {
        DummyBackend.create_stream_output()
    }

    fn create_stream_and_socket(
        &self,
        ty: MediaStreamType,
    ) -> (Box<dyn MediaSocket>, MediaStreamId) {
        DummyBackend.create_stream_and_socket(ty)
    }

    fn create_audioinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        DummyBackend.create_audioinput_stream(set)
    }

    fn create_videoinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        DummyBackend.create_videoinput_stream(set)
    }

    fn create_audio_context(
        &self,
        id: &ClientContextId,
        options: AudioContextOptions,
    ) -> Result<Arc<Mutex<AudioContext>>, AudioSinkError> {
        DummyBackend.create_audio_context(id, options)
    }

    fn create_webrtc(&self, signaller: Box<dyn WebRtcSignaller>) -> WebRtcController {
        DummyBackend.create_webrtc(signaller)
    }

    fn can_play_type(&self, media_type: &str) -> SupportsMediaType {
        match can_play_type(media_type) {
            types::Support::No => SupportsMediaType::No,
            types::Support::Maybe => SupportsMediaType::Maybe,
            types::Support::Probably => SupportsMediaType::Probably,
        }
    }

    fn mute(&self, id: &ClientContextId, muted: bool) {
        with_players(id, |player| {
            let _ = servo_media_traits::MediaInstance::mute(player, muted);
        });
    }

    fn suspend(&self, id: &ClientContextId) {
        with_players(id, |player| {
            let _ = servo_media_traits::MediaInstance::suspend(player);
        });
    }

    fn resume(&self, id: &ClientContextId) {
        with_players(id, |player| {
            let _ = servo_media_traits::MediaInstance::resume(player);
        });
    }

    fn get_device_monitor(&self) -> Box<dyn MediaDeviceMonitor> {
        DummyBackend.get_device_monitor()
    }
}
