//! What the user can choose and press, whatever the scanner model.

use crate::Model;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Starts, pauses and continues.
    Play,
    /// Chooses what + and - change.
    Mode,
    Plus,
    Minus,
}

/// Laser line patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaserPattern {
    Cross,
    Single,
    Parallel,
}

impl LaserPattern {
    pub const ALL: [Self; 3] = [Self::Single, Self::Cross, Self::Parallel];
}

/// What is being scanned. Each scanner model has its own settings for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Surface {
    #[default]
    Normal,
    /// Dark or black: sends little light back.
    Dark,
    /// Shiny metal: sends most light away from the cameras.
    Shiny,
}

impl Surface {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Dark, Self::Shiny];
}

/// How to start laser mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaserSetup {
    pub pattern: LaserPattern,
    pub surface: Surface,
    /// From 1 to [`crate::ScannerModel::brightest`].
    pub brightness: u32,
}

impl LaserSetup {
    /// With the brightness that suits the surface.
    pub fn new(model: Model, pattern: LaserPattern, surface: Surface) -> Self {
        Self {
            pattern,
            surface,
            brightness: model.brightness(surface),
        }
    }
}

/// The sizes of Full-field HD frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthSize {
    /// Single shots in full detail.
    Full,
    /// Continuous video in a smaller size.
    Small,
}

/// How bright Full-field HD pictures are, from 1 to 10 (story H-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullFieldBrightness(u8);

impl FullFieldBrightness {
    pub const LIMITS: std::ops::RangeInclusive<u8> = 1..=10;
    pub const DARKEST: Self = Self(*Self::LIMITS.start());
    pub const BRIGHTEST: Self = Self(*Self::LIMITS.end());

    /// `None` outside the limits.
    pub fn new(step: u8) -> Option<Self> {
        Self::LIMITS.contains(&step).then_some(Self(step))
    }

    pub fn step(self) -> u8 {
        self.0
    }
}
