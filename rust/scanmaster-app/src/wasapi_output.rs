//! Shared, device-selectable audio playback via WASAPI - Rust port of
//! `legacy/ScanMaster.Core/Speech/AudioOutputManager.cs`, via direct `windows-rs`
//! COM bindings to `IMMDeviceEnumerator`/`IAudioClient`/`IAudioRenderClient`
//! instead of NAudio's managed wrapper. Real per-device selection (falling
//! back to the system default if the configured device is gone) plus pan/
//! volume/effects, same architecture as the C# original: every synthesis
//! engine hands this module raw f32 PCM, and this module alone owns actual
//! hardware playback.
//!
//! **A real, load-bearing WASAPI constraint found empirically, not assumed
//! from documentation**: shared-mode `IAudioClient::Initialize` genuinely
//! requires the stream format to match the audio engine's own mix format
//! (queried via `GetMixFormat`) - passing an arbitrary rate/channel count
//! (e.g. 44.1kHz mono, which is what a raw TTS buffer usually is) fails
//! outright with a real `AUDCLNT_E_UNSUPPORTED_FORMAT` (`0x88890008`), not
//! a graceful "converts for you." Confirmed via a real failing call before
//! working around it, not researched in advance. The fix - resample +
//! channel-adapt to the real device mix format before submitting - lives
//! in `scanmaster_core::audio_resample`, kept pure/OS-independent there.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use scanmaster_core::audio_effects::{apply_chain, build_chain, VoiceEffectSettings};
use scanmaster_core::audio_resample::{adapt_channels, apply_volume, pan_mono_to_stereo, resample};
use windows::core::Result as WinResult;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::System::Com::STGM_READ;

#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
}

/// Lists active render (output) devices - the caller should offer a
/// "System Default" option mapping to `None`, matching
/// `AudioOutputManager.EnumerateDevices`'s own documented convention.
pub fn enumerate_devices() -> WinResult<Vec<AudioDeviceInfo>> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let count = devices.GetCount()?;
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let dev = devices.Item(i)?;
            let id = dev.GetId()?.to_string().unwrap_or_default();
            let store: IPropertyStore = dev.OpenPropertyStore(STGM_READ)?;
            let mut pv = store.GetValue(&PKEY_Device_FriendlyName)?;
            let name = PropVariantToStringAlloc(&pv).ok().and_then(|s| s.to_string().ok()).unwrap_or_default();
            let _ = PropVariantClear(&mut pv);
            out.push(AudioDeviceInfo { id, name });
        }
        Ok(out)
    }
}

pub struct WasapiOutput {
    requested_device_id: Option<String>,
    pan: f32,
    volume: f32,
    effects: Option<VoiceEffectSettings>,
}

impl Default for WasapiOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl WasapiOutput {
    pub fn new() -> Self {
        Self { requested_device_id: None, pan: 0.0, volume: 1.0, effects: None }
    }

    /// `None` means "system default" - same convention as
    /// `AudioOutputManager.SetOutputDevice`.
    pub fn set_output_device(&mut self, device_id: Option<String>) {
        self.requested_device_id = device_id;
    }

    pub fn set_pan(&mut self, pan: f32) {
        self.pan = pan.clamp(-1.0, 1.0);
    }

    pub fn set_volume(&mut self, volume_percent: u32) {
        self.volume = (volume_percent.min(100) as f32) / 100.0;
    }

    /// Takes the effects out, for a caller that applies them itself.
    pub fn take_effects(&mut self) -> Option<VoiceEffectSettings> {
        self.effects.take()
    }

    pub fn set_effects(&mut self, effects: Option<VoiceEffectSettings>) {
        self.effects = effects;
    }

    fn resolve_device(&self, enumerator: &IMMDeviceEnumerator) -> WinResult<windows::Win32::Media::Audio::IMMDevice> {
        unsafe {
            if let Some(id) = &self.requested_device_id {
                let hstr = windows::core::HSTRING::from(id.as_str());
                // GetDevice also finds an unplugged or disabled device, and
                // sound sent there is never heard: only an active one counts.
                if let Ok(dev) = enumerator.GetDevice(&hstr) {
                    if dev.GetState().is_ok_and(|state| state == DEVICE_STATE_ACTIVE) {
                        return Ok(dev);
                    }
                }
                // Configured device not found/not active - fall back to the
                // system default rather than failing the whole playback,
                // matching AudioOutputManager.ResolveDevice's own behavior.
                scanmaster_core::logging::log_warn("Audio", "the chosen output device is not connected; using the system default");
            }
            enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)
        }
    }

    /// Plays already-synthesized mono f32 PCM at `input_sample_rate`,
    /// applying the configured effects chain (on the dry mono signal, same
    /// order as the C# original), pan (mono->stereo), volume, and
    /// resampling/channel-adapting to the real device mix format. Blocks
    /// until playback completes.
    pub fn play_blocking(&self, samples: &[f32], input_sample_rate: u32) -> WinResult<()> {
        self.play_blocking_cancellable(samples, input_sample_rate, &std::sync::atomic::AtomicBool::new(false))
    }

    /// Real gap closed here (user-reported: Stop didn't stop speech read
    /// through a non-SAPI5 engine at all - this module's own doc comment
    /// used to admit "this module doesn't carry the async/cancellation
    /// plumbing the C# original has; that's real follow-up work" - now
    /// wired in). Checked both in the fill loop (skips writing any more
    /// buffer once cancelled) and the drain loop (stops waiting for
    /// already-queued audio to finish playing out) - a real `client.Stop()`
    /// call on cancellation silences the device immediately rather than
    /// letting whatever's already buffered keep playing.
    pub fn play_blocking_cancellable(
        &self,
        samples: &[f32],
        input_sample_rate: u32,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> WinResult<()> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = self.resolve_device(&enumerator)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;

            let mix_ptr = client.GetMixFormat()?;
            let device_channels = std::ptr::addr_of!((*mix_ptr).nChannels).read_unaligned() as usize;
            let device_rate = std::ptr::addr_of!((*mix_ptr).nSamplesPerSec).read_unaligned();

            // 1. Effects run on the dry mono signal, before pan - reverb/
            //    echo/compression are defined per-voice, not per-speaker-
            //    position, matching AudioOutputManager.PlayCoreAsync's own
            //    ordering comment.
            let mut mono = samples.to_vec();
            if let Some(effects) = &self.effects {
                let mut chain = build_chain(input_sample_rate, 1, effects);
                apply_chain(&mut chain, &mut mono, 1);
            }

            // 2. Pan (mono -> stereo) if requested.
            let (panned, panned_channels) =
                if self.pan != 0.0 { (pan_mono_to_stereo(&mono, self.pan), 2usize) } else { (mono, 1usize) };

            // 3. Volume.
            let mut with_volume = panned;
            apply_volume(&mut with_volume, self.volume);

            // 4. Resample to the device's real rate, then adapt channel
            //    count - the real WASAPI shared-mode constraint this
            //    module's own doc comment documents.
            let resampled = resample(&with_volume, panned_channels, input_sample_rate, device_rate);
            let device_ready = adapt_channels(&resampled, panned_channels, device_channels);

            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, mix_ptr, None)?;
            let buffer_frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;

            let total_frames = device_ready.len() / device_channels.max(1);
            client.Start()?;

            let mut written_frames = 0usize;
            while written_frames < total_frames {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    client.Stop()?;
                    return Ok(());
                }
                let padding = client.GetCurrentPadding()?;
                let available = buffer_frames.saturating_sub(padding) as usize;
                let to_write = available.min(total_frames - written_frames);
                if to_write == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
                let ptr = render.GetBuffer(to_write as u32)?;
                let dst = std::slice::from_raw_parts_mut(ptr as *mut f32, to_write * device_channels);
                let src_start = written_frames * device_channels;
                dst.copy_from_slice(&device_ready[src_start..src_start + to_write * device_channels]);
                render.ReleaseBuffer(to_write as u32, 0)?;
                written_frames += to_write;
            }
            loop {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let padding = client.GetCurrentPadding()?;
                if padding == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            client.Stop()?;
            Ok(())
        }
    }
}

/// A single, session-scoped WASAPI stream, opened once and fed multiple
/// chunks' worth of PCM without a per-chunk CoCreateInstance/Activate/
/// Initialize/Start round-trip.
///
/// Real bug fixed here (user-reported: long unnatural pauses between
/// Kokoro/Supertonic chunks when reading a document): every chunk played
/// via `WasapiOutput::play_blocking_cancellable` paid the FULL
/// `CoCreateInstance -> GetDefaultAudioEndpoint -> Activate -> GetMixFormat
/// -> Initialize -> Start -> ... -> Stop` cost - a real, measurable fixed
/// tax (WASAPI shared-mode `Initialize` is commonly tens of ms) on top of
/// each chunk's own ONNX inference time, with the device silent the whole
/// time. This type does that setup exactly ONCE per read session instead
/// of once per chunk. Not `Send`/`Sync` (holds real COM interface
/// pointers, per `windows-rs`'s `define_interface!` giving interfaces no
/// blanket `Send` impl) - must be created, used, and dropped on one
/// dedicated thread for its entire lifetime, the same constraint already
/// documented elsewhere in this codebase for `Sapi5Voice`'s own COM STA
/// object.
pub struct WasapiSession {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
    device_channels: usize,
    device_rate: u32,
    pan: f32,
    volume: f32,
    effects: Option<VoiceEffectSettings>,
}

impl WasapiSession {
    /// Opens the stream once, copying `output`'s device/pan/volume/effects
    /// configuration - the same `resolve_device`/`Activate`/`GetMixFormat`/
    /// `Initialize`/`Start` sequence `play_blocking_cancellable` already
    /// does, just performed once instead of per chunk.
    pub fn open(output: &WasapiOutput) -> WinResult<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = output.resolve_device(&enumerator)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;

            let mix_ptr = client.GetMixFormat()?;
            let device_channels = std::ptr::addr_of!((*mix_ptr).nChannels).read_unaligned() as usize;
            let device_rate = std::ptr::addr_of!((*mix_ptr).nSamplesPerSec).read_unaligned();

            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, mix_ptr, None)?;
            let buffer_frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;

            Ok(Self {
                client,
                render,
                buffer_frames,
                device_channels,
                device_rate,
                pan: output.pan,
                volume: output.volume,
                effects: output.effects.clone(),
            })
        }
    }

    /// Feeds one chunk's PCM into the already-open stream via the same
    /// effects/pan/volume/resample/adapt-channels pipeline
    /// `play_blocking_cancellable` uses (steps 1-4, unchanged) - but only
    /// the fill loop, no `Initialize`/`Start` and no drain-to-silence wait
    /// before returning, so the next chunk's samples can be queued
    /// immediately behind this chunk's tail once available. Returns
    /// `Ok(true)` if cancelled mid-chunk.
    /// Changes the volume (0..100) for chunks played from now on.
    pub fn set_volume(&mut self, volume_percent: u32) {
        self.volume = (volume_percent.min(100) as f32) / 100.0;
    }

    pub fn play_chunk_cancellable(
        &self,
        samples: &[f32],
        input_sample_rate: u32,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> WinResult<bool> {
        unsafe {
            let mut mono = samples.to_vec();
            if let Some(effects) = &self.effects {
                let mut chain = build_chain(input_sample_rate, 1, effects);
                apply_chain(&mut chain, &mut mono, 1);
            }
            let (panned, panned_channels) =
                if self.pan != 0.0 { (pan_mono_to_stereo(&mono, self.pan), 2usize) } else { (mono, 1usize) };
            let mut with_volume = panned;
            apply_volume(&mut with_volume, self.volume);
            let resampled = resample(&with_volume, panned_channels, input_sample_rate, self.device_rate);
            let device_ready = adapt_channels(&resampled, panned_channels, self.device_channels);

            let total_frames = device_ready.len() / self.device_channels.max(1);
            let mut written_frames = 0usize;
            while written_frames < total_frames {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return Ok(true);
                }
                let padding = self.client.GetCurrentPadding()?;
                let available = self.buffer_frames.saturating_sub(padding) as usize;
                let to_write = available.min(total_frames - written_frames);
                if to_write == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
                let ptr = self.render.GetBuffer(to_write as u32)?;
                let dst = std::slice::from_raw_parts_mut(ptr as *mut f32, to_write * self.device_channels);
                let src_start = written_frames * self.device_channels;
                dst.copy_from_slice(&device_ready[src_start..src_start + to_write * self.device_channels]);
                self.render.ReleaseBuffer(to_write as u32, 0)?;
                written_frames += to_write;
            }
            Ok(false)
        }
    }

    /// Like `play_chunk_cancellable`, but waits until the chunk has nearly
    /// finished playing (so the next one follows with no gap as long as it
    /// is ready), calls `on_progress(input samples played)` as it goes (for
    /// word tracking), and while `paused` is set halts the stream in place.
    /// Returns `Ok(true)` if cancelled.
    pub fn play_chunk_tracked(
        &self,
        samples: &[f32],
        input_sample_rate: u32,
        pan_override: Option<f32>,
        cancel: &std::sync::atomic::AtomicBool,
        paused: &std::sync::atomic::AtomicBool,
        on_progress: &mut dyn FnMut(usize),
    ) -> WinResult<bool> {
        use std::sync::atomic::Ordering::Relaxed;
        unsafe {
            let mut mono = samples.to_vec();
            if let Some(effects) = &self.effects {
                let mut chain = build_chain(input_sample_rate, 1, effects);
                apply_chain(&mut chain, &mut mono, 1);
            }
            let pan = pan_override.unwrap_or(self.pan);
            let (panned, panned_channels) =
                if pan != 0.0 { (pan_mono_to_stereo(&mono, pan), 2usize) } else { (mono, 1usize) };
            let mut with_volume = panned;
            apply_volume(&mut with_volume, self.volume);
            let resampled = resample(&with_volume, panned_channels, input_sample_rate, self.device_rate);
            let device_ready = adapt_channels(&resampled, panned_channels, self.device_channels);

            let total_frames = device_ready.len() / self.device_channels.max(1);
            // Frames already queued from earlier chunks play first.
            let queued_before = self.client.GetCurrentPadding()? as usize;
            let mut written_frames = 0usize;
            let low_water = (self.device_rate as usize) / 8; // return with ~125 ms left
            let to_input = |device_frames: usize| device_frames * input_sample_rate as usize / self.device_rate.max(1) as usize;
            loop {
                if cancel.load(Relaxed) {
                    return Ok(true);
                }
                if paused.load(Relaxed) {
                    self.client.Stop()?;
                    while paused.load(Relaxed) {
                        if cancel.load(Relaxed) {
                            return Ok(true);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(30));
                    }
                    self.client.Start()?;
                }
                let padding = self.client.GetCurrentPadding()? as usize;
                // Frames of this chunk already heard.
                let played = (written_frames + queued_before).saturating_sub(padding).saturating_sub(queued_before).min(total_frames);
                on_progress(to_input(played));
                if written_frames >= total_frames {
                    if padding <= low_water {
                        return Ok(false);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    continue;
                }
                let available = self.buffer_frames as usize - padding.min(self.buffer_frames as usize);
                let to_write = available.min(total_frames - written_frames);
                if to_write == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                let ptr = self.render.GetBuffer(to_write as u32)?;
                let dst = std::slice::from_raw_parts_mut(ptr as *mut f32, to_write * self.device_channels);
                let src_start = written_frames * self.device_channels;
                dst.copy_from_slice(&device_ready[src_start..src_start + to_write * self.device_channels]);
                self.render.ReleaseBuffer(to_write as u32, 0)?;
                written_frames += to_write;
            }
        }
    }

    /// Called once when the read session ends (Stop, or end of document):
    /// drains remaining buffered audio to real silence (the old per-chunk
    /// drain loop, now done once) then stops the stream.
    pub fn close(self, cancel: &std::sync::atomic::AtomicBool) -> WinResult<()> {
        unsafe {
            loop {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let padding = self.client.GetCurrentPadding()?;
                if padding == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            self.client.Stop()?;
            Ok(())
        }
    }
}
