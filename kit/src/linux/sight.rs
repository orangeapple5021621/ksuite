//! Whether somebody is busy with something that fills the screen.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Free,
    /// A program has the whole screen in front of everybody.
    Full,
    /// Nothing else can be shown over it. No desktop here has that.
    Exclusive,
}

impl Stage {
    pub fn is_taken(self) -> bool {
        self != Self::Free
    }
}

/// Nobody knows before `tasks::watch` was called, or where the desktop tells nothing.
pub fn stage() -> Stage {
    if super::tasks::all().iter().any(|task| task.is_front && task.is_full) { Stage::Full } else { Stage::Free }
}
