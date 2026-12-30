use crate::{Login, media_cache};
use gpui::{App, RenderImage, WeakEntity};
use reqwest::blocking::Client;
use std::{
    cell::RefCell,
    collections::{HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
};

const MAX_DOWNLOADS: usize = 4;

#[derive(Clone, Default)]
pub struct Covers(Rc<RefCell<Images>>, Rc<RefCell<Images>>);

#[derive(Default)]
struct Images {
    pending: HashSet<String>,
    // Remember failures too, so a missing cover does not trigger a request every frame.
    ready: VecDeque<(String, Option<Arc<RenderImage>>)>,
}

impl Covers {
    pub fn clear(&mut self, cx: &mut App) {
        let old = std::mem::take(self);
        for cache in [old.0, old.1] {
            for (_, image) in cache.borrow_mut().ready.drain(..) {
                if let Some(image) = image {
                    cx.drop_image(image, None);
                }
            }
        }
    }

    pub fn get(
        &self,
        url: &str,
        client: &Client,
        view: &WeakEntity<Login>,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        self.load(url, client, view, cx, false)
    }

    pub fn large(
        &self,
        url: &str,
        client: &Client,
        view: &WeakEntity<Login>,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        self.load(url, client, view, cx, true)
    }

    fn load(
        &self,
        url: &str,
        client: &Client,
        view: &WeakEntity<Login>,
        cx: &mut App,
        large: bool,
    ) -> Option<Arc<RenderImage>> {
        let bucket = if large { &self.1 } else { &self.0 };
        let mut images = bucket.borrow_mut();
        if let Some(index) = images.ready.iter().position(|(key, _)| key == url) {
            let entry = images.ready.remove(index)?;
            let image = entry.1.clone();
            images.ready.push_front(entry);
            return image;
        }
        // Only the currently visible rows compete for free slots on the next redraw.
        if images.pending.len() >= MAX_DOWNLOADS || !images.pending.insert(url.to_owned()) {
            return None;
        }
        let cache = Rc::downgrade(bucket);
        let view = view.clone();
        let url = url.to_owned();
        let client = client.clone();
        cx.spawn(async move |cx| {
            let (url, image) = smol::unblock(move || {
                let image = media_cache::cover(&client, &url, if large { 600 } else { 160 });
                (url, image)
            })
            .await;
            let Some(cache) = cache.upgrade() else { return };
            let _ = view.update(cx, |_this, cx| {
                let mut images = cache.borrow_mut();
                images.pending.remove(&url);
                #[cfg(windows)]
                if image.is_some()
                    && _this
                        .desktop
                        .player
                        .queue
                        .current()
                        .and_then(|t| t.artwork())
                        == Some(url.as_str())
                {
                    _this.sync_player_cover(cx);
                }
                images.ready.push_front((url, image));
                let capacity = if large { 2 } else { 128 };
                if images.ready.len() > capacity
                    && let Some((_, Some(old))) = images.ready.pop_back()
                {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
        })
        .detach();
        None
    }
}
