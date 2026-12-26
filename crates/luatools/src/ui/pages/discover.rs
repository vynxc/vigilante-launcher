use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::widgets::*;
use super::super::{theme, AppView};
use crate::controller::format_size_binary;
use crate::sources;

fn source_hint(
    row: &crate::controller::SourceRowView,
    signed_in: bool,
    usage: Option<crate::models::StandardUsage>,
    supporter: bool,
) -> String {
    if row.can_download() {
        if row.requires_luatools_auth() {
            if !signed_in {
                return "Sign in with Discord to download".into();
            }
            if let Some(u) = usage {
                if supporter {
                    return format!("{} used today · Unlimited", u.used);
                }
                return format!("{} of {} used today", u.used, u.limit);
            }
            return "Available".into();
        }
        if let Some(stats) = &row.stats {
            return stats.clone();
        }
        "Available".into()
    } else if row.needs_key && row.locked {
        match &row.kind {
            sources::SourceKind::Hubcap => "Needs an API key".into(),
            sources::SourceKind::DepotBox => "Needs a DepotBox API key in Settings".into(),
            sources::SourceKind::SteamToolsProxy | sources::SourceKind::LuaVaultProxy => {
                "Connect a SteamTools session in Settings".into()
            }
            sources::SourceKind::HttpTemplate { .. } => "Needs an API key in Sources".into(),
            sources::SourceKind::LuaToolsApi => "Sign in to LuaTools".into(),
            sources::SourceKind::Ryuu | sources::SourceKind::Walftech => {
                "Unavailable right now".into()
            }
        }
    } else if row.requires_luatools_auth() && !signed_in {
        "Sign in with Discord to download".into()
    } else if row.status == "unavailable" {
        "Unavailable right now".into()
    } else {
        row.status.clone()
    }
}

impl AppView {
    pub fn page_discover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let search_text = self.controller.add.search_text.clone();
        self.sync_input("add_search", &search_text, window, cx);
        let search_input = self.input(
            "add_search",
            &search_text,
            "Name, App ID or Steam link",
            window,
            cx,
        );
        let searching = self.controller.add.searching;
        let results_open = self.controller.add.results_open;
        let results = self.controller.add.results.clone();
        let details = self.controller.add.details.clone();
        let depot_info = self.controller.add.depot_info.clone();
        let checking = self.controller.add.checking;
        let sources_loaded = self.controller.add.sources_loaded;
        let sources_rows = self.controller.add.sources.clone();
        let error = self.controller.add.error.clone();
        let install_status = self.controller.add.install_status.clone();
        let install_failed = self.controller.add.install_failed;
        let dlc_loading = self.controller.add.dlc_loading;
        let dlc_info = self.controller.add.dlc_info.clone();
        let signed_in = self.controller.auth.is_signed_in;
        let usage = self.controller.add.usage.or(self.controller.usage);
        let supporter = self.controller.add.supporter || self.controller.supporter;

        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .min_h(px(52.))
            .px(px(28.))
            .child(page_title("Discover"))
            .child(div().flex_none().w(px(340.)).child(search_box_sized(
                &search_input,
                false,
                32.,
            )));

        let viewport_w = f32::from(window.viewport_size().width);
        let viewport_w = if viewport_w > 100.0 {
            viewport_w
        } else {
            1280.0
        };
        let section_w = (viewport_w - 224. - 344.).max(360.);
        let inner_w = (section_w - 56.).max(240.);

        let mut scroll = div()
            .id("discover-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(28.))
            .pb(px(36.));

        if searching {
            scroll = scroll.child(
                div()
                    .pt(px(16.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Searching…"),
            );
        }

        if results_open && !results.is_empty() {
            let mut list = div().flex().flex_col().gap(px(2.)).mx(px(-12.)).pt(px(16.));
            list = list.child(
                div()
                    .px(px(12.))
                    .pb(px(8.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(format!(
                        "{} result{} for “{}”",
                        results.len(),
                        if results.len() == 1 { "" } else { "s" },
                        search_text
                    )),
            );
            for r in &results {
                let result = r.clone();
                let active = details.as_ref().map(|d| d.appid) == Some(r.app_id);
                let thumb = match self.cover(r.icon.as_deref()) {
                    Some(img_src) => div()
                        .flex_none()
                        .w(px(104.))
                        .h(px(58.))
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
                        .w(px(104.))
                        .h(px(58.))
                        .rounded(px(4.))
                        .bg(theme::raised_fill())
                        .text_size(px(18.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_muted())
                        .child(r.name.chars().next().unwrap_or('?').to_string())
                        .into_any_element(),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("discover-result-{}", r.app_id)))
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .when(active, |d| d.bg(theme::bar_fill()))
                        .when(!active, |d| d.hover(|s| s.bg(theme::nav_hover())))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.expanded_desc = None;
                            this.controller.select_search_result(&result);
                            cx.notify();
                        }))
                        .child(thumb)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .font_weight(theme::W_500)
                                        .text_color(theme::text_primary())
                                        .truncate()
                                        .child(r.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(theme::text_muted())
                                        .child(format!("App {}", r.app_id)),
                                ),
                        ),
                );
            }
            scroll = scroll.child(list);
        } else {
            if !search_text.trim().is_empty()
                && !searching
                && details.is_none()
                && results.is_empty()
            {
                scroll = scroll.child(
                    div()
                        .pt(px(16.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child(format!("No results for “{}”", search_text)),
                );
            }
            let featured_top = self.controller.add.featured_top.clone();
            let featured_new = self.controller.add.featured_new.clone();
            let featured_loaded = self.controller.add.featured_loaded;
            if !featured_loaded {
                scroll = scroll.child(
                    div()
                        .pt(px(16.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("Loading featured games…"),
                );
            } else if featured_top.is_empty() && featured_new.is_empty() {
                scroll = scroll.child(
                    div()
                        .pt(px(16.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("Featured games are not available right now."),
                );
            } else {
                let selected_id = details.as_ref().map(|d| d.appid);
                for (idx, (title, items)) in [
                    ("Top sellers", featured_top),
                    ("New releases", featured_new),
                ]
                .into_iter()
                .enumerate()
                {
                    if items.is_empty() {
                        continue;
                    }
                    let usable = (inner_w - 8.).max(120.);
                    let cols = (((usable + 20.) / (240. + 20.)).floor() as usize).clamp(1, 4);
                    let card_w = ((usable - 20. * (cols as f32 - 1.)) / cols as f32).max(160.);
                    let mut grid = div().flex().flex_wrap().gap(px(20.));
                    for item in items.into_iter().take(3) {
                        let cover = self.cover(item.large_capsule_image.as_deref());
                        let chosen = item.clone();
                        let active = selected_id == Some(item.id);
                        let image = match cover {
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
                                .text_size(px(26.))
                                .font_weight(theme::W_600)
                                .text_color(theme::text_muted())
                                .child(item.name.chars().next().unwrap_or('?').to_string())
                                .into_any_element(),
                        };
                        grid = grid.child(
                            div()
                                .id(SharedString::from(format!("featured-{}-{}", idx, item.id)))
                                .flex()
                                .flex_col()
                                .w(px(card_w))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.expanded_desc = None;
                                    this.controller.select_featured(&chosen);
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .aspect_ratio(16. / 9.)
                                        .rounded(px(theme::R_SM))
                                        .overflow_hidden()
                                        .when(active, |d| {
                                            d.border_2().border_color(theme::accent())
                                        })
                                        .child(image),
                                )
                                .child(
                                    div()
                                        .mt(px(11.))
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .font_weight(theme::W_500)
                                        .text_color(theme::text_primary())
                                        .truncate()
                                        .child(item.name.clone()),
                                ),
                        );
                    }
                    scroll = scroll.child(
                        div()
                            .flex()
                            .flex_col()
                            .pt(px(if idx == 0 { 16. } else { 40. }))
                            .child(
                                div()
                                    .mb(px(14.))
                                    .text_size(px(18.))
                                    .line_height(px(24.))
                                    .font_weight(theme::W_600)
                                    .text_color(theme::text_primary())
                                    .child(title),
                            )
                            .child(grid),
                    );
                }
            }
        }

        let section = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(header)
            .child(scroll);

        // Detail aside
        let mut aside = div()
            .flex()
            .flex_none()
            .w(px(344.))
            .h_full()
            .border_l_1()
            .border_color(theme::line_hsla());
        if let Some(details) = details {
            let app_id = details.appid;
            let is_dlc = details.is_dlc();
            let filter = self.controller.core.app_info.get_filter_data(app_id);
            let overview = self.controller.core.app_info.get_overview(app_id);
            let header_url = details
                .header_image
                .clone()
                .unwrap_or_else(|| self.controller.game_header_url(app_id));
            let header_img = self.cover(Some(&header_url));
            let expanded = self.expanded_desc == Some(app_id);
            let description = overview
                .as_ref()
                .and_then(|o| o.short_description.clone())
                .unwrap_or_default();
            let truncated = if expanded || description.chars().count() <= 150 {
                description.clone()
            } else {
                let mut s: String = description.chars().take(150).collect();
                s.push('…');
                s
            };
            let subtitle = {
                let dev = overview
                    .as_ref()
                    .and_then(|o| o.developers.first().cloned());
                let date = filter
                    .as_ref()
                    .and_then(|f| f.release_year.map(|y| y.to_string()))
                    .or_else(|| details.release_date.clone());
                match (dev, date) {
                    (Some(d), Some(r)) => format!("{d}, {r}"),
                    (Some(d), None) => d,
                    (None, Some(r)) => r,
                    (None, None) => format!("App {app_id}"),
                }
            };
            let genres = filter
                .as_ref()
                .map(|f| {
                    f.genres
                        .iter()
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .or_else(|| {
                    if details.genres.is_empty() {
                        None
                    } else {
                        Some(
                            details
                                .genres
                                .iter()
                                .take(2)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", "),
                        )
                    }
                })
                .unwrap_or_else(|| "—".into());
            let on_linux = filter
                .as_ref()
                .map(|f| {
                    if f.linux {
                        "Native".to_string()
                    } else if f.windows {
                        "Proton".to_string()
                    } else {
                        "—".to_string()
                    }
                })
                .unwrap_or_else(|| "—".into());
            let depot_count = depot_info
                .as_ref()
                .map(|i| i.depots.len().to_string())
                .unwrap_or_else(|| "—".into());
            let dlc_count = depot_info
                .as_ref()
                .map(|i| i.dlc_ids.len().to_string())
                .unwrap_or_else(|| "—".into());
            let size_label = depot_info
                .as_ref()
                .map(|i| {
                    let sum: i64 = i
                        .depots
                        .iter()
                        .filter(|d| {
                            d.dlc_app_id.is_none()
                                && !d.is_shared
                                && d.language.is_none()
                                && d.os
                                    .as_deref()
                                    .map(|o| o.eq_ignore_ascii_case("windows"))
                                    .unwrap_or(true)
                        })
                        .map(|d| d.size)
                        .sum();
                    if sum > 0 {
                        format_size_binary(sum)
                    } else {
                        "—".into()
                    }
                })
                .unwrap_or_else(|| "—".into());

            let header_el: AnyElement = match header_img {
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
                    .text_size(px(40.))
                    .font_weight(theme::W_600)
                    .text_color(theme::text_muted())
                    .child(details.name.chars().next().unwrap_or('?').to_string())
                    .into_any_element(),
            };

            let primary_btn: AnyElement = if is_dlc {
                let label = if dlc_info.is_some() {
                    "Download .lua"
                } else {
                    "Check DLC"
                };
                let enabled = !checking && !dlc_loading;
                button_sm_enabled("discover-dlc-primary", ButtonKind::Primary, label, enabled)
                    .h(px(36.))
                    .px(px(18.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.controller.add.dlc_info.is_some() {
                            this.controller.download_dlc();
                        } else {
                            this.controller.fetch_sources();
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                let label = if checking {
                    "Checking sources…"
                } else {
                    "Add to library"
                };
                button_sm_enabled(
                    "discover-add-primary",
                    ButtonKind::Primary,
                    label,
                    !checking,
                )
                .h(px(36.))
                .px(px(18.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controller.add_to_library();
                    cx.notify();
                }))
                .into_any_element()
            };

            let mut body = div()
                .flex()
                .flex_col()
                .pt(px(52.))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .rounded(px(theme::R_SM))
                        .overflow_hidden()
                        .child(header_el),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .mt(px(20.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(20.))
                                .line_height(px(26.))
                                .font_weight(theme::W_600)
                                .text_color(theme::text_primary())
                                .truncate()
                                .child(details.name.clone()),
                        )
                        .when(is_dlc, |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(theme::W_600)
                                    .text_color(theme::accent())
                                    .child("DLC"),
                            )
                        }),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child(subtitle),
                );
            if !description.trim().is_empty() {
                body = body.child(
                    div()
                        .mt(px(14.))
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(theme::body_text())
                        .child(truncated),
                );
                if description.chars().count() > 150 {
                    body = body.child(
                        div().child(
                            div()
                                .id("discover-more")
                                .mt(px(2.))
                                .text_size(px(13.))
                                .text_color(theme::accent())
                                .cursor_pointer()
                                .hover(|s| s.text_color(theme::accent_hover()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.expanded_desc = if expanded { None } else { Some(app_id) };
                                    cx.notify();
                                }))
                                .child(if expanded { "Less" } else { "More" }),
                        ),
                    );
                }
            }
            body = body.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(20.))
                    .child(div().flex_1().min_w_0().child(primary_btn))
                    .child(
                        button_sm("discover-store", ButtonKind::Outline, "Store page").on_click(
                            cx.listener(move |this, _, _, _| {
                                this.controller.open_url(&format!(
                                    "https://store.steampowered.com/app/{app_id}/"
                                ));
                            }),
                        ),
                    ),
            );
            if let Some(err) = error.clone() {
                body = body.child(div().mt(px(12.)).child(error_banner(err)));
            }
            if let Some(st) = install_status.clone() {
                body = body.child(div().mt(px(12.)).child(if install_failed {
                    error_banner(st)
                } else {
                    success_banner(st)
                }));
            }

            if is_dlc {
                if dlc_loading {
                    body = body.child(
                        div()
                            .mt(px(16.))
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("Checking DLC depots…"),
                    );
                }
                if let Some(dlc) = dlc_info.clone() {
                    let mut deps = div()
                        .id("discover-dlc-depots")
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .max_h(px(200.))
                        .overflow_y_scroll();
                    for d in dlc
                        .depots
                        .iter()
                        .filter(|d| d.included)
                        .chain(dlc.depots.iter().filter(|d| !d.included))
                    {
                        deps = deps.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .py(px(2.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(theme::W_600)
                                        .text_color(if d.included {
                                            theme::success()
                                        } else {
                                            theme::warning()
                                        })
                                        .child(if d.included { "HAVE" } else { "MISSING" }),
                                )
                                .child(
                                    div()
                                        .font_family(theme::font_mono())
                                        .text_size(px(12.))
                                        .text_color(theme::text_primary())
                                        .child(d.depot_id.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme::text_muted())
                                        .child(d.meta()),
                                ),
                        );
                    }
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .mt(px(20.))
                            .pt(px(16.))
                            .border_t_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(theme::W_600)
                                            .text_color(theme::text_primary())
                                            .child(format!("{} · DLC depots", dlc.name)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(if dlc.missing_count == 0 {
                                                theme::success()
                                            } else {
                                                theme::warning()
                                            })
                                            .child(format!(
                                                "{} have / {} missing",
                                                dlc.have_count, dlc.missing_count
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(theme::text_muted())
                                    .child(format!(
                                        "Add the .lua to the active lua folder with the base game. Counts toward your daily limit ({}/day).",
                                        crate::config::DAILY_DOWNLOAD_LIMIT
                                    )),
                            )
                            .child(deps),
                    );
                }
            } else {
                // Get it from
                body = body.child(
                    div()
                        .mt(px(24.))
                        .mb(px(8.))
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_primary())
                        .child("Get it from"),
                );
                if checking && !sources_loaded {
                    body = body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("Checking sources…"),
                    );
                } else if sources_loaded {
                    let mut rows = div().flex().flex_col();
                    for row in &sources_rows {
                        let row_name = row.name.clone();
                        let needs_key = row.needs_key;
                        let row_click = row.clone();
                        let hint = source_hint(row, signed_in, usage, supporter);
                        let action: AnyElement = if row.can_download() {
                            let label = if row.requires_luatools_auth() {
                                "Add to library"
                            } else {
                                "Download"
                            };
                            let weak = cx.entity().downgrade();
                            let row_name = row_name.clone();
                            button_sm(
                                SharedString::from(format!("discover-src-dl-{}", app_id)),
                                ButtonKind::Primary,
                                label,
                            )
                            .on_click(move |_, _, cx| {
                                let name = row_name.clone();
                                weak.update(cx, |this, cx| {
                                    this.controller
                                        .start_manifest_download(&name, needs_key, false);
                                    cx.notify();
                                })
                                .ok();
                            })
                            .into_any_element()
                        } else if row.needs_key
                            && row.locked
                            && matches!(row.kind, sources::SourceKind::Hubcap)
                        {
                            button_sm(
                                SharedString::from(format!("discover-src-key-{}", app_id)),
                                ButtonKind::Outline,
                                "Enter key",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hubcap_modal_open = true;
                                cx.notify();
                            }))
                            .into_any_element()
                        } else if row.requires_luatools_auth() && !signed_in {
                            button_sm(
                                SharedString::from(format!("discover-src-signin-{}", app_id)),
                                ButtonKind::Outline,
                                "Sign in",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.controller.open_sign_in(None);
                                cx.notify();
                            }))
                            .into_any_element()
                        } else {
                            let label = if row.needs_key {
                                "Enter key"
                            } else {
                                "Unavailable"
                            };
                            button_sm_enabled(
                                SharedString::from(format!("discover-src-off-{}", app_id)),
                                ButtonKind::Outline,
                                label,
                                false,
                            )
                            .into_any_element()
                        };
                        let mut right = div().flex().items_center().gap(px(4.));
                        if let Some(url) = row.discord_url.clone() {
                            right = right.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "discover-src-discord-{}-{}",
                                        app_id, row.name
                                    )))
                                    .flex()
                                    .items_center()
                                    .h(px(30.))
                                    .px(px(8.))
                                    .rounded(px(theme::R_SM))
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .text_color(theme::text_secondary())
                                    .hover(|s| s.bg(theme::nav_hover()))
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        this.controller.open_url(&url);
                                    }))
                                    .child("Discord"),
                            );
                        }
                        right = right.child(action);
                        let source_id = format!("discover-src-{}-{}", app_id, row_click.name);
                        rows = rows.child(
                            div()
                                .id(SharedString::from(source_id))
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .min_h(px(60.))
                                .border_t_1()
                                .border_color(theme::line_hsla())
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .line_height(px(20.))
                                                .font_weight(theme::W_500)
                                                .text_color(theme::text_primary())
                                                .truncate()
                                                .child(row.display_name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .line_height(px(16.))
                                                .text_color(theme::text_muted())
                                                .truncate()
                                                .child(hint),
                                        ),
                                )
                                .child(right),
                        );
                    }
                    if sources_rows.is_empty() {
                        body = body.child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child("No sources are available for this game."),
                        );
                    } else {
                        body = body.child(rows);
                    }
                    if signed_in {
                        if let Some(u) = usage {
                            body = body.child(
                                div()
                                    .mt(px(4.))
                                    .text_size(px(12.))
                                    .text_color(theme::text_muted())
                                    .child(if supporter {
                                        "Unlimited downloads today".to_string()
                                    } else {
                                        format!("{} of {} downloads used today", u.used, u.limit)
                                    }),
                            );
                        }
                    }
                }
            }

            // Metadata table
            let dl_row = |label: &'static str, value: String| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(88.))
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(theme::text_muted())
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(theme::text_primary())
                            .child(value),
                    )
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .mt(px(20.))
                    .pt(px(20.))
                    .border_t_1()
                    .border_color(theme::line_hsla())
                    .child(dl_row("Size", size_label))
                    .child(dl_row("Genre", genres))
                    .child(dl_row("On Linux", on_linux))
                    .child(dl_row("Depots", depot_count))
                    .child(dl_row("DLC", dlc_count))
                    .child(dl_row("App ID", app_id.to_string())),
            );

            aside = aside.child(
                div()
                    .id("discover-aside-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .pb(px(28.))
                    .child(body),
            );
        } else {
            aside = aside.child(
                div()
                    .id("discover-aside-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .pt(px(60.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Select a game to see details and sources."),
            );
        }

        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme::page_bg())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(section)
                    .child(aside),
            )
            .into_any_element()
    }
}
