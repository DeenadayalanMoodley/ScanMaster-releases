//! Real WinRT camera device enumeration + single-shot photo capture -
//! backend for `dialogs::camera_capture`. Rust port of the WinRT calls
//! `CameraCaptureDialog.xaml.cs` makes (`DeviceInformation::FindAllAsync`,
//! `MediaCapture::InitializeAsync`/`CapturePhotoToStreamAsync`).
//!
//! Real, deliberate scope cut vs the C# original, flagged not hidden: C#
//! runs a continuous ~5fps preview loop rendered into a WPF `Image`
//! control while the camera is selected, before the user presses Capture.
//! This Rust port captures a single still photo directly on demand instead
//! of maintaining a live preview - building a real native GDI/WIC bitmap
//! renderer just for a live low-frame-rate preview is a large amount of
//! extra native rendering code for a sighted-user-only convenience (this
//! app is screen-reader-first; a live visual preview has no non-visual
//! equivalent to preserve), so it's cut rather than half-built. The real,
//! functionally load-bearing part - enumerate real cameras, capture a
//! real photo, hand it back as real JPEG bytes to insert into the
//! document - is not cut.

use windows::core::HSTRING;
use windows::Devices::Enumeration::{DeviceClass, DeviceInformation};
use windows::Media::Capture::{
    MediaCapture, MediaCaptureInitializationSettings, PhotoCaptureSource, StreamingCaptureMode,
};
use windows::Media::MediaProperties::ImageEncodingProperties;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

pub(crate) struct CameraDevice {
    pub(crate) id: String,
    pub(crate) name: String,
}

async fn enumerate_cameras() -> Result<Vec<CameraDevice>, String> {
    let wrap = |e: windows::core::Error| e.message();
    let devices = DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::VideoCapture)
        .map_err(wrap)?
        .await
        .map_err(wrap)?;

    let mut out = Vec::new();
    for d in &devices {
        let id = d.Id().map_err(wrap)?.to_string();
        let name = d.Name().map_err(wrap)?.to_string();
        out.push(CameraDevice { id, name });
    }
    Ok(out)
}

pub(crate) fn enumerate_cameras_blocking() -> Result<Vec<CameraDevice>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start camera-enumeration runtime: {e}"))?;
    rt.block_on(enumerate_cameras())
}

async fn capture_photo(device_id: &str) -> Result<Vec<u8>, String> {
    let wrap = |e: windows::core::Error| e.message();

    let capture = MediaCapture::new().map_err(wrap)?;
    let settings = MediaCaptureInitializationSettings::new().map_err(wrap)?;
    settings.SetVideoDeviceId(&HSTRING::from(device_id)).map_err(wrap)?;
    settings.SetStreamingCaptureMode(StreamingCaptureMode::Video).map_err(wrap)?;
    settings.SetPhotoCaptureSource(PhotoCaptureSource::Auto).map_err(wrap)?;
    capture
        .InitializeWithSettingsAsync(&settings)
        .map_err(wrap)?
        .await
        .map_err(|e| format!("camera init failed: {}", e.message()))?;

    let jpeg = ImageEncodingProperties::CreateJpeg().map_err(wrap)?;
    let stream = InMemoryRandomAccessStream::new().map_err(wrap)?;
    capture
        .CapturePhotoToStreamAsync(&jpeg, &stream)
        .map_err(wrap)?
        .await
        .map_err(|e| format!("capture failed: {}", e.message()))?;

    stream.Seek(0).map_err(wrap)?;
    let size = stream.Size().map_err(wrap)? as u32;
    let reader = DataReader::CreateDataReader(&stream).map_err(wrap)?;
    reader.LoadAsync(size).map_err(wrap)?.await.map_err(wrap)?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).map_err(wrap)?;

    if bytes.is_empty() {
        return Err("capture produced 0 bytes".to_string());
    }
    Ok(bytes)
}

pub(crate) fn capture_photo_blocking(device_id: &str) -> Result<Vec<u8>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start camera-capture runtime: {e}"))?;
    rt.block_on(capture_photo(device_id))
}

/// A camera's video modes ("1280x720 @ 30fps MJPG", up to 8 distinct),
/// port of the C# Scanner Diagnostics camera probe: initialises the camera
/// and lists `VideoDeviceController.GetAvailableMediaStreamProperties`.
async fn camera_modes(device_id: &str) -> Result<String, String> {
    use windows::core::Interface;
    use windows::Media::Capture::MediaStreamType;
    use windows::Media::MediaProperties::VideoEncodingProperties;
    let wrap = |e: windows::core::Error| e.message();
    let capture = MediaCapture::new().map_err(wrap)?;
    let settings = MediaCaptureInitializationSettings::new().map_err(wrap)?;
    settings.SetVideoDeviceId(&HSTRING::from(device_id)).map_err(wrap)?;
    settings.SetStreamingCaptureMode(StreamingCaptureMode::Video).map_err(wrap)?;
    capture
        .InitializeWithSettingsAsync(&settings)
        .map_err(wrap)?
        .await
        .map_err(|e| format!("(busy or not allowed) {}", e.message()))?;
    let props = capture
        .VideoDeviceController()
        .map_err(wrap)?
        .GetAvailableMediaStreamProperties(MediaStreamType::VideoRecord)
        .map_err(wrap)?;
    let mut modes: Vec<String> = Vec::new();
    for p in &props {
        let Ok(video) = p.cast::<VideoEncodingProperties>() else { continue };
        let (w, h) = (video.Width().unwrap_or(0), video.Height().unwrap_or(0));
        let fps = video.FrameRate().ok().map_or(0, |r| r.Numerator().unwrap_or(0) / r.Denominator().unwrap_or(1).max(1));
        let sub = video.Subtype().map(|s| s.to_string()).unwrap_or_default();
        let mode = format!("{w}x{h} @ {fps}fps {sub}");
        if !modes.contains(&mode) {
            modes.push(mode);
        }
        if modes.len() == 8 {
            break;
        }
    }
    let _ = capture.Close();
    Ok(if modes.is_empty() { "(no video modes reported)".to_string() } else { modes.join(", ") })
}

pub(crate) fn camera_modes_blocking(device_id: &str) -> Result<String, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start camera runtime: {e}"))?;
    rt.block_on(camera_modes(device_id))
}

#[cfg(test)]
mod live_tests {
    /// Lists cameras and their modes: `cargo test --release live_camera_modes -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_camera_modes() {
        for cam in super::enumerate_cameras_blocking().expect("enumerate") {
            println!("{}: {:?}", cam.name, super::camera_modes_blocking(&cam.id));
        }
        println!("done");
    }
}
