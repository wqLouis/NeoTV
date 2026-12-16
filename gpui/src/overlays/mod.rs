//! Global overlays: context menu, confirmation modal, toasts, the 影视 source
//! sheet, the 番剧 sheet and the download configuration sheet.

pub mod anime;
pub mod download;
pub mod source;

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::app::{MenuCommand, NeoApp};
use crate::state::ToastKind;
use crate::ui::icons::Icon;
use crate::ui::{MotionHoverExt, MotionPressExt};

impl NeoApp {
    pub fn toggle_favourite(&mut self, item: crate::state::FavouriteItem, cx: &mut Context<Self>) {
        let has = self
            .user
            .storage
            .favourites_get_all()
            .iter()
            .any(|f| f.id == item.id && f.source == item.source && f.episode == item.episode);
        if has {
            self.user
                .storage
                .favourites_remove(&item.id, &item.source, item.episode.as_deref());
            self.refresh_user_data();
            self.toast_success("已从收藏移出", cx);
        } else {
            let added_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            self.user
                .storage
                .favourites_add(crate::state::FavouriteItem { added_at, ..item });
            self.refresh_user_data();
            self.toast_success("已加入收藏", cx);
        }
        cx.notify();
    }

    pub fn execute_menu_command(&mut self, command: MenuCommand, cx: &mut Context<Self>) {
        match command {
            MenuCommand::ToggleFavourite {
                id,
                source,
                title,
                cover,
            } => {
                self.toggle_favourite(
                    crate::state::FavouriteItem {
                        id,
                        title,
                        source,
                        cover: if cover.is_empty() { None } else { Some(cover) },
                        episode: None,
                        episode_index: None,
                        added_at: 0,
                    },
                    cx,
                );
            }
            MenuCommand::DownloadTitle { title, cover } => {
                self.open_download_picker_for_title(title, cover, cx);
            }
            MenuCommand::RemoveFavourite(id, source) => {
                self.user.storage.favourites_remove(&id, &source, None);
                self.refresh_user_data();
                self.toast_success("已从收藏移出", cx);
            }
            MenuCommand::CopyTitle(title) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(title));
                self.toast_success("已复制片名", cx);
            }
            MenuCommand::OpenSubject(subject) => {
                self.open_source_overlay(*subject, cx);
            }
            MenuCommand::OpenAnime(id) => {
                self.open_anime_overlay_by_id(id, String::new(), None, cx);
            }
        }
        cx.notify();
    }

    pub fn render_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = self.menu.clone() else {
            return div().into_any_element();
        };
        let closing = menu.closing;
        let theme = self.theme.clone();
        let width = theme.s(208.0);
        let width_f = f32::from(width);
        let entries = menu.entries.clone();
        let count = entries.len().max(1) as f32;
        let height_f = (count * 32.0 + 12.0) * theme.scale;
        let margin = 8.0_f32;
        let mut left = menu.x;
        if left + width_f > self.width - margin {
            left = menu.x - width_f;
        }
        left = left.clamp(margin, (self.width - width_f - margin).max(margin));
        let mut top = menu.y;
        if top + height_f > self.height - margin {
            top = menu.y - height_f - 6.0 * theme.scale;
        }
        top = top.clamp(margin, (self.height - height_f - margin).max(margin));

        let panel_bg = theme.menu_bg;
        let mut panel = div()
            .id("app-menu")
            .relative()
            .w(width)
            .flex()
            .flex_col()
            .p(theme.s(6.0))
            .rounded(theme.s(12.0))
            .overflow_hidden()
            .bg(panel_bg)
            .border_1()
            .border_color(theme.sep)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(10.0), crate::ui::ha(0x000000, 0.55))
                    .blur_radius(theme.s(24.0)),
                gpui::BoxShadow::new(px(0.0), px(24.0), crate::ui::ha(0x000000, 0.45))
                    .blur_radius(theme.s(48.0)),
            ])
            .occlude();
        for (index, entry) in entries.into_iter().enumerate() {
            let command = entry.command.clone();
            let danger = entry.danger;
            let group_name = SharedString::from(format!("menu-row-{index}"));
            let normal_text = if danger { theme.bad_text } else { theme.label };
            let hover_text = if danger {
                gpui::white()
            } else {
                theme.accent_label
            };
            let mut row = div()
                .id(SharedString::from(format!("menu-{}", entry.label)))
                .group(group_name.clone())
                .flex()
                .items_center()
                .gap(theme.s(8.0))
                .h(theme.s(32.0))
                .px(theme.s(10.0))
                .rounded(theme.s(8.0))
                .text_size(theme.body())
                .cursor(CursorStyle::PointingHand)
                .motion_press(|s| s.opacity(0.86))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.s(14.0))
                        .child(if entry.checked == Some(true) {
                            crate::ui::effects::group_hover_animate(
                                SharedString::from(format!("menu-check-{index}")),
                                group_name.clone(),
                                Icon::Check.el(11.0 * theme.scale, normal_text, false),
                                crate::ui::effects::SPRING_SNAPPY,
                                move |el, t| {
                                    el.text_color(crate::ui::effects::blend_hsla(
                                        normal_text,
                                        hover_text,
                                        t,
                                    ))
                                },
                            )
                            .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .child(div().flex_1().truncate().child(entry.label.clone()))
                .children(entry.shortcut.map(|s| {
                    div()
                        .text_size(theme.footnote())
                        .text_color(theme.label_3)
                        .child(s)
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.execute_menu_command(command.clone(), cx);
                }));
            row = if danger {
                row.text_color(theme.bad_text)
                    .motion_hover(|s| s.bg(theme.bad).text_color(gpui::white()))
            } else {
                row.text_color(theme.label)
                    .motion_hover(|s| s.bg(theme.accent).text_color(theme.accent_label))
            };
            let row = row.bind_hover_group(group_name);
            panel = panel.child(row);
        }
        // Backdrop is rendered first as an absolute sibling under the menu so an
        // outside click dismisses it.
        let panel_el = if closing {
            crate::ui::effects::menu_exit("app-menu-exit", panel).into_any_element()
        } else {
            crate::ui::effects::menu_enter("app-menu-enter", panel).into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("menu-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.close_menu(cx);
                        }),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(width)
                    .child(panel_el),
            )
            .into_any_element()
    }

    pub fn render_modal(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(modal) = self.modal.clone() else {
            return div().into_any_element();
        };
        let closing = self.modal_closing;
        let theme = self.theme.clone();
        let card_width = (336.0 * theme.scale).min((self.width - 32.0).max(160.0));
        let cancel = modal.cancel_text.clone();
        let confirm = modal
            .confirm_text
            .clone()
            .unwrap_or_else(|| "确定".to_owned());
        let content_color = theme.label_2;
        let content_size = theme.subhead();
        let content_lines: Vec<SharedString> = modal
            .content
            .split('\n')
            .map(|line| {
                if line.is_empty() {
                    SharedString::from(" ")
                } else {
                    SharedString::from(line.to_owned())
                }
            })
            .collect();
        let mut card = div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .w(px(card_width))
            .p(theme.s(20.0))
            .rounded(theme.s(20.0))
            .overflow_hidden()
            .bg(theme.bg_elev)
            .border_1()
            .border_color(theme.glass_line)
            .shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone()).inset(),
                gpui::BoxShadow::new(px(0.0), px(8.0), theme.glass_shadow.clone())
                    .blur_radius(theme.s(24.0)),
                gpui::BoxShadow::new(px(0.0), px(24.0), theme.glass_shadow.clone())
                    .blur_radius(theme.s(48.0)),
            ])
            .occlude()
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(theme.headline())
                    .font_weight(FontWeight(600.0))
                    .text_color(theme.label)
                    .child(modal.title.clone()),
            )
            .child(
                div()
                    .mt(theme.s(6.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .children(content_lines.into_iter().map(move |line| {
                        div()
                            .w_full()
                            .text_center()
                            .text_size(content_size)
                            .line_height(relative(1.625))
                            .text_color(content_color)
                            .child(line)
                    })),
            );
        let mut actions = div()
            .flex()
            .items_center()
            .gap(theme.s(8.0))
            .mt(theme.s(20.0))
            .w_full();
        if let Some(label) = cancel {
            actions = actions.child(
                div()
                    .id("modal-cancel")
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .h(theme.s(36.0))
                    .rounded_full()
                    .bg(theme.fill)
                    .text_size(theme.subhead())
                    .font_weight(FontWeight(500.0))
                    .text_color(theme.label)
                    .cursor(CursorStyle::PointingHand)
                    .motion_hover(|s| s.bg(theme.fill_2))
                    .motion_press(|s| s.opacity(0.86))
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_modal(cx)))
                    .child(label),
            );
        }
        actions = actions.child(
            div()
                .id("modal-confirm")
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .h(theme.s(36.0))
                .rounded_full()
                .bg(theme.accent)
                .text_size(theme.subhead())
                .font_weight(FontWeight(500.0))
                .text_color(theme.accent_label)
                .cursor(CursorStyle::PointingHand)
                .motion_hover(|s| s.opacity(0.93))
                .motion_press(|s| s.opacity(0.84))
                .on_click(cx.listener(|this, _, _, cx| this.modal_confirm(cx)))
                .child(confirm),
        );
        card = card.child(actions);

        let backdrop = div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(crate::ui::ha(0x000000, 0.42))
            .on_click(cx.listener(|this, _, _, cx| this.dismiss_modal(cx)));
        let backdrop = if closing {
            crate::ui::effects::scrim_fade_out("modal-backdrop-exit", backdrop).into_any_element()
        } else {
            crate::ui::effects::scrim_fade_in("modal-backdrop-enter", backdrop).into_any_element()
        };
        let card = if closing {
            crate::ui::effects::dialog_exit("modal-card-exit", card).into_any_element()
        } else {
            crate::ui::effects::dialog_enter("modal-card-enter", card).into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(backdrop)
            .child(card)
            .into_any_element()
    }

    pub fn render_toasts(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let toasts = self.toasts.clone();
        let narrow = self.width < 768.0;
        let toast_width = if narrow {
            (self.width - 28.0 * theme.scale).max(120.0)
        } else {
            (384.0 * theme.scale).min((self.width - 32.0 * theme.scale).max(120.0))
        };
        let bottom = if narrow {
            theme.s(100.0)
        } else {
            theme.s(44.0)
        };
        let mut column = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(theme.s(10.0))
            .w(px(toast_width));
        for toast in toasts {
            let (icon, color, tint_alpha) = match toast.kind {
                ToastKind::Success => (Icon::CheckCircle, theme.good, 0.11),
                ToastKind::Warning => (Icon::Warning, theme.warn, 0.12),
                ToastKind::Error => (Icon::ErrorCircle, theme.bad, 0.12),
            };
            let mut tint = color;
            tint.a = tint_alpha;
            let mut badge_bg = color;
            badge_bg.a = 0.16;
            let mut badge_border = color;
            badge_border.a = 0.26;
            let row = div()
                .relative()
                .flex()
                .items_center()
                .gap(theme.s(11.0))
                .w_full()
                .min_h(theme.s(48.0))
                .px(theme.s(14.0))
                .py(theme.s(11.0))
                .rounded(theme.s(18.0))
                .overflow_hidden()
                .bg(theme.glass)
                .border_1()
                .border_color(theme.glass_line)
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.0), px(1.0), theme.glass_highlight.clone()).inset(),
                    gpui::BoxShadow::new(px(0.0), px(14.0), theme.glass_shadow.clone())
                        .blur_radius(theme.s(36.0)),
                    gpui::BoxShadow::new(px(0.0), px(2.0), crate::ui::ha(0x000000, 0.14))
                        .blur_radius(theme.s(8.0)),
                ])
                .child(div().absolute().inset_0().rounded(theme.s(18.0)).bg(tint))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(theme.s(28.0))
                        .rounded_full()
                        .bg(badge_bg)
                        .border_1()
                        .border_color(badge_border)
                        .child(icon.el(15.0 * theme.scale, color, true)),
                )
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(theme.s(2.0))
                        .child(
                            div()
                                .text_size(theme.s(13.5))
                                .font_weight(FontWeight(560.0))
                                .line_height(relative(1.34))
                                .text_color(theme.label)
                                .child(toast.title.clone()),
                        )
                        .children(toast.description.clone().map(|d| {
                            div()
                                .text_size(theme.s(12.5))
                                .line_height(relative(1.4))
                                .text_color(theme.label_2)
                                .child(d)
                        })),
                );
            if toast.exiting {
                let exit_offset = 8.0 * theme.scale;
                column = column.child(crate::ui::effects::toast_exit(
                    SharedString::from(format!("toast-exit-{}", toast.id)),
                    row,
                    exit_offset,
                ));
            } else {
                let enter_offset = 10.0 * theme.scale;
                column = column.child(crate::ui::effects::toast_enter(
                    SharedString::from(format!("toast-enter-{}", toast.id)),
                    row,
                    enter_offset,
                ));
            }
        }
        div()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .bottom(bottom)
            .flex()
            .flex_col()
            .items_center()
            .child(column)
            .into_any_element()
    }
}
