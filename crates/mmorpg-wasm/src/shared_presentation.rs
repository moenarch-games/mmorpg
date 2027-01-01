//! The shared presentation tables and curves the browser draws from (#1059): Greyhaven's scene
//! lighting by the sun's height, the day/night clock and what a Ranger figure wears besides its
//! loadout. `mmorpg-presentation` owns them; this only translates them for JavaScript, so the
//! browser keeps only its three.js bindings.

use mmorpg_presentation::{
    clock, lighting,
    look::Look,
    mist,
    quality::Host,
    units::{
        chores::Chores,
        imported::{
            BOLT_GROOVE, BOLT_HAND_SOCKET, BOLT_ITEM, BOLT_SCALE, BOW_DRAW_AXIS, BOW_NOCK_JOINT,
            CROSSBOW_ITEM, CROSSBOW_LEFT_JOINT, Carry, DROP_ARMOR_OUTFIT, HAIR_SOCKET,
            HAIR_VARIANT, HEADWEAR_FIGURE, HairStyle, Hat, Loadout, Outfit, RESIDENT_HEADWEAR,
            THROWABLE_SOCKET, Throwable, UPPER_BODY_ROOT, placements,
        },
        signal,
        sway::HANGING_SOCKETS,
    },
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use strum::VariantArray;
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// Where `loadout`'s items ride with the weapon drawn, sheathed or unknown (`weapon_drawn`)
/// and the bow in hand or not (`imported::placements`, #1089), as JSON `[{"item", "socket",
/// "mode", "place"}]`: for a figure the shared presenter does not pose, such as the character
/// picker's.
///
/// # Errors
///
/// For an unknown loadout name.
#[wasm_bindgen(js_name = carriedPlacements)]
pub fn carried_placements(
    loadout: &str,
    weapon_drawn: Option<bool>,
    bow_in_hand: bool,
) -> Result<String, JsError> {
    let loadout = Loadout::VARIANTS
        .iter()
        .copied()
        .find(|known| known.name() == loadout)
        .ok_or_else(|| {
            JsError::new(&format!("the shared presentation has no loadout {loadout}"))
        })?;
    let carry = Carry {
        weapon_drawn,
        ..Carry::default()
    };
    let placed: Vec<_> = placements(Some(loadout), carry, bow_in_hand)
        .map(|placement| {
            json!({
                "item": placement.item,
                "socket": placement.socket,
                "mode": placement.place.code(),
                "place": placement.place.name(),
            })
        })
        .collect();
    Ok(Value::from(placed).to_string())
}

/// The equipment presentation tables, as JSON: per headwear name its items and sockets, the
/// residents' headwear and the figure headwear is fitted to; per hairstyle its entry, with the
/// tintable variant and slot; the crossbow and its bolt; every chore item on its socket; the
/// signal horn; the bow's nock and draw axis; the throwables dagger carriers hold hidden; the
/// sockets whose items hang and swing; the upper body's root joint; and the outfit whose plates
/// an equipped drop wears.
#[wasm_bindgen(js_name = equipmentTables)]
#[must_use]
pub fn equipment_tables() -> String {
    tables().to_string()
}

fn tables() -> Value {
    let items = |attachments: &[mmorpg_presentation::units::imported::Attachment]| {
        attachments
            .iter()
            .map(|at| json!({ "key": at.item, "socket": at.socket }))
            .collect::<Vec<_>>()
    };
    let headwear: serde_json::Map<_, _> = Hat::ALL
        .iter()
        .map(|hat| (hat.name().to_owned(), Value::from(items(hat.attachments()))))
        .collect();
    let hair: serde_json::Map<_, _> = HairStyle::ALL
        .iter()
        .map(|style| (style.name().to_owned(), Value::from(style.entry())))
        .collect();
    // Each distinct item on its socket: a figure carries every one hidden. The authored table
    // alone: the settlements' days would build the zone's terrain on the page (#1919).
    let chores: BTreeSet<_> = Chores::authored_items()
        .map(|chore| (chore.item, chore.socket))
        .collect();
    let class_trim: serde_json::Map<_, _> = mmorpg_core::PlayerClass::VARIANTS
        .iter()
        .map(|&class| Outfit::new(class, None))
        .map(|outfit| (outfit.preset().to_owned(), json!(outfit.trim())))
        .collect();
    let (translation, rotation) = BOLT_GROOVE;
    json!({
        "headwear": headwear,
        "residentHeadwear": items(&RESIDENT_HEADWEAR),
        "headwearFigure": HEADWEAR_FIGURE.character(),
        "hair": hair,
        "hairVariant": HAIR_VARIANT,
        "hairSocket": HAIR_SOCKET,
        "crossbow": { "key": CROSSBOW_ITEM, "leftJoint": CROSSBOW_LEFT_JOINT },
        "bolt": {
            "key": BOLT_ITEM,
            "handSocket": BOLT_HAND_SOCKET,
            "scale": BOLT_SCALE,
            "groove": { "translation": translation, "rotation": rotation },
        },
        "chores": chores
            .into_iter()
            .map(|(item, socket)| json!({ "item": item, "socket": socket }))
            .collect::<Vec<_>>(),
        "signalHorn": { "item": signal::HORN.item, "socket": signal::HORN.socket },
        "bow": { "nockJoint": BOW_NOCK_JOINT, "drawAxis": BOW_DRAW_AXIS },
        "throwables": {
            "socket": THROWABLE_SOCKET,
            "items": Throwable::ALL.map(Throwable::item),
            "carriers": Loadout::VARIANTS
                .iter()
                .filter(|loadout| loadout.daggers())
                .map(|loadout| loadout.name())
                .collect::<Vec<_>>(),
        },
        "hangingSockets": HANGING_SOCKETS,
        "upperBodyRoot": UPPER_BODY_ROOT,
        "dropArmorOutfit": DROP_ARMOR_OUTFIT,
        "classTrim": class_trim,
        "hairCatalogue": hair_catalogue(),
    })
}

/// The fit catalogue (`units::hair`, #1373) the browser draws a resolved look from: per hairstyle
/// key its entry and each body's fit (`{kit, variant}` or null), per facial hair key its piece
/// (`stubble`, a beard entry or null), each colour key's tint, and the textured kit's directory.
fn hair_catalogue() -> Value {
    use mmorpg_presentation::units::hair::{
        self as catalogue, FacialPiece, Fit, HairKit, TEXTURED_HAIR_KIT,
        TEXTURED_HAIR_KIT_DESCRIPTOR,
    };
    use mmorpg_presentation::units::imported::Figure;
    let fit = |fit: Option<Fit>| {
        fit.map_or(Value::Null, |fit| {
            let kit = match fit.kit {
                HairKit::HairKit => "hair",
                HairKit::Body => "body",
                HairKit::Textured => "textured",
            };
            json!({ "kit": kit, "variant": fit.variant })
        })
    };
    let hair: serde_json::Map<_, _> = catalogue::HAIR
        .iter()
        .map(|row| {
            (
                row.style.key().to_owned(),
                json!({ "entry": row.entry, "male": fit(row.male), "female": fit(row.female) }),
            )
        })
        .collect();
    let facial: serde_json::Map<_, _> = catalogue::FACIAL_HAIR
        .iter()
        .map(|row| {
            let piece = match row.piece {
                FacialPiece::None => Value::Null,
                FacialPiece::Stubble => Value::from("stubble"),
                FacialPiece::Beard(entry) => Value::from(entry),
            };
            (row.option.key().to_owned(), piece)
        })
        .collect();
    let colours: serde_json::Map<_, _> = catalogue::COLOURS
        .iter()
        .map(|row| (row.colour.key().to_owned(), Value::from(row.tint)))
        .collect();
    json!({
        "hair": hair,
        "defaults": {
            "male": catalogue::default_hair(Figure::Male).key(),
            "female": catalogue::default_hair(Figure::Female).key(),
        },
        "facialHair": facial,
        "colours": colours,
        "texturedKit": TEXTURED_HAIR_KIT,
        "texturedDescriptor": TEXTURED_HAIR_KIT_DESCRIPTOR,
    })
}

/// The hour the sky shows at zone `tick` (`clock::sky_hour`): reduced motion steps it hourly.
#[wasm_bindgen(js_name = zoneSkyHour)]
#[must_use]
pub fn zone_sky_hour(tick: u64, animate: bool) -> f32 {
    clock::sky_hour(tick, animate)
}

/// The Pages cycle's hour at `seconds` (`clock::pages_hour`), whose zero is noon.
#[wasm_bindgen(js_name = pagesHour)]
#[must_use]
pub fn pages_hour(seconds: f64, animate: bool) -> f32 {
    clock::pages_hour(seconds, animate)
}

/// The day's fraction since noon at `hour` (`clock::day_fraction`).
#[wasm_bindgen(js_name = dayFraction)]
#[must_use]
pub fn day_fraction(hour: f32) -> f32 {
    clock::day_fraction(hour)
}

/// Whether zone `tick` falls between dusk and dawn (`clock::zone_night`).
#[wasm_bindgen(js_name = isZoneNight)]
#[must_use]
pub fn is_zone_night(tick: u64) -> bool {
    clock::zone_night(tick)
}

/// The graphics preset (`low`, `medium` or `high`) first suggested for the browser on the GPU
/// `renderer` names (`UNMASKED_RENDERER_WEBGL`, else `RENDERER`): `mmorpg_presentation::quality`,
/// the native client's own rule (#1383).
#[wasm_bindgen(js_name = suggestGraphicsQuality)]
#[must_use]
pub fn suggest_graphics_quality(renderer: &str) -> String {
    use mmorpg_presentation::quality::{Host, classify, suggest};
    suggest(classify(renderer), Host::Browser).name().to_owned()
}

/// The lighting constants a renderer binding sets once, as JSON: the sun path, moonlight, the
/// bounce colour, the aerial perspective's per-metre coefficients, the emissive luminance and
/// the browser's sun shadows (`lighting::sun_cascades` for `Host::Browser`, #1573).
#[wasm_bindgen(js_name = lightingTables)]
#[must_use]
pub fn lighting_tables() -> String {
    let (extinction, inscattering) = lighting::fog_coefficients(lighting::FOG_VISIBILITY_METRES);
    let shadows = lighting::SUN_SHADOWS;
    json!({
        "emissiveNits": lighting::EMISSIVE_NITS,
        "sunShadows": {
            "numCascades": lighting::sun_cascades(Host::Browser),
            "minDistance": shadows.min_distance,
            "firstCascadeFarBound": shadows.first_cascade_far_bound,
            "maxDistance": shadows.max_distance,
            "overlapProportion": shadows.overlap_proportion,
            "depthBias": shadows.depth_bias,
            "normalBias": shadows.normal_bias,
        },
        "cascadeUpdateIntervals": lighting::cascade_update_intervals(Host::Browser),
        "minCasterTexels": lighting::MIN_CASTER_TEXELS,
        "noonElevationDegrees": lighting::NOON_ELEVATION_DEGREES,
        "moonLagHours": lighting::MOON_LAG_HOURS,
        "fogVisibilityMetres": lighting::FOG_VISIBILITY_METRES,
        "fogExtinction": extinction,
        "fogInscattering": inscattering,
    })
    .to_string()
}

/// How a placed entry's foliage moves and takes the light (#1705, `mmorpg_presentation::foliage`),
/// for a plant `height` metres tall: empty for an entry that stands still, otherwise its leaves'
/// wind (sway, height, branch, flutter; bark takes it without the flutter) and backlight
/// (diffuse transmission, thickness, forward scatter, its exponent). Once per kit entry.
#[wasm_bindgen(js_name = plantFoliage)]
#[must_use]
pub fn plant_foliage(key: &str, height: f32) -> Vec<f32> {
    use mmorpg_presentation::foliage;
    let Some(kind) = foliage::plant_kind(key) else {
        return Vec::new();
    };
    let wind = foliage::plant_wind(kind, height, true);
    // No backlight (zero transmission) for the meadow's cards; Greyhaven's look's otherwise
    // (#1727), as the native `frame::foliage_material`.
    let light = foliage::backlight(kind).map_or(
        foliage::Backlight {
            diffuse_transmission: 0.,
            thickness: 0.,
            forward_scatter: 0.,
            forward_scatter_exponent: 1.,
        },
        |light| presented_look().backlight(light),
    );
    vec![
        wind.sway,
        wind.height,
        wind.branch,
        wind.flutter,
        light.diffuse_transmission,
        light.thickness,
        light.forward_scatter,
        light.forward_scatter_exponent,
    ]
}

/// The look of the presented zone (#2102, `Look::of_zone`): Greyhaven's, or another terrain
/// zone's own.
fn presented_look() -> &'static Look {
    Look::of_zone(crate::scenery::presented_zone())
}

/// The colour shifts of the presented zone's look (#1727, #2102, `mmorpg_presentation::look`), as the native
/// client draws them: the nature library's leaves (linear tint, then their roughness or -1 to
/// keep the material's), its trunks, roots and rocks (tint), and the ground's layers (tint).
#[wasm_bindgen(js_name = lookMaterials)]
#[must_use]
pub fn look_materials() -> Vec<f32> {
    let look = presented_look();
    let mut out = Vec::with_capacity(10);
    out.extend(look.foliage.tint);
    out.push(look.foliage.roughness.unwrap_or(-1.));
    out.extend(look.wood_and_rock.tint);
    out.extend(look.ground.tint);
    out
}

/// One frame's shared lighting and fog in Greyhaven's look (#1727, `Look::greyhaven`, as the
/// native `frame::scene`), packed as scalars and RGB triples for the
/// Three.js binding. The Outpost grade follows the projected player in Greyhaven, the forest
/// interior's grade the camera's eye (`eye_x`, `eye_z`, #1705), and so does the ground mist
/// (#1713, `mmorpg_presentation::mist`). All of it is in `weather` (#1306,
/// [`crate::weather::weather_at`]; empty for a clear sky), whose clouds follow the grade; after
/// them the mist's volume count (0 without mist),
/// sRGB colour, glow (linear colour and strength), glow exponent, then per volume
/// [`MIST_VOLUME_FLOATS`] floats: 0 and a box's min, max, falloff and edge, or 1 and a sphere's
/// centre and radius, then 0s; last its density.
#[wasm_bindgen(js_name = sceneLight)]
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn scene_light(
    to_sun_up: f32,
    interior: f32,
    sky: bool,
    raw_sunlight: f32,
    hour: f32,
    viewer_x: Option<f64>,
    viewer_z: Option<f64>,
    eye_x: f64,
    eye_z: f64,
    weather: &[f32],
) -> Vec<f32> {
    // Known from the zone: the selection screen lights its first frame long before the scenery is
    // built (#1919).
    let greyhaven = crate::scenery::presented_greyhaven();
    let outpost = match (viewer_x, viewer_z) {
        (Some(x), Some(z)) if greyhaven => lighting::outpost_weight(x, z),
        _ => 0.,
    };
    let forest = if greyhaven && sky {
        mmorpg_presentation::grading::forest_weight(eye_x, eye_z)
    } else {
        0.
    };
    let look = presented_look();
    let mut light = lighting::SceneLight::new(to_sun_up, interior, sky, raw_sunlight, outpost);
    look.light(&mut light);
    let weather = crate::weather::unpacked(weather);
    weather.light(&mut light, interior);
    let mut fog = lighting::Fog::at(hour, outpost);
    look.fog(&mut fog);
    weather.fog(&mut fog);
    let mist = (greyhaven && sky)
        .then(|| mist::greyhaven_fog(eye_x, eye_z, fog.color, light.elevation))
        .flatten()
        .map(|mut mist| {
            look.mist(&mut mist);
            // No sun reaches the mist under closed clouds.
            mist.glow[3] *= 1. - weather.overcast;
            mist
        });
    let volumes = mist.as_ref().map_or(0, |mist| mist.volumes.len());
    let mut out = Vec::with_capacity(SCENE_LIGHT_FLOATS + volumes * MIST_VOLUME_FLOATS);
    out.extend([
        light.ev100,
        light.transmission,
        light.environment_intensity,
        light.bounce_nits,
        f32::from(u8::from(light.sun_shadows)),
        light.ambient_nits,
        light.sun_lux,
        light.moon_lux,
        lighting::FOG_VISIBILITY_METRES / fog.visibility,
    ]);
    out.extend(light.sunlight);
    out.extend(light.ambient_color);
    out.extend(light.sun_color);
    out.extend(light.moon_color);
    out.extend(light.bounce_color);
    out.extend(fog.color);
    // The fog's sun glow (#1698): colour and strength, then exponent.
    out.extend(light.sun_glow);
    out.push(light.sun_glow_exponent);
    // The day's wind (#1705): direction x, z, strength, gust strength, spacing, speed ...
    let wind = weather.wind(mmorpg_presentation::foliage::wind_at(hour));
    out.extend(wind.direction);
    out.extend([
        wind.strength,
        wind.gust_strength,
        wind.gust_spacing,
        wind.gust_speed,
    ]);
    // ... and Greyhaven's grade (`grading::Grade::to_array`) in its look.
    let mut grade = look.grade(light.elevation, forest, interior);
    weather.grade(&mut grade);
    out.extend(grade.to_array());
    // The weather's clouds (#1306): cover, shade, drift x and z; then the closed sky's sRGB
    // colour overhead and at the horizon and its cover. All 0 under a clear sky.
    let clouds = weather.clouds(&wind).filter(|_| sky);
    out.extend(clouds.map_or([0.; 4], |clouds| {
        let [x, z] = clouds.velocity;
        [clouds.coverage, clouds.shade, x, z]
    }));
    let dome = weather.dome(&fog).filter(|_| sky);
    out.extend(dome.map_or([0.; 7], |dome| {
        let ([r, g, b], [hr, hg, hb]) = (dome.zenith, dome.horizon);
        [r, g, b, hr, hg, hb, dome.cover]
    }));
    // The ground mist (#1713): three-lighting's `heightFog` without a layer.
    out.push(volumes as f32);
    match &mist {
        Some(mist) => {
            out.extend(mist.color);
            out.extend(mist.glow);
            out.push(mist.glow_exponent);
            for volume in &mist.volumes {
                match volume.shape {
                    mist::Shape::Box {
                        min,
                        max,
                        falloff,
                        edge,
                    } => {
                        out.push(0.);
                        out.extend(min);
                        out.extend(max);
                        out.extend([falloff, edge]);
                    }
                    mist::Shape::Sphere { centre, radius } => {
                        out.push(1.);
                        out.extend(centre);
                        out.extend([radius, 0., 0., 0., 0.]);
                    }
                }
                out.push(volume.density);
            }
        }
        None => out.extend([0.; 8]),
    }
    // Last, the look's ground under the sky (#2102, three-lighting's `groundAlbedo`), linear.
    out.extend(look.sky_ground.unwrap_or(SKY_GROUND));
    out
}

/// three-lighting's `DEFAULT_SKY.groundAlbedo`, as render-engine's `Sky::default()`.
const SKY_GROUND: [f32; 3] = [0.3; 3];

/// [`scene_light`]'s floats without mist volumes ...
const SCENE_LIGHT_FLOATS: usize = 80;
/// ... and per mist volume.
const MIST_VOLUME_FLOATS: usize = 10;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_name_every_choice_and_the_one_chore_per_item_and_socket() {
        let tables = tables();
        assert_eq!(tables["headwear"]["ranger-cap"][0]["socket"], "head.armor");
        assert_eq!(tables["headwear"]["class"], json!([]));
        assert_eq!(tables["hair"]["parted"], "hair.simple-parted");
        assert_eq!(tables["signalHorn"]["item"], "equipment.tool.signal-horn");
        assert!(!tables["chores"].as_array().unwrap().is_empty());
        assert_eq!(
            scene_light(1., 0., true, 1., 12., None, None, 600., 0., &[]).len(),
            SCENE_LIGHT_FLOATS
        );
        // At the Wolfrun ruins the mist's volumes follow (#1713).
        assert_eq!(
            scene_light(1., 0., true, 1., 12., None, None, -92., 48., &[]).len(),
            SCENE_LIGHT_FLOATS + mist::greyhaven()[0].volumes.len() * MIST_VOLUME_FLOATS
        );
        assert_eq!(
            tables["throwables"]["carriers"],
            json!(["dagger", "dagger.twin", "bow-and-quiver.dagger.twin"])
        );
        assert_eq!(tables["upperBodyRoot"], "spine_01");
    }

    /// The WebGL 2 page draws Greyhaven's look (#1727) as the native frame does: the scene
    /// light, fog and grade it reads, and its leaves' backlight, are the look's.
    #[test]
    fn the_browser_draws_greyhavens_look() {
        let look = Look::greyhaven();
        let to_sun_up = 0.5;
        let v = scene_light(to_sun_up, 0., true, 1., 15., None, None, 600., 0., &[]);
        let mut light = lighting::SceneLight::new(to_sun_up, 0., true, 1., 0.);
        look.light(&mut light);
        let mut fog = lighting::Fog::at(15., 0.);
        look.fog(&mut fog);
        assert_eq!(v[0], light.ev100);
        assert_eq!(v[3], light.bounce_nits);
        assert_eq!(v[15..18], light.sun_color);
        assert_eq!(v[24..27], fog.color);
        assert_eq!(v[8], lighting::FOG_VISIBILITY_METRES / fog.visibility);
        assert_eq!(
            v[38..38 + mmorpg_presentation::grading::PACKED],
            look.grade(light.elevation, 0., 0.).to_array()
        );
        let base = lighting::SceneLight::new(to_sun_up, 0., true, 1., 0.);
        assert!(v[0] < base.ev100, "brighter than the hour curve alone");
        let leaves = plant_foliage("greyhaven.nature.tree.broadleaf", 8.);
        let own =
            mmorpg_presentation::foliage::backlight(mmorpg_presentation::foliage::PlantKind::Tree)
                .unwrap();
        assert_eq!(leaves[6], own.forward_scatter * look.foliage.backlight);
        assert_eq!(look_materials()[..3], look.foliage.tint);
    }

    #[test]
    fn a_sheathed_loadout_names_where_its_weapons_ride() {
        let placed: Value =
            serde_json::from_str(&carried_placements("sword", Some(false), false).unwrap())
                .unwrap();
        assert_eq!(
            placed,
            json!([{ "item": "equipment.sword.arming", "socket": "hand_r.weapon", "mode": 0, "place": "hip_r.stowed" }])
        );
        assert_eq!(
            carried_placements("sword", Some(true), false).unwrap(),
            "[]"
        );
    }
}
