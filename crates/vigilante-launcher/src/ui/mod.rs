//! GPUI desktop frontend for the source-agnostic Steam library / depot manager.

mod assets;
mod icons;
mod inputs;
mod overlays;
mod pages;
mod theme;
mod widgets;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::controller::{game_cover_url, Controller, GameTab, Page};
use icons::Icon;
use widgets::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LibraryView {
    Grid,
    List,
}

pub struct AppView {
    pub controller: Controller,
    pub inputs: HashMap<String, Entity<InputState>>,
    pub textareas: HashMap<String, Entity<TextareaState>>,
    pub images: HashMap<String, Option<Arc<RenderImage>>>,
    pub focus_handle: FocusHandle,
    bounds_logged: bool,
    pub sidebar_search_focus: Option<FocusHandle>,
    pub library_view: LibraryView,
    pub expanded_desc: Option<i64>,
    pub launch_selected: usize,
    pub overwrite_open: bool,
    pub save_preset_open: bool,
    pub rename_preset_open: bool,
    pub edit_playtime_open: bool,
    pub hubcap_modal_open: bool,
    pub add_source_modal_open: bool,
    pub steam_modal_open: bool,
}

impl AppView {
    pub fn new(controller: Controller, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            if this
                .update(cx, |this, cx| {
                    if this.controller.poll() {
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        Self {
            controller,
            inputs: HashMap::new(),
            textareas: HashMap::new(),
            images: HashMap::new(),
            focus_handle: cx.focus_handle(),
            bounds_logged: false,
            sidebar_search_focus: None,
            library_view: LibraryView::Grid,
            expanded_desc: None,
            launch_selected: 0,
            overwrite_open: false,
            save_preset_open: false,
            rename_preset_open: false,
            edit_playtime_open: false,
            hubcap_modal_open: false,
            add_source_modal_open: false,
            steam_modal_open: false,
        }
    }

    pub fn cover(&mut self, url: Option<&str>) -> Option<Arc<RenderImage>> {
        let url = url?.trim();
        if url.is_empty() {
            return None;
        }
        if let Some(existing) = self.images.get(url) {
            return existing.clone();
        }
        let bytes = self.controller.request_image(Some(url))?;
        let decoded = match image::load_from_memory(&bytes) {
            Ok(img) => img.to_rgba8(),
            Err(_) => {
                self.images.insert(url.to_string(), None);
                return None;
            }
        };
        let frame = image::Frame::new(decoded);
        let render = Arc::new(RenderImage::new(smallvec::smallvec![frame]));
        self.images.insert(url.to_string(), Some(render.clone()));
        Some(render)
    }

    /// 16:9 header art for a game.
    pub fn header_cover(&mut self, app_id: i64) -> Option<Arc<RenderImage>> {
        let url = self.controller.game_header_url(app_id);
        self.cover(Some(&url))
    }

    /// Vertical 2:3 library cover, falling back to header art while it loads or if missing.
    pub fn library_cover(&mut self, app_id: i64) -> Option<Arc<RenderImage>> {
        if let Some(img) = self.cover(Some(&game_cover_url(app_id))) {
            return Some(img);
        }
        self.header_cover(app_id)
    }

    fn backdrop_url(&self) -> Option<String> {
        let c = &self.controller;
        match c.page {
            Page::Library => c.manage.selected.map(|id| c.game_header_url(id)),
            Page::Game => c.manage.selected.map(|id| c.game_header_url(id)),
            Page::Add => c.add.details.as_ref().map(|d| {
                d.header_image
                    .clone()
                    .unwrap_or_else(|| c.game_header_url(d.appid))
            }),
            Page::Fixes => c.fixes.selected_app.map(|id| c.game_header_url(id)),
            _ => None,
        }
    }

    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let current = self.controller.page;
        let search = self.controller.manage.search.clone();
        self.sync_input("manage_search", &search, window, cx);
        let search_input = self.input("manage_search", &search, "Search", window, cx);
        self.sidebar_search_focus = Some(search_input.read(cx).focus_handle(cx));
        let active_downloads = self.controller.manager.active_count();
        let items = self.controller.manager.items();
        let progress_label = if active_downloads == 0 {
            None
        } else {
            let best = items
                .iter()
                .filter(|i| i.status.is_active())
                .map(|i| i.percent())
                .fold(0.0f32, f32::max);
            if best > 0.0 {
                Some(format!("{:.0}%", best))
            } else {
                Some(active_downloads.to_string())
            }
        };
        let query = search.trim().to_lowercase();
        let mut games = self.controller.manage.games.clone();
        games.sort_by_key(|a| std::cmp::Reverse(a.modified));
        if !query.is_empty() {
            games.retain(|g| {
                g.name.to_lowercase().contains(&query) || g.app_id.to_string().contains(&query)
            });
        }
        let selected_game = self.controller.manage.selected;

        let nav_item = |page: Page, icon_kind: Icon, label: &'static str, badge: Option<String>| {
            let active = current == page;
            div()
                .id(SharedString::from(format!("nav-{}", label)))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(theme::R_SM))
                .cursor_pointer()
                .text_size(px(13.))
                .font_weight(theme::W_500)
                .text_color(if active {
                    theme::text_primary()
                } else {
                    theme::text_secondary()
                })
                .when(active, |d| d.bg(theme::bar_fill()))
                .when(!active, |d| {
                    d.hover(|s| s.bg(theme::nav_hover()).text_color(theme::text_primary()))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.controller.set_page(page);
                    cx.notify();
                }))
                .child(icon(icon_kind, px(16.), theme::text_muted()))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when_some(badge, |d, b| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .font_weight(theme::W_400)
                            .text_color(theme::accent())
                            .child(b),
                    )
                })
        };

        let mut installed = div()
            .id("sidebar-installed")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if !games.is_empty() {
            installed = installed.child(
                div()
                    .px(px(10.))
                    .pt(px(24.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("Installed"),
            );
            let mut list = div().flex().flex_col().gap(px(2.));
            for game in games.iter() {
                let app_id = game.app_id;
                let active = current == Page::Game && selected_game == Some(app_id);
                let cover = self.library_cover(app_id);
                let thumb = match cover {
                    Some(img_src) => div()
                        .flex_none()
                        .size(px(18.))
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
                        .size(px(18.))
                        .rounded(px(4.))
                        .bg(theme::raised_fill())
                        .text_size(px(10.))
                        .font_weight(theme::W_600)
                        .text_color(theme::text_muted())
                        .child(game.name.chars().next().unwrap_or('?').to_string())
                        .into_any_element(),
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("installed-{}", app_id)))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(theme::R_SM))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(if active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        })
                        .when(active, |d| d.bg(theme::bar_fill()))
                        .when(!active, |d| {
                            d.hover(|s| s.bg(theme::nav_hover()).text_color(theme::text_primary()))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.controller.open_game(app_id, GameTab::Overview);
                            cx.notify();
                        }))
                        .child(thumb)
                        .child(div().flex_1().min_w_0().truncate().child(game.name.clone())),
                );
            }
            installed = installed.child(list);
        }

        let search_box = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(32.))
            .px(px(10.))
            .mb(px(12.))
            .rounded(px(theme::R_SM))
            .bg(theme::search_fill())
            .text_color(theme::text_muted())
            .child(icon(Icon::Search, px(16.), theme::text_muted()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(gpui_kit::component::input::Input::new(&search_input).appearance(false)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(theme::W_400)
                    .text_color(theme::text_muted())
                    .child("/"),
            );

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(224.))
            .h_full()
            .px(px(10.))
            .pb(px(24.))
            .bg(theme::sidebar_fill())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(52.))
                    .px(px(10.))
                    .text_size(px(14.))
                    .font_weight(theme::W_600)
                    .text_color(theme::text_primary())
                    .child("Vigilante Launcher"),
            )
            .child(search_box)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(nav_item(Page::Library, Icon::Library, "Library", None))
                    .child(nav_item(Page::Add, Icon::Discover, "Discover", None))
                    .child(nav_item(
                        Page::Downloads,
                        Icon::Downloads,
                        "Downloads",
                        progress_label,
                    ))
                    .child(nav_item(Page::Fixes, Icon::Fixes, "Fixes", None))
                    .child(nav_item(Page::Sources, Icon::Sources, "Sources", None))
                    .child(nav_item(Page::Settings, Icon::Settings, "Settings", None)),
            )
            .child(div().flex_1().min_h_0().child(installed))
    }

    fn shell(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let content = self.render_page(window, cx);
        let overlays = self.render_overlays(window, cx);
        let tint = self.controller.core.settings.window_tint();
        let cover = if tint {
            self.backdrop_url().and_then(|url| self.cover(Some(&url)))
        } else {
            None
        };
        let mut root = div()
            .id("app-root")
            .track_focus(&self.focus_handle)
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus_handle, cx);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.controller.handle_dropped_paths(paths.paths().to_vec());
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key != "/" || event.keystroke.modifiers.modified() {
                    return;
                }
                let focused = window.focused(cx);
                let typing = focused
                    .map(|h| {
                        this.inputs
                            .values()
                            .any(|e| e.read(cx).focus_handle(cx) == h)
                            || this
                                .textareas
                                .values()
                                .any(|e| e.read(cx).focus_handle(cx) == h)
                    })
                    .unwrap_or(false);
                if !typing {
                    if let Some(handle) = this.sidebar_search_focus.clone() {
                        window.focus(&handle, cx);
                    }
                }
            }))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme::page_bg())
            .font_family(theme::font_body())
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(theme::text_primary())
            .child(div().absolute().inset_0().bg(theme::page_bg()));
        if let Some(cover) = cover {
            root = root
                .child(
                    img(ImageSource::Render(cover))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.16),
                )
                .child(div().absolute().inset_0().bg(linear_gradient(
                    180.,
                    linear_color_stop(theme::stage_ink_a(0.35), 0.),
                    linear_color_stop(theme::stage_ink_a(0.90), 1.),
                )));
        }
        root.child(
            div()
                .relative()
                .size_full()
                .flex()
                .child(self.sidebar(window, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(content),
                ),
        )
        .children(overlays)
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.bounds_logged && std::env::var_os("VIGILANTE_DEBUG_BOUNDS").is_some() {
            let b = window.bounds();
            eprintln!(
                "VIGILANTE_BOUNDS {} {} {} {}",
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height)
            );
            self.bounds_logged = true;
        }
        self.shell(window, cx)
    }
}

pub fn run(startup_url: Option<String>) -> Result<(), String> {
    let mut controller = Controller::new(startup_url);
    if let Ok(page) = std::env::var("VIGILANTE_START_PAGE") {
        let page = match page.trim().to_ascii_lowercase().as_str() {
            "home" | "library" | "manage" | "installed" => Some(Page::Library),
            "add" | "discover" => Some(Page::Add),
            "fixes" => Some(Page::Fixes),
            "downloads" => Some(Page::Downloads),
            "settings" => Some(Page::Settings),
            "sources" | "mode" | "steam" => Some(Page::Sources),
            "game" | "builds" | "depots" | "tools" => Some(Page::Game),
            _ => None,
        };
        if let Some(page) = page {
            controller.set_page(page);
        }
    }
    if let Ok(tab) = std::env::var("VIGILANTE_START_TOOL_TAB") {
        let tab = match tab.trim().to_ascii_lowercase().as_str() {
            "achievements" => Some(GameTab::Achievements),
            "stats" => Some(GameTab::Stats),
            "launch" => Some(GameTab::Launch),
            "fixes" => Some(GameTab::Fixes),
            "depots" => Some(GameTab::Depots),
            "overview" | "playtime" | "drm" | "steamstub" => Some(GameTab::Overview),
            _ => None,
        };
        if let Some(tab) = tab {
            controller.game_set_tab(tab);
            if let Some(app_id) = controller.manage.selected {
                controller.open_game(app_id, tab);
            }
        }
    }
    let mut debug_hubcap = false;
    let mut debug_add_source = false;
    let mut debug_steam = false;
    let mut debug_playtime = false;
    if let Ok(modal) = std::env::var("VIGILANTE_DEBUG_MODAL") {
        match modal.trim().to_ascii_lowercase().as_str() {
            "onboarding" => controller.onboarding_open = true,
            "signin" | "sign-in" => controller.open_sign_in(None),
            "hubcap" => debug_hubcap = true,
            "addsource" | "add-source" => debug_add_source = true,
            "steam" => debug_steam = true,
            "playtime" => debug_playtime = true,
            _ => {}
        }
    }
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            assets::load_fonts(cx);
            theme::apply_component_theme(cx);
            let bounds = if std::env::var_os("VIGILANTE_FIXED_BOUNDS").is_some() {
                Bounds {
                    origin: point(px(40.), px(40.)),
                    size: size(px(1440.), px(900.)),
                }
            } else {
                Bounds::centered(None, size(px(1440.), px(900.)), cx)
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: true,
                show: true,
                titlebar: Some(TitlebarOptions {
                    title: Some("Vigilante Launcher".into()),
                    ..Default::default()
                }),
                app_id: Some("vigilante-launcher".into()),
                window_min_size: Some(size(px(980.), px(660.))),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title("Vigilante Launcher");
                cx.new(|cx| {
                    let mut view = AppView::new(controller, cx);
                    view.hubcap_modal_open = debug_hubcap;
                    view.add_source_modal_open = debug_add_source;
                    view.steam_modal_open = debug_steam;
                    view.edit_playtime_open = debug_playtime;
                    view
                })
            });
            if opened.is_err() {
                eprintln!("vigilante-launcher: failed to open the window");
            } else {
                cx.activate(true);
            }
        });
    Ok(())
}
