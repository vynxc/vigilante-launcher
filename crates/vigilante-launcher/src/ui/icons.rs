//! Stroke SVG icon subset bundled with the app.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Library,
    Discover,
    Downloads,
    Sources,
    Settings,
    Fixes,
    Search,
    Filter,
    Plus,
    Grid,
    List,
    ChevronLeft,
    ChevronDown,
    ArrowUp,
    ArrowDown,
    Trash,
    Check,
    Close,
}

impl Icon {
    pub fn file(self) -> &'static str {
        match self {
            Icon::Library => "ui-library",
            Icon::Discover => "ui-discover",
            Icon::Downloads => "ui-downloads",
            Icon::Sources => "ui-sources",
            Icon::Settings => "ui-settings",
            Icon::Fixes => "ui-fixes",
            Icon::Search => "ui-search",
            Icon::Filter => "ui-filter",
            Icon::Plus => "ui-plus",
            Icon::Grid => "ui-grid",
            Icon::List => "ui-list",
            Icon::ChevronLeft => "ui-chevron-left",
            Icon::ChevronDown => "ui-chevron-down",
            Icon::ArrowUp => "ui-arrow-up",
            Icon::ArrowDown => "ui-arrow-down",
            Icon::Trash => "ui-trash",
            Icon::Check => "ui-check",
            Icon::Close => "ui-close",
        }
    }

    pub fn asset_path(self) -> String {
        format!("icons/{}.svg", self.file())
    }
}

pub const ICON_NAMES: &[&str] = &[
    "ui-library",
    "ui-discover",
    "ui-downloads",
    "ui-sources",
    "ui-settings",
    "ui-fixes",
    "ui-search",
    "ui-filter",
    "ui-plus",
    "ui-grid",
    "ui-list",
    "ui-chevron-left",
    "ui-chevron-down",
    "ui-arrow-up",
    "ui-arrow-down",
    "ui-trash",
    "ui-check",
    "ui-close",
];

pub fn icon_bytes(file: &str) -> Option<&'static [u8]> {
    Some(match file {
        "ui-library" => include_bytes!("../../assets/icons/ui-library.svg"),
        "ui-discover" => include_bytes!("../../assets/icons/ui-discover.svg"),
        "ui-downloads" => include_bytes!("../../assets/icons/ui-downloads.svg"),
        "ui-sources" => include_bytes!("../../assets/icons/ui-sources.svg"),
        "ui-settings" => include_bytes!("../../assets/icons/ui-settings.svg"),
        "ui-fixes" => include_bytes!("../../assets/icons/ui-fixes.svg"),
        "ui-search" => include_bytes!("../../assets/icons/ui-search.svg"),
        "ui-filter" => include_bytes!("../../assets/icons/ui-filter.svg"),
        "ui-plus" => include_bytes!("../../assets/icons/ui-plus.svg"),
        "ui-grid" => include_bytes!("../../assets/icons/ui-grid.svg"),
        "ui-list" => include_bytes!("../../assets/icons/ui-list.svg"),
        "ui-chevron-left" => include_bytes!("../../assets/icons/ui-chevron-left.svg"),
        "ui-chevron-down" => include_bytes!("../../assets/icons/ui-chevron-down.svg"),
        "ui-arrow-up" => include_bytes!("../../assets/icons/ui-arrow-up.svg"),
        "ui-arrow-down" => include_bytes!("../../assets/icons/ui-arrow-down.svg"),
        "ui-trash" => include_bytes!("../../assets/icons/ui-trash.svg"),
        "ui-check" => include_bytes!("../../assets/icons/ui-check.svg"),
        "ui-close" => include_bytes!("../../assets/icons/ui-close.svg"),
        _ => return None,
    })
}
