//! The pages that were visited, and the little pictures of the bookmarks.

use super::find::{Kind, Profile};
use super::marks::EPOCHS;
use super::store::{untouched, value, Store};
use std::io::Result;
use std::path::Path;

/// The engine forgets pages after 90 days, so older ones wouldn't stay.
const KEPT: i64 = 90 * 86_400_000_000;

/// The same columns for every browser: `pages(id, address, title)` and `calls(page, at, how, seconds)`.
fn view(kind: Kind, since: i64) -> String {
    match kind {
        Kind::Chromium => format!(
            "CREATE TEMP TABLE calls AS SELECT url AS page, visit_time AS at, transition AS how, visit_duration AS lasted FROM old.visits WHERE visit_time > {since};
             CREATE TEMP TABLE pages AS SELECT id, url AS address, title FROM old.urls WHERE url LIKE 'http%' AND id IN (SELECT page FROM calls);"
        ),
        // Embedded parts of pages and downloads were never opened by hand.
        Kind::Firefox => format!(
            "CREATE TEMP TABLE calls AS SELECT place_id AS page, visit_date + {EPOCHS} AS at, 0x30000000 | (CASE visit_type WHEN 2 THEN 1 WHEN 3 THEN 2 ELSE 0 END) AS how, 0 AS lasted
                FROM old.moz_historyvisits WHERE visit_type NOT IN (4, 7, 8) AND visit_date + {EPOCHS} > {since};
             CREATE TEMP TABLE pages AS SELECT id, url AS address, coalesce(title, '') AS title FROM old.moz_places WHERE url LIKE 'http%' AND id IN (SELECT page FROM calls);"
        ),
    }
}

const JOIN: &str = "
    INSERT INTO main.urls (url, title, visit_count, typed_count, last_visit_time, hidden)
        SELECT address, title, 0, 0, 0, 0 FROM pages WHERE NOT EXISTS (SELECT 1 FROM main.urls u WHERE u.url = pages.address);
    CREATE TEMP TABLE pairs AS SELECT pages.id AS page, u.id AS url FROM pages JOIN main.urls u ON u.url = pages.address;
    CREATE INDEX temp.pair ON pairs (page);
    CREATE TEMP TABLE fresh AS SELECT pairs.url AS url, calls.at AS at, calls.how AS how, calls.lasted AS lasted FROM calls JOIN pairs ON pairs.page = calls.page
        WHERE NOT EXISTS (SELECT 1 FROM main.visits v WHERE v.url = pairs.url AND v.visit_time = calls.at);
    CREATE TEMP TABLE sums (url INTEGER PRIMARY KEY, calls, typed, newest);
    INSERT INTO sums SELECT url, count(*), sum(how & 0xff = 1), max(at) FROM fresh GROUP BY url;
    UPDATE main.urls SET
        visit_count = visit_count + (SELECT calls FROM sums WHERE sums.url = urls.id),
        typed_count = typed_count + (SELECT typed FROM sums WHERE sums.url = urls.id),
        last_visit_time = max(last_visit_time, (SELECT newest FROM sums WHERE sums.url = urls.id))
        WHERE id IN (SELECT url FROM sums);
    INSERT INTO main.visits (url, visit_time, from_visit, transition, segment_id, visit_duration) SELECT url, at, 0, how, 0, lasted FROM fresh ORDER BY at;";

fn file(from: &Profile) -> std::path::PathBuf {
    from.folder.join(if from.kind == Kind::Firefox { "places.sqlite" } else { "History" })
}

/// How many visits could come along.
pub fn count(from: &Profile, now: i64) -> usize {
    let question = match from.kind {
        Kind::Chromium => format!("SELECT count(*) FROM visits WHERE visit_time > {}", now - KEPT),
        Kind::Firefox => format!("SELECT count(*) FROM moz_historyvisits WHERE visit_type NOT IN (4, 7, 8) AND visit_date > {}", now - KEPT - EPOCHS),
    };
    Store::read(&file(from)).and_then(|store| store.number(&question)).unwrap_or(0)
}

/// Adds the visits that aren't in `own` yet, and tells how many those were.
pub fn add(own: &Path, from: &Profile, now: i64) -> Result<usize> {
    let theirs = file(from);
    if !theirs.exists() {
        return Ok(0);
    }
    let store = Store::change(own)?;
    store.run(&format!("ATTACH {} AS old", value(&untouched(&theirs))))?;
    store.together(|| store.run(&format!("{}{JOIN}", view(from.kind, now - KEPT))))
}

/// Brings the pictures of `pages` along, unless there is one already.
pub fn add_icons(own: &Path, from: &Profile, pages: &[String]) -> Result<usize> {
    let theirs = from.folder.join("Favicons");
    if from.kind != Kind::Chromium || !theirs.exists() || pages.is_empty() {
        return Ok(0);
    }
    let store = Store::change(own)?;
    store.run(&format!("ATTACH {} AS old; CREATE TEMP TABLE wanted (page TEXT PRIMARY KEY)", value(&untouched(&theirs))))?;
    store.together(|| {
        for some in pages.chunks(200) {
            let some: Vec<String> = some.iter().map(|page| format!("({})", value(page))).collect();
            store.run(&format!("INSERT OR IGNORE INTO wanted VALUES {}", some.join(",")))?;
        }
        store.run("
            CREATE TEMP TABLE pictures AS SELECT DISTINCT f.id AS id, f.url AS url, f.icon_type AS kind, m.page_url AS page FROM old.icon_mapping m JOIN old.favicons f ON f.id = m.icon_id
                WHERE m.page_url IN (SELECT page FROM wanted) AND m.page_url NOT IN (SELECT page_url FROM main.icon_mapping);
            CREATE TEMP TABLE missing AS SELECT DISTINCT id, url, kind FROM pictures WHERE url NOT IN (SELECT url FROM main.favicons);
            INSERT INTO main.favicons (url, icon_type) SELECT url, kind FROM missing;
            INSERT INTO main.favicon_bitmaps (icon_id, last_updated, image_data, width, height, last_requested)
                SELECT n.id, b.last_updated, b.image_data, b.width, b.height, b.last_requested FROM old.favicon_bitmaps b JOIN missing ON missing.id = b.icon_id JOIN main.favicons n ON n.url = missing.url;
            INSERT INTO main.icon_mapping (page_url, icon_id) SELECT pictures.page, n.id FROM pictures JOIN main.favicons n ON n.url = pictures.url;")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const URLS: &str = "CREATE TABLE urls(id INTEGER PRIMARY KEY AUTOINCREMENT, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0 NOT NULL, typed_count INTEGER DEFAULT 0 NOT NULL, last_visit_time INTEGER NOT NULL, hidden INTEGER DEFAULT 0 NOT NULL);
        CREATE TABLE visits(id INTEGER PRIMARY KEY AUTOINCREMENT, url INTEGER NOT NULL, visit_time INTEGER NOT NULL, from_visit INTEGER, transition INTEGER DEFAULT 0 NOT NULL, segment_id INTEGER, visit_duration INTEGER DEFAULT 0 NOT NULL);";
    const NOW: i64 = 13_400_000_000_000_000;

    fn made(file: &Path, words: &str) {
        std::fs::write(file, "").unwrap();
        Store::change(file).unwrap().run(words).unwrap();
    }

    #[test]
    fn visits_come_along_once() {
        let folder = std::env::temp_dir().join(format!("tangerine's past #{}", std::process::id()));
        let own = folder.join("own");
        std::fs::create_dir_all(&folder).unwrap();
        let (day, old) = (86_400_000_000, NOW - 100 * 86_400_000_000);
        made(&folder.join("History"), &format!("{URLS} INSERT INTO urls VALUES (7, 'https://a.example/', 'A', 9, 1, 1, 0), (8, 'https://it''s.example/', 'B', 1, 0, 1, 0), (9, 'brave://settings', 'S', 1, 0, 1, 0);
            INSERT INTO visits (url, visit_time, transition) VALUES (7, {0}, 1), (7, {1}, 0), (7, {old}, 0), (8, {1}, 0), (9, {1}, 0);", NOW - day, NOW - 2 * day));
        made(&own, &format!("{URLS} INSERT INTO urls VALUES (1, 'https://a.example/', 'Mine', 1, 0, {0}, 0); INSERT INTO visits (url, visit_time) VALUES (1, {0});", NOW - 3 * day));
        let from = Profile { browser: "Brave", name: String::new(), folder: folder.clone(), kind: Kind::Chromium };
        assert_eq!((count(&from, NOW), add(&own, &from, NOW).unwrap(), add(&own, &from, NOW).unwrap()), (4, 3, 0));
        let rows = Store::read(&own).unwrap().rows("SELECT url, title, visit_count, typed_count, last_visit_time FROM urls ORDER BY id").unwrap();
        assert_eq!(rows, [["https://a.example/", "Mine", "3", "1", &(NOW - day).to_string()], ["https://it's.example/", "B", "1", "0", &(NOW - 2 * day).to_string()]]);

        made(&folder.join("places.sqlite"), &format!("CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url, title); CREATE TABLE moz_historyvisits(id INTEGER PRIMARY KEY, place_id, visit_date, visit_type);
            INSERT INTO moz_places VALUES (1, 'https://f.example/', NULL); INSERT INTO moz_historyvisits VALUES (1, 1, {0}, 2), (2, 1, {0}, 4);", NOW - EPOCHS - day));
        let from = Profile { kind: Kind::Firefox, ..from };
        assert_eq!((count(&from, NOW), add(&own, &from, NOW).unwrap()), (1, 1));
        std::fs::write(folder.join("places.sqlite"), "no database at all, but long enough to be looked at").unwrap();
        assert!(add(&own, &from, NOW).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn bookmarks_keep_their_pictures() {
        let folder = std::env::temp_dir().join(format!("tangerine icons {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let shape = "CREATE TABLE favicons(id INTEGER PRIMARY KEY, url, icon_type); CREATE TABLE icon_mapping(id INTEGER PRIMARY KEY, page_url, icon_id); CREATE TABLE favicon_bitmaps(id INTEGER PRIMARY KEY, icon_id, last_updated, image_data, width, height, last_requested);";
        made(&folder.join("Favicons"), &format!("{shape} INSERT INTO favicons VALUES (4, 'https://a.example/i', 1), (5, 'https://b.example/i', 1); INSERT INTO icon_mapping VALUES (1, 'https://a.example/', 4), (2, 'https://a.example/2', 4), (3, 'https://b.example/', 5); INSERT INTO favicon_bitmaps VALUES (1, 4, 0, x'01', 16, 16, 0), (2, 4, 0, x'02', 32, 32, 0);"));
        let own = folder.join("own");
        made(&own, shape);
        let from = Profile { browser: "Brave", name: String::new(), folder: folder.clone(), kind: Kind::Chromium };
        let pages = ["https://a.example/".to_string(), "https://a.example/2".into(), "https://no.example/".into()];
        assert_eq!((add_icons(&own, &from, &pages).unwrap(), add_icons(&own, &from, &pages).unwrap()), (2, 0));
        assert_eq!(Store::read(&own).unwrap().number("SELECT count(*) FROM favicon_bitmaps b JOIN favicons f ON f.id = b.icon_id").unwrap(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
