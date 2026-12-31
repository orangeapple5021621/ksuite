//! A scanner that does not exist, for checks in a virtual machine: it speaks eSCL, as scanners in a network do, and
//! says so to the network. `pretend [PORT] [PAGES IN THE FEEDER]`

#[allow(dead_code)]
#[path = "../src/pdf.rs"]
mod pdf;
#[allow(dead_code)]
#[path = "../src/picture.rs"]
mod picture;

use kit::{rgb, theme, Align, Canvas, Rect, Style, Text};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::NetworkManagement::Dns::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

const NAME: &str = "Pretend Scanner";
const UUID: &str = "4509a320-00a0-008f-00b6-00000b1e5ca1";
/// In 300ths of an inch, as everything in this language.
const GLASS: (i32, i32) = (2550, 3510);
const FEEDER: (i32, i32) = (2550, 4200);

struct Job {
    left: usize,
    page: usize,
    area: [i32; 4],
    dots: i32,
    colour: String,
    is_glass: bool,
}

fn bed(name: &str, size: (i32, i32)) -> String {
    format!(
        "<scan:{name}><scan:MinWidth>16</scan:MinWidth><scan:MaxWidth>{w}</scan:MaxWidth><scan:MinHeight>16</scan:MinHeight><scan:MaxHeight>{h}</scan:MaxHeight>\
         <scan:MaxScanRegions>1</scan:MaxScanRegions><scan:SettingProfiles><scan:SettingProfile><scan:ColorModes><scan:ColorMode>BlackAndWhite1</scan:ColorMode>\
         <scan:ColorMode>Grayscale8</scan:ColorMode><scan:ColorMode>RGB24</scan:ColorMode></scan:ColorModes><scan:ContentTypes><pwg:ContentType>Photo</pwg:ContentType>\
         <pwg:ContentType>Text</pwg:ContentType></scan:ContentTypes><scan:DocumentFormats><pwg:DocumentFormat>image/jpeg</pwg:DocumentFormat>\
         <pwg:DocumentFormat>application/pdf</pwg:DocumentFormat><scan:DocumentFormatExt>image/jpeg</scan:DocumentFormatExt></scan:DocumentFormats>\
         <scan:SupportedResolutions><scan:DiscreteResolutions>{dots}</scan:DiscreteResolutions></scan:SupportedResolutions></scan:SettingProfile></scan:SettingProfiles>\
         <scan:SupportedIntents><scan:Intent>Document</scan:Intent><scan:Intent>TextAndGraphic</scan:Intent><scan:Intent>Photo</scan:Intent><scan:Intent>Preview</scan:Intent></scan:SupportedIntents>\
         <scan:MaxOpticalXResolution>600</scan:MaxOpticalXResolution><scan:MaxOpticalYResolution>600</scan:MaxOpticalYResolution></scan:{name}>",
        w = size.0,
        h = size.1,
        dots = [75, 150, 300, 600].map(|dots| format!("<scan:DiscreteResolution><scan:XResolution>{dots}</scan:XResolution><scan:YResolution>{dots}</scan:YResolution></scan:DiscreteResolution>")).concat(),
    )
}

const SPACES: &str = "xmlns:pwg=\"http://www.pwg.org/schemas/2010/12/sm\" xmlns:scan=\"http://schemas.hp.com/imaging/escl/2011/05/03\"";

fn abilities() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><scan:ScannerCapabilities {SPACES}><pwg:Version>2.63</pwg:Version><pwg:MakeAndModel>{NAME}</pwg:MakeAndModel>\
         <pwg:SerialNumber>1</pwg:SerialNumber><scan:UUID>{UUID}</scan:UUID><scan:Platen>{}</scan:Platen><scan:Adf>{}{}<scan:FeederCapacity>50</scan:FeederCapacity>\
         <scan:AdfOptions><scan:AdfOption>DetectPaperLoaded</scan:AdfOption><scan:AdfOption>Duplex</scan:AdfOption></scan:AdfOptions></scan:Adf></scan:ScannerCapabilities>",
        bed("PlatenInputCaps", GLASS),
        bed("AdfSimplexInputCaps", FEEDER),
        bed("AdfDuplexInputCaps", FEEDER),
    )
}

fn status(is_loaded: bool) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><scan:ScannerStatus {SPACES}><pwg:Version>2.63</pwg:Version><pwg:State>Idle</pwg:State><scan:AdfState>{}</scan:AdfState></scan:ScannerStatus>",
        if is_loaded { "ScannerAdfLoaded" } else { "ScannerAdfEmpty" }
    )
}

fn value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!(":{name}>"))? + name.len() + 2;
    Some(xml[start..].split('<').next()?.trim())
}

/// A sheet with a ruler along its edges, so that one can see which part arrived and how large it is.
fn paper(job: &Job) -> Vec<u8> {
    let whole = if job.is_glass { GLASS } else { FEEDER };
    let mut c = Canvas::with_margin(whole.0 * job.dots / 300, whole.1 * job.dots / 300, 0, job.dots as f32 / 100.0);
    let mut text = Text::new();
    c.clear(rgb(0xD8DADD));
    let sheet = if job.is_glass { Rect::new(60.0, 40.0, 583.0, 827.0) } else { Rect::new(0.0, 0.0, 850.0, 1100.0) };
    c.fill(sheet, 0.0, theme::WHITE);
    for inch in 0..14 {
        let (x, y) = (sheet.x + inch as f32 * 100.0, sheet.y + inch as f32 * 100.0);
        if x < sheet.right() {
            c.fill(Rect::new(x, sheet.y, 1.5, 16.0), 0.0, rgb(0x202124));
        }
        if y < sheet.bottom() {
            c.fill(Rect::new(sheet.x, y, 16.0, 1.5), 0.0, rgb(0x202124));
            text.draw(&mut c, &inch.to_string(), Style::ui(12.0, 500), (sheet.x + 22.0, y + 8.0), Align::Left, rgb(0x202124));
        }
    }
    let title = if job.is_glass { "A page on the glass".to_string() } else { format!("Page {} of the feeder", job.page) };
    text.draw(&mut c, &title, Style::ui(34.0, 650), (sheet.x + 70.0, sheet.y + 90.0), Align::Left, rgb(0x202124));
    for line in 0..16 {
        text.draw(&mut c, "The quick brown fox jumps over the lazy dog, and nobody minds.", Style::ui(14.0, 400), (sheet.x + 70.0, sheet.y + 160.0 + line as f32 * 26.0), Align::Left, rgb(0x202124));
    }
    for (i, color) in [0xE5484D, 0x30A46C, 0x0A7AFF].into_iter().enumerate() {
        c.fill(Rect::new(sheet.x + 70.0 + i as f32 * 110.0, sheet.y + 610.0, 90.0, 90.0), 12.0, rgb(color));
    }
    let [x, y, w, h] = job.area.map(|at| (at as i64 * job.dots as i64 / 300) as i32);
    let ((all_w, all_h), mut part) = (c.real_size(), Canvas::exact(w.max(1), h.max(1)));
    for row in 0..h.min(all_h - y) {
        let from = &c.line(y + row)[x as usize..(x + w).min(all_w) as usize];
        let from: Vec<u32> = if job.colour == "RGB24" { from.into() } else { from.iter().map(|p| grey(*p, job.colour != "Grayscale8")).collect() };
        part.line(row)[..from.len()].copy_from_slice(&from);
    }
    let (raw, out) = (std::env::temp_dir().join("pretend.bmp"), std::env::temp_dir().join("pretend.jpg"));
    part.save(&raw.to_string_lossy()).unwrap();
    picture::save(&[picture::Page { file: raw, dots: job.dots as f32, turns: 0 }], &out, picture::Kind::Jpeg).unwrap();
    std::fs::read(out).unwrap()
}

fn grey(p: u32, is_black: bool) -> u32 {
    let light = ((p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29) >> 8;
    0xFF00_0000 | (if is_black { (light > 128) as u32 * 255 } else { light }) * 0x01_0101
}

fn answer(to: &mut TcpStream, status: &str, more: &str, kind: &str, body: &[u8]) {
    let _ = write!(to, "HTTP/1.1 {status}\r\n{more}Content-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = to.write_all(body);
}

/// `what` is the language, and `told` what a machine says about itself in it.
fn announce(what: &str, port: u16, told: &[(&str, &str)]) {
    let host = HSTRING::from(format!("{}.local", std::env::var("COMPUTERNAME").unwrap_or_default()));
    let service = HSTRING::from(format!("{NAME}.{what}._tcp.local"));
    let (keys, values): (Vec<HSTRING>, Vec<HSTRING>) = told.iter().map(|(key, value)| (HSTRING::from(*key), HSTRING::from(*value))).unzip();
    let point = |all: &[HSTRING]| all.iter().map(|one| PCWSTR(one.as_ptr())).collect::<Vec<_>>();
    unsafe extern "system" fn done(status: u32, _: *const core::ffi::c_void, _: *const DNS_SERVICE_INSTANCE) {
        println!("announced: {status}");
    }
    unsafe {
        let service = DnsServiceConstructInstance(&service, &host, None, None, port, 0, 0, keys.len() as u32, point(&keys).as_ptr(), point(&values).as_ptr());
        let request = Box::leak(Box::new(DNS_SERVICE_REGISTER_REQUEST { Version: DNS_QUERY_REQUEST_VERSION1.0, pServiceInstance: service, pRegisterCompletionCallback: Some(done), ..Default::default() }));
        println!("announcing: {}", DnsServiceRegister(request, None));
    }
}

fn main() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut words = std::env::args().skip(1).filter_map(|word| word.parse::<usize>().ok());
    let (port, pages) = (words.next().unwrap_or(8090) as u16, words.next().unwrap_or(3));
    announce("_uscan", port, &[("txtvers", "1"), ("ty", NAME), ("rs", "eSCL"), ("pdl", "application/pdf,image/jpeg"), ("uuid", UUID), ("cs", "color,grayscale,binary"), ("is", "platen,adf"), ("duplex", "T"), ("vers", "2.63"), ("note", ""), ("adminurl", "http://localhost/")]);
    // It does not print, but can be found as if it did.
    announce("_ipp", port, &[("txtvers", "1"), ("ty", NAME), ("rp", "ipp/print"), ("pdl", "image/pwg-raster"), ("UUID", UUID)]);
    let (mut jobs, mut number) = (HashMap::<usize, Job>::new(), 0);
    for client in TcpListener::bind(("0.0.0.0", port)).expect("the port is taken").incoming().flatten() {
        let mut client = client;
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let (mut first, mut long, mut host) = (String::new(), 0usize, String::new());
        let _ = reader.read_line(&mut first);
        let mut waits = false;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap_or_default();
            match name.to_lowercase().as_str() {
                "content-length" => long = value.trim().parse().unwrap_or(0),
                "host" => host = value.trim().into(),
                "expect" => waits = true,
                _ => {}
            }
        }
        if waits {
            let _ = client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        let mut body = vec![0; long];
        let _ = reader.read_exact(&mut body);
        let body = String::from_utf8_lossy(&body).into_owned();
        let (method, path) = first.split_once(' ').map_or(("", ""), |(method, rest)| (method, rest.split(' ').next().unwrap_or("")));
        println!("{method} {path} {}", body.replace(['\r', '\n'], ""));
        let of_job = path.strip_prefix("/eSCL/ScanJobs/").and_then(|rest| rest.split('/').next()?.parse::<usize>().ok());
        match (method, path) {
            ("GET", "/eSCL/ScannerCapabilities") => answer(&mut client, "200 OK", "", "text/xml", abilities().as_bytes()),
            ("GET", "/eSCL/ScannerStatus") => answer(&mut client, "200 OK", "", "text/xml", status(pages > 0).as_bytes()),
            ("POST", "/eSCL/ScanJobs") => {
                let of = |name| value(&body, name).and_then(|value| value.parse().ok());
                let is_glass = value(&body, "InputSource") != Some("Feeder");
                let sides = if value(&body, "Duplex") == Some("true") { 2 } else { 1 };
                let whole = if is_glass { GLASS } else { FEEDER };
                number += 1;
                let area = [of("XOffset").unwrap_or(0), of("YOffset").unwrap_or(0), of("Width").unwrap_or(whole.0), of("Height").unwrap_or(whole.1)];
                jobs.insert(number, Job { left: if is_glass { 1 } else { pages * sides }, page: 1, area, dots: of("XResolution").unwrap_or(300), colour: value(&body, "ColorMode").unwrap_or("RGB24").into(), is_glass });
                answer(&mut client, "201 Created", &format!("Location: http://{host}/eSCL/ScanJobs/{number}\r\n"), "text/plain", b"");
            }
            ("GET", _) if path.ends_with("/NextDocument") => match of_job.and_then(|job| jobs.get_mut(&job)).filter(|job| job.left > 0) {
                Some(job) => {
                    let bytes = paper(job);
                    (job.left, job.page) = (job.left - 1, job.page + 1);
                    answer(&mut client, "200 OK", "", "image/jpeg", &bytes);
                }
                None => answer(&mut client, "404 Not Found", "", "text/plain", b""),
            },
            ("DELETE", _) => {
                of_job.map(|job| jobs.remove(&job));
                answer(&mut client, "200 OK", "", "text/plain", b"");
            }
            _ => answer(&mut client, "404 Not Found", "", "text/plain", b""),
        }
    }
}
