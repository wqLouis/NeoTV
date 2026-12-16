//! Poster/cover cache: fetches remote artwork through the Rust HTTP client,
//! decodes it on the GPU upload path (RGBA frames) and keeps it in memory for
//! the session. Mirrors `CachedImage.svelte` — pulsing fill while loading, a
//! film-slate slot only when the artwork is actually missing.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Context, Corners, Entity, IntoElement, ObjectFit, Pixels, RenderImage,
    SharedString, Styled, StyledImage as _, Window, div, img, point, prelude::*, px, size,
};
use image::{Frame, imageops::FilterType};

use crate::theme::Theme;
use crate::ui::icons::Icon;

/// Matches the Svelte image cache's `MAX_CACHE_SIZE`.
const MAX_IMAGE_CACHE: usize = 500;

#[derive(Default)]
pub struct ImageStore {
    entries: HashMap<String, Option<Arc<RenderImage>>>,
    order: VecDeque<String>,
    loading: HashSet<String>,
    ambient_entries: HashMap<String, Option<Arc<RenderImage>>>,
    ambient_order: VecDeque<String>,
    ambient_loading: HashSet<String>,
    ambient_pending: HashSet<String>,
}

fn insert_capped(
    entries: &mut HashMap<String, Option<Arc<RenderImage>>>,
    order: &mut VecDeque<String>,
    key: String,
    value: Option<Arc<RenderImage>>,
) {
    let is_new = !entries.contains_key(&key);
    entries.insert(key.clone(), value);
    if is_new {
        order.push_back(key);
        while order.len() > MAX_IMAGE_CACHE {
            if let Some(oldest) = order.pop_front() {
                entries.remove(&oldest);
            }
        }
    }
}

impl ImageStore {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self::default()
    }

    pub fn ensure(&mut self, url: &str, referer: Option<&str>, cx: &mut Context<Self>) {
        if url.is_empty() || self.entries.contains_key(url) || self.loading.contains(url) {
            return;
        }
        self.loading.insert(url.to_owned());
        let url_owned = url.to_owned();
        let referer_owned = referer.map(str::to_owned);
        cx.spawn(async move |this, cx| {
            let raw = load_raw_bytes(url_owned.clone(), referer_owned.clone()).await;
            let want_ambient = this
                .update(cx, |store, _| store.ambient_pending.remove(&url_owned))
                .unwrap_or(false);
            // Decode off the foreground thread: a shelf of tall covers is
            // dozens of megapixels and would otherwise stall the whole UI.
            let (decoded, ambient) = cx
                .background_spawn(async move {
                    let decoded = raw.as_ref().and_then(|bytes| decode_image(bytes, false));
                    let ambient = if want_ambient {
                        raw.as_ref().and_then(|bytes| decode_image(bytes, true))
                    } else {
                        None
                    };
                    (decoded, ambient)
                })
                .await;
            let _ = this
                .update(cx, |store, cx| {
                    store.loading.remove(&url_owned);
                    insert_capped(
                        &mut store.entries,
                        &mut store.order,
                        url_owned.clone(),
                        decoded,
                    );
                    if want_ambient {
                        insert_capped(
                            &mut store.ambient_entries,
                            &mut store.ambient_order,
                            url_owned.clone(),
                            ambient,
                        );
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    pub fn ensure_ambient(&mut self, url: &str, referer: Option<&str>, cx: &mut Context<Self>) {
        if url.is_empty()
            || self.ambient_entries.contains_key(url)
            || self.ambient_loading.contains(url)
        {
            return;
        }
        if matches!(self.entries.get(url), Some(None)) {
            self.ambient_entries.insert(url.to_owned(), None);
            return;
        }
        if self.loading.contains(url) {
            self.ambient_pending.insert(url.to_owned());
            return;
        }
        if self.entries.contains_key(url) {
            self.ambient_loading.insert(url.to_owned());
            let url_owned = url.to_owned();
            let referer_owned = referer.map(str::to_owned);
            cx.spawn(async move |this, cx| {
                let raw = load_raw_bytes(url_owned.clone(), referer_owned).await;
                let decoded = cx
                    .background_spawn(async move {
                        raw.as_ref().and_then(|bytes| decode_image(bytes, true))
                    })
                    .await;
                let _ = this
                    .update(cx, |store, cx| {
                        store.ambient_loading.remove(&url_owned);
                        insert_capped(
                            &mut store.ambient_entries,
                            &mut store.ambient_order,
                            url_owned.clone(),
                            decoded,
                        );
                        cx.notify();
                    })
                    .ok();
            })
            .detach();
            return;
        }
        self.ambient_pending.insert(url.to_owned());
        self.ensure(url, referer, cx);
    }

    pub fn get(&self, url: &str) -> Option<Arc<RenderImage>> {
        self.entries.get(url).and_then(|v| v.clone())
    }

    pub fn get_ambient(&self, url: &str) -> Option<Arc<RenderImage>> {
        self.ambient_entries.get(url).and_then(|v| v.clone())
    }
}

async fn load_raw_bytes(url: String, referer: Option<String>) -> Option<bytes::Bytes> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read(path).ok().map(Into::into);
    }
    if let Some(path) = url.strip_prefix("blob:") {
        // Native GPUI has no WebView blob registry. Treat a file-backed blob
        // path as local and fail fast for opaque blob ids instead of sending
        // them to HTTP.
        let path = path.strip_prefix("file://").unwrap_or(path);
        return std::fs::read(path).ok().map(Into::into);
    }
    if url.starts_with("data:") {
        return decode_data_url(&url);
    }
    if url.starts_with('/') || url.starts_with("./") || url.starts_with("../") {
        return std::fs::read(&url).ok().map(Into::into);
    }
    if let Some(cached) = crate::backend::cache::get(&url).await {
        return Some(cached.bytes());
    }
    let (bytes, content_type) =
        crate::backend::http::fetch_bytes_with_headers(&url, referer.as_deref(), None)
            .await
            .ok()?;
    /* Artwork is content-addressed: keep it forever in the same memory + disk
    cache Tauri's `fetch_url` uses. */
    crate::backend::cache::set(&url, bytes.clone(), content_type, 0).await;
    Some(bytes)
}

fn decode_data_url(url: &str) -> Option<bytes::Bytes> {
    let (meta, payload) = url.split_once(',')?;
    if meta.contains(";base64") {
        use base64::prelude::{BASE64_STANDARD, Engine as _};
        return BASE64_STANDARD.decode(payload).ok().map(Into::into);
    }
    let bytes = payload.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(out.into())
}

fn to_render_image(mut rgba: image::RgbaImage) -> Arc<RenderImage> {
    // GPUI uploads RenderImage frames as BGRA, matching its own decoder.
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    let data = smallvec::smallvec![frame];
    Arc::new(RenderImage::new(data))
}

fn decode_image(bytes: &[u8], ambient: bool) -> Option<Arc<RenderImage>> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = rgba.dimensions();
    if !ambient {
        // Cover art is displayed at most around 256x384 logical pixels (512x768
        // at 2x); keeping a full 1500x2121 RGBA texture per card burns hundreds
        // of megabytes of GPU memory for no visible gain.
        const MAX_COVER_W: u32 = 720;
        const MAX_COVER_H: u32 = 1080;
        let rgba = if width > MAX_COVER_W || height > MAX_COVER_H {
            let scale = (MAX_COVER_W as f32 / width as f32)
                .min(MAX_COVER_H as f32 / height as f32);
            let tw = ((width as f32) * scale).round().max(1.0) as u32;
            let th = ((height as f32) * scale).round().max(1.0) as u32;
            image::imageops::thumbnail(&rgba, tw, th)
        } else {
            rgba
        };
        return Some(to_render_image(rgba));
    }
    if width == 0 || height == 0 {
        return None;
    }
    // The billboard wash is blurred at 64px over a ~74rem panel; a small
    // downscale followed by a Gaussian blur gives the same soft colour field.
    let target_w = width.min(160).max(1);
    let target_h = ((height as f32) * (target_w as f32) / (width as f32))
        .round()
        .max(1.0) as u32;
    let small = if target_w < width {
        image::imageops::resize(&rgba, target_w, target_h, FilterType::Triangle)
    } else {
        rgba
    };
    let mut blurred = image::imageops::blur(&small, 8.0);
    // saturate(270%) brightness(.74) contrast(1.2)
    for pixel in blurred.pixels_mut() {
        let r = pixel[0] as f32 / 255.0;
        let g = pixel[1] as f32 / 255.0;
        let b = pixel[2] as f32 / 255.0;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let apply = |channel: f32| {
            let saturated = (luma + (channel - luma) * 2.7) * 0.74;
            let contrasted = (saturated - 0.5) * 1.2 + 0.5;
            (contrasted.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        pixel[0] = apply(r);
        pixel[1] = apply(g);
        pixel[2] = apply(b);
    }
    Some(to_render_image(blurred))
}

/// Paint a cover slot at the caller's bounds. The caller decides sizing and
/// rounding by wrapping this in a sized, clipped div.
pub fn cover_image(
    theme: &Theme,
    store: &ImageStore,
    src: &str,
    radius: Option<Pixels>,
) -> AnyElement {
    if let Some(data) = store.get(src) {
        // GPUI's overflow clip is rectangular, so rounded artwork must carry
        // the corner radii on the image quad itself.
        let mut image = img(data).size_full().object_fit(ObjectFit::Cover);
        if let Some(radius) = radius {
            image = image.rounded(radius);
        }
        crate::ui::effects::tween_element(
            SharedString::from(format!("image-in-{src}")),
            image,
            320,
            crate::ui::ease_out,
            |image, delta| image.opacity(delta),
        )
        .into_any_element()
    } else if matches!(store.entries.get(src), Some(None)) {
        let mut placeholder = div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(theme.fill_2)
            .text_color(theme.label_4);
        if let Some(radius) = radius {
            placeholder = placeholder.rounded(radius);
        }
        placeholder
            .child(Icon::Film.el(22.0 * theme.scale, theme.label_4, false))
            .into_any_element()
    } else {
        let mut base = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.fill);
        if let Some(radius) = radius {
            base = base.rounded(radius);
        }
        let mut shimmer = div().size_full().bg(theme.fill);
        if let Some(radius) = radius {
            shimmer = shimmer.rounded(radius);
        }
        base.child(crate::ui::pulse(
            SharedString::from(format!("image-loading-{src}")),
            shimmer,
            2000,
        ))
        .into_any_element()
    }
}

/// Blurred, saturated ambient wash used behind the home billboard and source
/// sheets. Painted through a canvas instead of `img` so the object-fit crop is
/// explicit and the rounded corners always match the surface bounds (GPUI's
/// image aspect-ratio layout can stretch cover images past the container and
/// leave square corners showing at the bottom).
pub fn ambient_image(
    theme: &Theme,
    store: &ImageStore,
    src: &str,
    radius: Option<Pixels>,
    tag: &str,
) -> AnyElement {
    if let Some(data) = store.get_ambient(src) {
        return painted_cover_image(
            data,
            radius,
            SharedString::from(format!("image-ambient-in-{tag}-{src}")),
            640,
        )
        .into_any_element();
    }
    let mut placeholder = div().size_full().bg(theme.fill);
    if let Some(radius) = radius {
        placeholder = placeholder.rounded(radius);
    }
    placeholder.into_any_element()
}

/// Paint an image with `object-fit: cover` and optional rounded corners via the
/// low-level window painter, so layout size never distorts the clip mask.
pub fn painted_cover_image(
    data: Arc<RenderImage>,
    radius: Option<Pixels>,
    animation_id: SharedString,
    duration_ms: u64,
) -> impl IntoElement {
    let paint_data = data.clone();
    let canvas = gpui::canvas(
        move |bounds, _window, _cx| bounds,
        move |bounds, _bounds, window, _cx| {
            let image_size = paint_data.size(0);
            let iw = px(image_size.width.0 as f32);
            let ih = px(image_size.height.0 as f32);
            if iw <= px(0.0) || ih <= px(0.0) {
                return;
            }
            let bounds_ratio = bounds.size.width / bounds.size.height;
            let image_ratio = iw / ih;
            let new_size = if bounds_ratio > image_ratio {
                size(bounds.size.width, ih * (bounds.size.width / iw))
            } else {
                size(iw * (bounds.size.height / ih), bounds.size.height)
            };
            let image_bounds = Bounds {
                origin: point(
                    bounds.origin.x + (bounds.size.width - new_size.width) / 2.0,
                    bounds.origin.y + (bounds.size.height - new_size.height) / 2.0,
                ),
                size: new_size,
            };
            let r = radius.unwrap_or(px(0.0));
            let radii = Corners {
                top_left: r,
                top_right: r,
                bottom_right: r,
                bottom_left: r,
            };
            let _ = window.paint_image(bounds, image_bounds, radii, paint_data.clone(), 0, false);
        },
    )
    .size_full();
    crate::ui::effects::tween_element(
        animation_id,
        canvas,
        duration_ms,
        crate::ui::ease_out,
        |el, delta| el.opacity(delta),
    )
}

/// Request a URL if it is not already cached or in flight.
pub fn want_image(store: &Entity<ImageStore>, cx: &mut App, url: &str, referer: Option<&str>) {
    if url.is_empty() {
        return;
    }
    let should = {
        let s = store.read(cx);
        !s.entries.contains_key(url) && !s.loading.contains(url)
    };
    if should {
        let _ = store.update(cx, |store, cx| store.ensure(url, referer, cx));
    }
}

/// Request the blurred billboard wash for a cover URL.
pub fn want_ambient_image(
    store: &Entity<ImageStore>,
    cx: &mut App,
    url: &str,
    referer: Option<&str>,
) {
    if url.is_empty() {
        return;
    }
    let should = {
        let s = store.read(cx);
        !s.ambient_entries.contains_key(url) && !s.ambient_loading.contains(url)
    };
    if should {
        let _ = store.update(cx, |store, cx| store.ensure_ambient(url, referer, cx));
    }
}

#[allow(dead_code)]
fn _keep(_: Option<&mut Window>) {}
