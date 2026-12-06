//! The Ranger figures' `humanoid-appearance` presets both clients draw: each figure bundle's own
//! (the male residents', and Tanner Hilda Brook's on the female figure, #493), the game's
//! humanoid enemy presets ([`ENEMY_PRESET_IDS`], #39) authored over the male outfits, and a
//! unit's own seeded variation of a shared preset (asset-tooling #380). The browser reads them
//! through `mmorpg-wasm`, the native client directly, so a guard or bandit is the same man in
//! both. Presentation only, never read by gameplay.
use super::imported::Figure;
use serde_json::{Map, Value, json};

/// The Redbrand band's red on the outfits' `faction` materials (linear).
const REDBRAND_RED: [f64; 4] = [0.3, 0.025, 0.02, 1.];

/// The Redbrand faction kit (asset-tooling #517, #522): its rolling release's directory beside
/// the figures (`characters/redbrand.kit`) and the name of its descriptor attachment.
pub const REDBRAND_KIT: &str = "redbrand.kit";
pub const REDBRAND_KIT_DESCRIPTOR: &str = "redbrand-descriptor";

/// The hair and beard kit (#677, asset-tooling #517, #525): its rolling release's directory
/// beside the figures (`characters/hair.kit`) and the name of its descriptor attachment.
pub const HAIR_KIT: &str = "hair.kit";
pub const HAIR_KIT_DESCRIPTOR: &str = "hair-descriptor";

/// The kit's outfit the bandits and crossbowmen wear when the kit is present (#675).
pub const REDBRAND_OUTFIT: &str = "outfit.redbrand";

/// The ids of [`enemy_presets`], in order (`imported::Resident::preset`).
pub const ENEMY_PRESET_IDS: [&str; 7] = [
    "enemy.marauder",
    "enemy.redbrand.bandit",
    "enemy.redbrand.crossbowman",
    "enemy.redbrand.brute",
    "enemy.redbrand.garrick",
    "enemy.redbrand.thorn",
    "enemy.redbrand.deserter",
];

/// The humanoid enemies' presets (#39), authored over the bundle's own outfits, armour,
/// headwear, hair, beards and face options. With the Redbrand kit (`redbrand`, #675) the bandits
/// and crossbowmen wear its [`REDBRAND_OUTFIT`] (coat, red mantle, belt and bracers, tinted by
/// the preset's faction colour); without it they keep the soldier's gambeson. The brutes and
/// Garrick keep the knight's plate. The marauders, bandits, crossbowmen and brutes each wear their
/// own seeded variation ([`vary_preset`]); Garrick wears his as authored. Weapons come from the
/// shared presenter's loadout.
#[must_use]
pub fn enemy_presets(redbrand: bool) -> Vec<Value> {
    let mut presets = soldier_enemy_presets();
    if redbrand {
        for preset in &mut presets {
            if preset["outfit"] == "outfit.soldier"
                && let Some(preset) = preset.as_object_mut()
            {
                preset.insert("outfit".into(), REDBRAND_OUTFIT.into());
                preset.remove("hiddenArmor");
            }
        }
    }
    presets
}

/// [`enemy_presets`] without the Redbrand kit.
fn soldier_enemy_presets() -> Vec<Value> {
    vec![
        // Ragged farmhands turned raiders: a smock, long unkempt hair and a full beard.
        json!({ "id": "enemy.marauder", "outfit": "outfit.farmer", "skin": "skin.dark",
            "hair": "hair.long", "tint": "tint.black", "facialHair": ["beard.full"],
            "face": { "eyes": "eyes.narrow", "face": "face.narrow", "mouth": "mouth.thin", "nose": "nose.long" } }),
        // The rank and file: the soldier's gambeson and sash in Redbrand red, bareheaded.
        json!({ "id": "enemy.redbrand.bandit", "outfit": "outfit.soldier", "skin": "skin.light",
            "hair": "hair.buzzed", "tint": "tint.brown", "facialHair": ["beard.short"],
            "hiddenArmor": ["soldier.kettle-hat"], "faction": REDBRAND_RED,
            "face": { "eyes": "eyes.base", "face": "face.base", "mouth": "mouth.thin", "nose": "nose.broad" } }),
        // The outriders keep the kettle hat.
        json!({ "id": "enemy.redbrand.crossbowman", "outfit": "outfit.soldier", "skin": "skin.dark",
            "hair": "hair.buzzed", "tint": "tint.black", "facialHair": ["beard.moustache"],
            "faction": REDBRAND_RED,
            "face": { "eyes": "eyes.narrow", "face": "face.narrow", "mouth": "mouth.base", "nose": "nose.long" } }),
        // The shield-bearers: knight's plate in Redbrand red under the Ironcrest helm.
        json!({ "id": "enemy.redbrand.brute", "outfit": "outfit.knight", "skin": "skin.dark",
            "headwear": "equipment.helm.ironcrest", "tint": "tint.black", "facialHair": ["beard.full"],
            "hiddenArmor": ["knight.bascinet"], "faction": REDBRAND_RED,
            "face": { "eyes": "eyes.base", "face": "face.broad", "mouth": "mouth.full", "nose": "nose.broad" } }),
        // Garrick Redbrand: bareheaded in plate and a deeper crimson, long black hair and a full beard.
        json!({ "id": "enemy.redbrand.garrick", "outfit": "outfit.knight", "skin": "skin.light",
            "hair": "hair.long", "tint": "tint.black", "facialHair": ["beard.full", "beard.moustache"],
            "hiddenArmor": ["knight.bascinet"], "faction": [0.42, 0.015, 0.015, 1],
            "face": { "eyes": "eyes.narrow", "face": "face.broad", "mouth": "mouth.thin", "nose": "nose.broad" } }),
        // Captain Ulric Thorn (#404): Garrick's plate gone near-black and scarred, cropped grey
        // hair and a short beard; intimidation in the colour, a stand-in recolour of the band.
        json!({ "id": "enemy.redbrand.thorn", "outfit": "outfit.knight", "skin": "skin.light",
            "hair": "hair.buzzed", "tint": "tint.grey", "facialHair": ["beard.short"],
            "hiddenArmor": ["knight.bascinet"], "faction": [0.09, 0.02, 0.03, 1],
            "face": { "eyes": "eyes.base", "face": "face.narrow", "mouth": "mouth.thin", "nose": "nose.long" } }),
        // The Redbrand Deserter (#1388): the rank and file's coat, its red faded to rust in the
        // woods, bareheaded with long unkept hair and a full beard.
        json!({ "id": "enemy.redbrand.deserter", "outfit": "outfit.soldier", "skin": "skin.light",
            "hair": "hair.long", "tint": "tint.brown", "facialHair": ["beard.full"],
            "hiddenArmor": ["soldier.kettle-hat"], "faction": [0.16, 0.06, 0.035, 1],
            "face": { "eyes": "eyes.narrow", "face": "face.broad", "mouth": "mouth.thin", "nose": "nose.broad" } }),
    ]
}

/// The `humanoid-appearance` a figure's characters are drawn from: its bundle's own, with the
/// game's enemy presets beside the male figure's (they wear his outfits, beards and headwear).
/// `kit` is the Redbrand kit's `redbrand-kit-descriptor-v1` when the kit was fetched: its
/// outfits and morph variants join the male's ([`with_kit`]) and the bandits wear its outfit.
/// The female figure's bundle (asset-tooling #378) is drawn as published: her residents' presets
/// (`resident.tanner`, #493) and no male-only options. `hair_kit` is the hair kit's
/// `hair-kit-descriptor-v1` when the kit was fetched: its pieces are the male's hair and beards
/// ([`with_hair_kit`]). `textured` is the textured hair kit's descriptor (#1373, asset-tooling
/// #557) when it was fetched: its styles fitted to the figure's head join either figure's
/// ([`with_textured_hair_kit`]).
#[must_use]
pub fn figure_appearance(
    figure: Figure,
    appearance: &Value,
    kit: Option<&Value>,
    hair_kit: Option<&Value>,
    textured: Option<&Value>,
) -> Value {
    let value = own_figure_appearance(figure, appearance, kit, hair_kit);
    match textured {
        Some(textured) => with_textured_hair_kit(&value, textured, textured_variant(figure)),
        None => value,
    }
}

/// The textured hair kit's fit variant of `figure`'s head.
#[must_use]
pub const fn textured_variant(figure: Figure) -> &'static str {
    match figure {
        Figure::Male => "male",
        Figure::Female => "female",
    }
}

/// `appearance` with the textured hair kit's styles (#1373, asset-tooling #557) for the fit
/// `variant` (`male`, `female`) after its own hair: each its kit entry, tint materials and the
/// chains (`secondary`) of that fit, its only variant `variant`. A style the appearance already
/// lists keeps the appearance's row.
#[must_use]
pub fn with_textured_hair_kit(appearance: &Value, kit: &Value, variant: &str) -> Value {
    let mut value = appearance.clone();
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    let hair = object
        .entry("hair")
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(own) = hair.as_array_mut() else {
        return value;
    };
    for style in list(&kit["hair"]) {
        if !list(&style["variants"]).iter().any(|fit| fit == variant)
            || own.iter().any(|row| row["entry"] == style["entry"])
        {
            continue;
        }
        let secondary = &style["secondary"][variant];
        own.push(json!({
            "id": style["id"],
            "entry": style["entry"],
            "label": style["label"],
            "socket": style["socket"],
            "tintMaterials": style["tintMaterials"],
            "variants": [variant],
            "secondary": if secondary.is_array() { secondary.clone() } else { json!([]) },
        }));
    }
    value
}

fn own_figure_appearance(
    figure: Figure,
    appearance: &Value,
    kit: Option<&Value>,
    hair_kit: Option<&Value>,
) -> Value {
    if figure == Figure::Female {
        return appearance.clone();
    }
    let kit = kit.filter(|kit| {
        list(&kit["outfits"])
            .iter()
            .any(|outfit| outfit["id"] == REDBRAND_OUTFIT)
    });
    let mut value = kit.map_or_else(|| appearance.clone(), |kit| with_kit(appearance, kit));
    if let Some(hair_kit) = hair_kit {
        value = with_hair_kit(&value, hair_kit);
    }
    if let Some(object) = value.as_object_mut() {
        let presets = object
            .entry("presets")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = presets.as_array_mut() {
            list.extend(enemy_presets(kit.is_some()));
        }
    }
    value
}

/// `appearance` with a faction kit's descriptor merged in (asset-tooling #522): its `outfits`
/// replace the bundle's own of the same id (their skins name the kit `entry` each variant is
/// drawn from), its `morphs.face.variants` join `face.variants`, and its `morphs.variety`
/// variants join `ages.variants` and `builds.variants` and its entries `builds.entries`.
#[must_use]
pub fn with_kit(appearance: &Value, kit: &Value) -> Value {
    let mut value = appearance.clone();
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    let outfits = list(&kit["outfits"]);
    if let Some(own) = object
        .entry("outfits")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
    {
        own.retain(|outfit| !outfits.iter().any(|kit| kit["id"] == outfit["id"]));
        own.extend(outfits.iter().cloned());
    }
    let morphs = &kit["morphs"];
    for (section, field, items) in [
        ("face", "variants", &morphs["face"]["variants"]),
        ("ages", "variants", &morphs["variety"]["variants"]),
        ("builds", "variants", &morphs["variety"]["variants"]),
        ("builds", "entries", &morphs["variety"]["entries"]),
    ] {
        let Some(own) = object
            .get_mut(section)
            .and_then(|section| section.get_mut(field))
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        for item in list(items) {
            if !own.contains(item) {
                own.push(item.clone());
            }
        }
    }
    value
}

/// `appearance` wearing the hair kit's pieces (#677, asset-tooling #525): the kit's `hair` and
/// `facialHair` replace the bundle's. Each piece is its own kit entry, so `facialHair` has no
/// shared `entry` and each beard option names its own. The keys are the bundle's option ids, so
/// presets keep working.
#[must_use]
pub fn with_hair_kit(appearance: &Value, kit: &Value) -> Value {
    let mut value = appearance.clone();
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    if !list(&kit["hair"]).is_empty() {
        object.insert("hair".into(), kit["hair"].clone());
    }
    if !list(&kit["facialHair"]["options"]).is_empty() {
        object.insert("facialHair".into(), kit["facialHair"].clone());
    }
    value
}

/// The tintable texture variant every hairstyle is drawn in.
pub const HAIR_VARIANT: &str = "hair-1";

/// The hair entries the bundle offers in the tintable [`HAIR_VARIANT`], in its order.
#[must_use]
pub fn tintable_hair(appearance: &Value) -> Vec<String> {
    list(&appearance["hair"])
        .iter()
        .filter(|style| {
            // The bundle's records list `textures`, the hair kit's `variants`.
            list(&style["textures"])
                .iter()
                .any(|texture| texture["variant"] == HAIR_VARIANT)
                || list(&style["variants"])
                    .iter()
                    .any(|variant| variant == HAIR_VARIANT)
        })
        .filter_map(|style| style["entry"].as_str().map(str::to_owned))
        .collect()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The string `id`s of a list of options.
fn ids(value: &Value) -> Vec<String> {
    list(value)
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect()
}

/// One UTF-16 unit of a seed string into the FNV-1a state.
fn mix(state: u32, unit: u16) -> u32 {
    (state ^ u32::from(unit)).wrapping_mul(16_777_619)
}

/// A small deterministic generator (mulberry32) over a string seed, bit-for-bit the browser's
/// former `seeded`.
pub(crate) struct Seeded(u32);

impl Seeded {
    pub(crate) fn new(seed: &str) -> Self {
        Self(seed.encode_utf16().fold(2_166_136_261_u32, mix))
    }

    /// [`Self::new`] of `"{key}#{seed}"`, without building the string: a unit's look is drawn
    /// every frame.
    pub(crate) fn keyed(key: &str, seed: u32) -> Self {
        let mut digits = [0_u16; 10];
        let mut len = 0;
        let mut rest = seed;
        loop {
            // A decimal digit, in 0..10: clippy sees the bound.
            let digit = (rest % 10) as u16;
            digits[len] = u16::from(b'0') + digit;
            len += 1;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let state = key.encode_utf16().fold(2_166_136_261_u32, mix);
        let state = mix(state, u16::from(b'#'));
        Self(digits[..len].iter().rev().copied().fold(state, mix))
    }

    pub(crate) fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let state = self.0;
        let mut t = (state ^ (state >> 15)).wrapping_mul(1 | state);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.
    }

    /// One of `items`; a draw is spent even on an empty list.
    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        let at = self.next() * items.len() as f64;
        items.get(at as usize)
    }
}

/// A unit's own random-but-fixed variation of the preset `id` (asset-tooling #380: "not every
/// man the same man with a different costume"): the preset's outfit, headwear, faction and hidden
/// armour stay, while skin, hairstyle (of [`tintable_hair`]), hair tint (the beards follow it),
/// facial hair, face features and, where the bundle offers them, age, build, height, skin tone and
/// head-skin stubble are drawn from the bundle's `humanoid-appearance` options by `seed`. The same seed always gives
/// the same man. None when `appearance` has no preset `id`.
#[must_use]
pub fn vary_preset(appearance: &Value, id: &str, seed: u32) -> Option<Value> {
    let hair_styles = tintable_hair(appearance);
    let base = list(&appearance["presets"])
        .iter()
        .find(|preset| preset["id"] == id)?;
    let mut random = Seeded::new(&format!("{id}#{seed}"));
    let mut own: Map<String, Value> = base.as_object()?.clone();
    let outfit = list(&appearance["outfits"])
        .iter()
        .find(|outfit| outfit["id"] == base["outfit"]);
    let skins: Vec<String> = outfit
        .map(|outfit| list(&outfit["skins"]))
        .unwrap_or_default()
        .iter()
        .filter(|skin| skin["variant"].is_string())
        .filter_map(|skin| skin["id"].as_str().map(str::to_owned))
        .collect();
    let skin = random.pick(&skins).cloned();
    let beards = ids(&appearance["facialHair"]["options"]);
    let moustaches: Vec<String> = beards
        .iter()
        .filter(|beard| beard.contains("moustache") || beard.contains("walrus"))
        .cloned()
        .collect();
    let beard = if random.next() < 0.2 {
        None
    } else {
        random.pick(&beards).cloned()
    };
    let facial_hair: Vec<String> = match beard {
        None => Vec::new(),
        Some(beard) => {
            if !moustaches.contains(&beard) && !moustaches.is_empty() && random.next() < 0.35 {
                let moustache = random.pick(&moustaches).cloned();
                [beard].into_iter().chain(moustache).collect()
            } else {
                vec![beard]
            }
        }
    };
    let mut face = base["face"].as_object().cloned().unwrap_or_default();
    for feature in list(&appearance["face"]["features"]) {
        let option = random.pick(&ids(&feature["options"])).cloned();
        if let (Some(feature), Some(option)) = (feature["id"].as_str(), option) {
            face.insert(feature.to_owned(), Value::String(option));
        }
    }
    let skin_tones = &appearance["skinTones"];
    let skin_value = skin
        .clone()
        .map_or_else(|| base["skin"].clone(), Value::String);
    let tones = if skin_tones["skin"] == skin_value && !skin_value.is_null() {
        ids(&skin_tones["tones"])
    } else {
        Vec::new()
    };
    let heights = &appearance["heights"];
    if let Some(skin) = skin {
        own.insert("skin".into(), Value::String(skin));
    }
    let hooded = base["headwear"].as_str().is_some_and(|hat| !hat.is_empty());
    if !hooded && let Some(hair) = random.pick(&hair_styles) {
        own.insert("hair".into(), Value::String(hair.clone()));
    }
    if let Some(tint) = random.pick(&ids(&appearance["tints"])) {
        own.insert("tint".into(), Value::String(tint.clone()));
    }
    own.insert("facialHair".into(), json!(facial_hair));
    own.insert("face".into(), Value::Object(face));
    let mut optional = |key: &str, value: Option<Value>| match value {
        Some(value) => {
            own.insert(key.into(), value);
        }
        None => {
            own.remove(key);
        }
    };
    optional(
        "age",
        random
            .pick(&ids(&appearance["ages"]["options"]))
            .map(|v| json!(v)),
    );
    optional(
        "build",
        random
            .pick(&ids(&appearance["builds"]["options"]))
            .map(|v| json!(v)),
    );
    optional("tone", random.pick(&tones).map(|v| json!(v)));
    let height = match (heights["min"].as_f64(), heights["max"].as_f64()) {
        (Some(min), Some(max)) if max > min => Some(json!(min + random.next() * (max - min))),
        _ => None,
    };
    optional("height", height);
    // Half the men show stubble in the painted head skin when the bundle has head skins.
    let stubble = !appearance["headSkins"].is_null() && random.next() < 0.5;
    optional("stubble", stubble.then_some(Value::Bool(true)));
    Some(Value::Object(own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mulberry32_matches_the_browser_generator() {
        // `seeded("resident.guard#3")` in the browser's former JavaScript.
        let mut random = Seeded::new("resident.guard#3");
        let draws: Vec<f64> = (0..3).map(|_| random.next()).collect();
        assert_eq!(
            draws,
            [
                0.205_510_765_546_932_82,
                0.134_662_900_352_850_56,
                0.920_486_883_027_479
            ]
        );
        for (key, seed) in [
            ("resident.guard", 3),
            ("enemy.marauder", 0),
            ("x", 4_000_000_123),
        ] {
            let mut keyed = Seeded::keyed(key, seed);
            let mut built = Seeded::new(&format!("{key}#{seed}"));
            assert_eq!(keyed.next(), built.next(), "{key}#{seed}");
        }
    }

    #[test]
    fn a_varied_preset_keeps_its_gear_and_draws_the_rest() {
        let appearance = figure_appearance(
            Figure::Male,
            &json!({
                "presets": [],
                "outfits": [{ "id": "outfit.soldier", "skins": [
                    { "id": "skin.dark", "variant": "outfit.soldier" },
                    { "id": "skin.light", "variant": "outfit.soldier.skin.light" }] }],
                "tints": [{ "id": "tint.black" }, { "id": "tint.grey" }],
                "facialHair": { "options": [{ "id": "beard.full" }, { "id": "beard.moustache" }] },
            }),
            None,
            None,
            None,
        );
        let own = vary_preset(&appearance, "enemy.redbrand.bandit", 7).expect("the bandit preset");
        assert_eq!(own["outfit"], "outfit.soldier");
        assert_eq!(own["faction"], json!(REDBRAND_RED));
        assert_eq!(own["hiddenArmor"], json!(["soldier.kettle-hat"]));
        assert_eq!(
            vary_preset(&appearance, "enemy.redbrand.bandit", 7),
            Some(own)
        );
        assert!(vary_preset(&appearance, "enemy.unknown", 7).is_none());
    }

    #[test]
    fn the_hair_kit_replaces_the_male_hair_and_beards() {
        let bundle = json!({
            "hair": [{ "entry": "hair.long", "textures": [{ "variant": "hair-2" }] }],
            "facialHair": { "entry": "facial-hair.beards", "options": [{ "id": "beard.full", "node": "beard.full" }] },
        });
        let kit = json!({
            "hair": [{ "entry": "hair.long", "variants": ["hair-1", "hair-2"] }],
            "facialHair": { "followsHairTint": true, "options": [{ "id": "beard.full", "entry": "beard.full" }] },
        });
        let male = figure_appearance(Figure::Male, &bundle, None, Some(&kit), None);
        assert_eq!(male["hair"], kit["hair"]);
        assert_eq!(male["facialHair"]["options"][0]["entry"], "beard.full");
        assert!(male["facialHair"]["entry"].is_null());
        assert_eq!(tintable_hair(&male), vec!["hair.long".to_owned()]);
        // Without the kit, and on the female figure, the bundle's stay.
        let kept = figure_appearance(Figure::Male, &bundle, None, None, None);
        assert_eq!(kept["facialHair"]["entry"], "facial-hair.beards");
        assert_eq!(
            figure_appearance(Figure::Female, &bundle, None, Some(&kit), None),
            bundle
        );
    }

    #[test]
    fn the_textured_kit_joins_either_figure_in_its_fit() {
        let bundle =
            json!({ "hair": [{ "entry": "hair.long", "textures": [{ "variant": "hair-1" }] }] });
        let kit = json!({ "hair": [{
            "id": "hair.box-braids", "entry": "hair.box-braids", "socket": "head.hair",
            "variants": ["male", "female"], "tintMaterials": ["MI_Hair_Textured"],
            "secondary": { "female": [{ "id": "hair.braids.back", "joints": ["braids_back_01"] }] },
        }] });
        let woman = figure_appearance(Figure::Female, &bundle, None, None, Some(&kit));
        let rows = woman["hair"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["variants"], json!(["female"]));
        assert_eq!(rows[1]["secondary"][0]["joints"][0], "braids_back_01");
        let man = figure_appearance(Figure::Male, &bundle, None, None, Some(&kit));
        assert_eq!(
            man["hair"][1]["secondary"],
            json!([]),
            "no chains in his fit"
        );
        // Textured rows are not in the tintable hair-1 variant the residents draw from.
        assert_eq!(tintable_hair(&woman), vec!["hair.long".to_owned()]);
    }

    #[test]
    fn the_female_figure_keeps_her_own_presets_only() {
        let bundle = json!({ "presets": [{ "id": "resident.tanner", "outfit": "outfit.tanner" }] });
        let female = figure_appearance(Figure::Female, &bundle, None, None, None);
        assert_eq!(female, bundle);
        let male = figure_appearance(Figure::Male, &bundle, None, None, None);
        assert_eq!(male["presets"].as_array().map(Vec::len), Some(8));
        assert_eq!(
            super::super::imported::Resident::of_name("Tanner Hilda Brook")
                .map(super::super::imported::Resident::figure),
            Some(Figure::Female)
        );
    }

    #[test]
    fn the_redbrand_kit_dresses_the_bandits() {
        let bundle = json!({
            "presets": [],
            "outfits": [{ "id": "outfit.soldier" }, { "id": "outfit.redbrand", "variant": "outfit.redbrand" }],
            "face": { "variants": ["default", "outfit.soldier"] },
            "ages": { "variants": ["default"] },
            "builds": { "variants": ["default"], "entries": ["armor.soldier"] },
        });
        let kit = json!({
            "outfits": [{ "id": "outfit.redbrand", "skins": [
                { "id": "skin.dark", "entry": "redbrand.kit.outfit", "variant": "default" }] }],
            "morphs": {
                "face": { "variants": ["default", "skin.light"] },
                "variety": { "variants": ["default", "skin.light"], "entries": ["redbrand.kit.armor"] },
            },
        });
        let male = figure_appearance(Figure::Male, &bundle, Some(&kit), None, None);
        let outfits = list(&male["outfits"]);
        assert_eq!(outfits.len(), 2);
        assert_eq!(outfits[1], kit["outfits"][0]);
        assert_eq!(
            male["face"]["variants"],
            json!(["default", "outfit.soldier", "skin.light"])
        );
        assert_eq!(
            male["builds"]["entries"],
            json!(["armor.soldier", "redbrand.kit.armor"])
        );
        let outfit = |id: &str| {
            list(&male["presets"])
                .iter()
                .find(|preset| preset["id"] == id)
                .map(|preset| preset["outfit"].clone())
        };
        assert_eq!(
            outfit("enemy.redbrand.bandit"),
            Some(json!(REDBRAND_OUTFIT))
        );
        assert_eq!(
            outfit("enemy.redbrand.crossbowman"),
            Some(json!(REDBRAND_OUTFIT))
        );
        assert_eq!(outfit("enemy.redbrand.brute"), Some(json!("outfit.knight")));
        // Without the kit the bandits keep the soldier's gambeson.
        let plain = figure_appearance(Figure::Male, &bundle, None, None, None);
        assert!(
            list(&plain["presets"])
                .iter()
                .all(|preset| preset["outfit"] != REDBRAND_OUTFIT)
        );
    }
}
