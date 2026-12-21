mod discover;
mod downloads;
mod fixes;
mod game;
mod library;
mod settings;
mod sources;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::AppView;
use crate::controller::Page;

impl AppView {
    pub fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.controller.page {
            Page::Library => self.page_library(window, cx),
            Page::Game => self.page_game(window, cx),
            Page::Add => self.page_discover(window, cx),
            Page::Fixes => self.page_fixes(window, cx),
            Page::Downloads => self.page_downloads(window, cx),
            Page::Sources => self.page_sources(window, cx),
            Page::Settings => self.page_settings(window, cx),
        }
    }
}
