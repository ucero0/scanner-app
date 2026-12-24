//! A message for the user.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Something went as wanted.
    Done(String),
    /// A problem, or a question before something risky.
    Problem(String),
}

impl Notice {
    pub fn text(&self) -> &str {
        match self {
            Self::Done(text) | Self::Problem(text) => text,
        }
    }
}
