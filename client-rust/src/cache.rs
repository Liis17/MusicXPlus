use crate::library::Track;
use rusqlite::Connection;
use std::{fs, time::Duration};

// Older snapshots discarded VK restrictions. Rebuild the list once so the
// unrequested tail is safe to use when constructing a queue. The third version
// adds the original of each saved copy, which liked tracks are recognized by.
const VERSION: u8 = 3;

pub struct Snapshot {
    total: Option<u64>,
    tracks: Vec<Track>,
}

fn open() -> Option<Connection> {
    let dir = crate::paths::data()?;
    fs::create_dir_all(&dir).ok()?;
    let db = Connection::open(dir.join("library.sqlite3")).ok()?;
    init(&db)?;
    Some(db)
}

fn init(db: &Connection) -> Option<()> {
    db.busy_timeout(Duration::from_millis(500)).ok()?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS libraries (
            user_id INTEGER PRIMARY KEY, total INTEGER, tracks BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS last_tracks (
            user_id INTEGER PRIMARY KEY, track BLOB NOT NULL
        );",
    )
    .ok()?;
    Some(())
}

pub fn load(user_id: u64) -> Option<Snapshot> {
    read(&open()?, user_id)
}

fn read(db: &Connection, user_id: u64) -> Option<Snapshot> {
    let (total, data): (Option<i64>, Vec<u8>) = db
        .query_row(
            "SELECT total, tracks FROM libraries WHERE user_id = ?1",
            [i64::try_from(user_id).ok()?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()?;
    let (VERSION, tracks) = serde_json::from_slice::<(u8, Vec<Track>)>(&data).ok()? else {
        return None;
    };
    Some(Snapshot {
        total: total.map(u64::try_from).transpose().ok()?,
        tracks,
    })
}

pub fn save(user_id: u64, total: Option<u64>, tracks: &[Track]) {
    if let Some(db) = open() {
        let _ = write(&db, user_id, total, tracks);
    }
}

// A single statement replaces a complete snapshot atomically. Never store raw VK responses.
fn write(db: &Connection, user_id: u64, total: Option<u64>, tracks: &[Track]) -> Option<usize> {
    let data = serde_json::to_vec(&(VERSION, tracks)).ok()?;
    db.execute(
        "INSERT INTO libraries(user_id,total,tracks) VALUES (?1,?2,?3)
         ON CONFLICT(user_id) DO UPDATE SET total=excluded.total, tracks=excluded.tracks
         WHERE total IS NOT excluded.total OR tracks != excluded.tracks",
        (
            i64::try_from(user_id).ok()?,
            total.map(i64::try_from).transpose().ok()?,
            data,
        ),
    )
    .ok()
}

pub fn last_track(user_id: u64) -> Option<Track> {
    read_last(&open()?, user_id)
}

fn read_last(db: &Connection, user_id: u64) -> Option<Track> {
    let data: Vec<u8> = db
        .query_row(
            "SELECT track FROM last_tracks WHERE user_id = ?1",
            [i64::try_from(user_id).ok()?],
            |row| row.get(0),
        )
        .ok()?;
    serde_json::from_slice(&data).ok()
}

#[cfg(windows)]
pub fn save_last_track(user_id: u64, track: &Track) {
    if let Some(db) = open() {
        let _ = write_last(&db, user_id, track);
    }
}

#[cfg(any(windows, test))]
fn write_last(db: &Connection, user_id: u64, track: &Track) -> Option<usize> {
    db.execute(
        "INSERT INTO last_tracks(user_id,track) VALUES (?1,?2)
         ON CONFLICT(user_id) DO UPDATE SET track=excluded.track",
        (
            i64::try_from(user_id).ok()?,
            serde_json::to_vec(track).ok()?,
        ),
    )
    .ok()
}

impl Snapshot {
    pub fn tail(&self, total: Option<u64>, fresh: &[Track]) -> Option<&[Track]> {
        // Compare VK totals, not vector lengths. VK may omit unavailable tracks.
        let cut = match (self.total, total) {
            (Some(old), Some(new)) => {
                usize::try_from(fresh.len() as i128 + old as i128 - new as i128).ok()?
            }
            (None, None)
                if self
                    .tracks
                    .get(..fresh.len())
                    .is_some_and(|prefix| crate::library::same_tracks(prefix, fresh)) =>
            {
                fresh.len()
            }
            _ => return None,
        };
        let prefix = self.tracks.get(..cut)?;
        // Require a contiguous overlap at the predicted boundary. Repeated titles
        // or a single track moved to the front are not sufficient evidence.
        const OVERLAP: usize = 12;
        if cut < OVERLAP || fresh.len() < OVERLAP || cut == self.tracks.len() {
            return None;
        }
        let aligned = fresh
            .iter()
            .rev()
            .zip(prefix.iter().rev())
            .take(OVERLAP)
            .all(|(a, b)| {
                a.owner_id.is_some() && a.id.is_some() && a.owner_id == b.owner_id && a.id == b.id
            });
        aligned.then(|| &self.tracks[cut..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(range: std::ops::Range<i64>) -> Vec<Track> {
        range
            .map(|id| Track {
                sources: Vec::new(),
                restricted: false,
                release_key: None,
                popup: None,
                owner_id: Some(-22),
                id: Some(id),
                duration: None,
                album: None,
                thumb: None,
                large_thumb: None,
                title: "Same title".into(),
                artist: "Same artist".into(),
            })
            .collect()
    }

    #[test]
    fn cached_tail_preserves_vk_restrictions_without_treating_missing_urls_as_blocks() {
        let db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let mut list = tracks(0..260);
        list[253].restricted = true;
        db.execute(
            "INSERT INTO libraries(user_id,total,tracks) VALUES (2,260,?1)",
            [serde_json::to_vec(&(1u8, &list)).unwrap()],
        )
        .unwrap();
        assert!(read(&db, 2).is_none());
        write(&db, 2, Some(260), &list).unwrap();
        let cached = read(&db, 2).unwrap();
        let tail = cached.tail(Some(260), &list[..250]).unwrap();
        assert!(tail[3].restricted);
        assert!(!tail[4].restricted && tail[4].sources.is_empty());
    }

    #[test]
    fn sqlite_keeps_order_duplicates_and_separate_accounts() {
        let db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let mut list = tracks(0..500);
        list.swap(3, 45);
        list.push(list[0].clone());
        let legacy = serde_json::to_vec(&list).unwrap();
        db.execute(
            "INSERT INTO libraries(user_id,total,tracks) VALUES (4,502,?1)",
            [legacy],
        )
        .unwrap();
        assert!(read(&db, 4).is_none());
        assert_eq!(write(&db, 4, Some(502), &list), Some(1));
        assert_eq!(write(&db, 4, Some(502), &list), Some(0));
        assert_eq!(write(&db, 5, None, &tracks(2..10)), Some(1));
        let stored = read(&db, 4).unwrap();
        assert_eq!(stored.total, Some(502));
        assert!(stored.tracks == list);
        assert!(read(&db, 5).unwrap().tracks == tracks(2..10));
        assert!(read(&db, 6).is_none());
        assert_eq!(write(&db, 4, Some(0), &[]), Some(1));
        assert!(read(&db, 4).unwrap().tracks.is_empty());
        db.execute("UPDATE libraries SET tracks=x'FF' WHERE user_id=5", [])
            .unwrap();
        assert!(read(&db, 5).is_none());
    }

    #[test]
    fn last_track_is_replaced_and_kept_per_account() {
        let db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let list = tracks(0..3);
        assert!(read_last(&db, 4).is_none());
        write_last(&db, 4, &list[0]).unwrap();
        write_last(&db, 4, &list[1]).unwrap();
        write_last(&db, 5, &list[2]).unwrap();
        assert!(read_last(&db, 4).unwrap() == list[1]);
        assert!(read_last(&db, 5).unwrap() == list[2]);
    }

    #[test]
    fn additions_and_deletions_at_front_preserve_the_remaining_tracks() {
        let cached = Snapshot {
            total: Some(1768),
            tracks: tracks(0..1767),
        };
        for start in [-5, 0, 3] {
            let mut page = tracks(start..start + 250);
            let total = Some((1768 - start) as u64);
            let tail = cached.tail(total, &page).unwrap();
            page.extend_from_slice(tail);
            assert!(page == tracks(start..1767));
        }
    }

    #[test]
    fn ambiguous_overlap_and_changes_beyond_first_page_need_more_pages() {
        let cached = Snapshot {
            total: Some(800),
            tracks: tracks(0..800),
        };
        let mut first = tracks(0..250);
        assert!(cached.tail(Some(799), &first).is_none());
        first.last_mut().unwrap().owner_id = Some(7);
        assert!(cached.tail(Some(800), &first).is_none());
        first.last_mut().unwrap().owner_id = None;
        assert!(cached.tail(Some(800), &first).is_none());
        assert!(cached.tail(Some(1100), &tracks(-300..-50)).is_none());
        assert!(cached.tail(Some(1100), &tracks(-300..200)).unwrap() == tracks(200..800));
        let mut deleted = tracks(0..350);
        deleted.extend(tracks(351..501));
        assert!(cached.tail(Some(799), &deleted).unwrap() == tracks(501..800));
    }
}
