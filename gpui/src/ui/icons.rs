//! Icon element helper. Geometry comes from `icons_data.rs`, extracted from
//! phosphor-svelte (the exact icon set the Tauri frontend used).

use gpui::{Styled, Svg, svg};

#[allow(dead_code)]
#[path = "icons_data.rs"]
mod data;

pub use data::*;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    House,
    Compass,
    Search,
    Heart,
    History,
    Download,
    Settings,
    Play,
    Filter,
    Close,
    CaretLeft,
    CaretRight,
    CaretDown,
    Check,
    Sliders,
    SlidersHorizontal,
    Episodes,
    Pause,
    FullscreenEnter,
    FullscreenExit,
    Volume,
    Mute,
    Bug,
    Refresh,
    Rewind,
    Forward,
    Film,
    Alert,
    Trash,
    Plus,
    Spinner,
    CheckCircle,
    ErrorCircle,
    Info,
    Warning,
    ArrowUp,
    Pin,
    Store,
    Mobile,
    Folder,
    MonitorPlay,
    FilmStrip,
    Drive,
    CloudDownload,
    Fire,
    Clock,
    Star,
    External,
    List,
    SidebarSimple,
    Gear,
}

impl Icon {
    pub fn is_fill(self) -> bool {
        matches!(self, Icon::Play | Icon::Pause)
    }

    pub fn svg(self, filled: bool) -> &'static str {
        let full = filled || self.is_fill();
        match self {
            Icon::House if full => HOUSE_FILL,
            Icon::House => HOUSE_REGULAR,
            Icon::Compass if full => COMPASS_FILL,
            Icon::Compass => COMPASS_REGULAR,
            Icon::Search => MAGNIFYINGGLASS_REGULAR,
            Icon::Heart if full => HEART_FILL,
            Icon::Heart => HEART_REGULAR,
            Icon::History => CLOCKCOUNTERCLOCKWISE_REGULAR,
            Icon::Download => DOWNLOADSIMPLE_REGULAR,
            Icon::Settings if full => GEARSIX_FILL,
            Icon::Settings => GEARSIX_REGULAR,
            Icon::Play => PLAY_FILL,
            Icon::Filter if full => FUNNELSIMPLE_FILL,
            Icon::Filter => FUNNELSIMPLE_REGULAR,
            Icon::Close => X_REGULAR,
            Icon::CaretLeft => CARETLEFT_REGULAR,
            Icon::CaretRight => CARETRIGHT_REGULAR,
            Icon::CaretDown => CARETDOWN_REGULAR,
            Icon::Check => CHECK_REGULAR,
            Icon::Sliders if full => SLIDERS_FILL,
            Icon::Sliders => SLIDERS_REGULAR,
            Icon::SlidersHorizontal => SLIDERSHORIZONTAL_REGULAR,
            Icon::Episodes => LISTDASHES_REGULAR,
            Icon::Pause => PAUSE_FILL,
            Icon::FullscreenEnter => ARROWSOUTSIMPLE_REGULAR,
            Icon::FullscreenExit => ARROWSINSIMPLE_REGULAR,
            Icon::Volume => SPEAKERHIGH_REGULAR,
            Icon::Mute => SPEAKERSLASH_REGULAR,
            Icon::Bug => BUG_REGULAR,
            Icon::Refresh => ARROWCLOCKWISE_REGULAR,
            Icon::Rewind => ARROWCOUNTERCLOCKWISE_REGULAR,
            Icon::Forward => ARROWCLOCKWISE_REGULAR,
            Icon::Film if full => FILMSLATE_FILL,
            Icon::Film => FILMSLATE_REGULAR,
            Icon::Alert => WARNINGCIRCLE_REGULAR,
            Icon::Trash => TRASH_REGULAR,
            Icon::Plus => PLUS_REGULAR,
            Icon::Spinner => CIRCLENOTCH_REGULAR,
            Icon::CheckCircle => CHECKCIRCLE_FILL,
            Icon::ErrorCircle => XCIRCLE_FILL,
            Icon::Info => INFO_FILL,
            Icon::Warning => WARNING_FILL,
            Icon::ArrowUp => ARROWUP_REGULAR,
            Icon::Pin if full => PUSHPIN_FILL,
            Icon::Pin => PUSHPIN_REGULAR,
            Icon::Store => STOREFRONT_REGULAR,
            Icon::Mobile => DEVICEMOBILE_REGULAR,
            Icon::Folder => FOLDEROPEN_REGULAR,
            Icon::MonitorPlay => MONITORPLAY_REGULAR,
            Icon::FilmStrip => FILMSTRIP_REGULAR,
            Icon::Drive => HARDDRIVES_REGULAR,
            Icon::CloudDownload => CLOUDARROWDOWN_REGULAR,
            Icon::Fire if full => FIRE_FILL,
            Icon::Fire => FIRE_REGULAR,
            Icon::Clock => CLOCK_REGULAR,
            Icon::Star if full => STAR_FILL,
            Icon::Star => STAR_REGULAR,
            Icon::External => ARROWSQUAREOUT_REGULAR,
            Icon::List => LIST_REGULAR,
            Icon::SidebarSimple => SIDEBARSIMPLE_REGULAR,
            Icon::Gear => GEAR_REGULAR,
        }
    }

    pub fn el(self, size: f32, color: gpui::Hsla, filled: bool) -> Svg {
        svg()
            .data(self.svg(filled).as_bytes())
            .size(gpui::px(size))
            .text_color(color)
    }
}
