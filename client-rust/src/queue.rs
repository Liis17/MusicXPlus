use crate::library::{Track, TrackSource, same_tracks};
use std::sync::Arc;

// Keep a snapshot of the list the listener picked. Searching or changing tabs
// afterwards must not change the meaning of Previous and Next.
#[derive(Default)]
pub struct Queue {
    pub tracks: Arc<Vec<Track>>,
    pub order: Vec<usize>,
    pub cursor: usize,
    pub shuffled: bool,
    pub source: TrackSource,
    follow_pages: bool,
}

impl Queue {
    pub fn start(
        &mut self,
        tracks: Arc<Vec<Track>>,
        source: TrackSource,
        mut indices: Vec<usize>,
        selected: Option<usize>,
        follow_pages: bool,
    ) -> bool {
        // Keep source indices intact for duplicate tracks, filtered views and
        // refresh offsets. Only the playback order omits restricted entries.
        indices.retain(|&i| !tracks[i].restricted);
        if indices.is_empty() {
            return false;
        }
        let cursor = match selected {
            Some(index) => {
                let Some(cursor) = indices.iter().position(|&i| i == index) else {
                    return false;
                };
                cursor
            }
            None if self.shuffled => fastrand::usize(..indices.len()),
            None => 0,
        };
        self.tracks = tracks;
        self.source = source;
        self.order = indices;
        self.cursor = cursor;
        self.follow_pages = follow_pages;
        if self.shuffled {
            self.shuffle_from_current();
        }
        true
    }

    pub fn current(&self) -> Option<&Track> {
        self.tracks.get(*self.order.get(self.cursor)?)
    }

    pub fn has_next(&self) -> bool {
        self.cursor + 1 < self.order.len()
    }

    pub fn select(&mut self, position: usize) -> bool {
        if position >= self.order.len() {
            return false;
        }
        self.cursor = position;
        true
    }

    pub fn shuffle(&mut self, enabled: bool) {
        if self.shuffled == enabled {
            return;
        }
        self.shuffled = enabled;
        if enabled {
            self.shuffle_from_current();
        } else if let Some(&current) = self.order.get(self.cursor) {
            // All source selections follow the original library index, including
            // artist/album/search results. Distinct occurrences keep distinct indices.
            self.order.sort_unstable();
            self.cursor = self.order.binary_search(&current).unwrap();
        }
    }

    fn shuffle_from_current(&mut self) {
        if self.order.len() > 1 {
            self.order.swap(0, self.cursor);
            fastrand::shuffle(&mut self.order[1..]);
            self.cursor = 0;
        }
    }

    pub fn follows(&self, source: &TrackSource) -> bool {
        self.follow_pages && source == &self.source
    }

    pub fn extend(&mut self, source: &TrackSource, tracks: &Arc<Vec<Track>>) {
        if !self.follows(source) || tracks.len() <= self.tracks.len() {
            return;
        }
        // Reopening the same playlist can return a new order. The running
        // player and its queue must still refer to the original occurrences.
        if !same_tracks(&self.tracks, &tracks[..self.tracks.len()]) {
            self.detach();
            return;
        }
        self.order
            .extend((self.tracks.len()..tracks.len()).filter(|&i| !tracks[i].restricted));
        self.tracks = tracks.clone();
        if self.shuffled && self.has_next() {
            fastrand::shuffle(&mut self.order[self.cursor + 1..]);
        }
    }

    // Keep the cursor attached to the same occurrence. If that one was
    // removed, report whether a replacement exists in the requested direction.
    pub fn prune_restricted(&mut self, backwards: bool) -> bool {
        let blocked = self.current().is_some_and(|track| track.restricted);
        let allowed = |&i: &usize| !self.tracks[i].restricted;
        let before = self.order[..self.cursor]
            .iter()
            .copied()
            .filter(allowed)
            .count();
        self.order.retain(allowed);
        let target = if blocked && backwards {
            before.checked_sub(1)
        } else {
            Some(before)
        };
        self.cursor = target.unwrap_or(0).min(self.order.len().saturating_sub(1));
        target.is_some_and(|i| i < self.order.len())
    }

    pub fn detach(&mut self) {
        self.follow_pages = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: usize) -> Arc<Vec<Track>> {
        let track: Track =
            serde_json::from_str(r#"{"artist":"A","title":"B","owner_id":2,"id":9}"#).unwrap();
        Arc::new(vec![track; n])
    }

    #[test]
    fn restricted_rows_are_never_in_the_order_even_after_paging_and_shuffle() {
        let mut list = tracks(8);
        for i in [0, 2, 5, 7] {
            Arc::make_mut(&mut list)[i].restricted = true;
        }
        let mut q = Queue::default();
        q.start(
            Arc::new(list[..4].to_vec()),
            TrackSource::Library,
            (0..4).collect(),
            Some(3),
            true,
        );
        assert_eq!(q.order, [1, 3]);
        assert_eq!(q.cursor, 1);
        q.shuffle(true);
        q.extend(&TrackSource::Library, &list);
        assert_eq!(q.order[0], 3);
        assert!(q.order.iter().all(|&index| !list[index].restricted));
        q.shuffle(false);
        assert_eq!(q.order, [1, 3, 4, 6]);
        assert_eq!(q.cursor, 1);
    }

    #[test]
    fn rejected_selection_does_not_replace_a_playing_queue() {
        let mut q = Queue::default();
        let mut list = tracks(5);
        Arc::make_mut(&mut list)[1].restricted = true;
        assert!(q.start(
            list.clone(),
            TrackSource::Library,
            vec![1, 2, 4],
            None,
            false
        ));
        assert_eq!(q.order, [2, 4]);
        q.select(1);
        assert!(!q.start(
            list.clone(),
            TrackSource::Library,
            vec![0, 1],
            Some(1),
            false
        ));
        assert!(!q.start(list, TrackSource::Library, vec![1], None, false));
        assert_eq!(q.order, [2, 4]);
        assert_eq!(q.cursor, 1);
    }

    #[test]
    fn late_restrictions_skip_in_order_and_preserve_the_playing_occurrence() {
        let rows: Vec<Track> = serde_json::from_str(
            r#"[
            {"owner_id":1,"id":7,"artist":"B","title":"X"},
            {"owner_id":2,"id":7,"artist":"B","title":"X"},
            {"owner_id":1,"id":7,"artist":"B","title":"X"},
            {"owner_id":1,"id":8,"artist":"B","title":"Y"},
            {"owner_id":1,"id":9,"artist":"B","title":"Z"}
        ]"#,
        )
        .unwrap();
        let mut blocked = rows[0].clone();
        blocked.restricted = true;
        for (selected, backwards, found, expected) in [
            (0, true, false, 1),
            (2, false, true, 3),
            (2, true, true, 1),
            (3, false, true, 3),
            (4, false, true, 4),
        ] {
            let mut q = Queue::default();
            q.start(
                Arc::new(rows.clone()),
                TrackSource::Library,
                (0..5).collect(),
                Some(selected),
                true,
            );
            let snapshot = q.tracks.clone();
            assert!(crate::library::sync_restrictions(
                &mut q.tracks,
                std::slice::from_ref(&blocked)
            ));
            assert_eq!(q.prune_restricted(backwards), found);
            assert_eq!(q.order, [1, 3, 4]);
            assert_eq!(q.order[q.cursor], expected);
            assert!(!snapshot[0].restricted);
        }
    }

    #[test]
    fn late_restriction_at_the_end_does_not_restart_the_last_allowed_song() {
        let mut list = tracks(4);
        let mut q = Queue::default();
        q.start(
            list.clone(),
            TrackSource::Library,
            vec![2, 0, 3, 1],
            Some(1),
            true,
        );
        q.shuffled = true;
        Arc::make_mut(&mut q.tracks)[1].restricted = true;
        assert!(!q.prune_restricted(false));
        assert_eq!(q.order, [2, 0, 3]);
        assert!(!q.has_next());
        for entry in Arc::make_mut(&mut list) {
            entry.restricted = true;
        }
        q.tracks = list;
        assert!(!q.prune_restricted(false));
        assert!(q.current().is_none() && q.order.is_empty());
        q.shuffle(false);
        q.shuffle(true);
        assert!(q.current().is_none());
    }

    #[test]
    fn shuffle_preserves_selected_occurrence_and_restores_filtered_order() {
        let mut q = Queue::default();
        q.start(
            tracks(10),
            TrackSource::Library,
            vec![0, 2, 4, 7, 9],
            Some(4),
            false,
        );
        q.shuffle(true);
        assert_eq!(q.order[0], 4);
        assert!(q.select(3));
        let current = q.order[3];
        q.extend(&TrackSource::Library, &tracks(20));
        q.shuffle(false);
        assert_eq!(q.order, [0, 2, 4, 7, 9]);
        assert_eq!(q.order[q.cursor], current);
        assert!(!q.select(5));
        assert!(q.select(4) && !q.has_next());
    }

    #[test]
    fn reloading_a_changed_playlist_keeps_the_playing_snapshot() {
        let source = TrackSource::Playlist(crate::library::PlaylistId {
            owner_id: 2,
            id: 5,
            access_key: None,
        });
        let mut q = Queue::default();
        q.start(tracks(2), source.clone(), vec![0, 1], Some(0), true);
        let mut updated = tracks(3);
        Arc::make_mut(&mut updated)[0].id = Some(17);
        q.extend(&source, &updated);
        assert_eq!(q.current().unwrap().id, Some(9));
        assert_eq!(q.order, [0, 1]);
    }

    #[test]
    fn pagination_only_shuffles_the_unplayed_tail() {
        let mut q = Queue::default();
        q.shuffle(true);
        q.start(
            tracks(4),
            TrackSource::Library,
            (0..4).collect(),
            Some(3),
            true,
        );
        assert_eq!(q.order[0], 3);
        q.select(2);
        let heard = q.order[..3].to_owned();
        q.extend(&TrackSource::Similar(1, 99), &tracks(16));
        assert_eq!(q.order.len(), 4);
        q.extend(&TrackSource::Library, &tracks(12));
        assert_eq!(&q.order[..3], heard);
        q.detach();
        q.extend(&TrackSource::Library, &tracks(15));
        q.shuffle(false);
        assert_eq!(q.order, (0..12).collect::<Vec<_>>());
    }
}
