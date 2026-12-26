use gpui_kit::prelude::*;
use gpui_kit::*;

use super::super::widgets::*;
use super::super::{theme, AppView};
use crate::controller::format_bytes;

fn static_toggle(on: bool) -> Div {
    div()
        .relative()
        .flex_none()
        .w(px(theme::TOGGLE_W))
        .h(px(theme::TOGGLE_H))
        .rounded(px(theme::TOGGLE_H / 2.))
        .bg(if on {
            theme::accent()
        } else {
            theme::toggle_off()
        })
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(if on {
                    theme::TOGGLE_W - theme::TOGGLE_KNOB - 3.
                } else {
                    3.
                }))
                .size(px(theme::TOGGLE_KNOB))
                .rounded_full()
                .bg(if on {
                    theme::toggle_knob_on()
                } else {
                    theme::toggle_knob_off()
                }),
        )
}

impl AppView {
    pub fn page_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let auto_update = self.controller.core.settings.auto_update_apps();
        let tint = self.controller.core.settings.window_tint();
        let donate = self.controller.core.settings.donate_keys();
        let fast_fetch = self.controller.core.settings.fast_fetch();
        let dns = self.controller.core.settings.dns_mode();
        let github_input_value = self.controller.settings.github_token_input.clone();
        let github_status = self.controller.settings.github_status.clone();
        let github_error = self.controller.settings.github_error.clone();
        let github_saved = self.controller.core.settings.github_token().is_some();
        let ryuu_input_value = self.controller.settings.ryuu_key_input.clone();
        let ryuu_status = self.controller.settings.ryuu_status.clone();
        let ryuu_error = self.controller.settings.ryuu_error.clone();
        let ryuu_saved = self.controller.core.settings.ryuu_api_key().is_some();
        let depotbox_input_value = self.controller.settings.depotbox_key_input.clone();
        let depotbox_status = self.controller.settings.depotbox_status.clone();
        let depotbox_error = self.controller.settings.depotbox_error.clone();
        let depotbox_saved = self.controller.core.settings.depotbox_api_key().is_some();
        let steamtools_input_value = self.controller.settings.steamtools_token_input.clone();
        let steamtools_status = self.controller.settings.steamtools_status.clone();
        let steamtools_error = self.controller.settings.steamtools_error.clone();
        let steamtools_saved = self.controller.core.settings.steamtools_token().is_some();
        let update_status = self.controller.settings.update_status.clone();
        let cache_bytes = self.controller.cache_size_bytes();
        let cache_loc = self.controller.cache_location();
        let weak = cx.entity().downgrade();

        let dns_label = match dns.as_str() {
            "Always" => "Always use Cloudflare",
            "Never" => "System DNS only",
            _ => "Automatic",
        };
        let weak_dns = weak.clone();
        let dns_dd = dropdown("settings-dns", dns_label, 32., true, move |menu, _, _| {
            let mut menu = menu;
            for (label, value) in [
                ("Automatic", "Auto"),
                ("Always use Cloudflare", "Always"),
                ("System DNS only", "Never"),
            ] {
                let weak_c = weak_dns.clone();
                menu = menu.item(menu_choice(label, dns_label == label, move |_, _, cx| {
                    let value = value.to_string();
                    weak_c
                        .update(cx, |this, cx| {
                            this.controller.set_dns_mode(&value);
                            cx.notify();
                        })
                        .ok();
                }));
            }
            menu
        });

        let github_input = self.bound_input(
            "settings_github",
            &github_input_value,
            "Paste a GitHub token (ghp_… or github_pat_…)",
            window,
            cx,
        );
        let ryuu_input = self.bound_input(
            "settings_ryuu",
            &ryuu_input_value,
            "Paste a Ryuu API key",
            window,
            cx,
        );
        let depotbox_input = self.bound_input(
            "settings_depotbox",
            &depotbox_input_value,
            "Paste a DepotBox API key (dpb_live_…)",
            window,
            cx,
        );
        let steamtools_input = self.bound_input(
            "settings_steamtools",
            &steamtools_input_value,
            "Paste a SteamTools session token",
            window,
            cx,
        );

        let session = std::env::var("XDG_SESSION_TYPE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| {
                let mut chars = s.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => s,
                }
            })
            .unwrap_or_else(|| "Linux".into());

        let inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(720.))
            .mx_auto()
            .pt(px(20.))
            .child(heading("Settings"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(32.))
                    .child(section_title("General"))
                    .child(switch_row(
                        "settings-auto-update",
                        "Keep games updated automatically",
                        Some("Install without pinning a version so Steam keeps games updated. Turn off to lock games to the downloaded version."),
                        auto_update,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.set_auto_update_apps(!auto_update);
                            cx.notify();
                        }),
                    ))
                    .child(switch_row(
                        "settings-tint",
                        "Tint the window with game art",
                        Some("Uses the artwork of the game you have selected"),
                        tint,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.set_window_tint(!tint);
                            cx.notify();
                        }),
                    ))
                    .child(switch_row(
                        "settings-donate",
                        "Donate decryption keys",
                        Some("Share spare Steam depot decryption keys to grow the community pool. Only validated keys are sent, never account info."),
                        donate,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.set_donate_keys(!donate);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(36.))
                    .child(section_title("Storage and network"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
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
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .line_height(px(20.))
                                            .text_color(theme::text_primary())
                                            .child("Keep game details offline"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .text_color(theme::text_muted())
                                            .child("Cover art, depots and store details are always saved on this computer"),
                                    ),
                            )
                            .child(static_toggle(true)),
                    )
                    .child(switch_row(
                        "settings-fast-fetch",
                        "FastFetch",
                        Some("Automatically download from the first available source."),
                        fast_fetch,
                        cx.listener(move |this, _, _, cx| {
                            this.controller.set_fast_fetch(!fast_fetch);
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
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
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .line_height(px(20.))
                                            .text_color(theme::text_primary())
                                            .child("Cache"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .text_color(theme::text_muted())
                                            .child(format!(
                                                "{} in {}",
                                                format_bytes(cache_bytes as i64),
                                                cache_loc
                                            )),
                                    ),
                            )
                            .child(
                                button_sm(
                                    "settings-cache-clear",
                                    ButtonKind::Outline,
                                    "Clear",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.controller.clear_metadata_cache();
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .min_h(px(60.))
                            .py(px(8.))
                            .border_t_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(240.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_primary())
                                    .child("DNS"),
                            )
                            .child(dns_dd),
                    )
                    .child(
                        div()
                            .pb(px(4.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme::text_muted())
                            .child("If your DNS provider blocks a source or GitHub, the app can look up addresses through Cloudflare (1.1.1.1) instead of your system resolver. Automatic only switches after your normal DNS fails."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(36.))
                    .child(section_title("Manifest providers"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_primary())
                                    .child("Ryuu API key"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_muted())
                                    .child("Optional. Links your generator.ryuu.lol account for tool/fix features. Public Ryuu manifest downloads work without a key."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().flex_1().min_w_0().child(ryuu_input))
                                    .child(
                                        button_sm("settings-ryuu-save", ButtonKind::Outline, "Save")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.controller.validate_ryuu_key();
                                                cx.notify();
                                            })),
                                    )
                                    .when(ryuu_saved, |d| {
                                        d.child(
                                            button_sm("settings-ryuu-clear", ButtonKind::Danger, "Clear")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.controller.clear_ryuu_key();
                                                    cx.notify();
                                                })),
                                        )
                                    }),
                            )
                            .when_some(ryuu_status, |d, s| {
                                d.child(div().text_size(px(12.)).text_color(theme::success()).child(s))
                            })
                            .when_some(ryuu_error, |d, e| d.child(error_banner(e))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_primary())
                                    .child("DepotBox API key"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_muted())
                                    .child("Enables DepotBox direct manifest/Lua downloads. Get a key at depotbox.lol/pricing."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().flex_1().min_w_0().child(depotbox_input))
                                    .child(
                                        button_sm("settings-depotbox-save", ButtonKind::Outline, "Save")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.controller.validate_depotbox_key();
                                                cx.notify();
                                            })),
                                    )
                                    .when(depotbox_saved, |d| {
                                        d.child(
                                            button_sm("settings-depotbox-clear", ButtonKind::Danger, "Clear")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.controller.clear_depotbox_key();
                                                    cx.notify();
                                                })),
                                        )
                                    })
                                    .child(
                                        button_sm("settings-depotbox-get", ButtonKind::Ghost, "Get key")
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.controller.open_url("https://depotbox.lol/pricing");
                                            })),
                                    ),
                            )
                            .when_some(depotbox_status, |d, s| {
                                d.child(div().text_size(px(12.)).text_color(theme::success()).child(s))
                            })
                            .when_some(depotbox_error, |d, e| d.child(error_banner(e))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_primary())
                                    .child("SteamTools / Manilua session"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_muted())
                                    .child("Unlocks the SteamTools API and LuaVault sources through manilua.steamtools.app. Run `vigilante-launcher providers steamtools-pair` for a Discord login code, or paste an existing session token."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().flex_1().min_w_0().child(steamtools_input))
                                    .child(
                                        button_sm("settings-steamtools-save", ButtonKind::Outline, "Save")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.controller.validate_steamtools_token();
                                                cx.notify();
                                            })),
                                    )
                                    .when(steamtools_saved, |d| {
                                        d.child(
                                            button_sm("settings-steamtools-clear", ButtonKind::Danger, "Clear")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.controller.clear_steamtools_token();
                                                    cx.notify();
                                                })),
                                        )
                                    })
                                    .child(
                                        button_sm("settings-steamtools-open", ButtonKind::Ghost, "Open login")
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.controller.open_url("https://manilua.steamtools.app");
                                            })),
                                    ),
                            )
                            .when_some(steamtools_status, |d, s| {
                                d.child(div().text_size(px(12.)).text_color(theme::success()).child(s))
                            })
                            .when_some(steamtools_error, |d, e| d.child(error_banner(e))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(36.))
                    .child(section_title("GitHub"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(theme::line_hsla())
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(theme::text_primary())
                                    .child("GitHub API token"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_muted())
                                    .child("Optional. Used only for api.github.com requests (release checks, releases and private repositories). Raises the limit from 60 to 5,000 requests/hour. GITHUB_TOKEN / GH_TOKEN and the gh CLI are also supported."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().flex_1().min_w_0().child(github_input))
                                    .child(
                                        button_sm("settings-github-save", ButtonKind::Outline, "Save")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.controller.validate_github_token();
                                                cx.notify();
                                            })),
                                    )
                                    .when(github_saved, |d| {
                                        d.child(
                                            button_sm("settings-github-clear", ButtonKind::Danger, "Clear")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.controller.clear_github_token();
                                                    cx.notify();
                                                })),
                                        )
                                    })
                                    .child(
                                        button_sm("settings-github-get", ButtonKind::Ghost, "Get token")
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.controller.open_url(crate::config::GITHUB_TOKEN_URL);
                                            })),
                                    ),
                            )
                            .when_some(github_status, |d, s| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme::success())
                                        .child(s),
                                )
                            })
                            .when_some(github_error, |d, e| d.child(error_banner(e))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt(px(36.))
                    .child(section_title("About"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.))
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
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .line_height(px(20.))
                                            .text_color(theme::text_primary())
                                            .child(format!(
                                                "Vigilante Launcher {}",
                                                crate::config::APP_VERSION
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .text_color(theme::text_muted())
                                            .child(if session.eq_ignore_ascii_case("linux") {
                                                "gpui-kit 0.7.1 on Linux".to_string()
                                            } else {
                                                format!("gpui-kit 0.7.1 on Linux, {session}")
                                            }),
                                    ),
                            )
                            .child(
                                button_sm(
                                    "settings-updates",
                                    ButtonKind::Outline,
                                    "Check for updates",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.controller.check_for_updates();
                                    cx.notify();
                                })),
                            ),
                    )
                    .when_some(update_status, |d, s| {
                        d.child(
                            div()
                                .py(px(6.))
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child(s),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.))
                            .pt(px(8.))
                            .child(
                                button_sm("about-github", ButtonKind::Ghost, "Repository")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.controller
                                            .open_url(crate::config::GITHUB_REPO_URL);
                                    })),
                            )
                            .child(
                                button_sm("about-issues", ButtonKind::Ghost, "Issues")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.controller.open_url(&format!(
                                            "{}/issues",
                                            crate::config::GITHUB_REPO_URL
                                        ));
                                    })),
                            )
                            .child(
                                button_sm("about-releases", ButtonKind::Ghost, "Releases")
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.controller.open_url(&format!(
                                            "{}/releases",
                                            crate::config::GITHUB_REPO_URL
                                        ));
                                    })),
                            ),
                    ),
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
                    .id("settings-scroll")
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
