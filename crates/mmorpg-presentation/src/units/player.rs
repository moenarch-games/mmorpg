//! Headwear choices for imported players.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hat {
    Helm,
    Cap,
    Hood,
    /// The class starter outfit's own headwear (asset-tooling #379).
    Class,
}
