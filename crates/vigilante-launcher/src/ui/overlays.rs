//! Modal and toast overlays for the new design.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::widgets::*;
use super::{theme, AppView};

impl AppView {
    pub fn render_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let weak = cx.entity().downgrade();

        // Toast
        if let Some(t) = self.controller.toast.clone() {
            out.push(
                div()
                    .absolute()
                    .bottom(px(18.))
                    .right(px(18.))
                    .child(
                        div()
                            .w(px(360.))
                            .px(px(16.))
                            .py(px(12.))
                            .rounded(px(theme::R_MD))
                            .bg(theme::panel_fill())
                            .border_1()
                            .border_color(if t.error {
                                Hsla::from(theme::danger_text())
                            } else {
                                theme::border_hsla()
                            })
                            .shadow(theme::modal_shadow())
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(theme::W_600)
                                    .text_color(theme::text_primary())
                                    .child(t.title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(px(18.))
                                    .text_color(if t.error {
                                        theme::danger_text()
                                    } else {
                                        theme::text_secondary()
                                    })
                                    .child(t.body),
                            ),
                    )
                    .into_any_element(),
            );
        }

        // Onboarding
        if self.controller.onboarding_open {
            let weak_change = weak.clone();
            let weak_connect = weak.clone();
            let weak_toggle = weak.clone();
            let weak_skip = weak.clone();
            let weak_go = weak.clone();
            let rec = self.controller.onboarding_apply_recommended;
            let signed_in = self.controller.auth.is_signed_in;
            let display = self
                .controller
                .auth
                .display_name
                .clone()
                .or_else(|| self.controller.auth.email.clone())
                .unwrap_or_else(|| "Connected".into());
            let steam_path = self
                .controller
                .steam_path
                .clone()
                .unwrap_or_else(|| "Not found".into());
            let row = |title: &'static str, detail: String, right: AnyElement| {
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
                                    .font_weight(theme::W_500)
                                    .text_color(theme::text_primary())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(theme::text_muted())
                                    .child(detail),
                            ),
                    )
                    .child(right)
            };
            let body = div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Check your setup. You can change any of this later."),
                )
                .child(div().h(px(16.)))
                .child(row(
                    "Steam folder",
                    steam_path,
                    button_sm("onb-steam-change", ButtonKind::Outline, "Change")
                        .on_click(move |_, _, cx| {
                            weak_change
                                .update(cx, |this, cx| {
                                    this.steam_modal_open = true;
                                    cx.notify();
                                })
                                .ok();
                        })
                        .into_any_element(),
                ))
                .child(row(
                    "LuaTools source",
                    if signed_in {
                        format!("Connected as {display}")
                    } else {
                        "Not connected".into()
                    },
                    if signed_in {
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("Connected")
                            .into_any_element()
                    } else {
                        button_sm("onb-connect", ButtonKind::Outline, "Connect")
                            .on_click(move |_, _, cx| {
                                weak_connect
                                    .update(cx, |this, cx| {
                                        this.controller.open_sign_in(None);
                                        cx.notify();
                                    })
                                    .ok();
                            })
                            .into_any_element()
                    },
                ))
                .child(
                    div()
                        .id("onb-rec-row")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .min_h(px(68.))
                        .py(px(8.))
                        .border_t_1()
                        .border_color(theme::line_hsla())
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            weak_toggle
                                .update(cx, |this, cx| {
                                    this.controller.set_onboarding_recommended(!rec);
                                    cx.notify();
                                })
                                .ok();
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .flex_1()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(theme::W_500)
                                        .text_color(theme::text_primary())
                                        .child("Use the recommended setup"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme::text_muted())
                                        .child("steam-freebooter loader · FastFetch on"),
                                ),
                        )
                        .child(toggle("onb-rec-switch", rec, false)),
                );
            let footer = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("onb-skip", ButtonKind::Ghost, "Skip for now").on_click(
                        move |_, _, cx| {
                            weak_skip
                                .update(cx, |this, cx| {
                                    this.controller.skip_onboarding();
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button("onb-continue", ButtonKind::Primary, "Continue").on_click(
                        move |_, _, cx| {
                            weak_go
                                .update(cx, |this, cx| {
                                    this.controller.finish_onboarding();
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                );
            let weak_close = weak.clone();
            out.push(dialog_sheet(
                "onboarding".into(),
                "Welcome to Vigilante Launcher",
                500.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.controller.skip_onboarding();
                            cx.notify();
                        })
                        .ok();
                },
                false,
            ));
        }

        // Connect LuaTools / sign-in modal
        if self.controller.sign_in_open {
            let code = self.controller.sign_in_code.clone();
            let waiting = self.controller.sign_in_waiting;
            let error = self.controller.sign_in_error.clone();
            self.sync_input("sign_in_code", &code, window, cx);
            let code_input = self.input("sign_in_code", &code, "Paste your code", window, cx);
            let weak_discord = weak.clone();
            let weak_redeem = weak.clone();
            let weak_close = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Sign in with Discord, or enter a code."),
                )
                .when(waiting, |d| {
                    d.child(info_banner(
                        "Waiting for browser… complete the Discord login in your browser.",
                    ))
                })
                .child(
                    div()
                        .id("signin-discord")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .h(px(36.))
                        .rounded(px(theme::R_SM))
                        .bg(if waiting {
                            Hsla::from(theme::bar_fill())
                        } else {
                            Hsla::from(theme::accent())
                        })
                        .text_color(if waiting {
                            theme::text_muted()
                        } else {
                            theme::on_accent().into()
                        })
                        .text_size(px(14.))
                        .font_weight(theme::W_600)
                        .when(!waiting, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(theme::accent_hover()))
                                .on_click(move |_, _, cx| {
                                    weak_discord
                                        .update(cx, |this, cx| {
                                            this.controller.start_discord_sign_in();
                                            cx.notify();
                                        })
                                        .ok();
                                })
                        })
                        .child(if waiting {
                            "Waiting for Discord…"
                        } else {
                            "Continue with Discord"
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(theme::text_secondary())
                                .child("Code"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().flex_1().child(input_box(&code_input, false)))
                                .child(
                                    button_sm("signin-redeem", ButtonKind::Outline, "Redeem")
                                        .on_click(move |_, _, cx| {
                                            weak_redeem
                                                .update(cx, |this, cx| {
                                                    this.controller.submit_code();
                                                    cx.notify();
                                                })
                                                .ok();
                                        }),
                                ),
                        ),
                )
                .when_some(error, |d, err| d.child(error_banner(err)));
            let footer = div().child(
                button("signin-cancel", ButtonKind::Ghost, "Cancel").on_click(move |_, _, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.controller.close_sign_in();
                            cx.notify();
                        })
                        .ok();
                }),
            );
            let weak_close2 = weak.clone();
            out.push(dialog_sheet(
                "sign-in".into(),
                "Connect LuaTools source",
                400.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close2
                        .update(cx, |this, cx| {
                            this.controller.close_sign_in();
                            cx.notify();
                        })
                        .ok();
                },
                false,
            ));
        }

        // Hubcap key modal
        if self.hubcap_modal_open {
            let key = self.controller.settings.hubcap_key_input.clone();
            let status = self.controller.settings.hubcap_status.clone();
            let error = self.controller.settings.hubcap_error.clone();
            let saved = self.controller.core.settings.hubcap_api_key().is_some();
            self.sync_input("settings_hubcap", &key, window, cx);
            let input = self.input(
                "settings_hubcap",
                &key,
                "Paste your API key (smm_…)",
                window,
                cx,
            );
            let weak_save = weak.clone();
            let weak_clear = weak.clone();
            let weak_get = weak.clone();
            let weak_cancel = weak.clone();
            let weak_close = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Hubcap supplies community manifests with a personal API key."),
                )
                .child(input_box(&input, false))
                .when_some(status, |d, s| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::success())
                            .child(s),
                    )
                })
                .when_some(error, |d, e| d.child(error_banner(e)));
            let footer =
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .gap(px(8.))
                    .child(
                        button_sm("hubcap-modal-get", ButtonKind::Ghost, "Get a key").on_click(
                            move |_, _, cx| {
                                weak_get
                                    .update(cx, |this, _| {
                                        this.controller.open_url("https://hubcapmanifest.com");
                                    })
                                    .ok();
                            },
                        ),
                    )
                    .when(saved, |d| {
                        let weak_clear = weak_clear.clone();
                        d.child(
                            button_sm("hubcap-modal-clear", ButtonKind::Danger, "Clear key")
                                .on_click(move |_, _, cx| {
                                    weak_clear
                                        .update(cx, |this, cx| {
                                            this.controller.clear_hubcap_key();
                                            this.hubcap_modal_open = false;
                                            cx.notify();
                                        })
                                        .ok();
                                }),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        button("hubcap-modal-cancel", ButtonKind::Ghost, "Cancel").on_click(
                            move |_, _, cx| {
                                weak_cancel
                                    .update(cx, |this, cx| {
                                        this.hubcap_modal_open = false;
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        ),
                    )
                    .child(
                        button("hubcap-modal-save", ButtonKind::Primary, "Validate & save")
                            .on_click(move |_, _, cx| {
                                weak_save
                                    .update(cx, |this, cx| {
                                        this.controller.validate_hubcap_key();
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    );
            out.push(dialog_sheet(
                "hubcap".into(),
                "Hubcap API key",
                420.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.hubcap_modal_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        // Add custom source modal
        if self.add_source_modal_open {
            let id_val = self.controller.settings.extra_id.clone();
            let name_val = self.controller.settings.extra_name.clone();
            let url_val = self.controller.settings.extra_url.clone();
            let key_val = self.controller.settings.extra_key.clone();
            let discord_val = self.controller.settings.extra_discord.clone();
            let requires_key = self.controller.settings.extra_requires_key;
            let error = self.controller.settings.extra_error.clone();
            let has_extra = !self.controller.core.settings.extra_sources().is_empty();
            for (k, v) in [
                ("settings_extra_id", &id_val),
                ("settings_extra_name", &name_val),
                ("settings_extra_url", &url_val),
                ("settings_extra_key", &key_val),
                ("settings_extra_discord", &discord_val),
            ] {
                self.sync_input(k, v, window, cx);
            }
            let id_in = self.input("settings_extra_id", &id_val, "manifesthub", window, cx);
            let name_in = self.input("settings_extra_name", &name_val, "ManifestHub", window, cx);
            let url_in = self.input(
                "settings_extra_url",
                &url_val,
                "https://host/manifest?apikey={key}&appid={appid}",
                window,
                cx,
            );
            let key_in = self.input(
                "settings_extra_key",
                &key_val,
                "Paste the provider's API key",
                window,
                cx,
            );
            let discord_in = self.input(
                "settings_extra_discord",
                &discord_val,
                "https://discord.gg/…",
                window,
                cx,
            );
            let weak_add = weak.clone();
            let weak_clear = weak.clone();
            let weak_cancel = weak.clone();
            let weak_close = weak.clone();
            let weak_toggle = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Add a manifest provider URL template. Use {appid} and {key} as placeholders; return a .lua or .zip."),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(field_label("ID"))
                                .child(input_box(&id_in, false)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(field_label("Display name"))
                                .child(input_box(&name_in, false)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(field_label("URL template"))
                        .child(input_box(&url_in, false)),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(field_label("API key (optional)"))
                                .child(input_box(&key_in, false)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(field_label("Discord URL (optional)"))
                                .child(input_box(&discord_in, false)),
                        ),
                )
                .child(
                    div()
                        .id("extra-requires-key-row")
                        .flex()
                        .items_center()
                        .justify_between()
                        .py(px(4.))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            weak_toggle
                                .update(cx, |this, cx| {
                                    this.controller.settings.extra_requires_key =
                                        !this.controller.settings.extra_requires_key;
                                    cx.notify();
                                })
                                .ok();
                        })
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(theme::text_primary())
                                .child("Requires key"),
                        )
                        .child(toggle("extra-requires-key-sw", requires_key, false)),
                )
                .when_some(error, |d, e| d.child(error_banner(e)));
            let footer = div()
                .flex()
                .items_center()
                .w_full()
                .gap(px(8.))
                .when(has_extra, |d| {
                    let weak_clear = weak_clear.clone();
                    d.child(
                        button_sm("extra-clear", ButtonKind::Ghost, "Clear all").on_click(
                            move |_, _, cx| {
                                weak_clear
                                    .update(cx, |this, cx| {
                                        this.controller.clear_extra_sources();
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        ),
                    )
                })
                .child(div().flex_1())
                .child(
                    button("extra-cancel", ButtonKind::Ghost, "Cancel").on_click(
                        move |_, _, cx| {
                            weak_cancel
                                .update(cx, |this, cx| {
                                    this.add_source_modal_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button("extra-add", ButtonKind::Primary, "Add source").on_click(
                        move |_, _, cx| {
                            weak_add
                                .update(cx, |this, cx| {
                                    this.controller.add_extra_source();
                                    if this.controller.settings.extra_error.is_none() {
                                        this.add_source_modal_open = false;
                                    }
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                );
            out.push(dialog_sheet(
                "add-source".into(),
                "Add source",
                520.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.add_source_modal_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        // Steam folder modal
        if self.steam_modal_open {
            let val = self.controller.settings.steam_override_input.clone();
            let steam_path = self.controller.steam_path.clone();
            self.sync_input("settings_steam", &val, window, cx);
            let input = self.input(
                "settings_steam",
                &val,
                "Custom Steam folder (leave blank for auto-detect)",
                window,
                cx,
            );
            let weak_save = weak.clone();
            let weak_reset = weak.clone();
            let weak_open = weak.clone();
            let weak_cancel = weak.clone();
            let weak_close = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Point Vigilante Launcher at your Steam installation, or leave blank to auto-detect."),
                )
                .child(input_box(&input, false))
                .when_some(steam_path, |d, p| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child(format!("Detected: {p}")),
                    )
                });
            let footer = div()
                .flex()
                .items_center()
                .w_full()
                .gap(px(8.))
                .child(
                    button_sm("steam-modal-reset", ButtonKind::Ghost, "Reset to auto").on_click(
                        move |_, _, cx| {
                            weak_reset
                                .update(cx, |this, cx| {
                                    this.controller.reset_steam_override();
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .when(self.controller.steam_path.is_some(), |d| {
                    let weak_open = weak_open.clone();
                    d.child(
                        button_sm("steam-modal-open", ButtonKind::Ghost, "Open stplug-in")
                            .on_click(move |_, _, cx| {
                                weak_open
                                    .update(cx, |this, _| {
                                        this.controller.open_stplug_dir();
                                    })
                                    .ok();
                            }),
                    )
                })
                .child(div().flex_1())
                .child(
                    button("steam-modal-cancel", ButtonKind::Ghost, "Cancel").on_click(
                        move |_, _, cx| {
                            weak_cancel
                                .update(cx, |this, cx| {
                                    this.steam_modal_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button("steam-modal-save", ButtonKind::Primary, "Save").on_click(
                        move |_, _, cx| {
                            weak_save
                                .update(cx, |this, cx| {
                                    this.controller.save_steam_override();
                                    this.steam_modal_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                );
            out.push(dialog_sheet(
                "steam-folder".into(),
                "Steam folder",
                460.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.steam_modal_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        // Save preset modal
        if self.save_preset_open {
            let label = self.controller.builds.preset_label.clone();
            self.sync_input("builds_preset", &label, window, cx);
            let input = self.input("builds_preset", &label, "Preset name…", window, cx);
            let weak_save = weak.clone();
            let weak_cancel = weak.clone();
            let weak_close = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Save the current lua contents as a reusable depot preset."),
                )
                .child(input_box(&input, false));
            let footer = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("preset-save-cancel", ButtonKind::Ghost, "Cancel").on_click(
                        move |_, _, cx| {
                            weak_cancel
                                .update(cx, |this, cx| {
                                    this.save_preset_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button("preset-save-ok", ButtonKind::Primary, "Save preset").on_click(
                        move |_, _, cx| {
                            weak_save
                                .update(cx, |this, cx| {
                                    this.controller.save_builds_editor(true);
                                    this.save_preset_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                );
            out.push(dialog_sheet(
                "save-preset".into(),
                "Save as preset",
                400.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.save_preset_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        // Rename preset modal
        if self.rename_preset_open {
            let label = self.controller.builds.preset_label.clone();
            self.sync_input("builds_preset", &label, window, cx);
            let input = self.input("builds_preset", &label, "Preset name…", window, cx);
            let weak_save = weak.clone();
            let weak_cancel = weak.clone();
            let weak_close = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Rename the selected preset."),
                )
                .child(input_box(&input, false));
            let footer = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("preset-rename-cancel", ButtonKind::Ghost, "Cancel").on_click(
                        move |_, _, cx| {
                            weak_cancel
                                .update(cx, |this, cx| {
                                    this.rename_preset_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button("preset-rename-ok", ButtonKind::Primary, "Rename").on_click(
                        move |_, _, cx| {
                            weak_save
                                .update(cx, |this, cx| {
                                    this.controller.builds_rename_selected();
                                    this.rename_preset_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                );
            out.push(dialog_sheet(
                "rename-preset".into(),
                "Rename preset",
                400.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.rename_preset_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        // Edit recorded playtime modal
        if self.edit_playtime_open {
            let hours = self.controller.tools.edit_hours.clone();
            let error = self.controller.tools.error.clone();
            self.sync_input("tools_hours", &hours, window, cx);
            let input = self.input("tools_hours", &hours, "0.00", window, cx);
            let weak_save = weak.clone();
            let weak_cancel = weak.clone();
            let weak_close = weak.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("Enter the number of hours played. Steam must be closed while the file is written."),
                )
                .child(field_label("Hours played"))
                .child(input_box(&input, false))
                .when_some(error, |d, e| d.child(error_banner(e)));
            let footer = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("playtime-cancel", ButtonKind::Ghost, "Cancel").on_click(
                        move |_, _, cx| {
                            weak_cancel
                                .update(cx, |this, cx| {
                                    this.edit_playtime_open = false;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button("playtime-save", ButtonKind::Primary, "Save").on_click(
                        move |_, _, cx| {
                            weak_save
                                .update(cx, |this, cx| {
                                    this.controller.save_playtime_hours();
                                    if this.controller.tools.error.is_none() {
                                        this.edit_playtime_open = false;
                                    }
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                );
            out.push(dialog_sheet(
                "edit-playtime".into(),
                "Recorded playtime",
                400.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.edit_playtime_open = false;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        // Overwrite confirmation
        if self.overwrite_open {
            if let Some(item) = self.controller.pending_overwrite() {
                let weak_ok = weak.clone();
                let weak_skip = weak.clone();
                let weak_close = weak.clone();
                let diff = item.diff.clone().unwrap_or_default();
                let mut body = div().flex().flex_col().gap(px(10.)).child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme::text_secondary())
                        .child("A lua file already exists for this app. Review what changes."),
                );
                if !diff.has_changes() {
                    body = body.child(info_banner("No depot/DLC changes. Same content."));
                } else {
                    let mut list = div().flex().flex_col().gap(px(4.));
                    if !diff.added.is_empty() {
                        list = list.child(
                            div()
                                .text_size(px(12.))
                                .font_weight(theme::W_600)
                                .text_color(theme::success())
                                .child(format!("Added ({})", diff.added.len())),
                        );
                        for e in &diff.added {
                            list = list.child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme::text_primary())
                                    .child(format!(
                                        "+ {}  {}{}",
                                        e.id,
                                        if e.has_key() { "depot/key" } else { "DLC" },
                                        e.manifest_id
                                            .as_ref()
                                            .map(|m| format!(" · manifest {m}"))
                                            .unwrap_or_default()
                                    )),
                            );
                        }
                    }
                    if !diff.removed.is_empty() {
                        list = list.child(
                            div()
                                .text_size(px(12.))
                                .font_weight(theme::W_600)
                                .text_color(theme::danger_text())
                                .child(format!("Removed ({})", diff.removed.len())),
                        );
                        for e in &diff.removed {
                            list = list.child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme::text_primary())
                                    .child(format!(
                                        "- {}  {}{}",
                                        e.id,
                                        if e.has_key() { "depot/key" } else { "DLC" },
                                        e.comment
                                            .as_ref()
                                            .map(|c| format!(" · {c}"))
                                            .unwrap_or_default()
                                    )),
                            );
                        }
                    }
                    body = body.child(list);
                }
                let item_id = item.id.clone();
                let item_id2 = item.id.clone();
                let item_id3 = item.id.clone();
                let footer = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("overwrite-skip", ButtonKind::Ghost, "Skip").on_click(
                            move |_, _, cx| {
                                let id = item_id2.clone();
                                weak_skip
                                    .update(cx, |this, cx| {
                                        this.controller.confirm_overwrite(&id, false);
                                        this.overwrite_open = false;
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        ),
                    )
                    .child(
                        button("overwrite-ok", ButtonKind::Primary, "Replace").on_click(
                            move |_, _, cx| {
                                let id = item_id.clone();
                                weak_ok
                                    .update(cx, |this, cx| {
                                        this.controller.confirm_overwrite(&id, true);
                                        this.overwrite_open = false;
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        ),
                    );
                let title = format!("Replace '{}'?", item.title);
                out.push(dialog_sheet(
                    "overwrite".into(),
                    title,
                    500.,
                    body.into_any_element(),
                    Some(footer.into_any_element()),
                    move |_, cx| {
                        let id = item_id3.clone();
                        weak_close
                            .update(cx, |this, cx| {
                                this.controller.confirm_overwrite(&id, false);
                                this.overwrite_open = false;
                                cx.notify();
                            })
                            .ok();
                    },
                    true,
                ));
            }
        }

        // Generic confirm dialog
        if let Some(dialog_state) = self.controller.confirm.clone() {
            let weak_cancel = weak.clone();
            let weak_ok = weak.clone();
            let weak_close = weak.clone();
            let action = dialog_state.action.clone();
            let body = div().flex().flex_col().gap(px(8.)).child(
                div()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .text_color(theme::text_secondary())
                    .child(dialog_state.body.clone()),
            );
            let footer = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("confirm-cancel", ButtonKind::Ghost, "Cancel").on_click(
                        move |_, _, cx| {
                            weak_cancel
                                .update(cx, |this, cx| {
                                    this.controller.confirm = None;
                                    cx.notify();
                                })
                                .ok();
                        },
                    ),
                )
                .child(
                    button(
                        "confirm-ok",
                        ButtonKind::Danger,
                        dialog_state.confirm_label.clone(),
                    )
                    .on_click(move |_, _, cx| {
                        let action = action.clone();
                        weak_ok
                            .update(cx, |this, cx| {
                                this.controller.confirm = None;
                                this.controller.execute_confirm(action);
                                cx.notify();
                            })
                            .ok();
                    }),
                );
            out.push(dialog_sheet(
                "confirm".into(),
                dialog_state.title.clone(),
                460.,
                body.into_any_element(),
                Some(footer.into_any_element()),
                move |_, cx| {
                    weak_close
                        .update(cx, |this, cx| {
                            this.controller.confirm = None;
                            cx.notify();
                        })
                        .ok();
                },
                true,
            ));
        }

        out
    }
}
