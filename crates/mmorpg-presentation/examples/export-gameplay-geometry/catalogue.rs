//! The export's `catalogue` (#1541): what a figure can wear and hold, for Production Studio's
//! compose and try-on views. Every entry is read from the game's own tables and the fetched
//! bundles both clients dress from, never invented:
//!
//! - `looks`: each class's starter outfit on each body (`garments::items::starter_outfit`, the
//!   garment library's meshes fitted to `Figure::body`), with the regions each garment hides and
//!   the accepted release files of every part, and the class loadout's dressed items
//!   (`Loadout::attachments`);
//! - `figures`: each body's `humanoid-sockets` (joint, offset, what it accepts, the frame an item
//!   attaches by), its held-item scale (`appearance::held_item_scale`) and the rig's shared clip
//!   libraries, which a part naming a clip library by its digest plays;
//! - `items`: every `humanoid-equipment` entry's roles, frames and files.
//!
//! An item fits a socket when one of its roles is among the socket's `accepts`; it is drawn at
//! the posed joint times the socket's offset, by its grip frame, scaled about the grip by the
//! figure's held-item scale, as both clients attach socket items.

use std::path::Path;

use mmorpg_core::PlayerClass;
use mmorpg_presentation::units::appearance::held_item_scale;
use mmorpg_presentation::units::garments::Library;
use mmorpg_presentation::units::garments::items::starter_outfit;
use mmorpg_presentation::units::imported::{Figure, Loadout, Outfit};
use serde_json::{Value, json};
use strum::VariantArray;

use super::{release, sha256_hex};

const CLOTHING: &str = "humanoid.clothing";
const EQUIPMENT: &str = "humanoid.equipment";

/// One bundle directory under the fetched `characters/`.
struct Bundle<'a> {
    root: &'a Path,
    dir: &'a str,
}

impl Bundle<'_> {
    fn read(&self, relative: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.root.join(self.dir).join(relative))
            .map_err(|error| format!("{}/{relative}: {error}", self.dir))
    }

    fn json(&self, relative: &str) -> Result<Value, String> {
        serde_json::from_slice(&self.read(relative)?)
            .map_err(|error| format!("{}/{relative}: {error}", self.dir))
    }

    /// A file's entry: as the referring glTF names it, where it is, its digest and length.
    fn file(&self, uri: &str, relative: &str) -> Result<Value, String> {
        let bytes = self.read(relative)?;
        Ok(json!({
            "uri": uri,
            "path": format!("{}/{relative}", self.dir),
            "sha256": sha256_hex(&bytes),
            "bytes": bytes.len(),
        }))
    }

    /// A glTF and every buffer and image it names by relative URI: what a viewer fetches to draw
    /// it as released.
    fn gltf(&self, relative: &str) -> Result<Value, String> {
        let name = relative.rsplit('/').next().unwrap_or(relative);
        let mut files = vec![self.file(name, relative)?];
        let gltf = self.json(relative)?;
        let folder = relative.rsplit_once('/').map_or("", |(folder, _)| folder);
        for key in ["buffers", "images"] {
            for entry in gltf[key].as_array().into_iter().flatten() {
                let Some(uri) = entry["uri"].as_str() else {
                    continue;
                };
                if uri.starts_with("data:") {
                    continue;
                }
                let joined = normalise(folder, uri);
                files.push(self.file(uri, &joined)?);
            }
        }
        Ok(json!({
            "bundle": self.dir,
            "release": release(self.dir),
            "gltf": relative,
            "files": files,
        }))
    }
}

/// `uri` relative to `folder`, with `..` resolved.
fn normalise(folder: &str, uri: &str) -> String {
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in uri.split('/') {
        match part {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn figure_name(figure: Figure) -> &'static str {
    match figure {
        Figure::Male => "male",
        Figure::Female => "female",
    }
}

/// The catalogue, with what could not be read under its own `missing`.
pub fn catalogue(bundles: &Path) -> Value {
    let mut missing = Vec::new();
    let clothing = Bundle {
        root: bundles,
        dir: CLOTHING,
    };
    let equipment = Bundle {
        root: bundles,
        dir: EQUIPMENT,
    };

    // Each body: its sockets and held-item scale, and its own release.
    let mut figures = Vec::new();
    let mut bodies = Vec::new();
    for &figure in Figure::VARIANTS {
        let body = Bundle {
            root: bundles,
            dir: figure.body(),
        };
        let read = || -> Result<(Value, Value, Value, Vec<Value>), String> {
            let sockets = body.json(&format!("{}.default.humanoid-sockets.json", figure.body()))?;
            if sockets["unit"] != "meter" || sockets["axes"] != "right-handed-y-up" {
                return Err(format!(
                    "{}'s sockets are not metres, right-handed +Y up",
                    figure.body()
                ));
            }
            let appearance = body.json(&format!(
                "{}.default.humanoid-appearance.json",
                figure.body()
            ))?;
            let release = body.gltf(&format!("{}.default.gltf", figure.body()))?;
            // The shared clips of the one rig: what a part that names a clip library by its digest plays.
            let mut clips: Vec<String> = std::fs::read_dir(bundles.join(figure.body()))
                .map_err(|error| format!("{}: {error}", figure.body()))?
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| {
                    name.starts_with(&format!("{}.clips", figure.body())) && name.ends_with(".glb")
                })
                .collect();
            clips.sort();
            let clips = clips
                .iter()
                .map(|name| body.file(name, name))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((sockets, appearance, release, clips))
        };
        match read() {
            Ok((sockets, appearance, release, clips)) => {
                figures.push(json!({
                    "figure": figure_name(figure),
                    "body": figure.body(),
                    "heldItemScale": held_item_scale(&appearance),
                    "socketsFile": body.file(
                        &format!("{}.default.humanoid-sockets.json", figure.body()),
                        &format!("{}.default.humanoid-sockets.json", figure.body()),
                    ).unwrap_or(Value::Null),
                    "sockets": sockets["sockets"],
                    "clipLibraries": clips,
                }));
                bodies.push((figure, Some(release)));
            }
            Err(error) => {
                missing.push(json!({
                    "what": format!("the {} body's sockets and release", figure_name(figure)),
                    "why": format!("its bundle is not fetched (scripts/fetch-kits.sh): {error}"),
                }));
                bodies.push((figure, None));
            }
        }
    }

    // Each class's starter outfit on each body, from the garment library's fitted meshes.
    let library = (|| -> Result<(Library, Value), String> {
        let attachments = std::fs::read_dir(bundles.join(CLOTHING).join("attachments"))
            .map_err(|error| format!("{CLOTHING}/attachments: {error}"))?;
        let mut names: Vec<_> = attachments
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".json"))
            .collect();
        names.sort();
        let library = names
            .iter()
            .find_map(|name| {
                let text =
                    String::from_utf8(clothing.read(&format!("attachments/{name}")).ok()?).ok()?;
                Library::parse(&text).ok()
            })
            .ok_or("no garment library among its attachments")?;
        Ok((library, clothing.json("manifest.json")?))
    })();
    let mut looks = Vec::new();
    match &library {
        Ok((library, manifest)) => {
            for &class in PlayerClass::VARIANTS {
                for (figure, body_release) in &bodies {
                    let mut parts = vec![json!({
                        "asset": figure.body(),
                        "kind": "body",
                        "release": body_release,
                    })];
                    for item in starter_outfit(Some(class)) {
                        let Some(mesh) = library.meshes.get(item.mesh) else {
                            missing.push(json!({
                                "what": format!("{} garment {}", class.name(), item.mesh),
                                "why": "the garment library has no such mesh",
                            }));
                            continue;
                        };
                        let Some(fitted) = mesh.fitted(*figure) else {
                            missing.push(json!({
                                "what": format!("{} garment {} on the {} body", class.name(), item.mesh, figure_name(*figure)),
                                "why": "the library fits it to the other body only",
                            }));
                            continue;
                        };
                        let scene =
                            manifest["assets"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .find(|asset| {
                                    asset["key"] == mesh.entry.as_str()
                                        && asset["variant"] == fitted.variant.as_str()
                                });
                        let release = scene
                            .and_then(|scene| scene["path"].as_str())
                            .map(|path| clothing.gltf(path));
                        let release = match release {
                            Some(Ok(release)) => Some(release),
                            Some(Err(error)) => {
                                missing.push(json!({ "what": format!("{}.{} release files", mesh.entry, fitted.variant), "why": error }));
                                None
                            }
                            None => {
                                missing.push(json!({ "what": format!("{}.{} release files", mesh.entry, fitted.variant), "why": "the clothing manifest has no such scene" }));
                                None
                            }
                        };
                        parts.push(json!({
                            "asset": format!("{}.{}", mesh.entry, fitted.variant),
                            "kind": "garment",
                            "slot": item.slot,
                            "mesh": item.mesh,
                            "hides": fitted.hides,
                            "release": release,
                        }));
                    }
                    let outfit = Outfit::new(class, None);
                    looks.push(json!({
                        "id": format!("{}.{}", outfit.preset(), figure_name(*figure)),
                        "label": format!("{} starter outfit ({})", class.name(), figure_name(*figure)),
                        "class": class.name(),
                        "figure": figure_name(*figure),
                        "source": "mmorpg-presentation garments::items::starter_outfit fitted by the garment library to Figure::body",
                        "parts": parts,
                        "dressed": Loadout::of_class(class).attachments().iter().map(|at| json!({
                            "item": at.item,
                            "socket": at.socket,
                        })).collect::<Vec<_>>(),
                        "loadout": Loadout::of_class(class).name(),
                    }));
                }
            }
        }
        Err(error) => missing.push(json!({
            "what": "the class looks (body and garments)",
            "why": format!("the garment library is not fetched (scripts/fetch-kits.sh): {error}"),
        })),
    }

    // Every equipment entry: roles, frames and files.
    let mut items = Vec::new();
    match equipment.json("humanoid-equipment.index.json") {
        Ok(index) => {
            for entry in index["entries"].as_array().into_iter().flatten() {
                if entry["variant"] != "default" {
                    continue;
                }
                let Some(key) = entry["key"].as_str() else {
                    continue;
                };
                let names: Vec<&str> = entry["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                let (Some(descriptor), Some(gltf)) = (
                    names
                        .iter()
                        .find(|name| name.ends_with(".humanoid-item.json")),
                    names.iter().find(|name| name.ends_with(".gltf")),
                ) else {
                    continue;
                };
                let read = || -> Result<Value, String> {
                    let item = equipment.json(descriptor)?;
                    if item["unit"] != "meter" || item["axes"] != "right-handed-y-up" {
                        return Err(format!("{key} is not metres, right-handed +Y up"));
                    }
                    Ok(json!({
                        "item": key,
                        "roles": item["roles"],
                        "frames": item["frames"],
                        "release": equipment.gltf(gltf)?,
                    }))
                };
                match read() {
                    Ok(item) => items.push(item),
                    Err(error) => {
                        missing.push(json!({ "what": format!("item {key}"), "why": error }))
                    }
                }
            }
        }
        Err(error) => missing.push(json!({
            "what": "the equipment items",
            "why": format!("the equipment bundle is not fetched (scripts/fetch-kits.sh): {error}"),
        })),
    }

    missing.push(json!({
        "what": "loadout-specific placements",
        "why": "the crossbow bolt's groove and scale, the stow sockets while sheathed, the bow string's draw and the dagger sheaths follow the clients' carry state; the catalogue offers each item on the socket chosen, by its grip",
    }));
    missing.push(json!({
        "what": "garment zone looks on released parts",
        "why": "a released garment is listed as its library scene; the outfit's textures and palette colours per zone (garments::items) are applied by the clients' merge, not baked into the files",
    }));

    json!({
        "layer": "presentation",
        "rules": {
            "compatible": "an item fits a socket when one of its humanoid-item roles is among the socket's accepts",
            "attach": "item world = the figure's placement · the posed joint · the socket (translation, rotation [x, y, z, w]) · scale(heldItemScale) · inverse(the item's frame named by the socket's attachFrame); the item's frames are in its own glTF frame (mmorpg-client Equipment, the browser's socket items)",
            "heldItemScale": "a figure's held, stowed and carried items scale about the grip by its body's stature.ofMale (appearance::held_item_scale); headwear on a socket accepting armor or hair, and garments, take none",
            "hides": "a garment shown stops its body drawing the region nodes it hides (garments::resolve)",
        },
        "figures": figures,
        "looks": looks,
        "items": items,
        "missing": missing,
    })
}
