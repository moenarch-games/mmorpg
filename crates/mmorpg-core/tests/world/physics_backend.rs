//! Production always uses Engine; the independent Rapier oracle is feature gated.

use mmorpg_core::physics::{Backend, Vec3i, World};

#[test]
fn engine_is_default_and_diagnostic_rapier_is_feature_gated() {
    assert_eq!(World::new(Vec3i::ZERO).backend(), Backend::Engine);
    #[cfg(feature = "physics-ab")]
    assert_eq!(
        World::with_backend(Vec3i::ZERO, Backend::Rapier).backend(),
        Backend::Rapier
    );
}
