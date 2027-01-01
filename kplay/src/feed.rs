//! Hands sound that is made here to Windows' player, piece by piece, so that it plays like any other song.

use crate::{disc, files, midi, sun, synth};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::{Error, Interface, Ref, Result};
use windows::Foundation::TypedEventHandler;
use windows::Media::Core::*;
use windows::Media::MediaProperties::AudioEncodingProperties;
use windows::Storage::Streams::Buffer;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::WinRT::IBufferByteAccess;

/// Something that makes its samples itself, for both ears.
pub trait Sound: Send {
    fn length(&self) -> Duration;
    fn go(&mut self, to: Duration);
    /// Fills in the next samples and returns how many there were. None are left at 0.
    fn read(&mut self, out: &mut [[i16; 2]]) -> usize;
}

/// The sound of a file that Windows cannot play by itself, if it is one.
pub fn sound_of(path: &Path) -> Option<Result<Box<dyn Sound>>> {
    let written = || Some(Box::new(synth::Synth::new(synth::Band::of_windows()?, midi::read(&std::fs::read(path).ok()?)?)) as Box<dyn Sound>);
    if files::is_written(path) {
        return Some(written().ok_or(Error::from(E_FAIL)));
    }
    if files::is_from_sun(path) {
        return Some(sun::Song::open(path).map(|song| Box::new(song) as Box<dyn Sound>).ok_or(Error::from(E_FAIL)));
    }
    files::is_on_disc(path).then(|| Ok(Box::new(disc::Song::open(path)?) as Box<dyn Sound>))
}

/// Where the sound is by now, in samples.
struct Feed {
    sound: Box<dyn Sound>,
    at: u64,
}

fn time(samples: u64) -> Duration {
    Duration::from_secs_f64(samples as f64 / synth::RATE as f64)
}

pub fn source(sound: Box<dyn Sound>) -> Result<MediaSource> {
    let how = AudioEncodingProperties::CreatePcm(synth::RATE as u32, 2, 16)?;
    let source = MediaStreamSource::CreateFromDescriptor(&AudioStreamDescriptor::Create(&how)?)?;
    source.SetDuration(sound.length().into())?;
    source.SetCanSeek(true)?;
    source.SetBufferTime(Duration::from_millis(400).into())?;
    let feed = Arc::new(Mutex::new(Feed { sound, at: 0 }));
    let own = feed.clone();
    source.Starting(&TypedEventHandler::new(move |_, wish: Ref<MediaStreamSourceStartingEventArgs>| {
        let request = wish.ok()?.Request()?;
        // Without a place it goes on where it is.
        if let Ok(place) = request.StartPosition().and_then(|place| place.Value()) {
            let place = Duration::from(place);
            let mut feed = own.lock().map_err(|_| Error::from(E_FAIL))?;
            feed.sound.go(place);
            feed.at = (place.as_secs_f64() * synth::RATE as f64) as u64;
            request.SetActualStartPosition(place.into())?;
        }
        Ok(())
    }))?;
    source.SampleRequested(&TypedEventHandler::new(move |_, wish: Ref<MediaStreamSourceSampleRequestedEventArgs>| {
        const PIECE: usize = synth::RATE / 10;
        let mut feed = feed.lock().map_err(|_| Error::from(E_FAIL))?;
        let mut samples = [[0i16; 2]; PIECE];
        let count = feed.sound.read(&mut samples);
        // A request without an answer is the end.
        if count == 0 {
            return Ok(());
        }
        let size = (count * size_of::<[i16; 2]>()) as u32;
        let buffer = Buffer::Create(size)?;
        unsafe { std::ptr::copy_nonoverlapping(samples.as_ptr().cast(), buffer.cast::<IBufferByteAccess>()?.Buffer()?, size as usize) };
        buffer.SetLength(size)?;
        let sample = MediaStreamSample::CreateFromBuffer(&buffer, time(feed.at).into())?;
        sample.SetDuration(time(count as u64).into())?;
        feed.at += count as u64;
        wish.ok()?.Request()?.SetSample(&sample)
    }))?;
    MediaSource::CreateFromMediaStreamSource(&source)
}
