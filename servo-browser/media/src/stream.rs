//! A media file that is still being downloaded, as Media Foundation reads it.

use std::sync::{Arc, Mutex, MutexGuard};

use servo_base::generic_channel;
use servo_media_player::{PlayerEvent, SeekLock};
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, S_OK};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{BOOL, HRESULT, IUnknown, Interface, Ref, Result, implement};

use crate::bytes::Bytes;
use crate::player::Events;

struct PendingRead {
    at: u64,
    buffer: *mut u8,
    size: usize,
    result: IMFAsyncResult,
}

#[derive(Default)]
struct State {
    bytes: Bytes,
    position: u64,
    reads: Vec<PendingRead>,
    /// How much was read for a result, until `EndRead` asks.
    finished: Vec<(usize, u32)>,
    /// Whether script was asked to download from elsewhere.
    asked: bool,
    /// Where the last download that was asked for starts.
    asked_at: Option<u64>,
    closed: bool,
}

// SAFETY: the buffers belong to the reads, which own them until they complete.
unsafe impl Send for State {}

pub struct Download {
    state: Mutex<State>,
    events: Events,
}

impl Download {
    pub fn new(events: Events) -> Arc<Self> {
        Arc::new(Self { state: Default::default(), events })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Changes what is known of the file and answers the reads that can be now.
    pub fn update<R>(self: &Arc<Self>, change: impl FnOnce(&mut Bytes) -> R) -> R {
        let mut state = self.state();
        let result = change(&mut state.bytes);
        self.answer(state);
        result
    }

    /// Fails all reads, so that nothing waits for a download that is over.
    pub fn close(self: &Arc<Self>) {
        let mut state = self.state();
        state.closed = true;
        self.answer(state);
    }

    fn answer(self: &Arc<Self>, mut state: MutexGuard<'_, State>) {
        let mut done: Vec<(IMFAsyncResult, HRESULT)> = Vec::new();
        let mut ask_for = None;
        for read in std::mem::take(&mut state.reads) {
            if state.closed {
                state.finished.push((read.result.as_raw() as usize, 0));
                done.push((read.result, E_FAIL));
                continue;
            }
            // SAFETY: whoever started the read keeps the buffer until it is told
            // that the read is over.
            let buffer = unsafe { std::slice::from_raw_parts_mut(read.buffer, read.size) };
            match state.bytes.read(read.at, buffer) {
                Some(size) => {
                    state.finished.push((read.result.as_raw() as usize, size as u32));
                    done.push((read.result, S_OK));
                },
                None => {
                    ask_for = ask_for.or(state.bytes.missing(read.at));
                    state.reads.push(read);
                },
            }
        }
        let ask_for = ask_for.or_else(|| state.bytes.resume_at());
        if let Some(at) = ask_for &&
            !state.asked &&
            !state.closed
        {
            if state.asked_at == Some(at) && state.bytes.complete {
                // The server ended before the file did.
                state.bytes.length = Some(at);
                return self.answer(state);
            }
            state.asked = true;
            state.asked_at = Some(at);
            self.ask(at);
        }
        drop(state);
        for (result, status) in done {
            unsafe {
                let _ = result.SetStatus(status);
                if let Err(error) = MFInvokeCallback(&result) {
                    log::warn!("Could not answer a read: {error}");
                }
            }
        }
    }

    /// Asks script to download from `at` on instead.
    fn ask(self: &Arc<Self>, at: u64) {
        let Some((lock_channel, answers)) = generic_channel::channel() else {
            return;
        };
        let this = self.clone();
        self.events
            .send(PlayerEvent::SeekData(at, SeekLock { lock_channel }));
        std::thread::spawn(move || {
            let answer = answers.recv();
            let mut state = this.state();
            state.asked = false;
            if let Ok((true, _)) = &answer {
                state.bytes.arrive_at(at);
            }
            this.answer(state);
            if let Ok((_, done)) = answer {
                let _ = done.send(());
            }
        });
    }
}

#[implement(IMFByteStream)]
pub struct Stream(pub Arc<Download>);

impl IMFByteStream_Impl for Stream_Impl {
    fn GetCapabilities(&self) -> Result<u32> {
        let mut capabilities = MFBYTESTREAM_IS_READABLE | MFBYTESTREAM_IS_SEEKABLE;
        if !self.0.state().bytes.complete {
            capabilities |= MFBYTESTREAM_IS_PARTIALLY_DOWNLOADED;
        }
        Ok(capabilities)
    }

    fn GetLength(&self) -> Result<u64> {
        // All bits set stands for a length that is not known.
        Ok(self.0.state().bytes.length.unwrap_or(u64::MAX))
    }

    fn SetLength(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetCurrentPosition(&self) -> Result<u64> {
        Ok(self.0.state().position)
    }

    fn SetCurrentPosition(&self, position: u64) -> Result<()> {
        self.0.state().position = position;
        Ok(())
    }

    fn IsEndOfStream(&self) -> Result<BOOL> {
        let state = self.0.state();
        Ok(state.bytes.length.is_some_and(|length| state.position >= length).into())
    }

    fn Read(&self, buffer: *mut u8, size: u32, read: *mut u32) -> Result<()> {
        loop {
            let mut state = self.0.state();
            if state.closed {
                return Err(E_FAIL.into());
            }
            let at = state.position;
            // SAFETY: the caller passes a buffer of this size.
            let into = unsafe { std::slice::from_raw_parts_mut(buffer, size as usize) };
            if let Some(count) = state.bytes.read(at, into) {
                state.position = at + count as u64;
                if !read.is_null() {
                    unsafe { *read = count as u32 };
                }
                return Ok(());
            }
            let missing = state.bytes.missing(at);
            if let Some(from) = missing &&
                !state.asked
            {
                state.asked = true;
                state.asked_at = Some(from);
                self.0.ask(from);
            }
            drop(state);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn BeginRead(
        &self,
        buffer: *mut u8,
        size: u32,
        callback: Ref<IMFAsyncCallback>,
        context: Ref<IUnknown>,
    ) -> Result<()> {
        let result = unsafe { MFCreateAsyncResult(None, callback.as_ref(), context.as_ref())? };
        let mut state = self.0.state();
        let at = state.position;
        state.reads.push(PendingRead { at, buffer, size: size as usize, result });
        self.0.answer(state);
        Ok(())
    }

    fn EndRead(&self, result: Ref<IMFAsyncResult>) -> Result<u32> {
        let result = result.ok()?;
        let key = result.as_raw() as usize;
        let mut state = self.0.state();
        let index = state.finished.iter().position(|(result, _)| *result == key);
        let count = index.map_or(0, |index| state.finished.swap_remove(index).1);
        unsafe { result.GetStatus()? };
        state.position += count as u64;
        Ok(count)
    }

    fn Write(&self, _: *const u8, _: u32) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn BeginWrite(
        &self,
        _: *const u8,
        _: u32,
        _: Ref<IMFAsyncCallback>,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EndWrite(&self, _: Ref<IMFAsyncResult>) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn Seek(&self, origin: MFBYTESTREAM_SEEK_ORIGIN, offset: i64, _: u32) -> Result<u64> {
        let mut state = self.0.state();
        let from = if origin == msoBegin { 0 } else { state.position };
        state.position = from.saturating_add_signed(offset);
        Ok(state.position)
    }

    fn Flush(&self) -> Result<()> {
        Ok(())
    }

    fn Close(&self) -> Result<()> {
        Ok(())
    }
}
