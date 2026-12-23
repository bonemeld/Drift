//! The microphone: which there are, and one listened to on a thread of its own until it is dropped.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

/// Why a microphone gives nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Windows keeps apps from the microphone.
    Denied,
    Missing,
    Failed,
}

pub enum Heard {
    Started,
    Block(Vec<i16>),
    Lost(Trouble),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// An open microphone, closed when dropped.
pub struct Mic(Arc<AtomicBool>);

impl Drop for Mic {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Opens `device`, or the system's own choice when it is not there, and hands on what it hears.
pub fn listen(device: Option<String>) -> (Mic, UnboundedReceiver<Heard>) {
    let (said, heard) = unbounded_channel();
    let closed = Arc::new(AtomicBool::new(false));
    let mic = Mic(closed.clone());
    std::thread::spawn(move || {
        if let Err(trouble) = native::listen(device.as_deref(), &closed, &said) {
            said.send(Heard::Lost(trouble)).ok();
        }
    });
    (mic, heard)
}

pub fn devices() -> Vec<Device> {
    native::devices()
}

#[cfg(windows)]
mod native {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use tokio::sync::mpsc::UnboundedSender;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AudioCategory_Speech, AudioClientProperties, DEVICE_STATE_ACTIVE,
        IAudioCaptureClient, IAudioClient2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM,
        WAVEFORMATEX, eCapture, eConsole,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
    use windows::core::{HSTRING, Result};

    use super::super::phrases::{BLOCK, RATE};
    use super::{Device, Heard, Trouble};
    use crate::winrt;

    /// How much the system holds for us, in its 100 ns units, and how often it is emptied.
    const HELD: i64 = 2_000_000;
    const EVERY: Duration = Duration::from_millis(20);

    impl From<windows::core::Error> for Trouble {
        fn from(error: windows::core::Error) -> Self {
            match error.code() {
                code if code == E_ACCESSDENIED => Self::Denied,
                code if code == ERROR_NOT_FOUND.to_hresult() => Self::Missing,
                _ => Self::Failed,
            }
        }
    }

    fn all() -> Result<IMMDeviceEnumerator> {
        winrt::ready();
        // SAFETY: the thread is in an apartment, and the class is the system's own.
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
    }

    fn described(device: &IMMDevice) -> Result<Device> {
        // SAFETY: `device` is live; its id is copied before the string it came in is freed.
        unsafe {
            let id = device.GetId()?;
            let text = id.to_string();
            CoTaskMemFree(Some(id.as_ptr().cast()));
            let name = device
                .OpenPropertyStore(STGM_READ)?
                .GetValue(&PKEY_Device_FriendlyName)?;
            Ok(Device {
                id: text?,
                name: name.to_string(),
            })
        }
    }

    pub fn devices() -> Vec<Device> {
        let read = || -> Result<Vec<Device>> {
            // SAFETY: plain calls on live interfaces, each index below the count just read.
            unsafe {
                let found = all()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
                Ok((0..found.GetCount()?)
                    .filter_map(|at| described(&found.Item(at).ok()?).ok())
                    .collect())
            }
        };
        read().unwrap_or_default()
    }

    /// The microphone asked for while it is plugged in, else the system's own choice.
    fn chosen(wanted: Option<&str>) -> Result<IMMDevice> {
        let all = all()?;
        // SAFETY: plain calls on live interfaces.
        let named = wanted.and_then(|id| unsafe {
            let device = all.GetDevice(&HSTRING::from(id)).ok()?;
            (device.GetState().ok()? == DEVICE_STATE_ACTIVE).then_some(device)
        });
        match named {
            Some(device) => Ok(device),
            // SAFETY: as above.
            None => unsafe { all.GetDefaultAudioEndpoint(eCapture, eConsole) },
        }
    }

    fn start(wanted: Option<&str>) -> Result<(IAudioClient2, IAudioCaptureClient)> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let speech = AudioClientProperties {
            cbSize: size_of::<AudioClientProperties>() as u32,
            eCategory: AudioCategory_Speech,
            ..Default::default()
        };
        // SAFETY: the pointers are to locals that outlive the calls, and Initialize comes before GetService.
        unsafe {
            let client: IAudioClient2 = chosen(wanted)?.Activate(CLSCTX_ALL, None)?;
            // Only asks a driver that has them for its speech effects.
            client.SetClientProperties(&raw const speech).ok();
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, HELD, 0, &raw const format, None)?;
            let reader = client.GetService()?;
            client.Start()?;
            Ok((client, reader))
        }
    }

    /// Moves what the system holds into `samples`.
    fn empty(reader: &IAudioCaptureClient, samples: &mut Vec<i16>) -> Result<()> {
        // SAFETY: between GetBuffer and ReleaseBuffer `data` is `frames` samples of the format asked for.
        unsafe {
            while reader.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                reader.GetBuffer(&raw mut data, &raw mut frames, &raw mut flags, None, None)?;
                let count = frames as usize;
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    samples.resize(samples.len() + count, 0);
                } else {
                    samples.extend_from_slice(std::slice::from_raw_parts(data.cast::<i16>(), count));
                }
                reader.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }

    pub fn listen(
        wanted: Option<&str>,
        closed: &AtomicBool,
        said: &UnboundedSender<Heard>,
    ) -> std::result::Result<(), Trouble> {
        let (client, reader) = start(wanted)?;
        said.send(Heard::Started).ok();
        let mut samples = Vec::new();
        while !closed.load(Ordering::Relaxed) {
            empty(&reader, &mut samples)?;
            let whole = samples.len() - samples.len() % BLOCK;
            for block in samples.drain(..whole).collect::<Vec<_>>().chunks(BLOCK) {
                said.send(Heard::Block(block.to_vec())).ok();
            }
            std::thread::sleep(EVERY);
        }
        // SAFETY: the client is live.
        unsafe { client.Stop() }?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod native {
    use std::sync::atomic::AtomicBool;

    use tokio::sync::mpsc::UnboundedSender;

    use super::{Device, Heard, Trouble};

    pub fn devices() -> Vec<Device> {
        Vec::new()
    }

    pub fn listen(_: Option<&str>, _: &AtomicBool, _: &UnboundedSender<Heard>) -> Result<(), Trouble> {
        Err(Trouble::Missing)
    }
}
