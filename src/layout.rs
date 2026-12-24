//! Responsive window and stage layout tiers plus drag-hover state.

use meridian_toolkit::prelude::*;

use crate::Pulse;

const COMPACT_PAGE_WIDTH_MAX: f32 = 420.0;
const COMPACT_PAGE_HEIGHT_MAX: f32 = 540.0;
const ULTRA_COMPACT_PAGE_HEIGHT_MAX: f32 = 340.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DropState {
    #[default]
    Idle,
    Hovering,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeightTier {
    #[default]
    Regular,
    Compact,
    UltraCompact,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StageLayout {
    pub compact_width: bool,
    pub height_tier: HeightTier,
}

impl StageLayout {
    pub fn from_page_size(width: f32, height: f32) -> Self {
        let compact_width = width.is_finite() && width > 0.0 && width <= COMPACT_PAGE_WIDTH_MAX;
        let height_tier = if height.is_finite() && height > 0.0 {
            if height < ULTRA_COMPACT_PAGE_HEIGHT_MAX {
                HeightTier::UltraCompact
            } else if height < COMPACT_PAGE_HEIGHT_MAX {
                HeightTier::Compact
            } else {
                HeightTier::Regular
            }
        } else {
            HeightTier::Regular
        };
        Self {
            compact_width,
            height_tier,
        }
    }
}

impl Pulse {
    pub(crate) fn apply_stage_sized(&mut self, width: f32, height: f32) -> bool {
        if width.is_finite() && width > 0.0 {
            self.stage_width = Some(width);
        }
        let page_height = self.window_height.map_or(height, |window_h| {
            (window_h - self.toolbar_height.get()).max(0.0)
        });
        self.update_layout(width, page_height)
    }

    pub(crate) fn apply_window_changed(&mut self, geometry: &WindowGeometry) -> bool {
        let was = self.suspended.replace(geometry.state.suspended);
        if was != geometry.state.suspended {
            self.update_spectrum_driver();
        }
        if !geometry.height.is_finite() || geometry.height <= 0.0 {
            return false;
        }
        self.window_height = Some(geometry.height);
        if geometry.width.is_finite() && geometry.width > 0.0 {
            self.stage_width = Some(if self.playlist_visible {
                self.stage_width
                    .map_or(geometry.width, |w| w.min(geometry.width))
            } else {
                geometry.width
            });
        }
        let width = self.stage_width.unwrap_or(geometry.width);
        let page_height = (geometry.height - self.toolbar_height.get()).max(0.0);
        self.update_layout(width, page_height)
    }

    fn update_layout(&mut self, width: f32, page_height: f32) -> bool {
        let next_layout = StageLayout::from_page_size(width, page_height);
        if self.layout == Some(next_layout) {
            return false;
        }
        self.layout = Some(next_layout);
        true
    }

    pub(crate) fn resolved_layout(&self, cx: &Context) -> StageLayout {
        let toolbar_h = meridian_toolkit::toolbar_height(cx.style().corner_scale);
        self.toolbar_height.set(toolbar_h);
        let window_size = cx.size();
        let window_h = window_size.map(|(_, h)| h).or(self.window_height);
        let width = match (self.stage_width, window_size) {
            (Some(stage_w), Some((win_w, _))) => stage_w.min(win_w),
            (Some(stage_w), None) => stage_w,
            (None, Some((win_w, _))) => win_w,
            (None, None) => return self.layout.unwrap_or_default(),
        };
        if let Some(height) = window_h {
            let page_height = (height - toolbar_h).max(0.0);
            StageLayout::from_page_size(width, page_height)
        } else {
            StageLayout {
                compact_width: width.is_finite() && width > 0.0 && width <= COMPACT_PAGE_WIDTH_MAX,
                height_tier: self.layout.map_or(HeightTier::Regular, |l| l.height_tier),
            }
        }
    }
}
