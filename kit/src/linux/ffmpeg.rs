//! What unpacks films, if it is installed: no program of the suite brings that along itself.

use super::apps;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where it is, or `ffprobe`, which comes with it.
pub fn find(name: &str) -> Option<PathBuf> {
    apps::find(name)
}

/// One that says nothing but what it was asked for, and where that goes.
pub fn command(name: &str) -> Option<Command> {
    let mut command = Command::new(find(name)?);
    command.args(["-v", "error"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    Some(command)
}

/// What a command says, if it is done in time.
pub fn said(mut command: Command, patience: Duration) -> Option<Vec<u8>> {
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = out.read_to_end(&mut all);
        tell.send(all)
    });
    let all = told.recv_timeout(patience).ok();
    if all.is_none() {
        let _ = child.kill();
    }
    let has_worked = child.wait().is_ok_and(|end| end.success());
    all.filter(|all| has_worked && !all.is_empty())
}

/// A picture from a film, no larger than `most` either way. Films rarely show anything in their first seconds.
pub fn still(film: &Path, most: u32) -> Option<Vec<u8>> {
    const PATIENCE: Duration = Duration::from_secs(12);
    ["20", "3", "0"].into_iter().find_map(|from| {
        let mut command = command("ffmpeg")?;
        command.args(["-nostdin", "-ss", from, "-i"]).arg(film).args(["-map", "0:V:0", "-frames:v", "1", "-vf"]);
        command.arg(format!("scale={most}:{most}:force_original_aspect_ratio=decrease,setsar=1")).args(["-f", "image2pipe", "-c:v", "png", "pipe:1"]);
        said(command, PATIENCE)
    })
}

/// Where something begins. Before the name of the file, this jumps there instead of reading up to it.
pub fn start(at: Duration) -> [String; 2] {
    ["-ss".into(), format!("{:.3}", at.as_secs_f64())]
}

pub type Running = Arc<Mutex<Child>>;
/// Gets hold of what was started, to end it also while somebody waits for what it says.
pub type Watch = Box<dyn Fn(&Running) + Send>;

/// One that unpacks something and ends when nobody reads it any more.
pub struct Tool {
    child: Running,
    out: ChildStdout,
}

impl Tool {
    pub fn start(mut command: Command, watch: &dyn Fn(&Running)) -> Option<Self> {
        /// A few pictures wait in there, so that it does not stop for each.
        const ROOM: usize = 1 << 20;
        let mut child = command.spawn().ok()?;
        let out = child.stdout.take()?;
        let _ = rustix::pipe::fcntl_setpipe_size(&out, ROOM);
        let child = Arc::new(Mutex::new(child));
        watch(&child);
        Some(Self { child, out })
    }
}

impl Read for Tool {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.out.read(into)
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        end(&self.child);
    }
}

pub fn end(child: &Running) {
    let mut child = child.lock().unwrap();
    let _ = child.kill();
    let _ = child.wait();
}
