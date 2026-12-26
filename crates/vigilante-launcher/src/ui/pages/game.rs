use std::collections::HashMap;

use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::icons::Icon;
use super::super::widgets::*;
use super::super::{theme, AppView};
use crate::appinfo;
use crate::controller::{format_playtime, format_size_binary, pretty_os, GameMeta, GameTab, Page};
use crate::freebooter;
use crate::lua;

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

fn settings_link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    color: impl Into<Hsla>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(30.))
        .px(px(8.))
        .rounded(px(theme::R_SM))
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(theme::W_500)
        .text_color(color.into())
        .hover(|s| s.bg(theme::nav_hover()))
        .on_click(on_click)
        .child(label.into())
}

fn settings_row(label: &'static str, value: AnyElement, action: Option<AnyElement>) -> Div {
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .w_full()
        .min_h(px(52.))
        .py(px(8.))
        .border_b_1()
        .border_color(theme::line_hsla())
        .child(
            div()
                .flex_1()
                .min_w(px(120.))
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(theme::text_primary())
                .child(label),
        )
        .child(value);
    if let Some(action) = action {
        row = row.child(action);
    }
    row
}

fn parse_os_list(os_list: &str) -> (bool, bool) {
    let parts: Vec<String> = os_list
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    (
        parts.iter().any(|p| p == "windows"),
        parts.iter().any(|p| p == "linux"),
    )
}

fn launch_dirty(current: &[appinfo::LaunchOption], edited: &[appinfo::LaunchOption]) -> bool {
    current != edited
}

fn launch_title(name: &str, opt: &appinfo::LaunchOption) -> String {
    if !opt.description.trim().is_empty() {
        opt.description.trim().to_string()
    } else {
        format!("Play {name}")
    }
}

impl AppView {
    pub fn page_game(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let app_id = self
            .controller
            .manage
            .selected
            .or(self.controller.builds.selected)
            .or(self.controller.tools.selected);
        let Some(app_id) = app_id else {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_primary())
                        .child("No game selected"),
                )
                .child(
                    button("game-empty-back", ButtonKind::Primary, "Back to Library").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.controller.set_page(Page::Library);
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element();
        };
        if self.controller.builds.selected != Some(app_id)
            || self.controller.tools.selected != Some(app_id)
        {
            self.controller.ensure_game_loaded(app_id);
        }
        let name = self
            .controller
            .manage
            .games
            .iter()
            .chain(self.controller.builds.games.iter())
            .chain(self.controller.tools.games.iter())
            .find(|g| g.app_id == app_id)
            .map(|g| g.name.clone())
            .unwrap_or_else(|| {
                self.controller
                    .core
                    .app_list
                    .get_name(app_id)
                    .unwrap_or_else(|| format!("App {app_id}"))
            });
        let tab = self.controller.game_tab;
        if tab == GameTab::Fixes && self.controller.fixes.selected_app != Some(app_id) {
            self.controller.select_fix_game(app_id, name.clone());
        }
        let weak = cx.entity().downgrade();
        let tab_items = [
            (GameTab::Overview, "Overview"),
            (GameTab::Depots, "Depots"),
            (GameTab::Achievements, "Achievements"),
            (GameTab::Stats, "Stats"),
            (GameTab::Launch, "Launch options"),
            (GameTab::Fixes, "Fixes"),
        ];
        let gamebar = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .h(px(52.))
            .mx(px(-28.))
            .px(px(20.))
            .bg(theme::page_bg())
            .child(
                div()
                    .id("game-back")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .pl(px(6.))
                    .pr(px(10.))
                    .rounded(px(theme::R_SM))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(theme::W_500)
                    .text_color(theme::text_secondary())
                    .hover(|s| s.bg(theme::nav_hover()).text_color(theme::text_primary()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.controller.set_page(Page::Library);
                        cx.notify();
                    }))
                    .child(icon(Icon::ChevronLeft, px(16.), theme::text_secondary()))
                    .child("Library"),
            )
            .child(div().flex_1().min_w_0().child(nav_tabs(
                "game",
                &tab_items,
                tab,
                move |value, _, cx| {
                    weak.update(cx, |this, cx| {
                        this.controller.game_set_tab(value);
                        cx.notify();
                    })
                    .ok();
                },
            )));
        let content = match tab {
            GameTab::Overview => self.game_tab_overview(app_id, &name, window, cx),
            GameTab::Depots => self.game_tab_depots(app_id, &name, window, cx),
            GameTab::Achievements => self.game_tab_achievements(app_id, &name, window, cx),
            GameTab::Stats => self.game_tab_stats(app_id, &name, window, cx),
            GameTab::Launch => self.game_tab_launch(app_id, &name, window, cx),
            GameTab::Fixes => self.game_tab_fixes(app_id, &name, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(28.))
            .pb(px(28.))
            .bg(theme::page_bg())
            .child(gamebar)
            .child(content)
            .into_any_element()
    }

    fn game_tab_overview(
        &mut self,
        app_id: i64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let meta: GameMeta = self.controller.game_meta(app_id);
        let filter = self.controller.core.app_info.get_filter_data(app_id);
        let overview = self.controller.core.app_info.get_overview(app_id);
        let cover = self.library_cover(app_id);
        let install_dir = self.controller.game_install_dir(app_id);
        let lua_path = self.controller.core.vault().live_path(app_id);
        let launch_state = self.controller.tools.launch_state.clone();
        let launch_edit = self.controller.tools.launch_edit.clone();
        let launch_loading = self.controller.tools.launch_loading;
        let snapshot = self.controller.tools.snapshot.clone();
        let stats_loading = self.controller.tools.stats_loading;
        let builds_variants = self.controller.builds.variants.clone();
        let selected_variant = self
            .controller
            .builds
            .selected_variant
            .clone()
            .or_else(|| self.controller.builds.active_hash.clone());
        let tools_error = self.controller.tools.error.clone();
        let tools_status = self.controller.tools.status.clone();
        let expanded = self.expanded_desc == Some(app_id);
        let drm_installed = freebooter::installed();
        let weak = cx.entity().downgrade();

        let short_description = overview
            .as_ref()
            .and_then(|o| o.short_description.clone())
            .unwrap_or_default();
        let description = if expanded {
            overview
                .as_ref()
                .and_then(|o| o.detailed_description.clone())
                .unwrap_or_else(|| short_description.clone())
        } else {
            short_description.clone()
        };
        let truncated = if expanded || description.chars().count() <= 170 {
            description.clone()
        } else {
            let mut s: String = description.chars().take(170).collect();
            s.push('…');
            s
        };
        let subtitle = {
            let dev = overview
                .as_ref()
                .and_then(|o| o.developers.first().cloned());
            let date = filter
                .as_ref()
                .and_then(|f| f.release_date_text.clone())
                .or_else(|| {
                    filter
                        .as_ref()
                        .and_then(|f| f.release_year.map(|y| y.to_string()))
                });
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
                overview.as_ref().map(|o| {
                    o.genres
                        .iter()
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                })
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
        let metacritic = filter
            .as_ref()
            .and_then(|f| f.metacritic)
            .map(|m| m.to_string())
            .unwrap_or_else(|| "—".into());

        let cover_el: AnyElement = match cover {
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
                .text_size(px(54.))
                .font_weight(theme::W_600)
                .text_color(theme::text_muted())
                .child(name.chars().next().unwrap_or('?').to_string())
                .into_any_element(),
        };

        let stat_item = |label: &'static str, value: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(theme::text_muted())
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(theme::text_primary())
                        .child(value),
                )
        };
        let mut stats_strip = div()
            .flex()
            .flex_wrap()
            .gap(px(44.))
            .mt_auto()
            .pt(px(28.))
            .child(stat_item(
                "Played",
                meta.playtime_minutes
                    .map(format_playtime)
                    .unwrap_or_else(|| "—".into()),
            ));
        if let Some(two) = meta.playtime_two_weeks_minutes {
            stats_strip = stats_strip.child(stat_item("Last two weeks", format_playtime(two)));
        }
        stats_strip = stats_strip
            .child(stat_item(
                "Size",
                if meta.size_bytes > 0 {
                    format_size_binary(meta.size_bytes)
                } else {
                    "—".into()
                },
            ))
            .child(stat_item("Genre", genres))
            .child(stat_item("Metacritic", metacritic))
            .child(stat_item("On Linux", on_linux));
        if let Some(recs) = overview.as_ref().and_then(|o| o.recommendations) {
            stats_strip = stats_strip.child(stat_item("Recommendations", format!("{recs}")));
        }
        if let Some(price) = overview.as_ref().and_then(|o| o.price.clone()) {
            let label = overview
                .as_ref()
                .and_then(|o| o.discount_percent)
                .map(|d| format!("{price} (-{d}%)"))
                .unwrap_or(price);
            stats_strip = stats_strip.child(stat_item("Price", label));
        }

        let description_el = if description.trim().is_empty() {
            div()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .max_w(px(520.))
                .mt(px(16.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::body_text())
                        .child(truncated),
                )
                .when(!expanded && short_description.chars().count() > 170, |d| {
                    d.child(
                        settings_link(
                            "overview-more",
                            "More",
                            theme::accent(),
                            cx.listener(move |this, _, _, cx| {
                                this.expanded_desc = Some(app_id);
                                cx.notify();
                            }),
                        )
                        .h(px(20.))
                        .px(px(0.)),
                    )
                })
                .when(expanded, |d| {
                    d.child(
                        settings_link(
                            "overview-less",
                            "Less",
                            theme::accent(),
                            cx.listener(move |this, _, _, cx| {
                                this.expanded_desc = None;
                                cx.notify();
                            }),
                        )
                        .h(px(20.))
                        .px(px(0.)),
                    )
                })
                .when_some(
                    overview.as_ref().and_then(|o| {
                        let publishers = o.publishers.join(", ");
                        (!publishers.is_empty()).then(|| format!("Publishers: {publishers}"))
                    }),
                    |d, text| {
                        d.child(
                            div()
                                .pt(px(6.))
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child(text),
                        )
                    },
                )
                .when_some(
                    overview.as_ref().and_then(|o| {
                        let cats: Vec<_> = o.categories.iter().take(5).cloned().collect();
                        (!cats.is_empty()).then(|| cats.join(" · "))
                    }),
                    |d, text| {
                        d.child(
                            div()
                                .pt(px(4.))
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child(text),
                        )
                    },
                )
                .when_some(
                    overview
                        .as_ref()
                        .and_then(|o| o.supported_languages.clone()),
                    |d, text| {
                        d.child(
                            div()
                                .pt(px(4.))
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child(format!("Languages: {text}")),
                        )
                    },
                )
                .when_some(
                    overview.as_ref().and_then(|o| o.website.clone()),
                    |d, url| {
                        d.child(div().pt(px(6.)).child(
                            button_sm("overview-website", ButtonKind::Ghost, "Website").on_click(
                                cx.listener(move |this, _, _, _| {
                                    this.controller.open_url(&url);
                                }),
                            ),
                        ))
                    },
                )
        };

        // Achievements preview
        let mut ach_section = div().flex().flex_col().flex_1().min_w(px(420.));
        match snapshot.as_ref() {
            Some(snapshot) if !snapshot.achievements.is_empty() => {
                let total = snapshot.achievements.len();
                let unlocked = snapshot
                    .achievements
                    .iter()
                    .filter(|a| {
                        self.controller
                            .tools
                            .achievement_edits
                            .get(&a.api_name)
                            .copied()
                            .unwrap_or(a.unlocked)
                    })
                    .count();
                let frac = unlocked as f32 / total as f32;
                let weak_ach = weak.clone();
                ach_section = ach_section
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(32.))
                            .child(section_title("Achievements"))
                            .child(
                                settings_link(
                                    "overview-achievements-link",
                                    format!("{unlocked} of {total} unlocked"),
                                    theme::accent(),
                                    move |_, _, cx| {
                                        weak_ach
                                            .update(cx, |this, cx| {
                                                this.controller.game_set_tab(GameTab::Achievements);
                                                cx.notify();
                                            })
                                            .ok();
                                    },
                                )
                                .h(px(26.))
                                .px(px(0.)),
                            ),
                    )
                    .child(div().mt(px(8.)).mb(px(12.)).child(progress_bar(frac, None)))
                    .child(
                        div()
                            .py(px(4.))
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("Still locked"),
                    );
                let mut shown = 0usize;
                for a in snapshot.achievements.iter() {
                    let effective = self
                        .controller
                        .tools
                        .achievement_edits
                        .get(&a.api_name)
                        .copied()
                        .unwrap_or(a.unlocked);
                    if effective {
                        continue;
                    }
                    shown += 1;
                    let desc = if a.hidden && a.description.is_empty() {
                        "Hidden achievement".to_string()
                    } else {
                        a.description.clone()
                    };
                    ach_section = ach_section.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_primary())
                                    .child(a.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(theme::text_muted())
                                    .child(desc),
                            ),
                    );
                    if shown >= 4 {
                        break;
                    }
                }
                if shown == 0 {
                    ach_section = ach_section.child(
                        div()
                            .py(px(10.))
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("All achievements unlocked."),
                    );
                }
            }
            _ if stats_loading => {
                ach_section = ach_section.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("Loading achievements…"),
                );
            }
            _ => {
                ach_section = ach_section.child(section_title("Achievements")).child(
                    div()
                        .pt(px(8.))
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("No achievements available for this game yet."),
                );
            }
        }

        // Game settings
        let mut settings = div().flex().flex_col().flex_1().min_w(px(420.)).child(
            div()
                .flex()
                .items_center()
                .h(px(32.))
                .mb(px(8.))
                .child(section_title("Game settings")),
        );
        if let Some(err) = tools_error.clone() {
            settings = settings.child(error_banner(err));
        }
        if let Some(st) = tools_status.clone() {
            settings = settings.child(success_banner(st));
        }

        // Launch options row
        let arguments = launch_edit
            .first()
            .map(|o| o.arguments.clone())
            .unwrap_or_default();
        let original_args = launch_state
            .as_ref()
            .and_then(|s| s.current.first())
            .map(|o| o.arguments.clone());
        let launch_changed = !launch_loading
            && launch_state.is_some()
            && original_args.as_deref() != Some(arguments.as_str())
            && launch_edit.first().is_some();
        let launch_row = if launch_loading {
            settings_row(
                "Launch options",
                div()
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("Reading Steam's app cache…")
                    .into_any_element(),
                None,
            )
        } else if launch_edit.is_empty() {
            settings_row(
                "Launch options",
                div()
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("No launch options")
                    .into_any_element(),
                Some(
                    settings_link(
                        "overview-open-launch",
                        "Set up",
                        theme::accent(),
                        cx.listener(|this, _, _, cx| {
                            this.controller.game_set_tab(GameTab::Launch);
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                ),
            )
        } else {
            let launch_input =
                self.bound_input_sized("launch:0:arguments", &arguments, "", 32., window, cx);
            let right = div()
                .w(px(if launch_changed { 260. } else { 288. }))
                .child(launch_input);
            let action = if launch_changed {
                Some(
                    settings_link(
                        "overview-launch-apply",
                        "Apply",
                        theme::accent(),
                        cx.listener(|this, _, _, cx| {
                            this.controller.tools_save_launch_options();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                )
            } else {
                None
            };
            settings_row("Launch options", right.into_any_element(), action)
        };
        settings = settings.child(launch_row);

        // Depot preset row
        let current_preset_label = variants_label(&builds_variants, selected_variant.as_deref());
        let preset_el: AnyElement = if builds_variants.is_empty() {
            dropdown(
                "overview-preset-empty",
                "Default",
                32.,
                false,
                |menu, _, _| menu,
            )
        } else {
            let weak_preset = weak.clone();
            let variants_menu = builds_variants.clone();
            let selected_for_menu = selected_variant.clone();
            dropdown(
                "overview-preset",
                current_preset_label,
                32.,
                true,
                move |menu, _, _| {
                    let mut menu = menu;
                    for v in &variants_menu {
                        let hash = v.hash.clone();
                        let label = v.display_label();
                        let selected = selected_for_menu.as_deref() == Some(v.hash.as_str());
                        let weak_item = weak_preset.clone();
                        menu = menu.item(menu_choice(label, selected, move |_, _, cx| {
                            let hash = hash.clone();
                            weak_item
                                .update(cx, |this, cx| {
                                    this.controller.builds_select_variant(Some(hash));
                                    this.controller.builds_apply_selected();
                                    cx.notify();
                                })
                                .ok();
                        }));
                    }
                    menu
                },
            )
        };
        settings = settings.child(settings_row("Depot preset", preset_el, None));

        // Recorded playtime
        settings = settings.child(settings_row(
            "Recorded playtime",
            div()
                .text_size(px(13.))
                .text_color(theme::text_secondary())
                .child(
                    meta.playtime_minutes
                        .map(format_playtime)
                        .unwrap_or_else(|| "—".into()),
                )
                .into_any_element(),
            Some(
                settings_link(
                    "overview-edit-playtime",
                    "Edit",
                    theme::accent(),
                    cx.listener(|this, _, _, cx| {
                        this.controller.tools.error = None;
                        this.controller.tools.status = None;
                        this.edit_playtime_open = true;
                        cx.notify();
                    }),
                )
                .into_any_element(),
            ),
        ));

        // Install folder
        let folder_value = install_dir
            .as_deref()
            .map(short_folder)
            .unwrap_or_else(|| "Not installed".into());
        let folder_action = install_dir.as_ref().map(|dir| {
            let dir = std::path::PathBuf::from(dir);
            settings_link(
                "overview-open-folder",
                "Open",
                theme::accent(),
                cx.listener(move |this, _, _, _| {
                    this.controller.reveal_path(&dir);
                }),
            )
            .into_any_element()
        });
        settings = settings.child(settings_row(
            "Install folder",
            div()
                .text_size(px(13.))
                .text_color(theme::text_secondary())
                .child(folder_value)
                .into_any_element(),
            folder_action,
        ));

        // App ID
        settings = settings.child(settings_row(
            "App ID",
            div()
                .text_size(px(13.))
                .text_color(theme::text_secondary())
                .child(app_id.to_string())
                .into_any_element(),
            Some(
                settings_link(
                    "overview-copy-id",
                    "Copy",
                    theme::accent(),
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(app_id.to_string()));
                        this.controller.copy_notice(&app_id.to_string());
                        cx.notify();
                    }),
                )
                .into_any_element(),
            ),
        ));

        // Lua file actions
        let lua_name = format!("{app_id}.lua");
        let game_name = name.to_string();
        let lua_path2 = lua_path.clone();
        settings = settings.child(settings_row(
            "Lua file",
            div()
                .font_family(theme::font_mono())
                .text_size(px(12.))
                .text_color(theme::text_secondary())
                .child(lua_name)
                .into_any_element(),
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(settings_link(
                        "overview-update-lua",
                        "Update",
                        theme::accent(),
                        cx.listener(move |this, _, _, cx| {
                            this.controller.manage_update_game(app_id);
                            cx.notify();
                        }),
                    ))
                    .child(settings_link(
                        "overview-show-lua",
                        "Show",
                        theme::accent(),
                        cx.listener(move |this, _, _, _| {
                            if let Some(p) = lua_path2.clone() {
                                this.controller.reveal_path(&p);
                            } else if let Some(p) = this.controller.game_lua_path(app_id) {
                                this.controller.reveal_path(&p);
                            }
                        }),
                    ))
                    .child(settings_link(
                        "overview-remove-lua",
                        "Remove",
                        theme::danger_text(),
                        cx.listener(move |this, _, _, cx| {
                            this.controller
                                .confirm_delete_lua(app_id, game_name.clone());
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            ),
        ));

        // SteamStub DRM
        let drm_game_name = name.to_string();
        settings = settings.child(settings_row(
            "SteamStub DRM",
            div()
                .text_size(px(13.))
                .text_color(theme::text_secondary())
                .child(if drm_installed {
                    "Automatic with steam-freebooter"
                } else {
                    "Manual removal"
                })
                .into_any_element(),
            Some(
                settings_link(
                    "overview-remove-drm",
                    "Remove",
                    theme::accent(),
                    cx.listener(move |this, _, _, cx| {
                        this.controller
                            .tools_remove_steamstub_confirm(app_id, drm_game_name.clone());
                        cx.notify();
                    }),
                )
                .into_any_element(),
            ),
        ));

        let body = div()
            .id("overview-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pt(px(12.))
            .pb(px(36.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(32.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(216.))
                            .h(px(324.))
                            .rounded(px(8.))
                            .overflow_hidden()
                            .child(cover_el),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(380.))
                            .h(px(324.))
                            .child(
                                div()
                                    .mt(px(4.))
                                    .text_size(px(32.))
                                    .line_height(px(38.))
                                    .font_weight(theme::W_600)
                                    .text_color(theme::text_primary())
                                    .child(name.to_string()),
                            )
                            .child(
                                div()
                                    .mt(px(6.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_muted())
                                    .child(subtitle),
                            )
                            .when_some(
                                if description.trim().is_empty() {
                                    None
                                } else {
                                    Some(description_el)
                                },
                                |d, el| d.child(el),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.))
                                    .mt(px(24.))
                                    .child(
                                        button_styled(
                                            "overview-play",
                                            ButtonKind::Primary,
                                            None,
                                            "Play".into(),
                                            ButtonSize {
                                                height: 40.,
                                                padding_x: 44.,
                                                text_size: 14.,
                                            },
                                            true,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, _| {
                                                this.controller.open_url(&format!(
                                                    "steam://rungameid/{app_id}"
                                                ));
                                            }),
                                        ),
                                    )
                                    .child(
                                        button_styled(
                                            "overview-store",
                                            ButtonKind::Outline,
                                            None,
                                            "Store page".into(),
                                            ButtonSize {
                                                height: 40.,
                                                padding_x: 18.,
                                                text_size: 14.,
                                            },
                                            true,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, _| {
                                                this.controller.open_url(&format!(
                                                    "https://store.steampowered.com/app/{app_id}/"
                                                ));
                                            }),
                                        ),
                                    ),
                            )
                            .child(stats_strip),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(56.))
                    .pt(px(44.))
                    .child(ach_section)
                    .child(settings),
            );
        body.into_any_element()
    }

    fn game_tab_depots(
        &mut self,
        app_id: i64,
        _name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let contents = self.controller.builds.contents.clone();
        let depot_info = self.controller.builds.depot_info.clone();
        let depot_loading = self.controller.builds.depot_loading;
        let selected_depots = self.controller.builds.selected_depots.clone();
        let variants = self.controller.builds.variants.clone();
        let active_hash = self.controller.builds.active_hash.clone();
        let selected_variant = self
            .controller
            .builds
            .selected_variant
            .clone()
            .or_else(|| active_hash.clone());
        let editor_text = self.controller.builds.editor_text.clone();
        let editor_dirty = self.controller.builds.editor_dirty;
        let error = self.controller.builds.error.clone();
        let status = self.controller.builds.status.clone();
        let fetching = self.controller.builds.fetching_manifests;
        let manifest_status = self.controller.builds.manifest_status.clone();
        let out_dir = self.controller.builds.depot_out_dir.clone();
        let live_path = self
            .controller
            .core
            .vault()
            .live_path(app_id)
            .or_else(|| self.controller.game_lua_path(app_id));
        let weak = cx.entity().downgrade();

        struct DepotRow {
            id: i64,
            name: String,
            system: String,
            manifest: String,
            version: &'static str,
            size: i64,
        }
        let mut rows: Vec<DepotRow> = Vec::new();
        let entry_map: HashMap<i64, lua::LuaEntry> = contents
            .as_ref()
            .map(|c| {
                c.entries
                    .iter()
                    .chain(c.disabled_entries.iter())
                    .map(|e| (e.id, e.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let base_app_id = contents.as_ref().map(|c| c.base_app_id).unwrap_or(app_id);
        let disabled_ids: std::collections::HashSet<i64> = contents
            .as_ref()
            .map(|c| c.disabled_entries.iter().map(|e| e.id).collect())
            .unwrap_or_default();
        if let Some(info) = depot_info.as_ref() {
            let mut base_named = false;
            for d in &info.depots {
                let entry = entry_map.get(&d.id);
                let version = if disabled_ids.contains(&d.id) {
                    "Skip"
                } else if entry.and_then(|e| e.manifest_id.as_ref()).is_some() {
                    "Pinned"
                } else {
                    "Latest"
                };
                let manifest = entry
                    .and_then(|e| e.manifest_id.clone())
                    .or_else(|| d.public_manifest_id.clone())
                    .unwrap_or_else(|| "None".into());
                let system = match (&d.os, &d.language) {
                    (Some(os), Some(lang)) => format!("{} · {}", pretty_os(os), lang),
                    (Some(os), None) => pretty_os(os),
                    (None, Some(lang)) => lang.clone(),
                    _ => "Any".into(),
                };
                let name = if !base_named && d.dlc_app_id.is_none() && !d.is_shared {
                    base_named = true;
                    "Base game".to_string()
                } else if let Some(dlc) = d.dlc_app_id {
                    self.controller
                        .core
                        .app_list
                        .get_name(dlc)
                        .or_else(|| {
                            self.controller
                                .core
                                .app_info
                                .get_cached(dlc)
                                .map(|i| i.name)
                        })
                        .or_else(|| entry.and_then(|e| e.comment.clone()))
                        .unwrap_or_else(|| format!("DLC {dlc}"))
                } else if d.is_shared {
                    entry
                        .and_then(|e| e.comment.clone())
                        .unwrap_or_else(|| format!("Shared depot {}", d.id))
                } else if d.id == base_app_id {
                    "Base game".to_string()
                } else {
                    entry
                        .and_then(|e| e.comment.clone())
                        .unwrap_or_else(|| format!("Depot {}", d.id))
                };
                rows.push(DepotRow {
                    id: d.id,
                    name,
                    system,
                    manifest,
                    version,
                    size: d.size,
                });
            }
            if let Some(c) = contents.as_ref() {
                for e in c.entries.iter().chain(c.disabled_entries.iter()) {
                    if e.id != base_app_id
                        && !info.depots.iter().any(|d| d.id == e.id)
                        && e.has_key()
                    {
                        let version = if c.disabled_entries.iter().any(|d| d.id == e.id) {
                            "Skip"
                        } else if e.manifest_id.is_some() {
                            "Pinned"
                        } else {
                            "Latest"
                        };
                        rows.push(DepotRow {
                            id: e.id,
                            name: e
                                .comment
                                .clone()
                                .unwrap_or_else(|| format!("Depot {}", e.id)),
                            system: "Any".into(),
                            manifest: e
                                .manifest_id
                                .clone()
                                .or_else(|| e.commented_manifest_id.clone())
                                .unwrap_or_else(|| "None".into()),
                            version,
                            size: e.size_on_disk.unwrap_or(0),
                        });
                    }
                }
            }
        } else if let Some(c) = contents.as_ref() {
            let mut base_named = false;
            for e in c.entries.iter().chain(c.disabled_entries.iter()) {
                let version = if c.disabled_entries.iter().any(|d| d.id == e.id) {
                    "Skip"
                } else if e.manifest_id.is_some() {
                    "Pinned"
                } else {
                    "Latest"
                };
                let name = if !base_named && e.has_key() {
                    base_named = true;
                    if e.id == base_app_id {
                        "Base game".to_string()
                    } else {
                        "Base game".to_string()
                    }
                } else {
                    e.comment
                        .clone()
                        .unwrap_or_else(|| format!("Depot {}", e.id))
                };
                rows.push(DepotRow {
                    id: e.id,
                    name,
                    system: "Any".into(),
                    manifest: e
                        .manifest_id
                        .clone()
                        .or_else(|| e.commented_manifest_id.clone())
                        .unwrap_or_else(|| "None".into()),
                    version,
                    size: e.size_on_disk.unwrap_or(0),
                });
            }
        }
        let selected_count = rows
            .iter()
            .filter(|r| selected_depots.contains(&r.id))
            .count();
        let selected_size: i64 = rows
            .iter()
            .filter(|r| selected_depots.contains(&r.id))
            .map(|r| r.size)
            .sum();

        // Header row with preset controls
        let preset_label = variants_label(&variants, selected_variant.as_deref());
        let weak_preset = weak.clone();
        let variants_menu = variants.clone();
        let selected_for_menu = selected_variant.clone();
        let preset_dd = dropdown(
            "depots-preset",
            preset_label,
            36.,
            !variants.is_empty(),
            move |menu, _, _| {
                let mut menu = menu;
                if variants_menu.is_empty() {
                    return menu.item(PopupMenuItem::new("No saved presets").disabled(true));
                }
                for v in &variants_menu {
                    let hash = v.hash.clone();
                    let label = v.display_label();
                    let selected = selected_for_menu.as_deref() == Some(v.hash.as_str());
                    let weak_item = weak_preset.clone();
                    menu = menu.item(menu_choice(label, selected, move |_, _, cx| {
                        let hash = hash.clone();
                        weak_item
                            .update(cx, |this, cx| {
                                this.controller.builds_select_variant(Some(hash));
                                cx.notify();
                            })
                            .ok();
                    }));
                }
                menu
            },
        );
        // Preset manage menu (rename/delete) attached to a small ellipsis-like label
        let weak_mgr = weak.clone();
        let has_selected_variant = selected_variant.is_some();
        let selected_label_now = variants_label(&variants, selected_variant.as_deref());
        let manage_dd = dropdown(
            "depots-preset-manage",
            "Manage",
            36.,
            !variants.is_empty(),
            move |menu, _, _| {
                let mut menu = menu;
                let weak_rename = weak_mgr.clone();
                let weak_delete = weak_mgr.clone();
                let rename_label = selected_label_now.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new("Rename selected…")
                            .disabled(!has_selected_variant)
                            .on_click(move |_, _, cx| {
                                let label = rename_label.clone();
                                weak_rename
                                    .update(cx, |this, cx| {
                                        this.controller.builds.preset_label = label.clone();
                                        this.rename_preset_open = true;
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    )
                    .item(
                        PopupMenuItem::new("Delete selected")
                            .disabled(!has_selected_variant)
                            .on_click(move |_, _, cx| {
                                weak_delete
                                    .update(cx, |this, cx| {
                                        this.controller.builds_delete_selected();
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    );
                menu
            },
        );

        let mut header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .pb(px(16.))
            .child(div().flex_1().min_w(px(200.)).child(heading("Depots")))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Preset"),
            )
            .child(preset_dd)
            .child(manage_dd)
            .child(
                button_sm("depots-save-preset", ButtonKind::Outline, "Save as preset").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.controller.builds.preset_label.clear();
                        this.save_preset_open = true;
                        cx.notify();
                    }),
                ),
            )
            .child(
                button_sm_enabled(
                    "depots-apply-preset",
                    ButtonKind::Outline,
                    "Apply preset",
                    selected_variant.is_some(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controller.builds_apply_selected();
                    cx.notify();
                })),
            );

        if let Some(err) = error.clone() {
            header = header.child(div().w_full().child(error_banner(err)));
        }
        if let Some(st) = status.clone() {
            header = header.child(div().w_full().child(success_banner(st)));
        }
        if depot_loading && depot_info.is_none() {
            header = header.child(
                div()
                    .w_full()
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("Loading depot metadata…"),
            );
        }

        // Table
        let mut table = div()
            .id("depots-table")
            .flex()
            .flex_col()
            .max_h(px(230.))
            .overflow_y_scroll();
        table = table.child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(32.))
                .flex_none()
                .text_size(px(12.))
                .text_color(theme::text_muted())
                .child(div().w(px(18.)).flex_none())
                .child(div().flex_1().min_w(px(180.)).child("Depot"))
                .child(div().w(px(110.)).child("System"))
                .child(div().w(px(160.)).child("Manifest"))
                .child(div().w(px(100.)).child("Version"))
                .child(div().w(px(80.)).text_right().child("Size")),
        );
        if rows.is_empty() {
            table = table.child(
                div()
                    .py(px(16.))
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child(if depot_loading {
                        "Loading depot metadata…"
                    } else {
                        "No depot metadata available. You can still edit the lua file below."
                    }),
            );
        }
        let sizes_for_rows = rows.iter().map(|r| (r.id, r.size)).collect::<Vec<_>>();
        let _ = sizes_for_rows;
        for row in rows {
            let depot_id = row.id;
            let checked = selected_depots.contains(&depot_id);
            let version = row.version;
            let weak_version = weak.clone();
            let version_dd = dropdown(
                SharedString::from(format!("depot-version-{}", depot_id)),
                version,
                28.,
                true,
                move |menu, _, _| {
                    let mut menu = menu;
                    for choice in ["Pinned", "Latest", "Skip"] {
                        let weak_choice = weak_version.clone();
                        let choice_static = choice;
                        menu =
                            menu.item(menu_choice(choice, version == choice, move |_, _, cx| {
                                weak_choice
                                    .update(cx, |this, cx| {
                                        this.controller
                                            .builds_set_depot_version(depot_id, choice_static);
                                        cx.notify();
                                    })
                                    .ok();
                            }));
                    }
                    menu
                },
            );
            table = table.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(56.))
                    .flex_none()
                    .border_b_1()
                    .border_color(theme::line_hsla())
                    .child(div().w(px(18.)).flex_none().child(checkbox_small(
                        SharedString::from(format!("depot-check-{}", depot_id)),
                        checked,
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.builds_toggle_depot_selection(depot_id);
                            cx.notify();
                        }),
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .flex_1()
                            .min_w(px(180.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_primary())
                                    .truncate()
                                    .child(row.name),
                            )
                            .child(
                                div()
                                    .font_family(theme::font_mono())
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(theme::text_muted())
                                    .child(depot_id.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .text_size(px(13.))
                            .text_color(theme::text_secondary())
                            .truncate()
                            .child(row.system),
                    )
                    .child(
                        div()
                            .w(px(160.))
                            .text_size(px(13.))
                            .text_color(theme::text_secondary())
                            .truncate()
                            .child(row.manifest),
                    )
                    .child(div().w(px(100.)).child(version_dd))
                    .child(
                        div()
                            .w(px(80.))
                            .text_size(px(13.))
                            .text_color(theme::text_secondary())
                            .text_right()
                            .child(if row.size > 0 {
                                format_size_binary(row.size)
                            } else {
                                "—".into()
                            }),
                    ),
            );
        }

        // Selection & download toolbar
        let out_input = self.bound_input_sized(
            "builds_out_dir",
            &out_dir,
            "~/Games/depots",
            36.,
            window,
            cx,
        );
        let toolbar = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .py(px(14.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(if selected_count > 0 {
                        format!(
                            "{selected_count} selected, {}",
                            if selected_size > 0 {
                                format_size_binary(selected_size)
                            } else {
                                "—".into()
                            }
                        )
                    } else {
                        "0 selected".to_string()
                    }),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_secondary())
                    .child("Save to"),
            )
            .child(div().w(px(220.)).child(out_input))
            .child(
                button_sm("depots-choose-out", ButtonKind::Outline, "Choose").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.pick_depot_out_dir(cx);
                        cx.notify();
                    }),
                ),
            )
            .child(
                button_sm("depots-open-out", ButtonKind::Ghost, "Show").on_click(cx.listener(
                    |this, _, _, _| {
                        this.controller.builds_open_out_dir();
                    },
                )),
            )
            .child(
                button_sm_enabled(
                    "depots-fetch",
                    ButtonKind::Outline,
                    "Get manifests",
                    selected_count > 0 && !fetching,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controller.fetch_selected_depot_manifests();
                    cx.notify();
                })),
            )
            .child(
                button_sm_enabled(
                    "depots-download",
                    ButtonKind::Outline,
                    "Download",
                    selected_count > 0,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controller.builds_download_selected_depots();
                    cx.notify();
                })),
            );
        let manifest_status_el = manifest_status.map(|s| {
            div()
                .flex_none()
                .pb(px(8.))
                .text_size(px(12.))
                .text_color(theme::text_muted())
                .child(s)
        });

        // Code editor + save bar
        self.sync_textarea("builds_editor", &editor_text, window, cx);
        let ta = self.textarea("builds_editor", &editor_text, 12, window, cx);
        let live_path_show = live_path.clone();
        let file_label = format!("{app_id}.lua");
        let mut code_section = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(150.))
            .pt(px(20.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(32.))
                    .mb(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(theme::W_600)
                            .text_color(theme::text_primary())
                            .child(file_label.clone()),
                    )
                    .child(settings_link(
                        "depots-show-file",
                        "Show file",
                        theme::accent(),
                        cx.listener(move |this, _, _, _| {
                            if let Some(p) = live_path_show.clone() {
                                this.controller.reveal_path(&p);
                            }
                        }),
                    )),
            )
            .child(div().flex_1().min_h_0().flex().child(code_textarea(&ta)));
        if editor_dirty {
            code_section = code_section.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mt(px(12.))
                    .p(px(10.))
                    .pl(px(18.))
                    .rounded(px(8.))
                    .bg(theme::bar_fill())
                    .border_1()
                    .border_color(theme::border_hsla())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(160.))
                            .text_size(px(13.))
                            .text_color(theme::text_primary())
                            .child(format!("{file_label} has unsaved changes")),
                    )
                    .child(
                        button_sm("depots-revert", ButtonKind::Ghost, "Revert").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.controller.reload_builds_app();
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button_sm("depots-save", ButtonKind::Primary, "Save changes").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.controller.save_builds_editor(false);
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(table)
            .child(toolbar)
            .when_some(manifest_status_el, |d, el| d.child(el))
            .child(code_section)
            .into_any_element()
    }

    fn game_tab_achievements(
        &mut self,
        app_id: i64,
        _name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let snapshot = self.controller.tools.snapshot.clone();
        let loading = self.controller.tools.stats_loading;
        let search = self.controller.tools.achievement_search.clone();
        let errors = self.controller.tools.error.clone();
        let statuses = self.controller.tools.status.clone();
        let has_changes = self.controller.tools_has_stat_changes();
        let stat_changes = self
            .controller
            .build_stats_edit()
            .map(|e| e.stats.len())
            .unwrap_or(0);
        let change_count = self.controller.tools.achievement_edits.len() + stat_changes;
        self.sync_input("tools_ach_search", &search, window, cx);
        let search_input = self.input(
            "tools_ach_search",
            &search,
            "Search achievements",
            window,
            cx,
        );
        let search_box = div()
            .w(px(240.))
            .child(search_box_sized(&search_input, false, 36.));
        let header = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .pb(px(14.))
            .child(heading("Achievements"))
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .pl(px(4.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(
                        snapshot
                            .as_ref()
                            .map(|s| {
                                let total = s.achievements.len();
                                let unlocked = s
                                    .achievements
                                    .iter()
                                    .filter(|a| {
                                        self.controller
                                            .tools
                                            .achievement_edits
                                            .get(&a.api_name)
                                            .copied()
                                            .unwrap_or(a.unlocked)
                                    })
                                    .count();
                                format!("{unlocked} of {total}")
                            })
                            .unwrap_or_default(),
                    ),
            )
            .child(search_box)
            .child(
                button_sm("ach-lock-all", ButtonKind::Ghost, "Lock all").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.controller.tools_bulk_achievements(false);
                        cx.notify();
                    },
                )),
            )
            .child(
                button_sm("ach-unlock-all", ButtonKind::Outline, "Unlock all").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.controller.tools_bulk_achievements(true);
                        cx.notify();
                    }),
                ),
            );

        let mut scroll = div()
            .id("ach-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(px(16.));
        if let Some(err) = errors {
            scroll = scroll.child(div().mb(px(8.)).child(error_banner(err)));
        }
        if let Some(st) = statuses {
            scroll = scroll.child(div().mb(px(8.)).child(success_banner(st)));
        }
        if loading && snapshot.is_none() {
            scroll = scroll.child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Loading achievement schema…"),
            );
        } else if let Some(snapshot) = snapshot {
            if snapshot.achievements.is_empty() {
                scroll = scroll.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("This game has no achievements."),
                );
            } else {
                let query = search.trim().to_lowercase();
                let mut locked: Vec<_> = Vec::new();
                let mut unlocked: Vec<_> = Vec::new();
                for a in &snapshot.achievements {
                    if !query.is_empty()
                        && !a.name.to_lowercase().contains(&query)
                        && !a.description.to_lowercase().contains(&query)
                        && !a.api_name.to_lowercase().contains(&query)
                    {
                        continue;
                    }
                    let effective = self
                        .controller
                        .tools
                        .achievement_edits
                        .get(&a.api_name)
                        .copied()
                        .unwrap_or(a.unlocked);
                    if effective {
                        unlocked.push((a.clone(), effective));
                    } else {
                        locked.push((a.clone(), effective));
                    }
                }
                let section =
                    |title: &'static str, items: Vec<(crate::gamestats::AchievementInfo, bool)>| {
                        let mut out = div().flex().flex_col();
                        if items.is_empty() {
                            return out;
                        }
                        out = out.child(
                            div()
                                .mt(px(18.))
                                .mb(px(4.))
                                .text_size(px(13.))
                                .line_height(px(20.))
                                .font_weight(theme::W_600)
                                .text_color(theme::text_primary())
                                .child(title),
                        );
                        for (a, effective) in items {
                            let original = a.unlocked;
                            let api_name = a.api_name.clone();
                            let modified = effective != original;
                            let meta_text_right = if a.protected {
                                "Protected by Steam".to_string()
                            } else if modified && effective {
                                "Will unlock".to_string()
                            } else if modified && !effective {
                                "Will lock".to_string()
                            } else if let Some(p) = &a.progress {
                                format!("{:.0} of {:.0}", p.value, p.max_val)
                            } else if a.hidden {
                                "Hidden".to_string()
                            } else {
                                String::new()
                            };
                            let meta_color = if modified {
                                theme::accent()
                            } else {
                                theme::text_muted()
                            };
                            let desc = if a.hidden && !effective {
                                "Hidden achievement".to_string()
                            } else {
                                a.description.clone()
                            };
                            let date_text = if effective && !modified {
                                a.unlocked_at
                                    .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                                    .map(|dt| dt.format("%b %-d, %Y").to_string())
                                    .unwrap_or_default()
                            } else if effective && modified {
                                "Unlocked".to_string()
                            } else {
                                String::new()
                            };
                            let right_text = if meta_text_right.is_empty() {
                                date_text
                            } else {
                                meta_text_right
                            };
                            out = out.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .h(px(52.))
                                    .border_b_1()
                                    .border_color(theme::line_hsla())
                                    .child(checkbox_small(
                                        SharedString::from(format!("ach-{}", a.api_name)),
                                        effective,
                                        a.protected,
                                        cx.listener(move |this, _, _, cx| {
                                            this.controller.tools_toggle_achievement(
                                                &api_name, original, !effective,
                                            );
                                            cx.notify();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(1.))
                                            .child(
                                                div()
                                                    .text_size(px(13.))
                                                    .line_height(px(18.))
                                                    .font_weight(theme::W_500)
                                                    .text_color(theme::text_primary())
                                                    .truncate()
                                                    .child(a.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .line_height(px(16.))
                                                    .text_color(theme::text_muted())
                                                    .truncate()
                                                    .child(desc),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(180.))
                                            .flex_none()
                                            .text_right()
                                            .text_size(px(12.))
                                            .text_color(meta_color)
                                            .truncate()
                                            .child(right_text),
                                    ),
                            );
                        }
                        out
                    };
                scroll = scroll
                    .child(section("Locked", locked))
                    .child(section("Unlocked", unlocked));
            }
        } else {
            scroll = scroll.child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Achievement data is not available yet."),
            );
        }

        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(scroll);
        if has_changes && change_count > 0 {
            root = root.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mt(px(8.))
                    .p(px(10.))
                    .pl(px(18.))
                    .rounded(px(8.))
                    .bg(theme::bar_fill())
                    .border_1()
                    .border_color(theme::border_hsla())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .text_size(px(13.))
                            .text_color(theme::text_primary())
                            .child(format!(
                                "{change_count} change{}. Steam restarts when you save.",
                                if change_count == 1 { "" } else { "s" }
                            )),
                    )
                    .child(
                        button_sm("ach-revert", ButtonKind::Ghost, "Revert").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.controller.reload_tool_snapshot(app_id);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button_sm("ach-save", ButtonKind::Primary, "Save changes").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.controller.tools_request_save_stats();
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        root.into_any_element()
    }

    fn game_tab_stats(
        &mut self,
        app_id: i64,
        _name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let snapshot = self.controller.tools.snapshot.clone();
        let loading = self.controller.tools.stats_loading;
        let search = self.controller.tools.stat_search.clone();
        let errors = self.controller.tools.error.clone();
        let statuses = self.controller.tools.status.clone();
        let has_changes = self.controller.tools_has_stat_changes();
        let stat_changes = self
            .controller
            .build_stats_edit()
            .map(|e| e.stats.len())
            .unwrap_or(0);
        let change_count = self.controller.tools.achievement_edits.len() + stat_changes;
        self.sync_input("tools_stat_search", &search, window, cx);
        let search_input = self.input("tools_stat_search", &search, "Search stats", window, cx);
        let header = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .pb(px(14.))
            .child(heading("Stats"))
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .pl(px(4.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(
                        snapshot
                            .as_ref()
                            .map(|s| format!("{} stats", s.stats.len()))
                            .unwrap_or_default(),
                    ),
            )
            .child(
                div()
                    .w(px(240.))
                    .child(search_box_sized(&search_input, false, 36.)),
            );

        let mut scroll = div()
            .id("stats-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(px(16.));
        if let Some(err) = errors {
            scroll = scroll.child(div().mb(px(8.)).child(error_banner(err)));
        }
        if let Some(st) = statuses {
            scroll = scroll.child(div().mb(px(8.)).child(success_banner(st)));
        }
        if loading && snapshot.is_none() {
            scroll = scroll.child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Loading stats…"),
            );
        } else if let Some(snapshot) = snapshot {
            if !snapshot.has_schema {
                scroll = scroll.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(theme::text_secondary())
                        .child("Steam hasn't downloaded this game's stats schema yet. Launch the game once in Steam and come back."),
                );
            } else if snapshot.stats.is_empty() {
                scroll = scroll.child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("This game has no stats to edit."),
                );
            } else {
                scroll = scroll.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .h(px(32.))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(theme::text_muted())
                        .child(div().flex_1().min_w(px(200.)).child("Stat"))
                        .child(div().w(px(180.)).child("Value"))
                        .child(div().flex_1().min_w(px(160.)).child("Notes")),
                );
                let query = search.trim().to_lowercase();
                for stat in &snapshot.stats {
                    if !query.is_empty()
                        && !stat.display_name.to_lowercase().contains(&query)
                        && !stat.api_name.to_lowercase().contains(&query)
                    {
                        continue;
                    }
                    let original = if stat.is_float {
                        format!("{}", stat.value)
                    } else {
                        format!("{}", stat.value.round() as i64)
                    };
                    let desired = self
                        .controller
                        .tools
                        .stat_inputs
                        .get(&stat.stat_id)
                        .cloned()
                        .unwrap_or_else(|| original.clone());
                    let changed = desired.trim() != original.trim();
                    let notes = if changed {
                        format!("Was {original}")
                    } else if stat.protected {
                        "Protected by Steam".to_string()
                    } else if stat.increment_only {
                        "Can only go up".to_string()
                    } else if stat.is_float {
                        "Decimal".to_string()
                    } else {
                        String::new()
                    };
                    let value_el: AnyElement = if stat.protected {
                        div()
                            .text_size(px(13.))
                            .text_color(theme::text_primary())
                            .child(original.clone())
                            .into_any_element()
                    } else {
                        let key = format!("tools_stat:{}", stat.stat_id);
                        div()
                            .w(px(180.))
                            .child(self.bound_input(&key, &desired, "", window, cx))
                            .into_any_element()
                    };
                    scroll = scroll.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .h(px(52.))
                            .border_b_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .font_weight(theme::W_500)
                                            .text_color(theme::text_primary())
                                            .truncate()
                                            .child(stat.display_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::font_mono())
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .text_color(theme::text_muted())
                                            .truncate()
                                            .child(stat.api_name.clone()),
                                    ),
                            )
                            .child(div().w(px(180.)).flex_none().child(value_el))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(160.))
                                    .text_size(px(12.))
                                    .text_color(if changed {
                                        theme::text_secondary()
                                    } else {
                                        theme::text_muted()
                                    })
                                    .truncate()
                                    .child(notes),
                            ),
                    );
                }
            }
        } else {
            scroll = scroll.child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("Stats are not available yet."),
            );
        }

        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(scroll);
        if has_changes && change_count > 0 {
            root = root.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mt(px(8.))
                    .p(px(10.))
                    .pl(px(18.))
                    .rounded(px(8.))
                    .bg(theme::bar_fill())
                    .border_1()
                    .border_color(theme::border_hsla())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .text_size(px(13.))
                            .text_color(theme::text_primary())
                            .child(format!(
                                "{change_count} change{}. Steam restarts when you save.",
                                if change_count == 1 { "" } else { "s" }
                            )),
                    )
                    .child(
                        button_sm("stats-revert", ButtonKind::Ghost, "Revert").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.controller.reload_tool_snapshot(app_id);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button_sm("stats-save", ButtonKind::Primary, "Save changes").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.controller.tools_request_save_stats();
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        root.into_any_element()
    }

    fn game_tab_launch(
        &mut self,
        app_id: i64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let loading = self.controller.tools.launch_loading;
        let launch_state = self.controller.tools.launch_state.clone();
        let launch_edit = self.controller.tools.launch_edit.clone();
        let errors = self.controller.tools.error.clone();
        let statuses = self.controller.tools.status.clone();
        let weak = cx.entity().downgrade();
        let count = launch_edit.len();
        let selected_idx = if count == 0 {
            0
        } else {
            self.launch_selected.min(count - 1)
        };
        let dirty = launch_state
            .as_ref()
            .map(|s| launch_dirty(&s.current, &launch_edit))
            .unwrap_or(false);

        let is_modded = launch_state.as_ref().map(|s| s.is_modded).unwrap_or(false);
        let mut header = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .pb(px(14.))
            .child(heading("Launch options"))
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .pl(px(4.))
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(if is_modded {
                        "Changed from the original"
                    } else {
                        ""
                    }),
            );
        if is_modded {
            header = header
                .child(
                    button_sm("launch-restore-all", ButtonKind::Ghost, "Restore all games")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.controller.tools_restore_all_launch_confirm();
                            cx.notify();
                        })),
                )
                .child(
                    button_sm("launch-restore", ButtonKind::Outline, "Restore original").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.controller.tools_restore_launch_confirm();
                            cx.notify();
                        }),
                    ),
                );
        }

        let mut root = div().flex().flex_col().flex_1().min_h_0().child(header);
        if let Some(err) = errors {
            root = root.child(div().mb(px(8.)).child(error_banner(err)));
        }
        if let Some(st) = statuses {
            root = root.child(div().mb(px(8.)).child(success_banner(st)));
        }
        if loading && launch_state.is_none() {
            return root
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child("Reading Steam's app cache…"),
                )
                .into_any_element();
        }
        let Some(state) = launch_state else {
            let weak_refresh = weak.clone();
            return root
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Steam has no cached info for this game yet. Launch Steam once, then try again."),
                )
                .child(
                    div().mt(px(12.)).flex().child(
                        button_sm("launch-refresh", ButtonKind::Outline, "Refresh").on_click(
                            move |_, _, cx| {
                                weak_refresh
                                    .update(cx, |this, cx| {
                                        this.controller.reload_tool_launch(app_id);
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        ),
                    ),
                )
                .into_any_element();
        };

        // Left list
        let mut left_list = div()
            .id("launch-options-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if launch_edit.is_empty() {
            left_list = left_list.child(
                div()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child("No launch options for this game."),
            );
        }
        for (i, opt) in launch_edit.iter().enumerate() {
            let active = i == selected_idx;
            let title = launch_title(name, opt);
            let subtitle = if i == 0 || opt.kind.eq_ignore_ascii_case("default") {
                "Default".to_string()
            } else {
                "Added by you".to_string()
            };
            left_list = left_list.child(
                div()
                    .id(SharedString::from(format!("launch-opt-{}", i)))
                    .flex()
                    .flex_none()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(12.))
                    .py(px(10.))
                    .mb(px(4.))
                    .rounded(px(theme::R_SM))
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme::bar_fill()))
                    .when(!active, |d| d.hover(|s| s.bg(theme::nav_hover())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.launch_selected = i;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .font_weight(theme::W_500)
                            .text_color(theme::text_primary())
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(theme::text_muted())
                            .child(subtitle),
                    ),
            );
        }
        let left = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(300.))
            .min_h_0()
            .child(left_list)
            .child(div().flex_none().flex().pt(px(4.)).child(
                button_sm("launch-add", ButtonKind::Ghost, "Add option").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.controller.tools_add_launch_option();
                        this.launch_selected =
                            this.controller.tools.launch_edit.len().saturating_sub(1);
                        cx.notify();
                    },
                )),
            ));

        // Right form
        let mut right = div().flex().flex_col().flex_1().min_w_0().max_w(px(760.));
        if let Some(opt) = launch_edit.get(selected_idx).cloned() {
            let idx = selected_idx;
            let title = launch_title(name, &opt);
            let len = launch_edit.len();
            right = right.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .h(px(36.))
                    .mb(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(theme::W_600)
                            .text_color(theme::text_primary())
                            .truncate()
                            .child(title),
                    )
                    .child(icon_flat(
                        "launch-up",
                        Icon::ArrowUp,
                        false,
                        idx > 0,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.tools_move_launch_option(idx, true);
                            this.launch_selected = idx.saturating_sub(1);
                            cx.notify();
                        }),
                    ))
                    .child(icon_flat(
                        "launch-down",
                        Icon::ArrowDown,
                        false,
                        idx + 1 < len,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.tools_move_launch_option(idx, false);
                            this.launch_selected = (idx + 1).min(len.saturating_sub(1));
                            cx.notify();
                        }),
                    ))
                    .child(icon_flat(
                        "launch-delete",
                        Icon::Trash,
                        false,
                        len > 1,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.tools_delete_launch_option(idx);
                            if this.launch_selected >= this.controller.tools.launch_edit.len() {
                                this.launch_selected =
                                    this.controller.tools.launch_edit.len().saturating_sub(1);
                            }
                            cx.notify();
                        }),
                    )),
            );
            let field_row = |label: &'static str, control: AnyElement| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .min_h(px(56.))
                    .border_b_1()
                    .border_color(theme::line_hsla())
                    .child(
                        div()
                            .w(px(160.))
                            .flex_none()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(theme::text_primary())
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().child(control))
            };
            let key = |field: &str| format!("launch:{}:{}", idx, field);
            let mut form = div()
                .id("launch-form-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb(px(8.));
            form = form
                .child(field_row(
                    "Name",
                    self.bound_input_sized(
                        &key("description"),
                        &opt.description,
                        "Play game",
                        36.,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ))
                .child(field_row(
                    "Executable",
                    self.bound_input_sized(
                        &key("executable"),
                        &opt.executable,
                        "game.exe",
                        36.,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ))
                .child(field_row(
                    "Arguments",
                    self.bound_input_sized(
                        &key("arguments"),
                        &opt.arguments,
                        "-windowed",
                        36.,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ))
                .child(field_row(
                    "Working folder",
                    self.bound_input_sized(
                        &key("working_dir"),
                        &opt.working_dir,
                        "Same as the game folder",
                        36.,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ));
            let (win_checked, linux_checked) = parse_os_list(&opt.os_list);
            form = form.child(field_row(
                "Systems",
                div()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(checkbox_small(
                                SharedString::from(format!("launch-win-{}", idx)),
                                win_checked,
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.controller.tools_toggle_launch_os(idx, "windows");
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme::text_secondary())
                                    .child("Windows"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(checkbox_small(
                                SharedString::from(format!("launch-linux-{}", idx)),
                                linux_checked,
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.controller.tools_toggle_launch_os(idx, "linux");
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme::text_secondary())
                                    .child("Linux"),
                            ),
                    )
                    .into_any_element(),
            ));
            let arch_label = match opt.os_arch.trim() {
                "64" => "64-bit",
                "32" => "32-bit",
                _ => "Any",
            };
            let weak_arch = weak.clone();
            let arch_dd = dropdown(
                SharedString::from(format!("launch-arch-{}", idx)),
                arch_label,
                36.,
                true,
                move |menu, _, _| {
                    let mut menu = menu;
                    for (label, val) in [("64-bit", "64"), ("32-bit", "32"), ("Any", "")] {
                        let weak_c = weak_arch.clone();
                        menu =
                            menu.item(menu_choice(label, arch_label == label, move |_, _, cx| {
                                weak_c
                                    .update(cx, |this, cx| {
                                        this.controller.tools_set_launch_arch(idx, val);
                                        cx.notify();
                                    })
                                    .ok();
                            }));
                    }
                    menu
                },
            );
            form = form
                .child(field_row(
                    "Architecture",
                    div().w(px(140.)).child(arch_dd).into_any_element(),
                ))
                .child(field_row(
                    "Beta branch",
                    self.bound_input_sized(
                        &key("beta_key"),
                        &opt.beta_key,
                        "Any branch",
                        36.,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ))
                .child(field_row(
                    "Needs DLC",
                    self.bound_input_sized(
                        &key("owns_dlc"),
                        &opt.owns_dlc,
                        "App ID, or leave empty",
                        36.,
                        window,
                        cx,
                    )
                    .into_any_element(),
                ));
            right = right.child(form);
        }

        let content = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(32.))
            .pt(px(4.))
            .child(left)
            .child(right);
        root = root.child(content);
        let _ = state;
        if dirty {
            root = root.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mt(px(8.))
                    .p(px(10.))
                    .pl(px(18.))
                    .rounded(px(8.))
                    .bg(theme::bar_fill())
                    .border_1()
                    .border_color(theme::border_hsla())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(200.))
                            .text_size(px(13.))
                            .text_color(theme::text_primary())
                            .child("1 change not saved"),
                    )
                    .child(
                        button_sm("launch-revert", ButtonKind::Ghost, "Revert").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.controller.reload_tool_launch(app_id);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button_sm("launch-save", ButtonKind::Primary, "Save and apply").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.controller.tools_save_launch_options();
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        root.into_any_element()
    }

    fn game_tab_fixes(&mut self, app_id: i64, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .pt(px(10.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .pb(px(14.))
                    .child(heading("Fixes"))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .text_color(theme::text_muted())
                            .child(format!("App {app_id} · {name}")),
                    ),
            );
        root = root.child(
            div()
                .id("game-fixes-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb(px(16.))
                .child(self.fixes_detail_panel(app_id, name, cx)),
        );
        root.into_any_element()
    }
}

fn variants_label(variants: &[crate::models::LuaVariant], selected_hash: Option<&str>) -> String {
    if let Some(hash) = selected_hash {
        if let Some(v) = variants.iter().find(|v| v.hash == hash) {
            return v.display_label();
        }
    }
    if let Some(v) = variants.first() {
        return v.display_label();
    }
    "Default".into()
}
