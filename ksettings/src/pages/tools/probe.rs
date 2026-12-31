//! Measures the way to the internet: how long a packet takes to the router and beyond, while the line is free and
//! while it is full.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::{GetBestRoute, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, MIB_IPFORWARDROW};

/// Cloudflare is near everywhere and lets everybody measure against it.
const FAR: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
/// It gives out no more than this at once.
const FROM: &str = "https://speed.cloudflare.com/__down?bytes=50000000";
const TO: &str = "https://speed.cloudflare.com/__up";
const PIECE: u32 = 25_000_000;
/// So many at once fill a fast line, too.
const LINES: usize = 6;
const QUIET: Duration = Duration::from_secs(3);
const FULL: Duration = Duration::from_secs(5);
/// A line takes this long until it is really full.
const RISE: Duration = Duration::from_millis(1500);
const PAUSE: Duration = Duration::from_millis(40);
const PATIENCE: u32 = 1000;

/// The times of many packets, in thousandths of a second.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pings {
    /// Half of them were faster.
    pub middle: f32,
    /// How much one differs from the next.
    pub wobble: f32,
    /// The share that never came back.
    pub lost: f32,
}

#[derive(Clone, Copy)]
pub struct Load {
    pub pings: Option<Pings>,
    /// Bits per second.
    pub speed: f64,
}

impl Load {
    /// Whether enough came through to say anything about a full line.
    pub fn is_full(&self) -> bool {
        self.speed > 1e5
    }
}

#[derive(Clone, Copy)]
pub struct Found {
    /// None where nothing stands between, such as in a VPN.
    pub router: Option<Pings>,
    pub internet: Option<Pings>,
    pub down: Load,
    pub up: Load,
}

#[derive(Clone, Copy)]
pub enum State {
    Never,
    /// What it is doing right now.
    Busy(&'static str),
    Done(Found),
}

static STATE: Mutex<State> = Mutex::new(State::Never);

pub fn state() -> State {
    *STATE.lock().unwrap()
}

pub fn is_busy() -> bool {
    matches!(state(), State::Busy(_))
}

fn say(what: State) {
    *STATE.lock().unwrap() = what;
}

pub fn start() {
    if is_busy() {
        return;
    }
    say(State::Busy("Looking at the free line"));
    std::thread::spawn(|| say(State::Done(measure(say))));
}

fn measure(say: impl Fn(State)) -> Found {
    let near = router();
    let (router, internet) = std::thread::scope(|both| {
        let router = both.spawn(|| ping(near?, QUIET));
        let internet = ping(FAR, QUIET);
        (router.join().unwrap_or(None), internet)
    });
    say(State::Busy("Filling the line with a download"));
    let down = fill(|on| kit::fetch::drink(FROM, on));
    say(State::Busy("Filling the line with an upload"));
    let up = fill(|on| kit::fetch::pour(TO, PIECE, on));
    Found { router, internet, down, up }
}

/// Keeps the line full, and measures what that does to everything else on it.
fn fill(carry: impl Fn(&dyn Fn(usize) -> bool) -> std::io::Result<()> + Sync) -> Load {
    let (is_over, carried) = (AtomicBool::new(false), AtomicU64::new(0));
    let on = |bytes: usize| {
        carried.fetch_add(bytes as u64, Relaxed);
        !is_over.load(Relaxed)
    };
    std::thread::scope(|all| {
        for _ in 0..LINES {
            all.spawn(|| while !is_over.load(Relaxed) && carry(&on).is_ok() {});
        }
        std::thread::sleep(RISE);
        let (begin, before) = (Instant::now(), carried.load(Relaxed));
        let pings = ping(FAR, FULL - RISE);
        let speed = (carried.load(Relaxed) - before) as f64 * 8.0 / begin.elapsed().as_secs_f64();
        is_over.store(true, Relaxed);
        Load { pings, speed }
    })
}

/// The next stop on the way out.
fn router() -> Option<Ipv4Addr> {
    let mut way = MIB_IPFORWARDROW::default();
    let found = unsafe { GetBestRoute(u32::from_ne_bytes(FAR.octets()), None, &mut way) };
    let next = Ipv4Addr::from(way.dwForwardNextHop.to_ne_bytes());
    (found == 0 && next.is_private()).then_some(next)
}

fn ping(to: Ipv4Addr, time: Duration) -> Option<Pings> {
    let end = Instant::now() + time;
    let (mut times, mut lost) = (Vec::new(), 0);
    unsafe {
        let line = IcmpCreateFile().ok()?;
        let content = [0u8; 32];
        // Windows wants room for its answer, the content and a message about what went wrong.
        let mut answer = [0u64; (size_of::<ICMP_ECHO_REPLY>() + 32 + 8 + 16).div_ceil(8)];
        while Instant::now() < end {
            let start = Instant::now();
            let came = IcmpSendEcho(line, u32::from_ne_bytes(to.octets()), content.as_ptr().cast(), content.len() as u16, None, answer.as_mut_ptr().cast(), size_of_val(&answer) as u32, PATIENCE);
            // Windows only tells whole thousandths, and a router is faster than that.
            let took = start.elapsed();
            match came > 0 && (*answer.as_ptr().cast::<ICMP_ECHO_REPLY>()).Status == 0 {
                true => times.push(took.as_secs_f32() * 1000.0),
                false => lost += 1,
            }
            std::thread::sleep(PAUSE.saturating_sub(took));
        }
        let _ = IcmpCloseHandle(line);
    }
    sum_up(&times, lost)
}

fn sum_up(times: &[f32], lost: usize) -> Option<Pings> {
    if times.is_empty() {
        return None;
    }
    let mut sorted = times.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let steps: f32 = times.windows(2).map(|two| (two[0] - two[1]).abs()).sum();
    Some(Pings {
        middle: sorted[sorted.len() / 2],
        wobble: steps / (times.len() - 1).max(1) as f32,
        lost: lost as f32 / (times.len() + lost) as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_packets_do_not_spoil_the_middle() {
        let sum = sum_up(&[10.0, 12.0, 10.0, 300.0, 10.0], 5).unwrap();
        assert_eq!((sum.middle, sum.lost), (10.0, 0.5));
        assert_eq!(sum.wobble, (2.0 + 2.0 + 290.0 + 290.0) / 4.0);
        assert_eq!(sum_up(&[], 20), None);
        assert_eq!(sum_up(&[7.0], 0), Some(Pings { middle: 7.0, wobble: 0.0, lost: 0.0 }));
    }

    #[test]
    fn this_pc_answers_itself() {
        let own = ping(Ipv4Addr::LOCALHOST, Duration::from_millis(200)).unwrap();
        assert!(own.lost == 0.0 && own.middle < 50.0, "{own:?}");
    }

    /// `cargo test -p ksettings the_line_is_measured -- --ignored --nocapture`: loads up to a gigabyte on a fast line.
    #[test]
    #[ignore]
    fn the_line_is_measured() {
        let found = measure(|_| {});
        println!("router {:?}\ninternet {:?}", found.router, found.internet);
        for (name, load) in [("down", found.down), ("up", found.up)] {
            println!("{name} {:.0} Mbit/s, {:?}", load.speed / 1e6, load.pings);
            assert!(load.is_full());
        }
    }
}
