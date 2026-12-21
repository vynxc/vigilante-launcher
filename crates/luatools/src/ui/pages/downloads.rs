use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::widgets::*;
use super::super::{theme, AppView};
use crate::controller::format_bytes;
use crate::downloads::DownloadItemView;
use crate::models::DownloadStatus;

fn relative_day(completed_at_ms: i64) -> String {
    if completed_at_ms <= 0 {
        return String::new();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(completed_at_ms);
    let diff = (now - completed_at_ms).max(0);
    let day = 86_400_000i64;
    if diff < day {
        "Today".into()
    } else if diff < day * 2 {
        "Yesterday".into()
    } else {
        format!("{} days ago", diff / day)
    }
}

fn status_line(item: &DownloadItemView) -> (String, String) {
    match item.status {
        DownloadStatus::AwaitingConfirmation => (
            item.message
                .clone()
                .unwrap_or_else(|| format!("{} is already here. Replace it?", item.title)),
            String::new(),
        ),
        DownloadStatus::Verifying => (
            item.detail
                .clone()
                .map(|d| {
                    if d.to_lowercase().starts_with("checking") {
                        d
                    } else {
                        format!("Checking files, {d}")
                    }
                })
                .unwrap_or_else(|| "Checking files…".into()),
            item.message.clone().unwrap_or_default(),
        ),
        DownloadStatus::Queued => ("Waiting".into(), String::new()),
        DownloadStatus::Downloading => (
            item.detail.clone().unwrap_or_else(|| "Downloading…".into()),
            item.message.clone().unwrap_or_default(),
        ),
        DownloadStatus::Installing => (
            item.detail.clone().unwrap_or_else(|| "Installing…".into()),
            item.message.clone().unwrap_or_default(),
        ),
        DownloadStatus::Paused => (
            item.detail.clone().unwrap_or_else(|| "Paused".into()),
            item.message.clone().unwrap_or_default(),
        ),
        DownloadStatus::Failed => (
            item.message
                .clone()
                .or_else(|| item.detail.clone())
                .unwrap_or_else(|| "Download failed.".into()),
            String::new(),
        ),
        DownloadStatus::Completed => ("Finished".into(), String::new()),
        DownloadStatus::Cancelled => ("Cancelled".into(), String::new()),
    }
}

impl AppView {
    pub fn page_downloads(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let items = self.controller.manager.items();
        let history = self.controller.manager.history();
        let hero_idx = items.iter().position(|i| {
            matches!(
                i.status,
                DownloadStatus::Downloading
                    | DownloadStatus::Paused
                    | DownloadStatus::Verifying
                    | DownloadStatus::Installing
            )
        });
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .h(px(52.))
            .px(px(28.))
            .child(page_title("Downloads"));

        let mut body = div()
            .id("downloads-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(28.))
            .pb(px(36.));

        if let Some(idx) = hero_idx {
            let item = &items[idx];
            let app_id = item.app_id;
            let cover = self.header_cover(app_id);
            let image: AnyElement = match cover {
                Some(img_src) => img(ImageSource::Render(img_src))
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => div()
                    .size_full()
                    .bg(theme::raised_fill())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(34.))
                    .font_weight(theme::W_600)
                    .text_color(theme::text_muted())
                    .child(item.title.chars().next().unwrap_or('?').to_string())
                    .into_any_element(),
            };
            let pct = item.percent();
            let label = match item.status {
                DownloadStatus::Paused => "Resume",
                DownloadStatus::Downloading => "Pause",
                _ => "Cancel",
            };
            let id_pause = item.id.clone();
            let hero_status = item.status;
            let action_btn = button_styled(
                SharedString::from(format!("dl-hero-action-{}", item.id)),
                ButtonKind::Outline,
                None,
                label.into(),
                BTN_MD,
                true,
            )
            .w(px(88.))
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = id_pause.clone();
                match hero_status {
                    DownloadStatus::Paused => this.controller.download_resume(&id),
                    DownloadStatus::Downloading => this.controller.download_pause(&id),
                    _ => this.controller.download_cancel(&id),
                }
                cx.notify();
            }));
            let mut prog_row = div().flex().items_center().gap(px(16.)).mt(px(18.));
            if let Some(total) = item.total_bytes.filter(|t| *t > 0) {
                prog_row = prog_row
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(progress_bar(item.percent() / 100.0, None)),
                    )
                    .child(action_btn);
                let mut details = div().flex().items_center().gap(px(16.)).mt(px(8.));
                details = details
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_primary())
                            .child(format!("{:.0}%", pct)),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_secondary())
                            .child(format!(
                                "{} of {}",
                                format_bytes(item.bytes_read),
                                format_bytes(total)
                            )),
                    );
                if let Some(detail) = item.detail.clone() {
                    details = details.child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_muted())
                            .child(detail),
                    );
                }
                prog_row = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(260.))
                    .child(prog_row)
                    .child(details);
            } else {
                let detail = item
                    .detail
                    .clone()
                    .or_else(|| item.message.clone())
                    .unwrap_or_else(|| "Working…".into());
                prog_row = prog_row
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .text_size(px(13.))
                            .text_color(theme::text_secondary())
                            .child(detail),
                    )
                    .child(action_btn);
            }
            let hero = div()
                .flex()
                .flex_wrap()
                .gap(px(28.))
                .pt(px(12.))
                .child(
                    div()
                        .flex_none()
                        .w(px(320.))
                        .max_w(relative(1.0))
                        .aspect_ratio(16. / 9.)
                        .rounded(px(8.))
                        .overflow_hidden()
                        .child(image),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(280.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(24.))
                                        .line_height(px(30.))
                                        .font_weight(theme::W_600)
                                        .text_color(theme::text_primary())
                                        .truncate()
                                        .child(item.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(20.))
                                        .text_color(theme::text_muted())
                                        .truncate()
                                        .child(format!("{} · {}", item.subtitle, item.kind)),
                                ),
                        )
                        .child(prog_row),
                );
            body = body.child(hero);
        }

        let up_next: Vec<&DownloadItemView> = items
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != hero_idx)
            .map(|(_, i)| i)
            .collect();
        if items.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .pt(px(120.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(theme::W_600)
                            .text_color(theme::text_primary())
                            .child("Nothing downloading right now"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_muted())
                            .child("Add a game from Discover to start a download."),
                    ),
            );
        }
        if !up_next.is_empty() {
            body = body.child(
                div()
                    .pt(px(if hero_idx.is_some() { 40. } else { 20. }))
                    .pb(px(4.))
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(theme::W_600)
                    .text_color(theme::text_primary())
                    .child("Up next"),
            );
            let mut list = div().flex().flex_col();
            for item in &up_next {
                let cover = self.header_cover(item.app_id);
                let thumb: AnyElement = match cover {
                    Some(img_src) => div()
                        .flex_none()
                        .w(px(100.))
                        .h(px(56.))
                        .rounded(px(4.))
                        .overflow_hidden()
                        .child(
                            img(ImageSource::Render(img_src))
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .into_any_element(),
                    None => div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(100.))
                        .h(px(56.))
                        .rounded(px(4.))
                        .bg(theme::raised_fill())
                        .text_size(px(18.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_muted())
                        .child(item.title.chars().next().unwrap_or('?').to_string())
                        .into_any_element(),
                };
                let (line, extra) = status_line(item);
                let line_color = if item.status == DownloadStatus::Failed {
                    theme::danger_text()
                } else {
                    theme::text_muted()
                };
                let mut actions = div().flex().flex_none().items_center().gap(px(4.));
                let id = item.id.clone();
                match item.status {
                    DownloadStatus::AwaitingConfirmation => {
                        let id_skip = id.clone();
                        actions = actions
                            .child(
                                button_sm(
                                    SharedString::from(format!("dl-skip-{}", item.id)),
                                    ButtonKind::Ghost,
                                    "Skip",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.controller.confirm_overwrite(&id_skip, false);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button_sm(
                                    SharedString::from(format!("dl-review-{}", item.id)),
                                    ButtonKind::Outline,
                                    "Review",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.overwrite_open = true;
                                        cx.notify();
                                    },
                                )),
                            );
                    }
                    DownloadStatus::Paused => {
                        let id_resume = id.clone();
                        let id_cancel = id.clone();
                        actions = actions
                            .child(
                                button_sm(
                                    SharedString::from(format!("dl-resume-{}", item.id)),
                                    ButtonKind::Outline,
                                    "Resume",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.controller.download_resume(&id_resume);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button_sm(
                                    SharedString::from(format!("dl-cancel-{}", item.id)),
                                    ButtonKind::Ghost,
                                    "Cancel",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.controller.download_cancel(&id_cancel);
                                        cx.notify();
                                    },
                                )),
                            );
                    }
                    DownloadStatus::Failed | DownloadStatus::Cancelled => {
                        let id_remove = id.clone();
                        let id_retry = id.clone();
                        actions = actions
                            .child(
                                button_sm(
                                    SharedString::from(format!("dl-remove-{}", item.id)),
                                    ButtonKind::Ghost,
                                    "Remove",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.controller.download_remove(&id_remove);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button_sm(
                                    SharedString::from(format!("dl-retry-{}", item.id)),
                                    ButtonKind::Outline,
                                    "Try again",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.controller.download_retry(&id_retry);
                                        cx.notify();
                                    },
                                )),
                            );
                    }
                    DownloadStatus::Completed => {
                        let id_remove = id.clone();
                        actions = actions.child(
                            button_sm(
                                SharedString::from(format!("dl-remove-{}", item.id)),
                                ButtonKind::Ghost,
                                "Remove",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.controller.download_remove(&id_remove);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    _ => {
                        let id_cancel = id.clone();
                        actions = actions.child(
                            button_sm(
                                SharedString::from(format!("dl-cancel-{}", item.id)),
                                ButtonKind::Ghost,
                                "Cancel",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.controller.download_cancel(&id_cancel);
                                    cx.notify();
                                },
                            )),
                        );
                    }
                }
                let mut text_col = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(theme::W_500)
                            .text_color(theme::text_primary())
                            .truncate()
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(line_color)
                            .child(line),
                    );
                if let Some(_total) = item.total_bytes.filter(|t| *t > 0) {
                    if matches!(
                        item.status,
                        DownloadStatus::Verifying | DownloadStatus::Downloading
                    ) {
                        text_col = text_col.child(
                            div()
                                .w(px(300.))
                                .max_w(relative(1.0))
                                .pt(px(4.))
                                .child(progress_bar(item.percent() / 100.0, None)),
                        );
                    }
                }
                if !extra.is_empty() {
                    text_col = text_col.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child(extra),
                    );
                }
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .min_h(px(72.))
                        .py(px(8.))
                        .child(thumb)
                        .child(text_col)
                        .child(actions),
                );
            }
            body = body.child(list);
        }

        // Finished / history
        let finished_head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .pt(px(if hero_idx.is_some() { 44. } else { 28. }))
            .pb(px(4.))
            .child(section_title("Finished"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_muted())
                            .child("Changes apply live"),
                    )
                    .when(!history.is_empty(), |d| {
                        d.child(
                            button_sm("dl-clear-history", ButtonKind::Ghost, "Clear history")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.controller.confirm_clear_history();
                                    cx.notify();
                                })),
                        )
                    }),
            );
        body = body.child(finished_head);
        if history.is_empty() {
            body = body.child(
                div()
                    .py(px(8.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("No finished downloads yet."),
            );
        } else {
            let mut table = div().flex().flex_col();
            for rec in &history {
                let cover = self.header_cover(rec.app_id);
                let thumb: AnyElement = match cover {
                    Some(img_src) => div()
                        .flex_none()
                        .w(px(64.))
                        .h(px(36.))
                        .rounded(px(4.))
                        .overflow_hidden()
                        .child(
                            img(ImageSource::Render(img_src))
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .into_any_element(),
                    None => div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(64.))
                        .h(px(36.))
                        .rounded(px(4.))
                        .bg(theme::raised_fill())
                        .text_size(px(12.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_muted())
                        .child(rec.title.chars().next().unwrap_or('?').to_string())
                        .into_any_element(),
                };
                let subtitle = if rec.status == "Completed" {
                    format!("{} · {}", rec.subtitle, rec.kind)
                } else if let Some(msg) = &rec.message {
                    format!("{} · {}", rec.subtitle, msg)
                } else {
                    format!("{} · {}", rec.subtitle, rec.kind)
                };
                let reveal = rec.reveal_path.clone();
                let mut right = div().flex().items_center().gap(px(10.));
                if let Some(path) = reveal {
                    let path = std::path::PathBuf::from(path);
                    right = right.child(
                        div()
                            .id(SharedString::from(format!("hist-show-{}", rec.id)))
                            .flex()
                            .items_center()
                            .h(px(30.))
                            .px(px(8.))
                            .rounded(px(theme::R_SM))
                            .cursor_pointer()
                            .text_size(px(13.))
                            .font_weight(theme::W_500)
                            .text_color(theme::accent())
                            .hover(|s| s.bg(theme::nav_hover()))
                            .on_click(cx.listener(move |this, _, _, _| {
                                this.controller.reveal_path(&path);
                            }))
                            .child("Show"),
                    );
                }
                right = right.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_secondary())
                        .child(relative_day(rec.completed_at_ms)),
                );
                table = table.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .h(px(60.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.))
                                .flex_1()
                                .min_w(px(0.))
                                .child(thumb)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(theme::W_500)
                                        .text_color(theme::text_primary())
                                        .child(rec.title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(220.))
                                .flex_none()
                                .truncate()
                                .text_size(px(13.))
                                .text_color(theme::text_secondary())
                                .child(subtitle),
                        )
                        .child(right),
                );
            }
            body = body.child(table);
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme::page_bg())
            .child(header)
            .child(body)
            .into_any_element()
    }
}
