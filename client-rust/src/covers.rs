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
const CAPACITY: usize = 128;

#[derive(Clone, Default)]
pub struct Covers(Rc<RefCell<Images>>);

#[derive(Default)]
struct Images {
    pending: HashSet<String>,
    // Remember failures too, so a missing cover does not trigger a request every frame.
    ready: VecDeque<(String, Option<Arc<RenderImage>>)>,
}

impl Covers {
    pub fn clear(&mut self, cx: &mut App) {
        let old = std::mem::take(self);
        for (_, image) in old.0.borrow_mut().ready.drain(..) {
            if let Some(image) = image {
                cx.drop_image(image, None);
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
        let mut images = self.0.borrow_mut();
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
        let cache = Rc::downgrade(&self.0);
        let view = view.clone();
        let url = url.to_owned();
        let client = client.clone();
        cx.spawn(async move |cx| {
            let (url, image) = smol::unblock(move || {
                let image = media_cache::cover(&client, &url);
                (url, image)
            })
            .await;
            let Some(cache) = cache.upgrade() else { return };
            let _ = view.update(cx, |this, cx| {
                let mut images = cache.borrow_mut();
                images.pending.remove(&url);
                if image.is_some()
                    && this
                        .desktop
                        .player
                        .queue
                        .current()
                        .and_then(|t| t.artwork())
                        == Some(url.as_str())
                {
                    this.sync_player_cover(cx);
                }
                images.ready.push_front((url, image));
                if images.ready.len() > CAPACITY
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
