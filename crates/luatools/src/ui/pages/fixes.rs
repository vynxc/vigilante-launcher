use std::collections::HashMap;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::widgets::*;
use super::super::{theme, AppView};

impl AppView {
    pub fn page_fixes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let listings = self.controller.fixes.listings.clone();
        let loading = self.controller.fixes.loading;
        let error = self.controller.fixes.error.clone();
        let selected_app = self.controller.fixes.selected_app;
        let selected_name = self.controller.fixes.selected_name.clone();
        let search = self.controller.fixes.search.clone();
        self.sync_input("fixes_search", &search, window, cx);
        let search_input = self.input("fixes_search", &search, "Search fixes", window, cx);

        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .h(px(52.))
            .px(px(28.))
            .child(page_title("Fixes"))
            .child(
                div()
                    .w(px(260.))
                    .child(search_box_sized(&search_input, false, 32.)),
            );

        let mut body = div()
            .id("fixes-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(28.))
            .pb(px(36.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(1040.))
                    .pt(px(14.)),
            );
        let mut inner = div().flex().flex_col().w_full();

        if let Some(listings) = listings.clone() {
            let installed: HashMap<i64, String> = self
                .controller
                .installed_lua_tiles()
                .into_iter()
                .map(|t| (t.app_id, t.name))
                .collect();
            let my_games: Vec<_> = listings
                .games
                .iter()
                .filter(|g| {
                    g.appid
                        .parse::<i64>()
                        .map(|id| installed.contains_key(&id))
                        .unwrap_or(false)
                })
                .cloned()
                .collect();

            inner = inner.child(section_title("My games"));
            if my_games.is_empty() {
                inner = inner.child(
                    div()
                        .pt(px(8.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("No installed games have fixes listed yet."),
                );
            } else {
                let mut row = div().flex().flex_wrap().gap(px(8.)).pt(px(8.));
                for g in my_games {
                    let app_id = g.appid.parse::<i64>().unwrap_or(0);
                    let active = selected_app == Some(app_id);
                    let name = g.name.clone();
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("fix-mygame-{}", g.appid)))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(theme::R_SM))
                            .bg(if active {
                                Hsla::from(theme::bar_fill())
                            } else {
                                theme::card_fill()
                            })
                            .border_1()
                            .border_color(if active {
                                theme::border_hsla()
                            } else {
                                theme::line_hsla()
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::nav_hover()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.controller.select_fix_game(app_id, name.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .font_weight(theme::W_500)
                                    .text_color(theme::text_primary())
                                    .child(g.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(theme::text_muted())
                                    .child(format!("{} fixes · App {}", g.fix_count, g.appid)),
                            ),
                    );
                }
                inner = inner.child(row);
            }

            let query = search.trim().to_lowercase();
            let filtered: Vec<_> = listings
                .games
                .iter()
                .filter(|g| {
                    query.is_empty()
                        || g.name.to_lowercase().contains(&query)
                        || g.appid.contains(&query)
                })
                .cloned()
                .collect();
            inner = inner.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .pt(px(28.))
                    .pb(px(8.))
                    .child(section_title("All fixes"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child(format!("{} games", filtered.len())),
                    ),
            );
            if filtered.is_empty() {
                inner = inner.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("No fixes match your search."),
                );
            } else {
                let mut grid = div()
                    .id("fixes-list")
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .max_h(px(250.))
                    .overflow_y_scroll();
                for g in filtered {
                    let app_id = g.appid.parse::<i64>().unwrap_or(0);
                    let active = selected_app == Some(app_id);
                    let name = g.name.clone();
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("fix-game-{}", g.appid)))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .w(px(240.))
                            .flex_none()
                            .px(px(12.))
                            .py(px(9.))
                            .rounded(px(theme::R_SM))
                            .bg(if active {
                                Hsla::from(theme::bar_fill())
                            } else {
                                theme::card_fill()
                            })
                            .border_1()
                            .border_color(if active {
                                theme::border_hsla()
                            } else {
                                theme::line_hsla()
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::nav_hover()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.controller.select_fix_game(app_id, name.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .font_weight(theme::W_500)
                                    .text_color(theme::text_primary())
                                    .truncate()
                                    .child(g.name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .font_family(theme::font_mono())
                                            .text_size(px(12.))
                                            .text_color(theme::text_muted())
                                            .child(g.appid.clone()),
                                    )
                                    .child(
                                        div().text_size(px(12.)).text_color(theme::accent()).child(
                                            format!(
                                                "{} fix{}",
                                                g.fix_count,
                                                if g.fix_count == 1 { "" } else { "es" }
                                            ),
                                        ),
                                    ),
                            ),
                    );
                }
                inner = inner.child(grid);
            }
        } else if loading {
            inner = inner.child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Loading fixes…"),
            );
        }
        if let Some(err) = error {
            inner = inner.child(div().mt(px(12.)).child(error_banner(err)));
        }

        if let Some(app_id) = selected_app {
            let name = selected_name.unwrap_or_else(|| format!("App {app_id}"));
            inner = inner.child(
                div()
                    .mt(px(28.))
                    .child(self.fixes_detail_panel(app_id, &name, cx)),
            );
        }

        body = body.child(inner);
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

    pub(crate) fn fixes_detail_panel(
        &mut self,
        app_id: i64,
        name: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fixes_loading = self.controller.fixes.fixes_loading;
        let fixes_resp = self.controller.fixes.fixes.clone();
        let applied = self.controller.fixes.applied.clone();
        let installed = self.controller.game_install_dir(app_id).is_some();

        let mut panel = div().flex().flex_col().flex_1().min_w_0();
        panel = panel.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(26.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_primary())
                        .child(name.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(80.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child(format!("App ID {app_id}")),
                )
                .child(
                    button_sm("fixes-store", ButtonKind::Outline, "Store page").on_click(
                        cx.listener(move |this, _, _, _| {
                            this.controller
                                .open_url(&format!("https://store.steampowered.com/app/{app_id}/"));
                        }),
                    ),
                ),
        );
        if !installed {
            panel = panel.child(
                div()
                    .pt(px(8.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(theme::warning())
                    .child("Install the game in Steam first to apply file fixes. Manifests can still be installed."),
            );
        }
        if fixes_loading && fixes_resp.is_none() {
            panel = panel.child(
                div()
                    .pt(px(14.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Loading fixes…"),
            );
        }
        if let Some(resp) = fixes_resp {
            if resp.fixes.is_empty() {
                panel = panel.child(
                    div()
                        .pt(px(14.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("No fixes available yet."),
                );
            } else {
                for fix in &resp.fixes {
                    let applied_fix = applied
                        .iter()
                        .find(|a| a.app_id == app_id && a.fix_id == fix.id)
                        .cloned();
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .py(px(14.))
                        .border_t_1()
                        .border_color(theme::line_hsla())
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .font_weight(theme::W_500)
                                        .text_color(theme::text_primary())
                                        .child(fix.title.clone()),
                                )
                                .when(applied_fix.is_some(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(theme::W_600)
                                            .text_color(theme::success())
                                            .child("APPLIED"),
                                    )
                                })
                                .when(!fix.tags.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme::text_muted())
                                            .child(
                                                fix.tags
                                                    .iter()
                                                    .map(|t| t.name.clone())
                                                    .collect::<Vec<_>>()
                                                    .join(" · "),
                                            ),
                                    )
                                })
                                .when_some(fix.source.clone(), |d, source| {
                                    d.child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(theme::W_600)
                                            .text_color(theme::accent())
                                            .child(source.to_uppercase()),
                                    )
                                })
                                .when_some(fix.size.clone(), |d, size| {
                                    d.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme::text_muted())
                                            .child(size),
                                    )
                                }),
                        );
                    if let Some(desc) = &fix.description {
                        if !desc.trim().is_empty() {
                            row = row.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_secondary())
                                    .child(desc.trim().to_string()),
                            );
                        }
                    }
                    if applied_fix.is_some() {
                        row =
                            row.child(div().text_size(px(12.)).text_color(theme::warning()).child(
                                "This fix is already applied. Revert it before installing another.",
                            ));
                        let fix_id = fix.id.clone();
                        let title = fix.title.clone();
                        let game_name = name.to_string();
                        row = row.child(div().flex().items_center().gap(px(6.)).child(
                            button_sm("fixes-revert", ButtonKind::Danger, "Revert").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.controller.confirm_revert_fix(
                                        app_id,
                                        game_name.clone(),
                                        fix_id.clone(),
                                        title.clone(),
                                    );
                                    cx.notify();
                                }),
                            ),
                        ));
                    } else {
                        let mut actions = div().flex().items_center().gap(px(6.));
                        if fix.has_fix {
                            let f = fix.clone();
                            actions = actions.child(
                                button_sm_enabled(
                                    "fixes-fix",
                                    ButtonKind::Primary,
                                    "Fix",
                                    !fixes_loading,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.controller.start_fix_job(&f, "fix");
                                        cx.notify();
                                    },
                                )),
                            );
                        }
                        if fix.has_manifest {
                            let f = fix.clone();
                            actions = actions.child(
                                button_sm("fixes-manifest", ButtonKind::Outline, "Manifest")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.controller.start_fix_job(&f, "manifest");
                                        cx.notify();
                                    })),
                            );
                        }
                        row = row.child(actions);
                    }
                    panel = panel.child(row);
                }
            }
        } else if !fixes_loading {
            panel = panel.child(
                div()
                    .pt(px(14.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Select a game to load fixes."),
            );
        }
        panel.into_any_element()
    }
}
