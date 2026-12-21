use std::borrow::Cow;

use anyhow::Result;
use gpui_kit::{App, AssetSource, SharedString};

use super::icons;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            return Ok(icons::icon_bytes(name).map(Cow::Borrowed));
        }
        Ok(None)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out = Vec::new();
        if path.starts_with("icons") {
            for name in icons::ICON_NAMES {
                out.push(SharedString::from(format!("icons/{name}.svg")));
            }
        }
        Ok(out)
    }
}

pub fn load_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/RedHatText-400.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../../assets/fonts/RedHatText-500.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../../assets/fonts/RedHatText-600.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../../assets/fonts/RedHatMono-400.ttf") as &[u8]),
        Cow::Borrowed(include_bytes!("../../assets/fonts/RedHatMono-500.ttf") as &[u8]),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("loading fonts: {err:#}");
    }
}
