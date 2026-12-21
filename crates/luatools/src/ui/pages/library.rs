use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::icons::Icon;
use super::super::widgets::*;
use super::super::{theme, AppView, LibraryView};
use crate::controller::{format_playtime, format_size_binary, mode_display_name, GameTab, Page};

fn modes_text(categories: &[String]) -> String {
    let wanted = [
        "Single-player",
        "Multi-player",
        "Online Co-op",
        "Co-op",
        "Shared/Split Screen Co-op",
        "Shared/Split Screen",
        "PvP",
        "Online PvP",
        "Cross-Platform Multiplayer",
        "MMO",
    ];
    let mut out: Vec<String> = Vec::new();
    for w in wanted {
        if let Some(c) = categories.iter().find(|c| c.eq_ignore_ascii_case(w)) {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(c)) {
                out.push(c.clone());
            }
        }
        if out.len() >= 2 {
            break;
        }
    }
    if out.is_empty() {
        categories
            .iter()
            .filter(|c| {
                let l = c.to_lowercase();
                l.contains("player") || l.contains("co-op") || l.contains("multi")
            })
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        out.join(", ")
    }
}

fn linux_label(linux: bool, windows: bool) -> String {
    if linux {
        "Native".into()
    } else if windows {
        "Proton".into()
    } else {
        "—".into()
    }
}

fn short_folder(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    if let Some(idx) = normalized.rfind("/common/") {
        format!("…/common/{}", &normalized[idx + 8..])
    } else if let Some((_, last)) = normalized.rsplit_once('/') {
        format!("…/{last}")
    } else {
        normalized
    }
}

impl AppView {
    pub fn page_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page_games_check = self.controller.manage.games.len();
        let loading = self.controller.manage.loading;
        let total_games = self.controller.manage.games.len();
        let search = self.controller.manage.search.clone();
        let filter_open = self.controller.manage.filter_open;
        let has_filters = self.controller.manage.has_active_filters();
        let (page_games, total_results, total_pages) = self.controller.manage_visible_games();
        let page = self.controller.manage.page;
        let selected_id = self.controller.manage.selected;
        let selected_game = selected_id.and_then(|id| {
            self.controller
                .manage
                .games
                .iter()
                .find(|g| g.app_id == id)
                .cloned()
        });
        let has_aside = selected_game.is_some();

        // Empty library state (no installed luas at all).
        if page_games_check == 0 {
            let mut section = div().flex().flex_col().flex_1().min_w_0().h_full().child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(52.))
                    .px(px(28.))
                    .child(page_title("Library")),
            );
            if loading {
                section = section.child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("Loading library…"),
                );
            } else {
                let weak = cx.entity().downgrade();
                section = section.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .px(px(24.))
                        .child(
                            div()
                                .text_size(px(20.))
                                .line_height(px(26.))
                                .font_weight(theme::W_600)
                                .text_color(theme::text_primary())
                                .child("No games yet"),
                        )
                        .child(
                            div()
                                .max_w(px(360.))
                                .text_size(px(14.))
                                .line_height(px(22.))
                                .text_color(theme::text_secondary())
                                .text_center()
                                .child("Find one in Discover, or drop .lua, .manifest or .zip files anywhere in this window."),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .mt(px(8.))
                                .child(
                                    button_styled(
                                        "lib-empty-discover",
                                        ButtonKind::Primary,
                                        None,
                                        "Open Discover".into(),
                                        BTN_MD,
                                        true,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.controller.set_page(Page::Add);
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    button_styled(
                                        "lib-empty-add",
                                        ButtonKind::Outline,
                                        None,
                                        "Add files".into(),
                                        BTN_MD,
                                        true,
                                    )
                                    .on_click(move |_, _, cx| {
                                        weak.update(cx, |this, cx| {
                                            this.pick_import_files(cx);
                                            cx.notify();
                                        })
                                        .ok();
                                    }),
                                ),
                        ),
                );
            }
            return div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(theme::page_bg())
                .child(section)
                .into_any_element();
        }

        // Header
        let mut header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(52.))
            .px(px(28.))
            .child(page_title("Library"))
            .child(
                div()
                    .flex_1()
                    .pl(px(8.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(format!("{} games", total_games)),
            )
            .child(
                button_styled(
                    "lib-filter",
                    ButtonKind::Ghost,
                    Some(Icon::Filter),
                    "Filter".into(),
                    BTN_SM,
                    true,
                )
                .when(has_filters, |d| d.text_color(theme::accent()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controller.manage.filter_open = !this.controller.manage.filter_open;
                    cx.notify();
                })),
            )
            .child(
                button_styled(
                    "lib-add-files",
                    ButtonKind::Ghost,
                    Some(Icon::Plus),
                    "Add files".into(),
                    BTN_SM,
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick_import_files(cx);
                    cx.notify();
                })),
            );
        let grid_active = self.library_view == LibraryView::Grid;
        header = header
            .child(icon_flat(
                "lib-view-grid",
                Icon::Grid,
                grid_active,
                true,
                cx.listener(|this, _, _, cx| {
                    this.library_view = LibraryView::Grid;
                    cx.notify();
                }),
            ))
            .child(icon_flat(
                "lib-view-list",
                Icon::List,
                !grid_active,
                true,
                cx.listener(|this, _, _, cx| {
                    this.library_view = LibraryView::List;
                    cx.notify();
                }),
            ));

        // Optional filter panel
        let mut filter_panel = None;
        if filter_open {
            let weak = cx.entity().downgrade();
            let (types, genres, years) = self.controller.manage_filter_options();
            let with_any = |values: Vec<String>| -> Vec<String> {
                let mut out = vec!["Any".to_string()];
                out.extend(values);
                out
            };
            let field =
                |title: &'static str,
                 opts: Vec<String>,
                 current: String,
                 setter: fn(&mut crate::controller::Controller, String)| {
                    let items: Vec<(usize, String)> = opts
                        .iter()
                        .cloned()
                        .enumerate()
                        .map(|(i, s)| (i, s))
                        .collect();
                    let active = opts.iter().position(|o| o == &current).unwrap_or(0);
                    let weak = weak.clone();
                    let opts_for_cb = opts.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(theme::W_600)
                                .text_color(theme::text_muted())
                                .child(title.to_string()),
                        )
                        .child(tabs(title, &items, active, move |idx, _, cx| {
                            let Some(value) = opts_for_cb.get(idx).cloned() else {
                                return;
                            };
                            weak.update(cx, |this, cx| {
                                setter(&mut this.controller, value);
                                this.controller.manage.page = 0;
                                cx.notify();
                            })
                            .ok();
                        }))
                };
            let sort_opts = vec![
                "Recently added".to_string(),
                "Name (A-Z)".to_string(),
                "Release date (newest)".to_string(),
                "Metacritic".to_string(),
                "Most reviewed".to_string(),
            ];
            let price_opts = vec!["Any".to_string(), "Free".to_string(), "Paid".to_string()];
            let content_opts = vec![
                "Any".to_string(),
                "Hide adult".to_string(),
                "Adult only".to_string(),
            ];
            let mut panel = div()
                .flex_none()
                .flex()
                .flex_wrap()
                .gap(px(18.))
                .px(px(28.))
                .pb(px(16.))
                .child(field(
                    "TYPE",
                    with_any(types),
                    self.controller.manage.selected_type.clone(),
                    |c, v| c.manage.selected_type = v,
                ))
                .child(field(
                    "GENRE",
                    with_any(genres),
                    self.controller.manage.selected_genre.clone(),
                    |c, v| c.manage.selected_genre = v,
                ))
                .child(field(
                    "YEAR",
                    with_any(years),
                    self.controller.manage.selected_year.clone(),
                    |c, v| c.manage.selected_year = v,
                ))
                .child(field(
                    "PRICE",
                    price_opts,
                    self.controller.manage.selected_price.clone(),
                    |c, v| c.manage.selected_price = v,
                ))
                .child(field(
                    "CONTENT",
                    content_opts,
                    self.controller.manage.selected_content.clone(),
                    |c, v| c.manage.selected_content = v,
                ))
                .child(field(
                    "SORT BY",
                    sort_opts,
                    self.controller.manage.selected_sort.clone(),
                    |c, v| c.manage.selected_sort = v,
                ))
                .child(
                    div().flex().items_end().pb(px(2.)).child(
                        button_sm_enabled(
                            "lib-clear-filters",
                            ButtonKind::Outline,
                            "Clear filters",
                            has_filters || !search.trim().is_empty(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.controller.manage_clear_filters();
                            this.controller.manage.search.clear();
                            this.controller.manage.page = 0;
                            cx.notify();
                        })),
                    ),
                );
            if self.controller.manage.selected_content == "Hide adult" {
                panel = panel.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::text_muted())
                        .child("Adult (18+) titles hidden"),
                );
            }
            filter_panel = Some(panel);
        }

        // Body scroll (grid or list)
        let viewport_w = f32::from(window.viewport_size().width);
        let viewport_w = if viewport_w > 100.0 {
            viewport_w
        } else {
            1280.0
        };
        let aside_open = selected_game.is_some();
        let section_w = (viewport_w - 224. - if aside_open { 344. } else { 0. }).max(320.);
        let inner_w = (section_w - 56.).max(240.);

        let mut body = div()
            .id("library-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(28.))
            .pb(px(28.));

        if page_games.is_empty() {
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
                            .child("No games match"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_muted())
                            .child("Try a different search or clear the filters."),
                    ),
            );
        } else if self.library_view == LibraryView::Grid {
            let usable = (inner_w - 8.).max(120.);
            let cols = (((usable + 24.) / (148. + 24.)).floor() as usize).clamp(2, 6);
            let card_w = ((usable - 24. * (cols as f32 - 1.)) / cols as f32).max(120.);
            let mut grid = div().flex().flex_wrap().gap(px(24.)).pt(px(12.));
            for game in &page_games {
                let app_id = game.app_id;
                let active = selected_id == Some(app_id);
                let meta = self.controller.game_meta(app_id);
                let cover = self.library_cover(app_id);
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
                        .text_size(px(28.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_muted())
                        .child(game.name.chars().next().unwrap_or('?').to_string())
                        .into_any_element(),
                };
                grid = grid.child(
                    div()
                        .id(SharedString::from(format!("lib-card-{}", app_id)))
                        .flex()
                        .flex_col()
                        .w(px(card_w))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.controller.manage_select(app_id);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .aspect_ratio(2. / 3.)
                                .rounded(px(theme::R_SM))
                                .overflow_hidden()
                                .when(active, |d| d.border_2().border_color(theme::accent()))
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
                                .child(game.name.clone()),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(theme::text_muted())
                                .child(if meta.size_bytes > 0 {
                                    format_size_binary(meta.size_bytes)
                                } else {
                                    "Size unknown".into()
                                }),
                        ),
                );
            }
            body = body.child(grid);
        } else {
            // List view
            let mut list = div().flex().flex_col().mx(px(-12.)).pt(px(4.));
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(32.))
                    .px(px(12.))
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child(div().flex_1().min_w(px(200.)).child("Game"))
                    .child(div().w(px(130.)).child("File"))
                    .child(div().w(px(72.)).child("Depots"))
                    .child(div().w(px(130.)).child("Preset"))
                    .child(div().w(px(80.)).text_right().child("Size")),
            );
            for game in &page_games {
                let app_id = game.app_id;
                let active = selected_id == Some(app_id);
                let meta = self.controller.game_meta(app_id);
                let cover = self.header_cover(app_id);
                let thumb = match cover {
                    Some(img_src) => div()
                        .flex_none()
                        .w(px(46.))
                        .h(px(26.))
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
                        .w(px(46.))
                        .h(px(26.))
                        .rounded(px(4.))
                        .bg(theme::raised_fill())
                        .text_size(px(11.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_muted())
                        .child(game.name.chars().next().unwrap_or('?').to_string())
                        .into_any_element(),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("lib-row-{}", app_id)))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .h(px(48.))
                        .px(px(12.))
                        .rounded(px(theme::R_SM))
                        .cursor_pointer()
                        .when(active, |d| d.bg(theme::card_fill()))
                        .when(!active, |d| d.hover(|s| s.bg(theme::nav_hover())))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.controller.manage_select(app_id);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .flex_1()
                                .min_w(px(200.))
                                .child(thumb)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(theme::W_500)
                                        .text_color(theme::text_primary())
                                        .child(game.name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(130.))
                                .font_family(theme::font_mono())
                                .text_size(px(12.))
                                .text_color(theme::text_secondary())
                                .child(format!("{app_id}.lua")),
                        )
                        .child(
                            div()
                                .w(px(72.))
                                .text_size(px(13.))
                                .text_color(theme::text_secondary())
                                .child(meta.depot_count.to_string()),
                        )
                        .child(
                            div()
                                .w(px(130.))
                                .text_size(px(13.))
                                .text_color(theme::text_secondary())
                                .truncate()
                                .child(meta.preset.clone()),
                        )
                        .child(
                            div()
                                .w(px(80.))
                                .text_size(px(13.))
                                .text_color(theme::text_secondary())
                                .text_right()
                                .child(if meta.size_bytes > 0 {
                                    format_size_binary(meta.size_bytes)
                                } else {
                                    "—".into()
                                }),
                        ),
                );
            }
            body = body.child(list);
        }

        if total_pages > 1 {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(20.))
                    .child(
                        button_sm_enabled("lib-prev", ButtonKind::Outline, "Prev", page > 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.controller.manage_prev_page();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child(format!(
                                "Page {} of {} · {} games",
                                page + 1,
                                total_pages,
                                total_results
                            )),
                    )
                    .child(
                        button_sm_enabled(
                            "lib-next",
                            ButtonKind::Outline,
                            "Next",
                            page + 1 < total_pages,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.controller.manage_next_page();
                            cx.notify();
                        })),
                    ),
            );
        }

        let section = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .child(header)
            .children(filter_panel)
            .child(body);

        // Right detail aside
        let mut aside = div()
            .flex()
            .flex_none()
            .w(px(344.))
            .h_full()
            .border_l_1()
            .border_color(theme::line_hsla());
        if let Some(game) = selected_game {
            let app_id = game.app_id;
            let meta = self.controller.game_meta(app_id);
            let filter = self.controller.core.app_info.get_filter_data(app_id);
            let overview = self.controller.core.app_info.get_overview(app_id);
            let header_img = self.header_cover(app_id);
            let active_variant = self.controller.core.vault().get_active_variant(app_id);
            let install_dir = self.controller.game_install_dir(app_id);
            let selected_mode = self
                .controller
                .core
                .settings
                .selected_mode()
                .unwrap_or_else(|| {
                    if self.controller.steam_found {
                        "SteamFreebooter".into()
                    } else {
                        "None".into()
                    }
                });
            let modes = filter
                .as_ref()
                .map(|f| modes_text(&f.categories))
                .unwrap_or_default();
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
                    overview.as_ref().map(|o| {
                        o.genres
                            .iter()
                            .take(2)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                })
                .unwrap_or_default();
            let dev_year = {
                let dev = overview
                    .as_ref()
                    .and_then(|o| o.developers.first().cloned());
                let year = filter
                    .as_ref()
                    .and_then(|f| f.release_year)
                    .map(|y| y.to_string());
                match (dev, year) {
                    (Some(d), Some(y)) => format!("{d}, {y}"),
                    (Some(d), None) => d,
                    (None, Some(y)) => y,
                    (None, None) => format!("App {app_id}"),
                }
            };
            let on_linux = filter
                .as_ref()
                .map(|f| linux_label(f.linux, f.windows))
                .unwrap_or_else(|| "—".into());
            let pinned_label = {
                let pinned = meta.active_pins;
                let skipped = meta.disabled_count;
                if pinned > 0 || skipped > 0 {
                    format!("{pinned} pinned, {skipped} skipped")
                } else if meta.commented_pins > 0 {
                    format!("{} auto pins", meta.commented_pins)
                } else if meta.depot_count > 0 {
                    format!("{} depots", meta.depot_count)
                } else {
                    "None".to_string()
                }
            };
            let dlc_label = if meta.dlc_count > 0 {
                format!("{} active", meta.dlc_count)
            } else {
                "None".into()
            };
            let source = active_variant
                .as_ref()
                .and_then(|v| v.source.clone())
                .unwrap_or_else(|| "Vigilante Launcher".into());
            let header_image: AnyElement = match header_img {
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
                    .text_size(px(36.))
                    .font_weight(theme::W_600)
                    .text_color(theme::text_muted())
                    .child(game.name.chars().next().unwrap_or('?').to_string())
                    .into_any_element(),
            };
            let list_view = self.library_view == LibraryView::List;
            let (primary_label, primary_id) = if list_view {
                ("Apply preset", "aside-preset")
            } else {
                ("Play", "aside-play")
            };

            let dl_row = |label: &'static str, value: AnyElement| {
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
            let text_value = |s: String| div().truncate().child(s).into_any_element();

            let detail = div()
                .id("library-aside-scroll")
                .size_full()
                .overflow_y_scroll()
                .px(px(20.))
                .pb(px(28.))
                .child(
                    div()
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
                                .child(header_image),
                        )
                        .child(
                            div()
                                .mt(px(20.))
                                .text_size(px(20.))
                                .line_height(px(26.))
                                .font_weight(theme::W_600)
                                .text_color(theme::text_primary())
                                .child(game.name.clone()),
                        )
                        .child(
                            div()
                                .mt(px(4.))
                                .text_size(px(13.))
                                .text_color(theme::text_muted())
                                .child(dev_year),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .mt(px(20.))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        button_styled(
                                            primary_id,
                                            ButtonKind::Primary,
                                            None,
                                            primary_label.into(),
                                            BTN_MD,
                                            true,
                                        )
                                        .w_full()
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if list_view {
                                                    this.controller
                                                        .open_game(app_id, GameTab::Depots);
                                                } else {
                                                    this.controller.open_url(&format!(
                                                        "steam://rungameid/{app_id}"
                                                    ));
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                                )
                                .child(
                                    button("aside-manage", ButtonKind::Outline, "Manage").on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.controller.open_game(app_id, GameTab::Overview);
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .mt(px(24.))
                                .child(dl_row(
                                    "Played",
                                    text_value(
                                        meta.playtime_minutes
                                            .map(format_playtime)
                                            .unwrap_or_else(|| "—".into()),
                                    ),
                                ))
                                .child(dl_row(
                                    "Genre",
                                    text_value(if genres.is_empty() {
                                        "—".into()
                                    } else {
                                        genres
                                    }),
                                ))
                                .child(dl_row(
                                    "Modes",
                                    text_value(if modes.is_empty() {
                                        "—".into()
                                    } else {
                                        modes
                                    }),
                                ))
                                .child(dl_row("On Linux", text_value(on_linux))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .mt(px(20.))
                                .pt(px(20.))
                                .border_t_1()
                                .border_color(theme::line_hsla())
                                .child(dl_row(
                                    "Size",
                                    text_value(if meta.size_bytes > 0 {
                                        format_size_binary(meta.size_bytes)
                                    } else {
                                        "—".into()
                                    }),
                                ))
                                .child(dl_row(
                                    "Folder",
                                    text_value(
                                        install_dir
                                            .as_deref()
                                            .map(short_folder)
                                            .unwrap_or_else(|| "—".into()),
                                    ),
                                ))
                                .child(dl_row("Preset", text_value(meta.preset.clone())))
                                .child(dl_row(
                                    "Depots",
                                    div()
                                        .id(SharedString::from(format!("aside-depots-{}", app_id)))
                                        .cursor_pointer()
                                        .text_color(theme::accent())
                                        .hover(|s| s.text_color(theme::accent_hover()))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.controller.open_game(app_id, GameTab::Depots);
                                            cx.notify();
                                        }))
                                        .child(pinned_label)
                                        .into_any_element(),
                                ))
                                .child(dl_row("DLC", text_value(dlc_label)))
                                .child(dl_row("Source", text_value(source)))
                                .child(dl_row(
                                    "Loader",
                                    text_value(mode_display_name(&selected_mode)),
                                ))
                                .child(dl_row("App ID", text_value(app_id.to_string()))),
                        ),
                );
            aside = aside.child(detail);
        }

        let mut main = div().flex().flex_1().min_w_0().h_full().child(section);
        if has_aside {
            main = main.child(aside);
        }
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme::page_bg())
            .child(main)
            .into_any_element()
    }
}
