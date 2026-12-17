use super::Cursor;
use mpx::vt::CursorShape;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blink {
    #[default]
    Off,
    Slow,
    Normal,
    Fast,
    Custom,
}

impl Blink {
    pub fn period(self, shape: CursorShape, interval_ms: u16) -> Option<Duration> {
        use CursorShape::*;
        if !matches!(shape, BlinkingBlock | BlinkingBar | BlinkingUnderline) {
            return None;
        }
        Some(Duration::from_millis(match self {
            Self::Slow => 750,
            Self::Normal | Self::Off => 500,
            Self::Fast => 300,
            Self::Custom => u64::from(interval_ms.clamp(100, 2000)),
        }))
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Terminal {
    pub rendering: super::Rendering,
    pub thickness: u8,
    pub rounded: bool,
    pub hints: bool,
    pub option_as_alt: bool,
    pub extra_leading: u8,
    pub blink: Blink,
    pub blink_ms: u16,
    pub force_cursor: bool,
    pub copy_on_select: bool,
    pub prefer_generated: bool,
    pub recent_paths: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            rendering: Default::default(),
            thickness: 2,
            rounded: false,
            hints: true,
            option_as_alt: false,
            extra_leading: 5,
            blink: Blink::Off,
            blink_ms: 500,
            force_cursor: false,
            copy_on_select: false,
            prefer_generated: false,
            recent_paths: false,
        }
    }
}

impl Cursor {
    /// A program's requested shape (including its blink bit) takes precedence
    /// unless the user explicitly elects to override it.
    pub fn effective(self, requested: CursorShape, force: bool, blink: bool) -> CursorShape {
        use CursorShape::*;
        if !force && requested != Default {
            return requested;
        }
        if !blink {
            return self.resolve(Default);
        }
        match self {
            Self::Block => BlinkingBlock,
            Self::Underline => BlinkingUnderline,
            Self::Bar => BlinkingBar,
        }
    }
}
