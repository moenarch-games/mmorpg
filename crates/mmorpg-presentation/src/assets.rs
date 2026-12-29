//! Asset facts both clients load by that have no other presentation owner: the owner-approved
//! Warden ability illustrations, the other abilities' icon bundle and the bound on live impact
//! effects. Other bundle names live with
//! their owners ([`crate::ground::BUNDLE_DIR`], [`crate::crag::BUNDLE`],
//! [`crate::units::imported::WILDLIFE_BUNDLE`], [`crate::units::kit_effects::STRIKE_BUNDLE`],
//! [`crate::buildings::BUILDINGS`], [`crate::units::imported::Figure`]). Presentation only.

/// One Warden ability's illustration: two PNG derivatives in `web/assets/warden-icons/`, which
/// the native client embeds and the browser bundles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WardenIcon {
    /// The ability it illustrates.
    pub ability: u32,
    /// The 64 px derivative's file name.
    pub regular: &'static str,
    /// The 512 px derivative's file name, for high-DPI displays and the native client.
    pub high_dpi: &'static str,
}

/// The Warden's illustrated abilities, by ability ID.
pub const WARDEN_ICONS: [WardenIcon; 4] = [
    WardenIcon {
        ability: 1,
        regular: "warden-1-64.png",
        high_dpi: "warden-1-512.png",
    },
    WardenIcon {
        ability: 2,
        regular: "warden-2-64.png",
        high_dpi: "warden-2-512.png",
    },
    WardenIcon {
        ability: 3,
        regular: "warden-3-64.png",
        high_dpi: "warden-3-512.png",
    },
    WardenIcon {
        ability: 4,
        regular: "warden-4-64.png",
        high_dpi: "warden-4-512.png",
    },
];

/// The drawn icons of every other ability (#1968, asset-tooling's rolling `ability-icons`
/// release), under the fetched bundles' root: ability 9 is `9-64px.png`, also in 32, 48 and
/// 128 px. An ability without a file keeps its glyph or its name.
pub const ABILITY_ICONS_BUNDLE: &str = "interface/ability-icons";

/// Most live combat impact effects (#52): the browser retires the oldest beyond it, the native
/// client holds this many sprites per kind and intensity and drops the bursts beyond.
pub const MAX_IMPACT_EFFECTS: u32 = 32;

#[cfg(test)]
mod tests {
    use super::*;

    /// Every listed derivative is in the repository, so a client never loads a missing file.
    #[test]
    fn every_warden_icon_file_exists() {
        let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/assets/warden-icons");
        for icon in WARDEN_ICONS {
            for file in [icon.regular, icon.high_dpi] {
                assert!(
                    std::path::Path::new(directory).join(file).is_file(),
                    "{file} is missing"
                );
            }
        }
    }
}
