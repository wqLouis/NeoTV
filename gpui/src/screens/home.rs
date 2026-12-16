//! Home / 发现: Douban charts plus Bangumi 番剧 discovery.

use std::collections::HashSet;
use std::time::Duration;

use gpui::{
    AnyElement, BoxShadow, Context, CursorStyle, Div, FontWeight, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::*, px, relative, svg,
};

use crate::api::anime::{self, BangumiSubject};
use crate::api::{self, DoubanSubject};
use crate::app::{BrowseKind, HomeKind, NeoApp, Route};
use crate::components::billboard::BillboardData;
use crate::components::poster::{PosterData, subject_menu_anime, subject_menu_douban};
use crate::screens::home::support::{SPRING_150, SPRING_240};
use crate::theme::Theme;
use crate::ui::effects::{
    animate_spring, blend_hsla, group_hover_animate, group_hover_svg_scale,
    spin_svg,
};
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionPressExt, MotionStateExt};

pub(crate) mod support;

impl NeoApp {
    pub fn load_home(&mut self, cx: &mut Context<Self>) {
        match self.home.kind {
            HomeKind::Anime => self.load_anime_home(false, cx),
            kind => self.load_douban_home(kind, false, cx),
        }
    }

    fn load_douban_home(&mut self, kind: HomeKind, refresh: bool, cx: &mut Context<Self>) {
        let cache_key = kind_key(kind);
        if !refresh {
            if support::is_douban_pending(cache_key) {
                return;
            }
            if let Some((hot, latest, top)) = self.home.cache.get(cache_key).cloned() {
                if self.home.kind == kind {
                    self.home.hot = hot;
                    self.home.latest = latest;
                    self.home.top = top;
                    self.home.loading = false;
                    self.home.failed = self.home.hot.is_empty()
                        && self.home.latest.is_empty()
                        && self.home.top.is_empty();
                }
                cx.notify();
                return;
            }
            if self.home.kind == kind {
                self.home.loading = true;
                self.home.failed = false;
                self.home.hot.clear();
                self.home.latest.clear();
                self.home.top.clear();
            }
            support::mark_douban_pending(cache_key);
            let token = support::next_douban_token(cache_key);
            if self.home.kind == kind {
                self.home.douban_in_flight = true;
            }
            self.spawn_douban_fetch(kind, cache_key, token, cx);
        } else {
            // Wait for a pending load of the same kind (mirrors the Svelte
            // `refreshDouban` await on `pendingByKind`).
            let entity = cx.entity().downgrade();
            cx.spawn(async move |_this, cx| {
                loop {
                    if !support::is_douban_pending(cache_key) {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                }
                let token = support::next_douban_token(cache_key);
                support::mark_douban_pending(cache_key);
                let kind_name = if kind == HomeKind::Movie {
                    "movie"
                } else {
                    "tv"
                };
                let latest_tag = if kind_name == "movie" {
                    "最新"
                } else {
                    "热门"
                };
                let top_tag = if kind_name == "movie" {
                    "豆瓣高分"
                } else {
                    "热门"
                };
                let (hot_res, latest_res, top_res) = tokio::join!(
                    api::search_subjects(kind_name, "热门", "recommend", 18, 0, true),
                    api::search_subjects(kind_name, latest_tag, "time", 18, 0, true),
                    api::search_subjects(kind_name, top_tag, "rank", 18, 0, true),
                );
                let all_ok = hot_res.is_ok() && latest_res.is_ok() && top_res.is_ok();
                let clean = |items: Vec<DoubanSubject>| {
                    items
                        .into_iter()
                        .filter(|s| !s.cover.is_empty())
                        .collect::<Vec<_>>()
                };
                let hot = clean(hot_res.unwrap_or_default());
                let latest = clean(latest_res.unwrap_or_default());
                let top = clean(top_res.unwrap_or_default());
                let empty = hot.is_empty() && latest.is_empty() && top.is_empty();
                let _ = entity.update(cx, |app, cx| {
                    if support::douban_token(cache_key) != token {
                        return;
                    }
                    support::unmark_douban_pending(cache_key);
                    if all_ok && !empty {
                        app.home.cache.insert(
                            cache_key.to_owned(),
                            (hot.clone(), latest.clone(), top.clone()),
                        );
                        if app.home.kind == kind {
                            app.home.hot = hot;
                            app.home.latest = latest;
                            app.home.top = top;
                            app.home.featured_id = None;
                            app.home.failed = false;
                            app.home.loading = false;
                        }
                        app.toast_success("已刷新", cx);
                    } else {
                        app.toast_error("刷新失败，仍显示已有内容", None, cx);
                    }
                    app.home.refreshing = false;
                    let cur_key = kind_key(app.home.kind);
                    app.home.douban_in_flight =
                        cur_key != "anime" && support::is_douban_pending(cur_key);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn spawn_douban_fetch(
        &mut self,
        kind: HomeKind,
        cache_key: &'static str,
        token: u64,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let kind_name = if kind == HomeKind::Movie {
                "movie"
            } else {
                "tv"
            };
            let latest_tag = if kind_name == "movie" {
                "最新"
            } else {
                "热门"
            };
            let top_tag = if kind_name == "movie" {
                "豆瓣高分"
            } else {
                "热门"
            };
            let (hot_res, latest_res, top_res) = tokio::join!(
                api::search_subjects(kind_name, "热门", "recommend", 18, 0, false),
                api::search_subjects(kind_name, latest_tag, "time", 18, 0, false),
                api::search_subjects(kind_name, top_tag, "rank", 18, 0, false),
            );
            let all_ok = hot_res.is_ok() && latest_res.is_ok() && top_res.is_ok();
            let clean = |items: Vec<DoubanSubject>| {
                items
                    .into_iter()
                    .filter(|s| !s.cover.is_empty())
                    .collect::<Vec<_>>()
            };
            let hot = clean(hot_res.unwrap_or_default());
            let latest = clean(latest_res.unwrap_or_default());
            let top = clean(top_res.unwrap_or_default());
            let empty = hot.is_empty() && latest.is_empty() && top.is_empty();
            let _ = entity.update(cx, |app, cx| {
                if support::douban_token(cache_key) != token {
                    return;
                }
                support::unmark_douban_pending(cache_key);
                let current = app.home.kind == kind;
                if all_ok {
                    app.home.cache.insert(
                        cache_key.to_owned(),
                        (hot.clone(), latest.clone(), top.clone()),
                    );
                    if current {
                        app.home.hot = hot;
                        app.home.latest = latest;
                        app.home.top = top;
                        app.home.loading = false;
                        app.home.failed = empty;
                    }
                } else if current {
                    app.home.hot.clear();
                    app.home.latest.clear();
                    app.home.top.clear();
                    app.home.loading = false;
                    app.home.failed = true;
                }
                let cur_key = kind_key(app.home.kind);
                app.home.douban_in_flight =
                    cur_key != "anime" && support::is_douban_pending(cur_key);
                cx.notify();
            });
        })
        .detach();
    }

    fn load_anime_home(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if !refresh {
            if self.home.anime_loading || support::is_anime_pending() {
                return;
            }
            if self.home.anime_loaded {
                return;
            }
        }
        let token = support::next_anime_token();
        support::mark_anime_pending();
        self.home.anime_loading = true;
        if !refresh {
            self.home.anime_failed = false;
        }
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            let (hot_res, calendar_res, top_res) = tokio::join!(
                anime::trending(Some(18), 0, refresh),
                anime::calendar(refresh),
                anime::search_subjects(None, "rank", "日本", None, None, 18, 0, refresh),
            );
            let hot_ok = hot_res.is_ok();
            let calendar_ok = calendar_res.is_ok();
            let top_ok = top_res.is_ok();
            let hot_items = hot_res.ok().map(|items| {
                items
                    .into_iter()
                    .filter(|s| !s.cover.is_empty())
                    .collect::<Vec<_>>()
            });
            let calendar_days = calendar_res.ok();
            let top_items = top_res.ok().map(|items| {
                items
                    .into_iter()
                    .filter(|s| !s.cover.is_empty())
                    .collect::<Vec<_>>()
            });
            let _ = entity.update(cx, |app, cx| {
                if support::anime_token() != token {
                    return;
                }
                support::unmark_anime_pending();
                app.home.anime_loading = false;
                if refresh {
                    app.home.refreshing = false;
                    let success = hot_ok || calendar_ok || top_ok;
                    if success {
                        if let Some(items) = hot_items {
                            app.home.anime_hot = items;
                            app.home.anime_featured_id = None;
                        }
                        if let Some(days) = calendar_days {
                            app.home.anime_calendar = days;
                        }
                        if let Some(items) = top_items {
                            app.home.anime_top = items;
                        }
                        app.home.anime_loaded = true;
                        app.home.anime_failed = false;
                        app.toast_success("已刷新", cx);
                    } else {
                        app.toast_error("番剧刷新失败，仍显示已有内容", None, cx);
                    }
                } else {
                    app.home.anime_hot = hot_items.unwrap_or_default();
                    app.home.anime_calendar = calendar_days.unwrap_or_default();
                    app.home.anime_top = top_items.unwrap_or_default();
                    app.home.anime_loaded = hot_ok || top_ok;
                    app.home.anime_failed = !app.home.anime_loaded;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_home(&mut self, cx: &mut Context<Self>) {
        if self.home.refreshing {
            return;
        }
        self.home.refreshing = true;
        match self.home.kind {
            HomeKind::Anime => self.load_anime_home(true, cx),
            kind => self.load_douban_home(kind, true, cx),
        }
        cx.notify();
    }

    pub fn set_home_kind(&mut self, kind: HomeKind, cx: &mut Context<Self>) {
        if self.home.kind == kind {
            return;
        }
        let old = self.home.kind;
        self.home.kind = kind;
        self.home.featured_id = None;
        self.home.anime_featured_id = None;
        support::clear_content_interaction();
        if (old == HomeKind::Anime) != (kind == HomeKind::Anime) {
            support::reset_wash();
        }
        if kind == HomeKind::Anime {
            if !self.home.anime_loaded && !self.home.anime_loading && !support::is_anime_pending() {
                self.load_anime_home(false, cx);
            }
        } else if let Some((hot, latest, top)) = self.home.cache.get(kind_key(kind)).cloned() {
            self.home.hot = hot;
            self.home.latest = latest;
            self.home.top = top;
            self.home.loading = false;
            self.home.failed =
                self.home.hot.is_empty() && self.home.latest.is_empty() && self.home.top.is_empty();
            self.home.douban_in_flight = support::is_douban_pending(kind_key(kind));
        } else {
            self.home.hot.clear();
            self.home.latest.clear();
            self.home.top.clear();
            self.home.loading = true;
            self.home.failed = false;
            self.load_douban_home(kind, false, cx);
        }
        cx.notify();
    }

    fn schedule_douban_prefetch(&mut self, other: HomeKind, cx: &mut Context<Self>) {
        if other == HomeKind::Anime {
            return;
        }
        let key = kind_key(other);
        if self.home.cache.contains_key(key) || support::is_douban_pending(key) {
            return;
        }
        if !support::take_prefetch_slot() {
            return;
        }
        let key: &'static str = key;
        let entity = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1400))
                .await;
            let should = entity
                .update(cx, |app, _| {
                    !app.home.cache.contains_key(key) && !support::is_douban_pending(key)
                })
                .unwrap_or(false);
            if !should {
                return;
            }
            // Claim the pending slot before the request so switching to this
            // kind mid-prefetch waits for this fetch instead of showing a
            // skeleton forever.
            support::mark_douban_pending(key);
            let token = support::next_douban_token(key);
            let kind_name = if other == HomeKind::Movie {
                "movie"
            } else {
                "tv"
            };
            let latest_tag = if kind_name == "movie" {
                "最新"
            } else {
                "热门"
            };
            let top_tag = if kind_name == "movie" {
                "豆瓣高分"
            } else {
                "热门"
            };
            let (hot_res, latest_res, top_res) = tokio::join!(
                api::search_subjects(kind_name, "热门", "recommend", 18, 0, false),
                api::search_subjects(kind_name, latest_tag, "time", 18, 0, false),
                api::search_subjects(kind_name, top_tag, "rank", 18, 0, false),
            );
            let all_ok = hot_res.is_ok() && latest_res.is_ok() && top_res.is_ok();
            let clean = |items: Vec<DoubanSubject>| {
                items
                    .into_iter()
                    .filter(|s| !s.cover.is_empty())
                    .collect::<Vec<_>>()
            };
            let hot = clean(hot_res.unwrap_or_default());
            let latest = clean(latest_res.unwrap_or_default());
            let top = clean(top_res.unwrap_or_default());
            let _ = entity.update(cx, |app, cx| {
                if support::douban_token(key) != token {
                    return;
                }
                support::unmark_douban_pending(key);
                let current = app.home.kind == other;
                if all_ok {
                    let empty = hot.is_empty() && latest.is_empty() && top.is_empty();
                    if !app.home.cache.contains_key(key) {
                        app.home.cache.insert(
                            key.to_owned(),
                            (hot.clone(), latest.clone(), top.clone()),
                        );
                    }
                    if current
                        && (app.home.hot.is_empty()
                            && app.home.latest.is_empty()
                            && app.home.top.is_empty())
                    {
                        app.home.hot = hot;
                        app.home.latest = latest;
                        app.home.top = top;
                        app.home.loading = false;
                        app.home.failed = empty;
                    }
                } else if current
                    && app.home.hot.is_empty()
                    && app.home.latest.is_empty()
                    && app.home.top.is_empty()
                {
                    app.home.loading = false;
                    app.home.failed = true;
                }
                app.home.douban_in_flight = app.home.kind != HomeKind::Anime
                    && support::is_douban_pending(kind_key(app.home.kind));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.home.kind != HomeKind::Anime
            && !self.home.douban_in_flight
            && !support::any_douban_pending()
            && !self.home.failed
            && self.home.cache.is_empty()
        {
            self.load_home(cx);
        }
        if self.home.kind != HomeKind::Anime
            && !self.home.loading
            && !self.home.refreshing
            && !support::is_douban_pending(kind_key(self.home.kind))
        {
            let other = if self.home.kind == HomeKind::Movie {
                HomeKind::Tv
            } else {
                HomeKind::Movie
            };
            self.schedule_douban_prefetch(other, cx);
        }

        let theme = self.theme.clone();
        let kind = self.home.kind;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.s(12.0))
            .mb(theme.s(20.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_size(theme.title_1())
                            .line_height(relative(1.18))
                            .font_weight(FontWeight(700.0))
                            .text_color(theme.label)
                            .child("发现"),
                    )
                    .child(
                        div()
                            .mt(theme.s(2.0))
                            .text_size(theme.footnote())
                            .line_height(relative(1.34))
                            .text_color(theme.label_3)
                            .truncate()
                            .child(if kind == HomeKind::Anime {
                                "Bangumi 热度与每周放送"
                            } else {
                                "豆瓣热门与高分推荐"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(theme.s(8.0))
                    .child(home_segmented(&theme, kind, cx))
                    .child(home_refresh_button(&theme, self.home.refreshing, cx)),
            );

        let mut page = div().flex().flex_col().w_full().child(header);
        if kind == HomeKind::Anime {
            page = page.child(self.render_home_anime(cx));
        } else {
            page = page.child(self.render_home_douban(cx));
        }
        page.into_any_element()
    }

    fn render_home_douban(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let kind = self.home.kind;
        if self.home.loading && self.home.hot.is_empty() {
            support::reset_wash();
            let id = SharedString::from(format!("home-skeleton-{kind:?}"));
            return support::fade_in_css(id, home_skeleton(&theme, self.width), 260)
                .into_any_element();
        }
        if self.home.failed && self.home.hot.is_empty() && self.home.latest.is_empty() {
            support::reset_wash();
            let empty = crate::ui::empty_state(
                &theme,
                Some(Icon::Film),
                "暂时取不到豆瓣数据",
                Some("检查网络连接后重试。搜索仍然可用。"),
            );
            return empty
                .child(retry_button(
                    &theme,
                    "home-retry",
                    "home-retry-btn",
                    move |this, cx| {
                        let key = kind_key(kind);
                        this.home.cache.remove(key);
                        this.home.failed = false;
                        this.home.hot.clear();
                        this.home.latest.clear();
                        this.home.top.clear();
                        this.home.loading = true;
                        this.load_douban_home(kind, false, cx);
                        cx.notify();
                    },
                    cx,
                ))
                .into_any_element();
        }

        let mut container = div().flex().flex_col().gap(theme.s(32.0));
        let mut billboard_ids: HashSet<String> = HashSet::new();
        let hot = self.home.hot.clone();
        let latest = self.home.latest.clone();
        let top = self.home.top.clone();
        let featured = self
            .home
            .featured_id
            .as_ref()
            .and_then(|id| {
                hot.iter()
                    .find(|s| &s.id == id)
                    .or_else(|| latest.iter().find(|s| &s.id == id))
            })
            .or_else(|| hot.first())
            .or_else(|| latest.first())
            .cloned();

        if let Some(featured) = featured {
            let row = if hot.iter().any(|s| s.id == featured.id) {
                &hot
            } else {
                &latest
            };
            let up_next: Vec<(String, String, String)> = row
                .iter()
                .filter(|s| s.id != featured.id)
                .take(3)
                .map(|s| (s.id.clone(), s.title.clone(), s.cover.clone()))
                .collect();
            billboard_ids.insert(featured.id.clone());
            for (id, _, _) in &up_next {
                billboard_ids.insert(id.clone());
            }
            let credits = {
                let director = featured
                    .director
                    .as_ref()
                    .filter(|d| !d.is_empty())
                    .map(|d| {
                        format!(
                            "导演 {}",
                            d.iter().take(2).cloned().collect::<Vec<_>>().join(" / ")
                        )
                    })
                    .unwrap_or_default();
                let actors = featured
                    .actors
                    .as_ref()
                    .filter(|a| !a.is_empty())
                    .map(|a| {
                        format!(
                            "主演 {}",
                            a.iter().take(3).cloned().collect::<Vec<_>>().join(" / ")
                        )
                    })
                    .unwrap_or_default();
                [director, actors]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            let kind_label = if kind == HomeKind::Movie {
                "电影"
            } else {
                "剧集"
            };
            let fav = self
                .user
                .storage
                .favourites_get_all()
                .iter()
                .any(|f| f.id == featured.id && f.source == "douban");
            let data = BillboardData {
                id: featured.id.clone(),
                title: featured.title.clone(),
                cover: featured.cover.clone(),
                score_label: if featured.rate.is_empty() {
                    String::new()
                } else {
                    format!("豆瓣 {}", featured.rate)
                },
                meta: kind_label.to_owned(),
                credits,
                info_line: String::new(),
                up_next,
                favourited: fav,
                extra_label: None,
                referer: Some("https://movie.douban.com/".to_owned()),
            };
            let fav_source = crate::state::FavouriteItem {
                id: featured.id.clone(),
                title: featured.title.clone(),
                source: "douban".to_owned(),
                cover: Some(featured.cover.clone()),
                episode: None,
                episode_index: None,
                added_at: 0,
            };
            let subject_for_play = featured.clone();
            let billboard = self.billboard(
                data,
                move |this, cx| this.open_source_overlay(subject_for_play.clone(), cx),
                move |this, cx| {
                    this.toggle_favourite(fav_source.clone(), cx);
                },
                None,
                cx,
            );
            container = container.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .w_full()
                    .mb(theme.s(4.0))
                    .child(support::rise_in_css(
                        "home-billboard-rise",
                        div().relative().w_full().child(billboard),
                        320,
                        4.0,
                    )),
            );
        } else {
            support::reset_wash();
        }

        let shelf_defs: Vec<(&'static str, Vec<DoubanSubject>)> = vec![
            (
                if kind == HomeKind::Movie {
                    "热门电影"
                } else {
                    "热门剧集"
                },
                hot.iter()
                    .filter(|s| !billboard_ids.contains(&s.id))
                    .cloned()
                    .collect(),
            ),
            (
                if kind == HomeKind::Movie {
                    "最新上架"
                } else {
                    "最新剧集"
                },
                latest,
            ),
            (
                if kind == HomeKind::Movie {
                    "豆瓣高分"
                } else {
                    "高分剧集"
                },
                top,
            ),
        ];

        let browse_kind = if kind == HomeKind::Movie {
            BrowseKind::Movie
        } else {
            BrowseKind::Tv
        };
        for (title, items) in shelf_defs {
            if items.is_empty() {
                continue;
            }
            let key = format!("{kind:?}-{title}");
            let card_w = (self.width * 0.082).clamp(112.0, 160.0) * theme.scale;
            let mut cards: Vec<AnyElement> = Vec::new();
            let count = items.len();
            for subject in items {
                let fav = self
                    .user
                    .storage
                    .favourites_get_all()
                    .iter()
                    .any(|f| f.id == subject.id && f.source == "douban");
                let caption = if kind == HomeKind::Movie {
                    "电影"
                } else {
                    "剧集"
                }
                .to_owned();
                let menu = subject_menu_douban(&subject, fav);
                let subject_for_click = subject.clone();
                cards.push(self.poster_card(
                    PosterData {
                        key: format!("{key}-douban-{}", subject.id),
                        title: subject.title.clone(),
                        art: subject.cover.clone(),
                        rating: subject.rate.clone(),
                        caption,
                        referer: Some("https://movie.douban.com/".to_owned()),
                        context_menu: Some(menu),
                    },
                    card_w,
                    move |this, cx| this.open_source_overlay(subject_for_click.clone(), cx),
                    cx,
                ));
            }
            let more_key = format!("shelf-more-{kind:?}-{title}");
            let shelf = self.home_shelf(
                &theme,
                &key,
                title,
                None,
                cards,
                count,
                card_w,
                (
                    more_key,
                    move |this: &mut NeoApp, cx: &mut Context<NeoApp>| {
                        this.browse.kind = browse_kind;
                        this.browse.items.clear();
                        this.browse.offset = 0;
                        this.browse.has_more = true;
                        this.browse.tag.clear();
                        this.navigate(Route::Browse, cx);
                        this.load_browse(cx, false);
                    },
                ),
                cx,
            );
            container = container.child(shelf);
        }
        container.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn home_shelf(
        &mut self,
        theme: &Theme,
        key: &str,
        title: &str,
        subtitle: Option<&str>,
        items: Vec<AnyElement>,
        item_count: usize,
        card_w: f32,
        more: (String, impl Fn(&mut NeoApp, &mut Context<NeoApp>) + 'static),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (more_key, on_more) = more;
        let content_w = self.page_inner_width(Route::Home);
        let gap = f32::from(theme.s(12.0));
        // Tauri's Shelf is paint-contained (`content-visibility: auto`), so its
        // scroller clips at the page content width while still padding the
        // first card 1.5rem in. Edge fades sit on those same clip edges.
        let pad = 24.0 * theme.scale;
        let content_total =
            item_count as f32 * card_w + item_count.saturating_sub(1) as f32 * gap + 2.0 * pad;
        let max_scroll = (content_total - content_w).max(0.0);
        let scrollable = max_scroll > 4.0;
        let handle = support::shelf_handle(key);
        let offset = f32::from(handle.offset().x);
        let at_start = offset >= -2.0;
        let at_end = !scrollable || offset <= -(max_scroll - 2.0);
        let rail_hovered = support::is_shelf_hovered(key);

        let mut row = div()
            .id(SharedString::from(format!("home-shelf-row-{key}")))
            .flex()
            .flex_row()
            .gap(theme.s(12.0))
            .w_full()
            .overflow_x_scroll()
            // Only Shift + wheel (or an actual horizontal gesture) may scroll
            // a shelf; a plain vertical wheel has to scroll the page instead.
            .restrict_scroll_to_axis()
            .px(px(pad))
            .py(theme.s(6.0))
            .track_scroll(&handle)
            .on_scroll({
                let handle = handle.clone();
                cx.listener(move |_this, event: &gpui::ScrollEvent, window, cx| {
                    if !event.modifiers.shift {
                        return;
                    }
                    let delta = event.delta.pixel_delta(window.line_height());
                    // Platforms that already translate Shift+wheel to a
                    // horizontal delta are handled by GPUI's axis scroll, but
                    // the page must still not scroll vertically too.
                    if f32::from(delta.x) != 0.0 {
                        cx.stop_propagation();
                        return;
                    }
                    if f32::from(delta.y) == 0.0 {
                        return;
                    }
                    let current = f32::from(handle.offset().x);
                    let next = (current + f32::from(delta.y)).clamp(-max_scroll, 0.0);
                    if (next - current).abs() > 0.01 {
                        handle.set_offset(gpui::point(px(next), handle.offset().y));
                        cx.notify();
                    }
                    // Horizontal shelf scrolling consumes the wheel gesture:
                    // never let the same Shift+wheel scroll the page vertically.
                    cx.stop_propagation();
                })
            });
        for card in items {
            row = row.child(card);
        }

        let mut title_col = div().flex().flex_col().min_w(px(0.0)).child(
            div()
                .text_size(theme.title_3())
                .line_height(relative(1.25))
                .font_weight(FontWeight(600.0))
                .text_color(theme.label)
                .child(title.to_owned()),
        );
        if let Some(sub) = subtitle {
            title_col = title_col.child(
                div()
                    .mt(theme.s(2.0))
                    .text_size(theme.footnote())
                    .line_height(relative(1.34))
                    .text_color(theme.label_3)
                    .child(sub.to_owned()),
            );
        }
        let hover_id = SharedString::from(format!("{more_key}-hover"));
        let more_btn = div()
            .id(SharedString::from(format!("{more_key}-btn")))
            .flex()
            .items_center()
            .h(theme.s(28.0))
            .px(theme.s(8.0))
            .rounded(theme.s(8.0))
            .text_size(theme.footnote())
            .line_height(relative(1.34))
            .font_weight(FontWeight(500.0))
            .text_color(theme.label_2)
            .cursor(CursorStyle::PointingHand)
            .motion_hover_with_id(hover_id, move |s| s.text_color(theme.accent_text))
            .on_click(cx.listener(move |this, _, _, cx| on_more(this, cx)))
            .child("全部");
        let header = div()
            .flex()
            .items_end()
            .justify_between()
            .gap(theme.s(12.0))
            .mb(theme.s(8.0))
            .child(title_col)
            .child(more_btn);

        let shelf_key = key.to_owned();
        let mut wrap = div()
            .id(SharedString::from(format!("home-shelf-rail-{key}")))
            .relative()
            .w_full()
            .on_hover(move |hovered, _, cx| support::set_shelf_hovered(&shelf_key, *hovered, cx))
            .child(row);

        let left_visible = !at_start;
        let right_visible = !at_end && scrollable;

        // Horizontal rail edge fades, matching Tauri's `.edge-fade-l/r`:
        // bg at the clip edge → 56% bg at 36% → transparent.
        let mut bg_mid = theme.bg;
        bg_mid.a *= 0.56;
        let mut clear = theme.bg;
        clear.a = 0.0;
        let fade_bottom = theme.s(6.0);
        let fade_l = div()
            .absolute()
            .top_0()
            .bottom(fade_bottom)
            .left_0()
            .w(theme.s(64.0))
            .flex()
            .child(
                div()
                    .w(relative(0.36))
                    .h_full()
                    .bg(gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(theme.bg, 0.0),
                        gpui::linear_color_stop(bg_mid, 1.0),
                    )),
            )
            .child(
                div()
                    .w(relative(0.64))
                    .h_full()
                    .bg(gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(bg_mid, 0.0),
                        gpui::linear_color_stop(clear, 1.0),
                    )),
            )
            .motion_state_with_id(
                SharedString::from(format!("home-shelf-fade-l-{key}")),
                !left_visible,
                |s| s.opacity(0.0),
            );
        let fade_r = div()
            .absolute()
            .top_0()
            .bottom(fade_bottom)
            .right_0()
            .w(theme.s(64.0))
            .flex()
            .child(
                div()
                    .w(relative(0.64))
                    .h_full()
                    .bg(gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(clear, 0.0),
                        gpui::linear_color_stop(bg_mid, 1.0),
                    )),
            )
            .child(
                div()
                    .w(relative(0.36))
                    .h_full()
                    .bg(gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(bg_mid, 0.0),
                        gpui::linear_color_stop(theme.bg, 1.0),
                    )),
            )
            .motion_state_with_id(
                SharedString::from(format!("home-shelf-fade-r-{key}")),
                !right_visible,
                |s| s.opacity(0.0),
            );
        wrap = wrap.child(fade_l).child(fade_r);

        if scrollable {
            let rail_h = card_w * 1.5 + f32::from(theme.s(41.4 + 12.0));
            let arrow_top = rail_h * 0.42 - f32::from(theme.s(15.0));
            let low_perf = self.settings.lean_effects();
            let arrow_bg = if low_perf { theme.bg_elev } else { theme.glass };
            let mut arrows: Vec<AnyElement> = Vec::new();
            for (side, direction, visible) in
                [(0, -1.0_f32, left_visible), (1, 1.0_f32, right_visible)]
            {
                let arrow_key = format!("home-arrow-{key}-{side}");
                let group = SharedString::from(format!("home-arrow-group-{key}-{side}"));
                let icon = if side == 0 {
                    Icon::CaretLeft
                } else {
                    Icon::CaretRight
                };
                let shown = visible && rail_hovered;
                // Only mount the interactive button while it is shown. A
                // hidden arrow used to keep an invisible hitbox over the poster
                // edge and swallow (or pass through to) poster clicks.
                let button: AnyElement = if shown {
                    let svg_icon = icon.el(12.0 * theme.scale, theme.label, false);
                    let svg_icon = group_hover_svg_scale(
                        SharedString::from(format!("{arrow_key}-icon")),
                        group.clone(),
                        svg_icon,
                        SPRING_240,
                        1.0,
                        1.1,
                    );
                    div()
                        .id(SharedString::from(format!("{arrow_key}-btn")))
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size_full()
                        .rounded_full()
                        .bg(arrow_bg)
                        .border_1()
                        .border_color(theme.glass_line)
                        .shadow(support::edge_arrow_shadow(theme))
                        .cursor(CursorStyle::PointingHand)
                        .occlude()
                        .on_click({
                            let handle = handle.clone();
                            let key = key.to_owned();
                            cx.listener(move |_this, _, _, cx| {
                                cx.stop_propagation();
                                support::scroll_shelf(
                                    cx,
                                    key.clone(),
                                    handle.clone(),
                                    direction,
                                    max_scroll,
                                    content_w,
                                );
                            })
                        })
                        .child(svg_icon)
                        .motion_press_with_id(
                            SharedString::from(format!("{arrow_key}-press")),
                            |s| s.opacity(0.86),
                        )
                        .bind_hover_group(group)
                        .into_any_element()
                } else {
                    div().size_full().into_any_element()
                };
                let arrow = div()
                    .id(SharedString::from(format!("{arrow_key}-frame")))
                    .absolute()
                    .top(px(arrow_top))
                    .when(side == 0, |el| el.left(theme.s(6.0)))
                    .when(side == 1, |el| el.right(theme.s(6.0)))
                    .size(theme.s(30.0))
                    .child(button)
                    .motion_state_with_id(
                        SharedString::from(format!("{arrow_key}-visibility")),
                        !shown,
                        |s| s.opacity(0.0),
                    )
                    .into_any_element();
                arrows.push(arrow);
            }
            for arrow in arrows {
                wrap = wrap.child(arrow);
            }
        }

        let shelf = div().relative().flex().flex_col().child(header).child(wrap);
        shelf.into_any_element()
    }

    fn render_home_anime(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        if self.home.anime_failed {
            support::reset_wash();
            let empty = crate::ui::empty_state(
                &theme,
                Some(Icon::Film),
                "暂时取不到番剧数据",
                Some("Bangumi 没有回答。检查网络连接后重试。"),
            );
            return empty
                .child(retry_button(
                    &theme,
                    "home-anime-retry",
                    "home-anime-retry-btn",
                    move |this, cx| {
                        this.load_anime_home(false, cx);
                        cx.notify();
                    },
                    cx,
                ))
                .into_any_element();
        }
        if self.home.anime_loading && self.home.anime_hot.is_empty() {
            support::reset_wash();
            return support::fade_in_css(
                SharedString::from("home-skeleton-anime"),
                home_skeleton(&theme, self.width),
                260,
            )
            .into_any_element();
        }
        let mut container = div().flex().flex_col().gap(theme.s(32.0));
        let mut anime_billboard_ids: HashSet<u32> = HashSet::new();

        let featured = self
            .home
            .anime_featured_id
            .and_then(|id| self.home.anime_hot.iter().find(|s| s.id == id))
            .or_else(|| self.home.anime_hot.first())
            .cloned();
        if let Some(subject) = featured {
            let up_next: Vec<(String, String, String)> = self
                .home
                .anime_hot
                .iter()
                .filter(|s| s.id != subject.id)
                .take(3)
                .map(|s| (s.id.to_string(), s.title.clone(), s.cover.clone()))
                .collect();
            anime_billboard_ids.insert(subject.id);
            for (id, _, _) in &up_next {
                if let Ok(parsed) = id.parse::<u32>() {
                    anime_billboard_ids.insert(parsed);
                }
            }
            let fav = self
                .user
                .storage
                .favourites_get_all()
                .iter()
                .any(|f| f.id == subject.id.to_string() && f.source == "bangumi");
            let data = BillboardData {
                id: subject.id.to_string(),
                title: subject.title.clone(),
                cover: subject.cover.clone(),
                score_label: if subject.score > 0.0 {
                    format!("Bangumi {:.1}", subject.score)
                } else {
                    String::new()
                },
                meta: [
                    "番剧".to_owned(),
                    if subject.eps > 0 {
                        format!("{} 集", subject.eps)
                    } else {
                        String::new()
                    },
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
                credits: subject
                    .tags
                    .iter()
                    .take(4)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" · "),
                info_line: anime_info_line(&subject),
                up_next,
                favourited: fav,
                extra_label: Some("全部番剧".to_owned()),
                referer: None,
            };
            let subject_play = subject.clone();
            let fav_item = crate::state::FavouriteItem {
                id: subject.id.to_string(),
                title: subject.title.clone(),
                source: "bangumi".to_owned(),
                cover: Some(subject.cover.clone()),
                episode: None,
                episode_index: None,
                added_at: 0,
            };
            let billboard = self.billboard(
                data,
                move |this, cx| this.open_anime_overlay(subject_play.clone(), cx),
                move |this, cx| this.toggle_favourite(fav_item.clone(), cx),
                Some(Box::new(|this, cx| {
                    this.browse.kind = BrowseKind::Anime;
                    this.browse.anime_items.clear();
                    this.browse.offset = 0;
                    this.navigate(Route::Browse, cx);
                    this.load_browse(cx, false);
                })),
                cx,
            );
            container = container.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .w_full()
                    .mb(theme.s(4.0))
                    .child(support::rise_in_css(
                        "home-billboard-rise",
                        div().relative().w_full().child(billboard),
                        320,
                        4.0,
                    )),
            );
        } else {
            support::reset_wash();
        }

        let today_weekday = weekday_today();
        let today: Vec<BangumiSubject> = self
            .home
            .anime_calendar
            .iter()
            .find(|d| d.weekday == today_weekday)
            .map(|d| d.items.clone())
            .unwrap_or_default();
        let today_subtitle = self
            .home
            .anime_calendar
            .iter()
            .find(|d| d.weekday == today_weekday)
            .map(|d| format!("每周放送表 · {}", d.label));
        let shelves: Vec<(&'static str, Option<String>, Vec<BangumiSubject>)> = vec![
            (
                "本周热门",
                None,
                self.home
                    .anime_hot
                    .iter()
                    .filter(|s| !anime_billboard_ids.contains(&s.id))
                    .cloned()
                    .collect(),
            ),
            ("今日放送", today_subtitle, today),
            ("高分番剧", None, self.home.anime_top.clone()),
        ];
        for (title, subtitle, items) in shelves {
            if items.is_empty() {
                continue;
            }
            let key = format!("anime-{title}");
            let card_w = (self.width * 0.082).clamp(112.0, 160.0) * theme.scale;
            let count = items.len();
            let mut cards: Vec<AnyElement> = Vec::new();
            for subject in items {
                let fav = self
                    .user
                    .storage
                    .favourites_get_all()
                    .iter()
                    .any(|f| f.id == subject.id.to_string() && f.source == "bangumi");
                let base = [
                    subject.air_date.get(..4).unwrap_or(""),
                    subject.platform.as_str(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                let base = if base.is_empty() {
                    "番剧".to_owned()
                } else {
                    base
                };
                let caption = if subject.eps > 0 {
                    format!("{base} · {} 集", subject.eps)
                } else {
                    base
                };
                let menu = subject_menu_anime(&subject, fav);
                let subject_play = subject.clone();
                cards.push(self.poster_card(
                    PosterData {
                        key: format!("{key}-anime-{}", subject.id),
                        title: subject.title.clone(),
                        art: subject.cover.clone(),
                        rating: if subject.score > 0.0 {
                            format!("{:.1}", subject.score)
                        } else {
                            String::new()
                        },
                        caption,
                        referer: None,
                        context_menu: Some(menu),
                    },
                    card_w,
                    move |this, cx| this.open_anime_overlay(subject_play.clone(), cx),
                    cx,
                ));
            }
            let more_key = format!("anime-shelf-more-{title}");
            let shelf = self.home_shelf(
                &theme,
                &key,
                title,
                subtitle.as_deref(),
                cards,
                count,
                card_w,
                (
                    more_key,
                    move |this: &mut NeoApp, cx: &mut Context<NeoApp>| {
                        this.browse.kind = BrowseKind::Anime;
                        this.browse.anime_items.clear();
                        this.browse.offset = 0;
                        this.browse.has_more = true;
                        this.navigate(Route::Browse, cx);
                        this.load_browse(cx, false);
                    },
                ),
                cx,
            );
            container = container.child(shelf);
        }
        container.into_any_element()
    }
}

fn kind_key(kind: HomeKind) -> &'static str {
    match kind {
        HomeKind::Movie => "movie",
        HomeKind::Tv => "tv",
        HomeKind::Anime => "anime",
    }
}

fn home_segmented(theme: &Theme, kind: HomeKind, cx: &mut Context<NeoApp>) -> Div {
    let options = [
        (HomeKind::Movie, "电影"),
        (HomeKind::Tv, "剧集"),
        (HomeKind::Anime, "番剧"),
    ];
    let selected = options
        .iter()
        .position(|(value, _)| *value == kind)
        .unwrap_or(0);
    let count_f = options.len() as f32;
    let font_size = f32::from(theme.footnote());
    let max_label = options
        .iter()
        .map(|(_, label)| crate::ui::estimate_label_width(label, font_size))
        .fold(0.0_f32, f32::max);
    let cell_w = max_label + 24.0 * theme.scale;
    let row_w = cell_w * count_f;

    let thumb_base = div()
        .absolute()
        .top(px(0.0))
        .bottom(px(0.0))
        .left(px(0.0))
        .w(px(cell_w))
        .rounded_full()
        .bg(theme.seg_thumb)
        .shadow(vec![
            BoxShadow::new(px(0.0), theme.s(1.0), crate::ui::ha(0x000000, 0.30))
                .blur_radius(theme.s(3.0)),
            BoxShadow::new(px(0.0), theme.s(1.0), crate::ui::ha(0xffffff, 0.20)).inset(),
        ]);
    let thumb = animate_spring(
        SharedString::from("home-kind-thumb"),
        thumb_base,
        SPRING_240,
        None,
        selected as f32,
        move |el, position| el.left(px(position.clamp(0.0, count_f - 1.0) * cell_w)),
    );
    let mut row = div()
        .relative()
        .flex()
        .flex_row()
        .items_stretch()
        .h(theme.s(28.0))
        .w(px(row_w))
        .child(thumb);
    for (index, (value, label)) in options.into_iter().enumerate() {
        let active = index == selected;
        let base_id = format!("home-seg-{index}");
        let btn = div()
            .id(SharedString::from(format!("home-seg-btn-{index}")))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(cell_w))
            .h_full()
            .rounded_full()
            .text_size(theme.footnote())
            .line_height(relative(1.34))
            .font_weight(FontWeight(500.0))
            .text_color(theme.label_2)
            .cursor(CursorStyle::PointingHand)
            .whitespace_nowrap()
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.home.kind != value {
                    this.set_home_kind(value, cx);
                }
            }))
            .child(label)
            .motion_state_with_id(
                SharedString::from(format!("{base_id}-state")),
                active,
                move |s| s.text_color(theme.label),
            )
            .motion_hover_with_id(SharedString::from(format!("{base_id}-hover")), move |s| {
                if active { s } else { s.text_color(theme.label) }
            })
            .motion_press_with_id(SharedString::from(format!("{base_id}-press")), |s| {
                s.opacity(0.86)
            });
        row = row.child(btn);
    }
    div()
        .flex()
        .items_center()
        .p(theme.s(3.0))
        .rounded_full()
        .bg(theme.fill)
        .shadow(vec![
            BoxShadow::new(px(0.0), theme.s(1.0), crate::ui::ha(0x000000, 0.12))
                .blur_radius(theme.s(2.0))
                .inset(),
        ])
        .child(row)
}

fn home_refresh_button(theme: &Theme, refreshing: bool, cx: &mut Context<NeoApp>) -> AnyElement {
    const ARROWCLOCKWISE_BOLD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="currentColor"><rect width="256" height="256" fill="none"/><path d="M240,56v48a8,8,0,0,1-8,8H184a8,8,0,0,1,0-16H211.4L184.81,71.64l-.25-.24a80,80,0,1,0-1.67,114.78,8,8,0,0,1,11,11.63A95.44,95.44,0,0,1,128,224h-1.32A96,96,0,1,1,195.75,60L224,85.8V56a8,8,0,1,1,16,0Z"/></svg>"##;
    let group = SharedString::from("home-refresh-group");
    let icon = svg()
        .data(ARROWCLOCKWISE_BOLD.as_bytes())
        .size(theme.s(16.0))
        .text_color(theme.label_2);
    let base_color = theme.label_2;
    let hover_color = theme.label;
    let icon: AnyElement = if refreshing {
        spin_svg("home-refresh-spin", icon, 1000).into_any_element()
    } else {
        group_hover_animate(
            "home-refresh-icon",
            group.clone(),
            icon,
            SPRING_150,
            move |svg, p| svg.text_color(blend_hsla(base_color, hover_color, p.clamp(0.0, 1.0))),
        )
        .into_any_element()
    };
    let button = div()
        .id("home-refresh")
        .flex()
        .items_center()
        .justify_center()
        .size(theme.s(36.0))
        .rounded_full()
        .bg(theme.glass)
        .border_1()
        .border_color(theme.glass_line)
        .shadow(vec![
            BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight).inset(),
            BoxShadow::new(px(0.0), px(-1.0), crate::ui::ha(0xffffff, 0.04)).inset(),
            BoxShadow::new(px(0.0), px(10.0), theme.glass_shadow)
                .blur_radius(theme.s(30.0))
                .spread_radius(px(-12.0 * theme.scale)),
        ])
        .cursor(if refreshing {
            CursorStyle::Arrow
        } else {
            CursorStyle::PointingHand
        })
        .on_click(cx.listener(|this, _, _, cx| {
            if !this.home.refreshing {
                this.refresh_home(cx);
            }
        }))
        .child(icon)
        .motion_state_with_id("home-refresh-disabled", refreshing, |s| s.opacity(0.45))
        .motion_press_with_id("home-refresh-press", |s| s.opacity(0.86));
    button.bind_hover_group(group).into_any_element()
}

fn retry_button(
    theme: &Theme,
    id: &'static str,
    key: &'static str,
    on_click: impl Fn(&mut NeoApp, &mut Context<NeoApp>) + 'static,
    cx: &mut Context<NeoApp>,
) -> AnyElement {
    let retry_bg = {
        let mut c = theme.fill;
        c.a *= 0.6;
        c
    };
    let hover_bg = theme.fill_2;
    let base_id = key.to_owned();
    let button = div()
        .id(id)
        .mt(theme.s(16.0))
        .flex()
        .items_center()
        .h(theme.s(32.0))
        .px(theme.s(14.0))
        .rounded(theme.s(8.0))
        .border_1()
        .border_color(theme.sep)
        .bg(retry_bg)
        .text_size(theme.subhead())
        .line_height(relative(1.38))
        .font_weight(FontWeight(500.0))
        .text_color(theme.label)
        .cursor(CursorStyle::PointingHand)
        .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx)))
        .child("重试")
        .motion_hover_with_id(SharedString::from(format!("{base_id}-hover")), move |s| {
            s.bg(hover_bg)
        })
        .motion_press_with_id(SharedString::from(format!("{base_id}-press")), |s| {
            s.opacity(0.86)
        });
    button.into_any_element()
}

fn weekday_today() -> u8 {
    #[cfg(unix)]
    {
        use std::ffi::{c_char, c_int, c_long};

        #[repr(C)]
        struct Tm {
            tm_sec: c_int,
            tm_min: c_int,
            tm_hour: c_int,
            tm_mday: c_int,
            tm_mon: c_int,
            tm_year: c_int,
            tm_wday: c_int,
            tm_yday: c_int,
            tm_isdst: c_int,
            tm_gmtoff: c_long,
            tm_zone: *const c_char,
        }

        unsafe extern "C" {
            fn localtime_r(timep: *const c_long, result: *mut Tm) -> *mut Tm;
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as c_long)
            .unwrap_or(0);
        let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
        let ptr = unsafe { localtime_r(&now, tm.as_mut_ptr()) };
        if !ptr.is_null() {
            let wd = unsafe { tm.assume_init() }.tm_wday;
            return if wd == 0 { 7 } else { wd as u8 };
        }
    }
    use std::time::{SystemTime, UNIX_EPOCH};
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 86400)
        .unwrap_or(0);
    // 1970-01-01 was a Thursday (4).
    ((days + 3) % 7 + 1) as u8
}

fn anime_info_line(subject: &BangumiSubject) -> String {
    let mut parts: Vec<String> = Vec::new();
    for raw in subject.info.split('/') {
        let mut cleaned = String::new();
        let mut depth = 0u32;
        for ch in raw.chars() {
            match ch {
                '（' | '(' => depth = depth.saturating_add(1),
                '）' | ')' => depth = depth.saturating_sub(1),
                _ if depth == 0 => cleaned.push(ch),
                _ => {}
            }
        }
        let part = cleaned.trim();
        if part.is_empty() || part == subject.platform {
            continue;
        }
        let leading_digits = part.chars().take_while(|c| c.is_ascii_digit()).count();
        let rest = part[leading_digits..].trim_start();
        if (1..=4).contains(&leading_digits) && (rest.starts_with('话') || rest.starts_with('集'))
        {
            continue;
        }
        if leading_digits == 4 && rest.starts_with('年') {
            continue;
        }
        parts.push(part.to_owned());
        if parts.len() >= 3 {
            break;
        }
    }
    let mut all: Vec<String> = Vec::new();
    if !subject.air_date.is_empty() {
        all.push(format!("首播 {}", subject.air_date));
    }
    all.extend(parts);
    all.join(" · ")
}

fn home_skeleton(theme: &Theme, width: f32) -> Div {
    let is_phone = width < 640.0;
    let is_lg = width >= 1024.0;
    let is_xl = width >= 1280.0;
    let hero_h = if is_xl {
        384.0
    } else if is_phone {
        208.0
    } else {
        240.0
    };
    let (hero_pad, hero_gap) = if is_xl {
        (0.0, 32.0)
    } else if is_phone {
        (16.0, 20.0)
    } else if is_lg {
        (32.0, 32.0)
    } else {
        (24.0, 24.0)
    };
    let poster_w = if is_xl {
        hero_h * 2.0 / 3.0
    } else if is_lg {
        176.0
    } else if !is_phone {
        144.0
    } else {
        128.0
    };
    let poster_h = poster_w * 1.5;
    let title_h = if is_phone {
        32.0
    } else if is_lg {
        40.0
    } else {
        36.0
    };

    let mut root = div().flex().flex_col().gap(theme.s(32.0));
    let mut inner = div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .gap(theme.s(hero_gap));
    if is_xl {
        inner = inner.h_full();
    }
    if hero_pad > 0.0 {
        inner = inner.p(theme.s(hero_pad));
    }
    if !is_phone {
        let poster = if is_xl {
            div()
                .flex()
                .flex_none()
                .h_full()
                .w(theme.s(poster_w))
                .rounded(theme.s(0.0))
        } else {
            div()
                .flex()
                .flex_none()
                .w(theme.s(poster_w))
                .h(theme.s(poster_h))
        };
        let poster = support::skeletonize(
            theme,
            "sk-hero-poster",
            poster,
            theme.s(if is_xl { 0.0 } else { 12.0 }),
        );
        inner = inner.child(poster);
    }
    let mut copy_col = div().flex().flex_col().flex_1().min_w(px(0.0));
    if is_xl {
        copy_col = copy_col.py(theme.s(32.0)).pr(theme.s(32.0));
    }
    let title_block = div()
        .w(relative(0.65))
        .max_w(theme.s(288.0))
        .h(theme.s(title_h));
    let title_block = support::skeletonize(theme, "sk-hero-title", title_block, theme.s(999.0));
    let meta_block = div()
        .mt(theme.s(10.0))
        .w(relative(0.45))
        .max_w(theme.s(208.0))
        .h(theme.s(17.0));
    let meta_block = support::skeletonize(theme, "sk-hero-meta", meta_block, theme.s(999.0));
    let credits_block = div()
        .mt(theme.s(6.0))
        .w(relative(0.72))
        .max_w(theme.s(320.0))
        .h(theme.s(15.0));
    let credits_block =
        support::skeletonize(theme, "sk-hero-credits", credits_block, theme.s(999.0));
    let action_1 = div().w(theme.s(116.0)).h(theme.s(36.0));
    let action_1 = support::skeletonize(theme, "sk-hero-action1", action_1, theme.s(8.0));
    let action_2 = div().w(theme.s(88.0)).h(theme.s(36.0));
    let action_2 = support::skeletonize(theme, "sk-hero-action2", action_2, theme.s(8.0));
    copy_col = copy_col
        .child(title_block)
        .child(meta_block)
        .child(credits_block)
        .child(
            div()
                .mt(theme.s(16.0))
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .child(action_1)
                .child(action_2),
        );
    inner = inner.child(copy_col);

    let mut hero = div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(theme.s(1184.0))
        .mx_auto()
        .self_center()
        .mb(theme.s(4.0))
        .justify_center()
        .rounded(theme.s(20.0))
        .overflow_hidden()
        .bg({
            let mut c = theme.bg_elev;
            c.a *= 0.7;
            c
        });
    if is_xl {
        hero = hero.h(theme.s(hero_h));
    } else {
        hero = hero.min_h(theme.s(hero_h));
    }
    hero = hero.child(inner);
    root = root.child(hero);

    let card_w = (width * 0.082).clamp(112.0, 160.0) * theme.scale;
    for row_ix in 0..3 {
        let mut shelf = div().flex().flex_col();
        let heading = div().w(theme.s(112.0)).h(theme.s(22.0));
        let heading = support::skeletonize(
            theme,
            format!("sk-heading-{row_ix}"),
            heading,
            theme.s(999.0),
        );
        let more = div().w(theme.s(32.0)).h(theme.s(12.0));
        let more = support::skeletonize(theme, format!("sk-more-{row_ix}"), more, theme.s(999.0));
        shelf = shelf.child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .mb(theme.s(8.0))
                .child(heading)
                .child(more),
        );
        let mut row = div().flex().flex_row().gap(theme.s(12.0)).overflow_hidden();
        for card_ix in 0..10 {
            let poster = div().w_full().h(px(card_w * 1.5));
            let poster = support::skeletonize(
                theme,
                format!("sk-poster-{row_ix}-{card_ix}"),
                poster,
                theme.s(12.0),
            );
            let title = div().mt(theme.s(7.0)).w(relative(0.8)).h(theme.s(13.0));
            let title = support::skeletonize(
                theme,
                format!("sk-title-{row_ix}-{card_ix}"),
                title,
                theme.s(999.0),
            );
            let meta = div().mt(theme.s(5.0)).w(relative(0.4)).h(theme.s(11.0));
            let meta = support::skeletonize(
                theme,
                format!("sk-meta-{row_ix}-{card_ix}"),
                meta,
                theme.s(999.0),
            );
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(card_w))
                    .child(poster)
                    .child(title)
                    .child(meta),
            );
        }
        let fade_row = div()
            .relative()
            .pl(theme.s(24.0))
            .overflow_hidden()
            .child(row);
        shelf = shelf.child(fade_row);
        root = root.child(shelf);
    }
    root
}
