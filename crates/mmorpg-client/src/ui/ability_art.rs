//! Bounded one-time PNG decode and egui upload of the action bar's icons: the approved Warden
//! illustrations, and the drawn icons of every other ability (#1968).
use egui::{ColorImage, TextureHandle, TextureOptions, Vec2};
use std::{collections::BTreeMap, io::Cursor};

mod icon_bundle {
    include!(concat!(env!("OUT_DIR"), "/ability_icons_bundle.rs"));
}

/// The 512 px derivatives of `mmorpg_presentation::assets::WARDEN_ICONS`, in its order; embedded
/// at build time, so the paths are literals.
const IMAGES: [(u32, &[u8]); 4] = [
    (
        1,
        include_bytes!("../../../../web/assets/warden-icons/warden-1-512.png"),
    ),
    (
        2,
        include_bytes!("../../../../web/assets/warden-icons/warden-2-512.png"),
    ),
    (
        3,
        include_bytes!("../../../../web/assets/warden-icons/warden-3-512.png"),
    ),
    (
        4,
        include_bytes!("../../../../web/assets/warden-icons/warden-4-512.png"),
    ),
];
struct Illustration {
    color: TextureHandle,
    locked: TextureHandle,
}
impl Illustration {
    /// Decodes the `size` px square PNG `bytes` and uploads it in colour and in grey.
    fn load(ctx: &egui::Context, name: &str, bytes: &[u8], size: u32) -> Result<Self, String> {
        let mut reader =
            image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(size);
        limits.max_image_height = Some(size);
        limits.max_alloc = Some(4 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader
            .decode()
            .map_err(|cause| format!("{name}: {cause}"))?;
        if decoded.width() != size || decoded.height() != size {
            return Err(format!("{name} has unexpected dimensions"));
        }
        let texture = |look, pixels: &[u8]| {
            ctx.load_texture(
                format!("{name}-{look}"),
                ColorImage::from_rgba_unmultiplied([size as usize; 2], pixels),
                TextureOptions::LINEAR,
            )
        };
        Ok(Self {
            color: texture("color", decoded.to_rgba8().as_raw()),
            locked: texture("locked", decoded.grayscale().to_rgba8().as_raw()),
        })
    }

    fn image(&self, locked: bool) -> egui::Image<'static> {
        let texture = if locked { &self.locked } else { &self.color };
        egui::Image::new((texture.id(), Vec2::splat(44.0)))
    }
}
#[derive(Default)]
enum State {
    #[default]
    Unloaded,
    Ready(BTreeMap<u32, Illustration>),
    Failed(String),
}
#[derive(Default)]
pub(super) struct AbilityArt {
    state: State,
    /// The drawn icons a bar has asked for; None for an ability without one.
    drawn: BTreeMap<u32, Option<Illustration>>,
}
impl AbilityArt {
    fn load(ctx: &egui::Context) -> Result<BTreeMap<u32, Illustration>, String> {
        let mut icons = BTreeMap::new();
        for (ability, bytes) in IMAGES {
            icons.insert(
                ability,
                Illustration::load(ctx, &format!("approved-warden-{ability}"), bytes, 512)?,
            );
        }
        Ok(icons)
    }

    /// Ability `ability`'s drawn icon, decoded when a bar first shows it; None when `files` has
    /// none or it does not decode, and the slot keeps its name alone.
    fn drawn(
        &mut self,
        ctx: &egui::Context,
        ability: u32,
        files: crate::bundled::Files,
    ) -> Option<&Illustration> {
        self.drawn
            .entry(ability)
            .or_insert_with(|| {
                let bytes = files.get(&format!("{ability}-64px.png"))?;
                Illustration::load(ctx, &format!("ability-{ability}"), bytes, 64).ok()
            })
            .as_ref()
    }

    pub(super) fn image(
        &mut self,
        ctx: &egui::Context,
        ability: u32,
        locked: bool,
    ) -> Option<egui::Image<'static>> {
        if !(1..=4).contains(&ability) {
            return Some(
                self.drawn(ctx, ability, icon_bundle::files())?
                    .image(locked),
            );
        }
        if matches!(self.state, State::Unloaded) {
            self.state = match Self::load(ctx) {
                Ok(icons) => State::Ready(icons),
                Err(cause) => State::Failed(cause),
            };
        }
        let State::Ready(icons) = &self.state else {
            return None;
        };
        Some(icons.get(&ability)?.image(locked))
    }

    pub(super) fn problem(&self) -> Option<&str> {
        match &self.state {
            State::Failed(cause) => Some(cause),
            State::Ready(_) | State::Unloaded => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approved_art_decodes_once_and_does_not_upload_again_for_repeated_or_locked_frames() {
        let context = egui::Context::default();
        context.tex_manager().write().take_delta().clear();
        let mut art = AbilityArt::default();
        assert!(art.image(&context, 1, false).is_some());
        let mut first = context.tex_manager().write().take_delta();
        let uploads = first.set.len();
        first.clear();
        assert_eq!(uploads, 8, "four color and four locked textures");
        for ability in 1..=4 {
            assert!(art.image(&context, ability, false).is_some());
            assert!(art.image(&context, ability, true).is_some());
        }
        assert!(art.problem().is_none());
        assert!(context.tex_manager().write().take_delta().set.is_empty());
    }

    /// Every class ability shows an icon (#1968), uploaded once; an ability the release does not
    /// draw, or whose file does not decode, shows none and is not a problem.
    #[test]
    fn every_class_ability_has_an_icon_and_a_missing_one_leaves_the_slot_its_name() {
        use strum::VariantArray as _;
        let context = egui::Context::default();
        let mut art = AbilityArt::default();
        for &class in mmorpg_core::PlayerClass::VARIANTS {
            for ability in mmorpg_client_model::hud::class_kit(class) {
                assert!(
                    art.image(&context, ability, false).is_some(),
                    "{ability} has no icon"
                );
            }
        }
        context.tex_manager().write().take_delta().clear();
        assert!(art.image(&context, 17, false).is_some());
        assert!(art.image(&context, 17, true).is_some());
        assert!(context.tex_manager().write().take_delta().set.is_empty());

        assert!(art.image(&context, 9_999, false).is_none());
        const BROKEN: crate::bundled::Held = &[("9-64px.png", b"not a PNG")];
        let broken = crate::bundled::Files::held(BROKEN, &crate::bundled::Art::ESSENTIAL);
        assert!(AbilityArt::default().drawn(&context, 9, broken).is_none());
        assert!(art.problem().is_none());
    }

    /// The embedded images are the shared table's abilities and high-DPI files.
    #[test]
    fn embedded_art_is_the_shared_warden_table() {
        use mmorpg_presentation::assets::WARDEN_ICONS;
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/assets/warden-icons");
        assert_eq!(IMAGES.len(), WARDEN_ICONS.len());
        for ((ability, bytes), icon) in IMAGES.into_iter().zip(WARDEN_ICONS) {
            assert_eq!(ability, icon.ability);
            assert_eq!(bytes, std::fs::read(directory.join(icon.high_dpi)).unwrap());
        }
    }
}
