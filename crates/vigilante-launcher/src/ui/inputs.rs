//! Text-input state management for the GPUI view.

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::widgets;
use super::AppView;

impl AppView {
    pub fn input(
        &mut self,
        key: &str,
        value: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(existing) = self.inputs.get(key) {
            return existing.clone();
        }
        let masked = key.contains("hubcap")
            || key.contains("extra_key")
            || key.contains("settings_hubcap")
            || key.contains("github");
        let state = widgets::new_input_with_mask(window, cx, value, placeholder, masked);
        let key_owned = key.to_string();
        cx.subscribe_in(
            &state,
            window,
            move |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let value = input.read(cx).value().to_string();
                    this.on_input_change(&key_owned, value, window, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.on_input_enter(&key_owned, window, cx);
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        self.inputs.insert(key.to_string(), state.clone());
        state
    }

    pub fn textarea(
        &mut self,
        key: &str,
        value: &str,
        rows: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        if let Some(existing) = self.textareas.get(key) {
            return existing.clone();
        }
        let state = widgets::new_textarea(window, cx, value, rows);
        let key_owned = key.to_string();
        cx.subscribe_in(
            &state,
            window,
            move |this, input, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    this.on_input_change(&key_owned, value, window, cx);
                    cx.notify();
                }
            },
        )
        .detach();
        self.textareas.insert(key.to_string(), state.clone());
        state
    }

    pub fn sync_input(
        &mut self,
        key: &str,
        desired: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.inputs.get(key).cloned() else {
            return;
        };
        if input.read(cx).value().as_ref() != desired {
            let desired = desired.to_string();
            input.update(cx, |state, cx| state.set_value(desired, window, cx));
        }
    }

    pub fn sync_textarea(
        &mut self,
        key: &str,
        desired: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.textareas.get(key).cloned() else {
            return;
        };
        if input.read(cx).value().as_ref() != desired {
            let desired = desired.to_string();
            input.update(cx, |state, cx| state.set_value(desired, window, cx));
        }
    }

    fn on_input_change(
        &mut self,
        key: &str,
        value: String,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if let Some(rest) = key.strip_prefix("tools_stat:") {
            if let Ok(stat_id) = rest.parse::<i32>() {
                self.controller.tools.stat_inputs.insert(stat_id, value);
            }
            return;
        }
        if let Some(rest) = key.strip_prefix("launch:") {
            let mut parts = rest.splitn(2, ':');
            if let (Some(idx), Some(field)) = (parts.next(), parts.next()) {
                if let Ok(idx) = idx.parse::<usize>() {
                    if let Some(opt) = self.controller.tools.launch_edit.get_mut(idx) {
                        match field {
                            "executable" => opt.executable = value,
                            "arguments" => opt.arguments = value,
                            "working_dir" => opt.working_dir = value,
                            "description" => opt.description = value,
                            "kind" => opt.kind = value,
                            "os_list" => opt.os_list = value,
                            "os_arch" => opt.os_arch = value,
                            "beta_key" => opt.beta_key = value,
                            "owns_dlc" => opt.owns_dlc = value,
                            _ => {}
                        }
                    }
                }
            }
            return;
        }
        match key {
            "add_search" => self.controller.add_search_changed(value),
            "sign_in_code" => self.controller.sign_in_code = value,
            "manage_search" | "library_search" => {
                self.controller.set_library_search(value);
            }
            "fixes_search" => self.controller.fixes.search = value,
            "builds_search" => self.controller.builds_set_search(value),
            "builds_preset" => self.controller.builds.preset_label = value,
            "builds_out_dir" => self.controller.builds.depot_out_dir = value,
            "builds_editor" => self.controller.builds_update_editor_text(value),
            "tools_hours" => self.controller.tools.edit_hours = value,
            "tools_ach_search" => self.controller.tools.achievement_search = value,
            "tools_stat_search" => self.controller.tools.stat_search = value,
            "settings_steam" => self.controller.settings.steam_override_input = value,
            "settings_hubcap" => self.controller.settings.hubcap_key_input = value,
            "settings_github" => self.controller.settings.github_token_input = value,
            "settings_ryuu" => self.controller.settings.ryuu_key_input = value,
            "settings_depotbox" => self.controller.settings.depotbox_key_input = value,
            "settings_steamtools" => self.controller.settings.steamtools_token_input = value,
            "settings_extra_id" => self.controller.settings.extra_id = value,
            "settings_extra_name" => self.controller.settings.extra_name = value,
            "settings_extra_url" => self.controller.settings.extra_url = value,
            "settings_extra_key" => self.controller.settings.extra_key = value,
            "settings_extra_discord" => self.controller.settings.extra_discord = value,
            _ => {}
        }
    }

    fn on_input_enter(&mut self, key: &str, _window: &mut Window, _cx: &mut Context<Self>) {
        match key {
            "add_search" => self.controller.submit_add_search(),
            "sign_in_code" => self.controller.submit_code(),
            "settings_steam" => self.controller.save_steam_override(),
            "settings_hubcap" => self.controller.validate_hubcap_key(),
            "settings_github" => self.controller.validate_github_token(),
            "settings_ryuu" => self.controller.validate_ryuu_key(),
            "settings_depotbox" => self.controller.validate_depotbox_key(),
            "settings_steamtools" => self.controller.validate_steamtools_token(),
            "tools_hours" => self.controller.save_playtime_hours(),
            _ => {}
        }
    }
}

impl AppView {
    pub fn bound_input(
        &mut self,
        key: &str,
        value: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.bound_input_sized(key, value, placeholder, 32., window, cx)
    }

    pub fn bound_input_sized(
        &mut self,
        key: &str,
        value: &str,
        placeholder: &str,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self.input(key, value, placeholder, window, cx);
        self.sync_input(key, value, window, cx);
        widgets::input_box_sized(&input, false, height)
    }

    pub fn bound_search(
        &mut self,
        key: &str,
        value: &str,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self.input(key, value, placeholder, window, cx);
        self.sync_input(key, value, window, cx);
        widgets::search_box(&input)
    }

    pub fn bound_textarea(
        &mut self,
        key: &str,
        value: &str,
        rows: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self.textarea(key, value, rows, window, cx);
        self.sync_textarea(key, value, window, cx);
        widgets::textarea_box(&input, rows)
    }

    /// Opens the platform file picker and imports selected .lua/.manifest/.zip files.
    pub fn pick_import_files(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add .lua, .manifest or .zip files".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if !paths.is_empty() {
                    this.update(cx, |this, cx| {
                        this.controller.handle_dropped_paths(paths);
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    /// Opens the platform folder picker for the depot download destination.
    pub fn pick_depot_out_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose download folder".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    this.update(cx, |this, cx| {
                        this.controller.builds_choose_out_dir(path);
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }
}
