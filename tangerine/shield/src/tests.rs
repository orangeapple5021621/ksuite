use super::*;
use std::time::Instant;

fn folder() -> PathBuf {
    std::env::temp_dir().join("tangerine shield test")
}

fn shield() -> Shield {
    let folder = folder();
    if newest(&folder).is_none() {
        assert!(lists::update(&folder), "the lists could not be fetched");
    }
    Shield::open(&folder, Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
#[ignore = "fetches the lists the first time"]
fn known_requests_are_judged() {
    let start = Instant::now();
    let shield = shield();
    println!("opened in {:?}, {} MB", start.elapsed(), std::fs::metadata(newest(&folder()).unwrap()).unwrap().len() >> 20);
    let news = "https://www.theguardian.com/international";
    let judge = |address: &str, kind: &str| shield.judge(address, news, kind, "get");
    assert!(matches!(judge("https://securepubads.g.doubleclick.net/tag/js/gpt.js", "script"), Verdict::Replaced(_)), "sites that wait for it get a stand-in");
    assert_eq!(judge("https://www.google-analytics.com/g/collect?v=2", "xhr"), Verdict::Blocked);
    assert_eq!(judge("https://connect.facebook.net/en_US/fbevents.js", "script"), Verdict::Blocked);
    assert_eq!(judge("https://assets.guim.co.uk/javascripts/app.js", "script"), Verdict::Fine);
    assert_eq!(shield.judge("https://en.wikipedia.org/wiki/Tangerine", "https://en.wikipedia.org/", "document", "get"), Verdict::Fine);
    println!("analytics: {:?}", format!("{:?}", judge("https://www.google-analytics.com/analytics.js", "script")).chars().take(90).collect::<String>());
    println!("address: {:?}", shield.judge("https://example.com/?utm_source=a&id=7&fbclid=x", "https://example.com/", "document", "get"));
    let start = Instant::now();
    for n in 0..10_000 {
        std::hint::black_box(shield.judge(&format!("https://cdn{n}.example.org/assets/app-{n}.js?v={n}"), news, "script", "get"));
    }
    println!("{:?} a request", start.elapsed() / 10_000);
}

#[test]
#[ignore = "fetches the lists the first time"]
fn pages_are_cleaned() {
    let shield = shield();
    for address in ["https://www.youtube.com/watch?v=x", "https://www.reddit.com/", "https://example.com/", "https://www.theguardian.com/", "https://github.com/"] {
        let start = Instant::now();
        let page = shield.page(address);
        println!("{address}: {:?}, style {} KB in {} rules, script {} KB, searches {}, asks {}", start.elapsed(), page.style.len() >> 10, page.style.lines().count(), page.script.len() >> 10, page.searches.chars().take(200).collect::<String>(), page.asks);
    }
    let page = shield.page("https://example.com/");
    let start = Instant::now();
    println!("{:?} in {:?}", shield.hides(&page, &["ad-banner".into(), "content".into(), "advertisement".into()], &["google_ads".into()]), start.elapsed());
}

#[test]
fn the_shield_rests_where_it_is_told_to() {
    let folder = std::env::temp_dir().join(format!("tangerine pauses {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (own, page) = (Pauses::open(&folder, true).unwrap(), Pauses::open(&folder, false).unwrap());
    own.rest("https://www.example.com/a?b", true);
    own.rest("https://news.example.org", true);
    own.count();
    assert!(page.rests_on("https://example.com/else") && page.rests_on("http://news.example.org:80/") && !page.rests_on("https://example.org/"));
    own.rest("https://example.com/", false);
    assert!(!page.rests_on("https://example.com/") && page.rests_on("https://news.example.org/x"));
    assert_eq!((page.total(), pauses::site("chrome://version"), pauses::site("about:blank")), (1, None, None));
}
