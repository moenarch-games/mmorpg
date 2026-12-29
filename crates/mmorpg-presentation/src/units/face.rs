//! The face detail both clients draw (#1372): what a generic body's published
//! `humanoid-appearance` descriptor (asset-tooling #854, #855) offers for a saved
//! [`mmorpg_core::FaceDetail`] and skin tone, read the same way by the shared resolver
//! ([`super::appearance::PlayerLook`]), the native renderer, the browser (through `mmorpg-wasm`)
//! and the appearance editors.
//!
//! Every capability is the descriptor's, never invented here: the continuous `face.controls`
//! (each a lower and an upper morph target), the `face.presets` (authored control and feature
//! values the editors apply), `complexion.skinTone` over `skinTones.tones`, `complexion.irises`,
//! the `ages` with their morphs and painted skin or wrinkle overlay, and `complexion.overlays`
//! (freckles, wrinkles and scars) with their neutral grey. A value the descriptor does not offer
//! draws nothing and its editor control is hidden, so no control is ever inert; the saved choice is
//! kept. The jaw's width and projection stay the physique's (#1370).

use std::collections::BTreeMap;

use mmorpg_core::{Age, FaceControl, FaceDetail, Iris, Mark};
use serde_json::{Value, json};

/// A normalized control in `[-1, 1]`, 0 neutral.
pub(super) fn signed(value: f32) -> f32 {
    ((value - 0.5) * 2.).clamp(-1., 1.)
}

#[allow(clippy::cast_possible_truncation)]
fn number(value: &Value) -> Option<f32> {
    value
        .as_f64()
        .filter(|value| value.is_finite())
        .map(|value| value as f32)
}

/// The descriptor's control of `control`, when it names both its targets.
fn control_targets(descriptor: &Value, control: FaceControl) -> Option<(&str, &str)> {
    let declared = &descriptor["face"]["controls"][control.key()];
    Some((declared["lower"].as_str()?, declared["upper"].as_str()?))
}

/// The morph weights of `detail`'s controls and age on a body with `descriptor`: each control's
/// lower or upper target by how far it leaves 0.5, then the chosen age option's morphs. Weights are
/// in `[0, 1]`; what the descriptor lacks adds nothing.
#[must_use]
pub fn morph_weights(descriptor: &Value, detail: &FaceDetail) -> BTreeMap<String, f32> {
    let mut weights = BTreeMap::new();
    for control in FaceControl::ALL {
        let Some((lower, upper)) = control_targets(descriptor, control) else {
            continue;
        };
        let value = signed(detail.control_value(control));
        for (target, part) in [(lower, (-value).max(0.)), (upper, value.max(0.))] {
            if part > 0. {
                weights.insert(target.to_owned(), part);
            }
        }
    }
    weights.extend(age_weights(descriptor, detail.age));
    weights
}

/// The descriptor's option of `age`.
fn age_option(descriptor: &Value, age: Age) -> Option<&Value> {
    descriptor["ages"]["options"]
        .as_array()?
        .iter()
        .find(|option| option["id"] == age.option())
}

/// The morph weights of the age option `age` (head, brows and the beards that follow it).
#[must_use]
pub fn age_weights(descriptor: &Value, age: Age) -> BTreeMap<String, f32> {
    age_option(descriptor, age)
        .and_then(|option| option["morphs"].as_object())
        .into_iter()
        .flatten()
        .filter_map(|(target, weight)| Some((target.clone(), number(weight)?)))
        .filter(|(_, weight)| *weight > 0.)
        .collect()
}

/// The painted head skin age of `age` (`headSkins.textures[].age`): `base`, `middle`, `aged` or
/// `weathered`; `base` for a body whose ages paint no skin (the woman's wrinkle overlay instead).
#[must_use]
pub fn age_skin(descriptor: &Value, age: Age) -> &str {
    age_option(descriptor, age)
        .and_then(|option| option["skin"].as_str())
        .unwrap_or("base")
}

/// The `headSkins` material a head wears for the body's skin `skin` (`skin.dark`), the painted
/// age `age_skin` and the stubble shade `stubble` (`dark`, `light`), if one is painted; None
/// keeps the body's authored head.
#[must_use]
pub fn head_skin<'a>(
    descriptor: &'a Value,
    skin: &str,
    age_skin: &str,
    stubble: Option<&str>,
) -> Option<&'a str> {
    descriptor["headSkins"]["textures"]
        .as_array()?
        .iter()
        .find(|texture| {
            texture["skin"] == skin
                && texture["age"] == age_skin
                && texture["stubble"].as_str() == stubble
        })?["material"]
        .as_str()
}

/// The linear base colour factor of skin tone `value` in `[0, 1]`: `complexion.skinTone.stops`
/// of `skinTones.tones`, at `value * (stops - 1)` linearly between neighbours, and the materials
/// it multiplies. None when the descriptor declares no tones.
#[must_use]
pub fn skin_tone(descriptor: &Value, value: f32) -> Option<([f32; 3], Vec<String>)> {
    let tone = &descriptor["complexion"]["skinTone"];
    let tones = descriptor["skinTones"]["tones"].as_array()?;
    let stops: Vec<[f32; 3]> = tone["stops"]
        .as_array()?
        .iter()
        .map(|stop| {
            let factor = tones.iter().find(|tone| tone["id"] == *stop)?["baseColorFactor"]
                .as_array()?
                .clone();
            Some([
                number(factor.first()?)?,
                number(factor.get(1)?)?,
                number(factor.get(2)?)?,
            ])
        })
        .collect::<Option<_>>()?;
    let last = stops.len().checked_sub(1)?;
    #[allow(clippy::cast_precision_loss)]
    let at = value.clamp(0., 1.) * last as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let below = (at.floor() as usize).min(last);
    let above = (below + 1).min(last);
    #[allow(clippy::cast_precision_loss)]
    let t = at - below as f32;
    let factor = std::array::from_fn(|i| stops[below][i] + (stops[above][i] - stops[below][i]) * t);
    let materials = tone["materials"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|material| material.as_str().map(str::to_owned))
        .collect();
    Some((factor, materials))
}

/// The eye material and the complexion material whose base colour texture it takes for `iris`;
/// None for the eye's own (brown) texture or an iris the descriptor lacks.
#[must_use]
pub fn iris(descriptor: &Value, iris: Iris) -> Option<(&str, &str)> {
    let irises = &descriptor["complexion"]["irises"];
    let id = format!("iris.{}", iris.key());
    if irises["default"] == id.as_str() {
        return None;
    }
    let option = irises["options"]
        .as_array()?
        .iter()
        .find(|option| option["id"] == id.as_str())?;
    Some((irises["material"].as_str()?, option["material"].as_str()?))
}

/// The complexion overlays a head with `detail` wears (`complexion.overlays`): each complexion
/// material and its weight in `(0, 1]`, the chosen marks and the age option's own (the woman's
/// wrinkles), the stronger where both name one. In mark order.
#[must_use]
pub fn overlays(descriptor: &Value, detail: &FaceDetail) -> Vec<(String, f32)> {
    let declared = &descriptor["complexion"]["overlays"]["options"];
    let age = age_option(descriptor, detail.age).map(|option| &option["overlays"]);
    Mark::ALL
        .into_iter()
        .filter_map(|mark| {
            let option = declared
                .as_array()?
                .iter()
                .find(|option| option["id"] == mark.overlay())?;
            let aged = age.and_then(|overlays| number(&overlays[mark.overlay()]));
            let weight = detail.mark(mark).max(aged.unwrap_or(0.)).min(1.);
            (weight > 0.).then(|| Some((option["material"].as_str()?.to_owned(), weight)))?
        })
        .collect()
}

/// The overlays' head material and neutral grey (`complexion.overlays.material`, `neutral`):
/// the head's base colour is multiplied by `mix(1, overlay / neutral, weight)` per overlay.
#[must_use]
pub fn overlay_target(descriptor: &Value) -> Option<(&str, f32)> {
    let overlays = &descriptor["complexion"]["overlays"];
    Some((
        overlays["material"].as_str()?,
        number(&overlays["neutral"]).filter(|neutral| *neutral > 0.)?,
    ))
}

/// The editor capability metadata of a body's face (#1372, for the browser editor now and the
/// native one of #1374), from its `descriptor`: the controls it declares (`{id, label, group}` in
/// the descriptor's order), the skin tone's stops with their swatches, the irises, ages and marks
/// it offers by their stable keys, and its authored presets (control values in `[0, 1]` and
/// feature options). A capability the descriptor lacks is left out, so no editor offers an inert
/// control.
#[must_use]
pub fn editor_options(descriptor: &Value) -> Value {
    let face = &descriptor["face"];
    let order: Vec<&str> = face["controlOrder"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut controls: Vec<FaceControl> = FaceControl::ALL
        .into_iter()
        .filter(|control| control_targets(descriptor, *control).is_some())
        .collect();
    controls.sort_by_key(|control| order.iter().position(|key| *key == control.key()));
    let controls: Vec<Value> = controls
        .into_iter()
        .map(|control| {
            let declared = &face["controls"][control.key()];
            json!({
                "id": control.key(),
                "label": declared["label"].as_str().unwrap_or(control.key()),
                "group": declared["group"].as_str().unwrap_or("face"),
            })
        })
        .collect();
    let irises: Vec<Value> = Iris::ALL
        .into_iter()
        .filter_map(|iris| {
            let id = format!("iris.{}", iris.key());
            let option = descriptor["complexion"]["irises"]["options"]
                .as_array()?
                .iter()
                .find(|option| option["id"] == id.as_str())?;
            Some(json!({"id": iris.key(), "label": option["label"]}))
        })
        .collect();
    let ages: Vec<Value> = Age::ALL
        .into_iter()
        .filter_map(|age| {
            let option = age_option(descriptor, age)?;
            Some(json!({"id": age.key(), "label": option["label"]}))
        })
        .collect();
    let marks: Vec<Value> = Mark::ALL
        .into_iter()
        .filter_map(|mark| {
            let option = descriptor["complexion"]["overlays"]["options"]
                .as_array()?
                .iter()
                .find(|option| option["id"] == mark.overlay())?;
            Some(json!({"id": mark.key(), "label": option["label"], "group": option["group"]}))
        })
        .collect();
    let tones = descriptor["skinTones"]["tones"].as_array();
    let skin_tone = skin_tone(descriptor, 0.).map(|_| {
        let stops: Vec<Value> = descriptor["complexion"]["skinTone"]["stops"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|stop| {
                let tone = tones?.iter().find(|tone| tone["id"] == *stop)?;
                Some(json!({"id": stop, "label": tone["label"], "factor": tone["baseColorFactor"]}))
            })
            .collect();
        json!({"stops": stops, "default": f32::from(mmorpg_core::DEFAULT_SKIN_TONE) / 255.})
    });
    let presets: Vec<Value> = face["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|preset| {
            let controls: serde_json::Map<String, Value> = preset["controls"]
                .as_object()?
                .iter()
                .filter(|(key, _)| FaceControl::from_key(key).is_some())
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Some(json!({
                "id": preset["id"],
                "label": preset["label"],
                "controls": controls,
                "features": preset["features"],
            }))
        })
        .collect();
    json!({
        "controls": controls,
        "skinTone": skin_tone,
        "irises": irises,
        "ages": ages,
        "marks": marks,
        "presets": presets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::value_byte;

    fn descriptor() -> Value {
        json!({
            "face": {
                "controlOrder": ["faceWidth", "noseTip", "jawWidth"],
                "controls": {
                    "faceWidth": {"label": "Face width", "group": "face",
                        "lower": "face.width.narrow", "upper": "face.width.wide"},
                    "noseTip": {"label": "Nose tip", "group": "nose",
                        "lower": "nose.tip.down", "upper": "nose.tip.up"},
                    "jawWidth": {"lower": "face.narrow", "upper": "face.broad"},
                },
                "presets": [{"id": "face.preset.stern", "label": "Stern",
                    "controls": {"noseTip": 0.3, "jawWidth": 0.9}, "features": {"face": "face.broad"}}],
            },
            "ages": {"options": [
                {"id": "age.base", "label": "Adult", "morphs": {}, "skin": "base"},
                {"id": "age.old", "label": "Old", "morphs": {"age.old": 1}, "skin": "aged",
                    "overlays": {"overlay.wrinkles": 0.6}},
            ]},
            "skinTones": {"tones": [
                {"id": "tone.fair", "label": "Fair", "baseColorFactor": [1.0, 1.0, 1.0, 1]},
                {"id": "tone.deep", "label": "Deep", "baseColorFactor": [0.2, 0.1, 0.0, 1]},
            ]},
            "complexion": {
                "skinTone": {"stops": ["tone.fair", "tone.deep"], "materials": ["MI_Skin"]},
                "irises": {"default": "iris.brown", "material": "MI_Eyes", "options": [
                    {"id": "iris.brown", "label": "Brown", "material": "iris.brown"},
                    {"id": "iris.blue", "label": "Blue", "material": "iris.blue"},
                ]},
                "overlays": {"material": "MI_Skin", "neutral": 0.2, "options": [
                    {"id": "overlay.freckles", "label": "Freckles", "group": "freckles",
                        "material": "overlay.freckles"},
                    {"id": "overlay.wrinkles", "label": "Wrinkles", "group": "age",
                        "material": "overlay.wrinkles"},
                ]},
            },
            "headSkins": {"textures": [
                {"skin": "skin.dark", "age": "aged", "material": "skin.dark.aged"},
                {"skin": "skin.dark", "age": "aged", "stubble": "dark",
                    "material": "skin.dark.aged.stubble.dark"},
            ]},
        })
    }

    #[test]
    fn controls_and_age_become_the_descriptors_morphs() {
        let descriptor = descriptor();
        assert!(morph_weights(&descriptor, &FaceDetail::DEFAULT).is_empty());
        let mut detail = FaceDetail::DEFAULT;
        detail.controls[FaceControl::FaceWidth as usize] = value_byte(1.);
        detail.controls[FaceControl::NoseTip as usize] = value_byte(0.25);
        // A control the body does not declare draws nothing.
        detail.controls[FaceControl::EyeSize as usize] = value_byte(1.);
        detail.age = Age::Old;
        let weights = morph_weights(&descriptor, &detail);
        assert_eq!(weights.get("face.width.wide"), Some(&1.));
        assert!((weights["nose.tip.down"] - 0.5).abs() < 0.01);
        assert_eq!(weights.get("age.old"), Some(&1.));
        assert_eq!(weights.len(), 3, "{weights:?}");
        assert_eq!(age_skin(&descriptor, Age::Old), "aged");
        assert_eq!(age_skin(&descriptor, Age::Young), "base", "an age it lacks");
        assert_eq!(
            head_skin(&descriptor, "skin.dark", "aged", Some("dark")),
            Some("skin.dark.aged.stubble.dark")
        );
        assert_eq!(
            head_skin(&descriptor, "skin.dark", "aged", None),
            Some("skin.dark.aged")
        );
        assert_eq!(head_skin(&descriptor, "skin.dark", "base", None), None);
    }

    #[test]
    fn complexion_follows_the_descriptor() {
        let descriptor = descriptor();
        let (fair, materials) = skin_tone(&descriptor, 0.).unwrap();
        assert_eq!(
            (fair, materials),
            ([1., 1., 1.], vec!["MI_Skin".to_owned()])
        );
        let (half, _) = skin_tone(&descriptor, 0.5).unwrap();
        assert!((half[0] - 0.6).abs() < 1e-6 && (half[2] - 0.5).abs() < 1e-6);
        assert_eq!(skin_tone(&json!({}), 0.5), None);
        assert_eq!(iris(&descriptor, Iris::Brown), None, "the eye's own");
        assert_eq!(
            iris(&descriptor, Iris::Blue),
            Some(("MI_Eyes", "iris.blue"))
        );
        assert_eq!(iris(&descriptor, Iris::Green), None, "not offered");
        let mut detail = FaceDetail {
            age: Age::Old,
            ..FaceDetail::DEFAULT
        };
        detail.marks[Mark::Freckles as usize] = 255;
        detail.marks[Mark::Wrinkles as usize] = 51;
        detail.marks[Mark::NoseScar as usize] = 255;
        assert_eq!(
            overlays(&descriptor, &detail),
            vec![
                ("overlay.freckles".to_owned(), 1.),
                ("overlay.wrinkles".to_owned(), 0.6)
            ],
            "the age's wrinkles are stronger; the body has no nose scar"
        );
        assert_eq!(overlay_target(&descriptor), Some(("MI_Skin", 0.2)));
    }

    #[test]
    fn the_editor_offers_only_what_the_body_declares() {
        let options = editor_options(&descriptor());
        let ids = |key: &str| -> Vec<String> {
            options[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|option| option["id"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(ids("controls"), ["faceWidth", "noseTip"]);
        assert_eq!(ids("irises"), ["brown", "blue"]);
        assert_eq!(ids("ages"), ["adult", "old"]);
        assert_eq!(ids("marks"), ["freckles", "wrinkles"]);
        assert_eq!(options["skinTone"]["stops"].as_array().unwrap().len(), 2);
        assert_eq!(
            options["presets"][0]["controls"],
            json!({"noseTip": 0.3}),
            "the jaw's width stays the physique's"
        );
        assert_eq!(editor_options(&json!({}))["skinTone"], Value::Null);
    }
}
