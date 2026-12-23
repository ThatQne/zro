//! What all players share: Media Foundation, the graphics device that decodes
//! video and the factory of media engines.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree,
};
use windows::core::{GUID, Interface, Result};

use crate::types::Optional;

pub struct Shared {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub manager: IMFDXGIDeviceManager,
    pub factory: IMFMediaEngineClassFactory,
}

// SAFETY: these objects are free-threaded, and the device is set to protect
// itself from being used by more than one thread.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

/// Makes COM and Media Foundation usable from every thread of the process that
/// has not chosen an apartment for itself.
fn start() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| unsafe {
        let started = CoIncrementMTAUsage()
            .and_then(|_| MFStartup(MF_VERSION, MFSTARTUP_FULL));
        if let Err(error) = &started {
            log::warn!("Media Foundation is not available: {error}");
        }
        started.is_ok()
    })
}

pub fn shared() -> Option<&'static Shared> {
    static SHARED: OnceLock<Option<Shared>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            if !start() {
                return None;
            }
            unsafe { create() }
                .inspect_err(|error| log::warn!("Could not set up video decoding: {error}"))
                .ok()
        })
        .as_ref()
}

unsafe fn create() -> Result<Shared> {
    unsafe {
        let mut device = None;
        let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let mut create = |driver, flags| {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        };
        create(D3D_DRIVER_TYPE_HARDWARE, flags)
            .or_else(|_| create(D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT))?;
        let device: ID3D11Device = device.ok_or_else(windows::core::Error::empty)?;
        let _ = device
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);

        let mut token = 0;
        let mut manager = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager: IMFDXGIDeviceManager = manager.ok_or_else(windows::core::Error::empty)?;
        manager.ResetDevice(&device, token)?;

        Ok(Shared {
            context: device.GetImmediateContext()?,
            factory: CoCreateInstance(
                &CLSID_MFMediaEngineClassFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )?,
            device,
            manager,
        })
    }
}

/// The codecs that come with an extension of Windows or the graphics card.
pub fn optional_codecs() -> Optional {
    static CODECS: OnceLock<Optional> = OnceLock::new();
    *CODECS.get_or_init(|| {
        if !start() {
            return Optional::default();
        }
        Optional {
            vp9: has_decoder(MFVideoFormat_VP90),
            av1: has_decoder(MFVideoFormat_AV1),
            hevc: has_decoder(MFVideoFormat_HEVC),
        }
    })
}

fn has_decoder(subtype: GUID) -> bool {
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: subtype,
    };
    let mut found: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0;
    let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE;
    unsafe {
        let result = MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            flags,
            Some(&input),
            None,
            &mut found,
            &mut count,
        );
        if !found.is_null() {
            for index in 0..count as usize {
                drop(found.add(index).read());
            }
            CoTaskMemFree(Some(found as *const c_void));
        }
        result.is_ok() && count > 0
    }
}
