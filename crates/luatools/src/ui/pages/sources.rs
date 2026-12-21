use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::icons::Icon;
use super::super::widgets::*;
use super::super::{theme, AppView};
use crate::freebooter;
use crate::steam::LoaderHint;

fn row(title: impl Into<SharedString>, detail: String, right: AnyElement) -> Div {
    let title: SharedString = title.into();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .min_h(px(68.))
        .py(px(8.))
        .border_t_1()
        .border_color(theme::line_hsla())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_1()
                .min_w(px(260.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(theme::W_500)
                        .text_color(theme::text_primary())
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(theme::text_muted())
                        .child(detail),
                ),
        )
        .child(div().flex().items_center().gap(px(4.)).child(right))
}

impl AppView {
    pub fn page_sources(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let signed_in = self.controller.auth.is_signed_in;
        let display = self
            .controller
            .auth
            .display_name
            .clone()
            .or_else(|| self.controller.auth.email.clone())
            .unwrap_or_else(|| "your account".into());
        let bot = self.controller.auth.is_bot_provisioned;
        let usage = self.controller.usage;
        let supporter = self.controller.supporter;
        let hubcap_saved = self.controller.core.settings.hubcap_api_key().is_some();
        let hubcap_status = self.controller.settings.hubcap_status.clone();
        let extra = self.controller.core.settings.extra_sources();
        let steam_found = self.controller.steam_found;
        let steam_path = self.controller.steam_path.clone().unwrap_or_default();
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
        let loader = self.controller.mode.loader;
        let sf = self.controller.mode.sf_status.clone();
        let busy = self.controller.mode.busy;
        let mode_error = self.controller.mode.error.clone();
        let entries = freebooter::read_entries();
        let config_path = freebooter::config_path();
        let log_path = freebooter::log_path();
        let data_dir = freebooter::data_dir();
        let lua_dir = freebooter::lua_dir();
        let cloud = freebooter::cloud_endpoint();
        let weak = cx.entity().downgrade();

        let lua_subtitle = if signed_in {
            let mut s = format!("Connected as {display}");
            if bot {
                s.push_str(" (temporary Discord account)");
            }
            if let Some(u) = usage {
                if supporter {
                    s.push_str(&format!(". {} downloads used today, unlimited.", u.used));
                } else {
                    s.push_str(&format!(
                        ". {} of {} downloads used today.",
                        u.used, u.limit
                    ));
                }
            } else {
                s.push('.');
            }
            s
        } else {
            "Not connected".into()
        };
        let lua_actions: AnyElement = if signed_in {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    button_sm("src-signout", ButtonKind::Ghost, "Disconnect").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.controller.sign_out();
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    button_sm("src-refresh-lua", ButtonKind::Outline, "Refresh").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.controller.refresh_luatools_status();
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element()
        } else {
            button_sm("src-connect", ButtonKind::Outline, "Connect")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controller.open_sign_in(None);
                    cx.notify();
                }))
                .into_any_element()
        };
        let hubcap_subtitle = if hubcap_saved {
            match hubcap_status {
                Some(s) => format!("Connected · {s}"),
                None => "Connected · personal API key saved.".into(),
            }
        } else {
            "Community manifests. Needs an API key.".into()
        };
        let mut hubcap_actions = div().flex().items_center().gap(px(4.));
        if hubcap_saved {
            hubcap_actions = hubcap_actions.child(
                button_sm("hubcap-refresh", ButtonKind::Ghost, "Refresh").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.controller.refresh_hubcap_stats();
                        cx.notify();
                    },
                )),
            );
        } else {
            hubcap_actions = hubcap_actions.child(
                button_sm("hubcap-get", ButtonKind::Ghost, "Get a key").on_click(cx.listener(
                    |this, _, _, _| {
                        this.controller.open_url("https://hubcapmanifest.com");
                    },
                )),
            );
        }
        hubcap_actions = hubcap_actions.child(
            button_sm(
                "hubcap-open",
                ButtonKind::Outline,
                if hubcap_saved {
                    "Change key"
                } else {
                    "Enter key"
                },
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.hubcap_modal_open = true;
                cx.notify();
            })),
        );
        let hubcap_actions = hubcap_actions.into_any_element();

        let mut where_rows = div()
            .flex()
            .flex_col()
            .child(row("LuaTools", lua_subtitle, lua_actions))
            .child(row("Hubcap", hubcap_subtitle, hubcap_actions));
        for (i, src) in extra.iter().enumerate() {
            let mut right = div().flex().items_center().gap(px(4.));
            if let Some(url) = src.discord_url.clone() {
                right = right.child(
                    button_sm("extra-discord", ButtonKind::Ghost, "Discord").on_click(cx.listener(
                        move |this, _, _, _| {
                            this.controller.open_url(&url);
                        },
                    )),
                );
            }
            right = right.child(
                button_sm("extra-remove", ButtonKind::Ghost, "Remove").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.controller.remove_extra_source(i);
                        cx.notify();
                    },
                )),
            );
            where_rows = where_rows.child(row(
                src.name.clone(),
                format!("{} · {}", src.id, src.url_template),
                right.into_any_element(),
            ));
        }

        let sf_hint = if loader == LoaderHint::SteamFreebooter || sf.installed {
            "detected"
        } else {
            "not loaded"
        };
        let loader_field = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(px(18.))
            .border_t_1()
            .border_color(theme::line_hsla())
            .child(
                div()
                    .pb(px(4.))
                    .text_size(px(14.))
                    .font_weight(theme::W_500)
                    .text_color(theme::text_primary())
                    .child("Loader"),
            )
            .child(
                div()
                    .pb(px(10.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(theme::text_muted())
                    .child(
                        "steam-freebooter is the native Linux loader used by Vigilante Launcher.",
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .min_h(px(32.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(16.))
                            .rounded_full()
                            .border_1()
                            .border_color(theme::accent())
                            .child(div().size(px(8.)).rounded_full().bg(theme::accent())),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(theme::text_primary())
                            .child("steam-freebooter"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child(sf_hint),
                    ),
            );

        // Loader details
        let mut status_line = if busy {
            "Working…".to_string()
        } else if sf.managed {
            format!(
                "Installed {} · SteamRT3 steamrt64/steam injection enabled",
                sf.version
                    .clone()
                    .unwrap_or_else(|| "bundled 64-bit runtime".into())
            )
        } else if sf.dev_layout {
            let base = if sf.has_injector_64 {
                "Dev build installed (managed from its source tree)"
            } else {
                "Dev build lacks the 64-bit injector required by current SteamRT3 — update freebooter-core and reinstall"
            };
            format!(
                "{base}{}",
                sf.latest
                    .as_ref()
                    .map(|l| format!(" · latest public: {l}"))
                    .unwrap_or_default()
            )
        } else if sf.offline {
            "Installed · update check offline".to_string()
        } else if sf.update_available {
            format!(
                "Installed {} · update available: {}",
                sf.version.clone().unwrap_or_else(|| "?".into()),
                sf.latest.clone().unwrap_or_default()
            )
        } else if sf.installed {
            format!(
                "Legacy public fallback installed {}{} · install the bundled runtime to upgrade for SteamRT3",
                sf.version
                    .clone()
                    .unwrap_or_else(|| "(no version marker)".into()),
                sf.latest
                    .as_ref()
                    .map(|l| format!(" · latest {l}"))
                    .unwrap_or_default()
            )
        } else {
            sf.latest
                .as_ref()
                .map(|l| format!("Available: {l}"))
                .unwrap_or_else(|| "Not installed".into())
        };
        if status_line.is_empty() {
            status_line = "Not installed".into();
        }
        let mut sf_controls = div().flex().flex_wrap().items_center().gap(px(6.));
        if busy {
            sf_controls = sf_controls.child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("Working…"),
            );
        } else {
            sf_controls = sf_controls.child(
                button_sm("loader-check", ButtonKind::Outline, "Check for updates").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.controller.mode.busy = false;
                        this.controller.refresh_mode_status();
                        cx.notify();
                    }),
                ),
            );
            if sf.dev_layout {
                sf_controls = sf_controls.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::text_muted())
                        .child("Bundled install disabled (dev build)"),
                );
            } else if sf.installed {
                sf_controls = sf_controls.child(
                    button_sm("loader-uninstall", ButtonKind::Danger, "Uninstall").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.controller.uninstall_steam_freebooter();
                            cx.notify();
                        }),
                    ),
                );
                let label = if sf.update_available {
                    "Update"
                } else if sf.managed {
                    "Reinstall"
                } else if freebooter::public_layout_present() {
                    "Install bundled runtime"
                } else {
                    "Reinstall"
                };
                sf_controls = sf_controls.child(
                    button_sm("loader-install", ButtonKind::Primary, label).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.controller.start_steam_freebooter_install();
                            cx.notify();
                        },
                    )),
                );
            } else {
                sf_controls = sf_controls.child(
                    button_sm("loader-install", ButtonKind::Primary, "Install").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.controller.start_steam_freebooter_install();
                            cx.notify();
                        }),
                    ),
                );
            }
        }
        let mut sf_section = div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(theme::line_hsla())
            .pt(px(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(240.))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(theme::W_500)
                                            .text_color(theme::text_primary())
                                            .child("steam-freebooter"),
                                    )
                                    .when(selected_mode == "SteamFreebooter", |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::success())
                                                .child("ACTIVE"),
                                        )
                                    })
                                    .when(sf.dev_layout, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::accent())
                                                .child("DEV BUILD"),
                                        )
                                    })
                                    .when(!sf.dev_layout && sf.managed, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::accent())
                                                .child("BUNDLED RUNTIME"),
                                        )
                                    })
                                    .when(!sf.dev_layout && !sf.managed && sf.installed, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::accent())
                                                .child("DETECTED"),
                                        )
                                    })
                                    .when(!sf.installed, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::text_muted())
                                                .child("NOT INSTALLED"),
                                        )
                                    })
                                    .when(sf.installed && sf.has_injector_64, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::success())
                                                .child("64-BIT READY"),
                                        )
                                    })
                                    .when(sf.installed && !sf.has_injector_64, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.))
                                                .font_weight(theme::W_600)
                                                .text_color(theme::danger_text())
                                                .child("64-BIT MISSING"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_muted())
                                    .child(status_line),
                            ),
                    )
                    .child(sf_controls),
            );
        if let Some(err) = mode_error {
            sf_section = sf_section.child(div().mt(px(10.)).child(error_banner(err)));
        }

        // Paths
        let mut paths: Vec<(&'static str, std::path::PathBuf)> = Vec::new();
        if let Some(launcher) = &sf.launcher {
            paths.push(("Launcher", launcher.clone()));
        } else {
            paths.push(("Data dir", data_dir.clone()));
        }
        if sf.has_injector_64 {
            paths.push(("64-bit injector", freebooter::lib64_injector_path()));
        }
        if sf.has_injector_32 {
            paths.push(("32-bit injector", freebooter::lib32_injector_path()));
        }
        paths.push(("Lua folder", lua_dir.clone()));
        paths.push(("Config", config_path.clone()));
        paths.push(("Log", log_path.clone()));
        let mut path_list = div().flex().flex_col().mt(px(8.));
        for (label, path) in paths {
            let p = path.clone();
            path_list = path_list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(theme::line_hsla())
                    .child(
                        div()
                            .w(px(130.))
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(theme::font_mono())
                            .text_size(px(12.))
                            .text_color(theme::text_primary())
                            .child(path.display().to_string()),
                    )
                    .child(
                        button_sm("loader-path-open", ButtonKind::Ghost, "Open").on_click(
                            cx.listener(move |this, _, _, _| {
                                this.controller.reveal_path(&p);
                            }),
                        ),
                    ),
            );
        }
        sf_section = sf_section.child(path_list);

        // Config
        if sf.installed || config_path.exists() {
            let cfg = sf.config.clone();
            let mut cfg_card = div()
                .flex()
                .flex_col()
                .mt(px(18.))
                .pt(px(14.))
                .border_t_1()
                .border_color(theme::line_hsla())
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(theme::W_500)
                        .text_color(theme::text_primary())
                        .child("config.yaml"),
                )
                .child(
                    div()
                        .pt(px(2.))
                        .pb(px(8.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(theme::text_muted())
                        .child("Changes are written atomically; steam-freebooter hot-reloads config.yaml within a second."),
                )
                .child(switch_row(
                    "mode-family",
                    "Disable family share lock",
                    None,
                    cfg.disable_family_share_lock,
                    cx.listener(move |this, _, _, cx| {
                        this.controller
                            .set_mode_setting_bool("disable_family_share_lock", !cfg.disable_family_share_lock);
                        cx.notify();
                    }),
                ))
                .child(switch_row(
                    "mode-not-owned",
                    "Play not-owned games",
                    None,
                    cfg.play_not_owned_games,
                    cx.listener(move |this, _, _, cx| {
                        this.controller
                            .set_mode_setting_bool("play_not_owned_games", !cfg.play_not_owned_games);
                        cx.notify();
                    }),
                ))
                .child(switch_row(
                    "mode-extended",
                    "Extended logging",
                    None,
                    cfg.extended_logging,
                    cx.listener(move |this, _, _, cx| {
                        this.controller
                            .set_mode_setting_bool("extended_logging", !cfg.extended_logging);
                        cx.notify();
                    }),
                ));
            let weak_log = weak.clone();
            let levels: Vec<(u8, String)> = (1u8..=4).map(|l| (l, l.to_string())).collect();
            cfg_card = cfg_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .min_h(px(52.))
                    .border_t_1()
                    .border_color(theme::line_hsla())
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(theme::text_primary())
                            .child("Log level"),
                    )
                    .child(tabs(
                        "mode-log-level",
                        &levels,
                        cfg.log_level,
                        move |level, _, cx| {
                            weak_log
                                .update(cx, |this, cx| {
                                    this.controller.set_mode_log_level(level);
                                    cx.notify();
                                })
                                .ok();
                        },
                    )),
            );
            cfg_card = cfg_card.child(
                div()
                    .pt(px(4.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(theme::text_muted())
                    .child(format!(
                        "Hubcap key in config: {} · Ryuu key: {} · Cloud RPC: {cloud}",
                        if cfg.has_hubcap_key {
                            "synced"
                        } else {
                            "not set"
                        },
                        if cfg.has_ryuu_key { "set" } else { "not set" },
                    )),
            );
            cfg_card = cfg_card.child(divier());
            cfg_card = cfg_card.child(
                div()
                    .pt(px(10.))
                    .pb(px(6.))
                    .text_size(px(13.))
                    .font_weight(theme::W_500)
                    .text_color(theme::text_primary())
                    .child(format!(
                        "Entries ({} steam, {} non-steam)",
                        cfg.steam_entries, cfg.non_steam_entries
                    )),
            );
            if entries.is_empty() {
                cfg_card = cfg_card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::text_muted())
                        .child(
                            "No entries yet. Adding a game writes its entry here automatically.",
                        ),
                );
            } else {
                let mut list = div()
                    .id("mode-entries")
                    .flex()
                    .flex_col()
                    .max_h(px(240.))
                    .overflow_y_scroll();
                for entry in &entries {
                    let e = entry.clone();
                    let mut r = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .py(px(6.))
                        .border_t_1()
                        .border_color(theme::line_hsla())
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme::text_primary())
                                .truncate()
                                .child(format!(
                                    "{} · {}",
                                    entry
                                        .name
                                        .clone()
                                        .unwrap_or_else(|| format!("App {}", entry.id)),
                                    entry.id
                                )),
                        );
                    if entry.is_steam {
                        let e1 = e.clone();
                        let e2 = e.clone();
                        let e3 = e.clone();
                        r = r.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(flag_toggle(
                                    SharedString::from(format!("sw-{}-spacewar", e.id)),
                                    "spacewar",
                                    e.spacewar_fix,
                                    cx,
                                    move |c, v| {
                                        c.set_mode_entry_flag(e1.id, "spacewar_fix", v);
                                    },
                                ))
                                .child(flag_toggle(
                                    SharedString::from(format!("sw-{}-epic", e.id)),
                                    "epic",
                                    e.epic_fix,
                                    cx,
                                    move |c, v| {
                                        c.set_mode_entry_flag(e2.id, "epic_fix", v);
                                    },
                                ))
                                .child(flag_toggle(
                                    SharedString::from(format!("sw-{}-offline", e.id)),
                                    "offline",
                                    e.force_offline,
                                    cx,
                                    move |c, v| {
                                        c.set_mode_entry_flag(e3.id, "force_offline", v);
                                    },
                                )),
                        );
                    } else {
                        r = r.child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme::text_muted())
                                .child("NON-STEAM"),
                        );
                    }
                    list = list.child(r);
                }
                cfg_card = cfg_card.child(list);
            }
            sf_section = sf_section.child(cfg_card);
        }

        // Capabilities
        let mut caps = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .mt(px(18.))
            .pt(px(14.))
            .border_t_1()
            .border_color(theme::line_hsla())
            .child(
                div()
                    .pb(px(4.))
                    .text_size(px(13.))
                    .font_weight(theme::W_500)
                    .text_color(theme::text_primary())
                    .child("What steam-freebooter handles"),
            );
        for line in [
            "SteamStub v3 DRM removal runs automatically on startup and launch; manual removal lives on each game's Overview.",
            "Lua files are scanned live and manifest pins + keys are injected into Steam's appinfo and depot requests.",
            "Cloud saves use built-in cloud RPC interception with local storage under ~/.config/steam-freebooter/cloudsave.",
            "Tickets, offline achievements cache, automatic EOS/Steam launch hooks and provider keys are read from config.yaml.",
        ] {
            caps = caps.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(div().text_color(theme::accent()).child("•"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme::text_muted())
                            .child(line),
                    ),
            );
        }
        sf_section = sf_section.child(caps);

        let inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(720.))
            .mx_auto()
            .pt(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(heading("Sources"))
                    .child(
                        button_styled(
                            "src-add-source",
                            ButtonKind::Outline,
                            Some(Icon::Plus),
                            "Add source".into(),
                            BTN_MD,
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.add_source_modal_open = true;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(36.))
                    .child(section_title("Where files come from"))
                    .child(where_rows),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(40.))
                    .child(section_title("Steam on this computer"))
                    .child(row(
                        "Steam folder",
                        if steam_found {
                            steam_path.clone()
                        } else {
                            "Not found — choose your Steam folder.".into()
                        },
                        button_sm("src-steam-change", ButtonKind::Outline, "Change")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.steam_modal_open = true;
                                cx.notify();
                            }))
                            .into_any_element(),
                    ))
                    .child(loader_field),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(40.))
                    .child(section_title("Loader details"))
                    .child(sf_section),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme::page_bg())
            .child(div().flex_none().h(px(52.)))
            .child(
                div()
                    .id("sources-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .pb(px(48.))
                    .child(inner),
            )
            .into_any_element()
    }
}

fn divier() -> Div {
    div().h(px(1.)).w_full().bg(theme::line_color()).mt(px(10.))
}

fn flag_toggle(
    id: SharedString,
    name: &'static str,
    value: bool,
    cx: &mut Context<AppView>,
    setter: impl Fn(&mut crate::controller::Controller, bool) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(11.))
                .text_color(theme::text_muted())
                .child(name),
        )
        .child(
            toggle(id, value, false).on_click(cx.listener(move |this, _, _, cx| {
                setter(&mut this.controller, !value);
                cx.notify();
            })),
        )
}
