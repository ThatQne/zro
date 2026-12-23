//! Media Source Extensions: media that script hands over in pieces.
//!
//! <https://w3c.github.io/media-source/>

use std::ops::Range;
use std::sync::Arc;

use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{BOOL, BSTR, HRESULT, IUnknown, Interface, OutRef, Ref, Result, implement};

use crate::engine;
use crate::player::ranges;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SourceEvent {
    Open,
    Ended,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BufferEvent {
    /// What was appended or removed is done.
    Done,
    Error,
}

type Callback<T> = Box<dyn Fn(T) + Send + Sync>;

#[derive(Clone)]
pub struct MediaSource(Arc<IMFMediaSourceExtension>);

// SAFETY: these objects are free-threaded.
unsafe impl Send for MediaSource {}
unsafe impl Sync for MediaSource {}

impl MediaSource {
    pub fn new(callback: Callback<SourceEvent>) -> Option<Self> {
        let shared = engine::shared()?;
        let create = || unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes: IMFAttributes =
                attributes.ok_or_else(windows::core::Error::empty)?;
            let notify: IMFMediaSourceExtensionNotify = SourceNotify(callback).into();
            attributes.SetUnknown(&MF_MSE_CALLBACK, &notify)?;
            shared
                .factory
                .cast::<IMFMediaEngineClassFactoryEx>()?
                .CreateMediaSourceExtension(0, &attributes)
        };
        create()
            .inspect_err(|error| log::warn!("Could not create a media source: {error}"))
            .ok()
            .map(|source| Self(Arc::new(source)))
    }

    pub fn add_buffer(&self, mime: &str, callback: Callback<BufferEvent>) -> Result<SourceBuffer> {
        let notify: IMFSourceBufferNotify = BufferNotify(callback).into();
        unsafe { self.0.AddSourceBuffer(&BSTR::from(mime), &notify) }
            .map(|buffer| SourceBuffer(Arc::new(buffer)))
    }

    pub fn remove_buffer(&self, buffer: &SourceBuffer) -> Result<()> {
        unsafe { self.0.RemoveSourceBuffer(&*buffer.0) }
    }

    pub fn duration(&self) -> f64 {
        unsafe { self.0.GetDuration() }
    }

    pub fn set_duration(&self, duration: f64) -> Result<()> {
        unsafe { self.0.SetDuration(duration) }
    }

    /// `error` is why there is no more: the network or a decoder, or nothing.
    pub fn end(&self, error: Option<EndError>) -> Result<()> {
        let error = match error {
            None => MF_MSE_ERROR_NOERROR,
            Some(EndError::Network) => MF_MSE_ERROR_NETWORK,
            Some(EndError::Decode) => MF_MSE_ERROR_DECODE,
        };
        unsafe { self.0.SetEndOfStream(error) }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum EndError {
    Network,
    Decode,
}

#[derive(Clone)]
pub struct SourceBuffer(Arc<IMFSourceBuffer>);

// SAFETY: these objects are free-threaded.
unsafe impl Send for SourceBuffer {}
unsafe impl Sync for SourceBuffer {}

impl SourceBuffer {
    pub fn append(&self, data: &[u8]) -> Result<()> {
        unsafe { self.0.Append(data) }
    }

    pub fn abort(&self) -> Result<()> {
        unsafe { self.0.Abort() }
    }

    pub fn remove(&self, times: Range<f64>) -> Result<()> {
        unsafe { self.0.Remove(times.start, times.end) }
    }

    pub fn buffered(&self) -> Vec<Range<f64>> {
        ranges(unsafe { self.0.GetBuffered() })
    }

    pub fn timestamp_offset(&self) -> f64 {
        unsafe { self.0.GetTimeStampOffset() }
    }

    pub fn set_timestamp_offset(&self, offset: f64) -> Result<()> {
        unsafe { self.0.SetTimeStampOffset(offset) }
    }

    pub fn set_append_window(&self, times: Range<f64>) -> Result<()> {
        unsafe {
            self.0.SetAppendWindowStart(times.start)?;
            self.0.SetAppendWindowEnd(times.end)
        }
    }
}

#[implement(IMFMediaSourceExtensionNotify)]
struct SourceNotify(Callback<SourceEvent>);

impl IMFMediaSourceExtensionNotify_Impl for SourceNotify_Impl {
    fn OnSourceOpen(&self) {
        (self.0)(SourceEvent::Open)
    }

    fn OnSourceEnded(&self) {
        (self.0)(SourceEvent::Ended)
    }

    fn OnSourceClose(&self) {
        (self.0)(SourceEvent::Close)
    }
}

#[implement(IMFSourceBufferNotify)]
struct BufferNotify(Callback<BufferEvent>);

impl IMFSourceBufferNotify_Impl for BufferNotify_Impl {
    fn OnUpdateStart(&self) {}

    fn OnAbort(&self) {}

    fn OnError(&self, code: HRESULT) {
        log::warn!("Appending media failed: {code:?}");
        (self.0)(BufferEvent::Error)
    }

    fn OnUpdate(&self) {}

    fn OnUpdateEnd(&self) {
        (self.0)(BufferEvent::Done)
    }
}

/// Gives a media engine the media source when it looks for what to play.
#[implement(IMFMediaEngineExtension)]
pub struct Extension(pub MediaSource);

impl IMFMediaEngineExtension_Impl for Extension_Impl {
    fn CanPlayType(&self, _: BOOL, _: &BSTR) -> Result<MF_MEDIA_ENGINE_CANPLAY> {
        Ok(MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED)
    }

    fn BeginCreateObject(
        &self,
        _: &BSTR,
        _: Ref<IMFByteStream>,
        kind: MF_OBJECT_TYPE,
        cookie: OutRef<IUnknown>,
        callback: Ref<IMFAsyncCallback>,
        context: Ref<IUnknown>,
    ) -> Result<()> {
        let _ = cookie.write(None);
        if kind != MF_OBJECT_MEDIASOURCE {
            return Err(MF_E_UNEXPECTED.into());
        }
        let source: IUnknown = self.0.0.cast()?;
        unsafe {
            let result = MFCreateAsyncResult(&source, callback.as_ref(), context.as_ref())?;
            result.SetStatus(S_OK)?;
            MFInvokeCallback(&result)
        }
    }

    fn CancelObjectCreation(&self, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }

    fn EndCreateObject(&self, result: Ref<IMFAsyncResult>) -> Result<IUnknown> {
        unsafe { result.ok()?.GetObject() }
    }
}
