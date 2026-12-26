//! Shared visibility state used across ALO models and ALA animations.

/// Visibility state of a bone or attached object.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Visibility {
    /// Item is visible.
    Visible,
    /// Item is hidden.
    Hidden,
}
