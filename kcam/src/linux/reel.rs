//! The file of a film, pressed by `ffmpeg`.

use kit::sound::{Frame, RATE};
use kit::tape::small;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use super::matroska::{head, write, Track, Video};
use super::{plain, Lens, Shot};
use windows::core::Result;

pub struct Reel {
    child: Child,
}

/// Bits a second: enough for a moving picture, and no more.
fn bits((w, h): (u32, u32), speed: u32) -> u64 {
    (w as u64 * h as u64 * (speed as u64 + 30) * 7 / 100).clamp(1_500_000, 45_000_000)
}

impl Reel {
    pub fn begin(path: &Path, lens: &Lens, has_sound: bool) -> Result<Self> {
        /// Colours as every other film has them today.
        const COLOURS: [&str; 10] = ["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"];
        let (size, speed) = (plain::even(&lens.format), lens.quality.speed.max(1));
        let (size, colours) = ((size.0 as u32, size.1 as u32), plain::colours(&lens.format));
        let program = kit::ffmpeg::find("ffmpeg").ok_or(super::NO_FILMS)?;
        let mut command = Command::new(program);
        command.args(["-v", "error", "-y", "-f", "matroska", "-i", "pipe:0"]).args(COLOURS);
        command.args(["-preset", "veryfast", "-b:v", &bits(size, speed).to_string()]);
        if has_sound {
            command.args(["-c:a", "aac", "-b:a", "160k"]);
        }
        command.args(["-movflags", "+faststart"]).arg(path).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut reel = Self { child: command.spawn()? };
        let video = Video { plain: (!plain::is_jpeg(lens.format.code)).then_some(*b"NV12"), size, speed, is_full: colours.is_full, is_wide: colours.is_wide };
        reel.send(|out| std::io::Write::write_all(out, &head(&video, has_sound.then_some(RATE))))?;
        Ok(reel)
    }

    fn send(&mut self, job: impl FnOnce(&mut std::process::ChildStdin) -> std::io::Result<()>) -> Result<()> {
        let sent = self.child.stdin.as_mut().map(job);
        if !matches!(sent, Some(Ok(()))) {
            return Err(self.trouble());
        }
        Ok(())
    }

    /// What it says about having stopped.
    fn trouble(&mut self) -> Box<dyn std::error::Error + Send + Sync> {
        self.child.stdin = None;
        let _ = self.child.kill();
        let mut said = String::new();
        let _ = self.child.stderr.take().map(|mut err| err.read_to_string(&mut said));
        let why = said.lines().rfind(|line| !line.trim().is_empty()).map(|line| format!("ffmpeg says: {}", line.trim()));
        why.unwrap_or_else(|| "ffmpeg has stopped".into()).into()
    }

    pub fn picture(&mut self, lens: &mut Lens, shot: &Shot, at: i64) -> Result<()> {
        if plain::is_jpeg(lens.format.code) {
            return self.send(|out| write(out, Track::Picture, at, &shot.bytes));
        }
        // One that is damaged is left out.
        let Some(bytes) = lens.plain(shot) else { return Ok(()) };
        self.send(|out| write(out, Track::Picture, at, bytes))
    }

    pub fn sound(&mut self, frames: &[Frame], at: i64) -> Result<()> {
        self.send(|out| write(out, Track::Sound, at, &small(frames)))
    }

    pub fn finish(mut self) -> Result<()> {
        self.child.stdin = None;
        if self.child.wait()?.success() {
            return Ok(());
        }
        Err(self.trouble())
    }
}

impl Drop for Reel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
