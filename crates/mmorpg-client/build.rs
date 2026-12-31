//! Embeds locally acquired assets; builds perform no network acquisition.
//! The Ranger figures and their equipment are embedded as asset-tooling publishes them, file by
//! file (#866): packed glTF the client decodes itself (`presentation::skinned::packed`).
//! The Greyhaven inn, the Sunken Shrine kit (#431), the ambient animals (#419), the
//! Outpost building kit (#420), the settlement props (#421) and Greyhaven's trees, rocks and bushes
//! (#49), their ground layer materials (#525) and the strike and spell effects (#894) keep the
//! manifest/resource embedding path.
//!
//! Release builds and wasm32 embed the bundle files; dev and test builds list them and read them
//! from `web/public/` at first use (#1326, [`embed`]), so their binaries stay small.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const CHARACTER: &str = "humanoid.ranger.male";
/// The female figure (#493, `imported::Figure::Female`).
const FEMALE: &str = "humanoid.ranger.female";
/// The man's generic body in underwear (#1332, `imported::Figure::body`).
const BODY: &str = "humanoid.body.male";
/// The woman's generic body (#1371): players of the female body base wear the garments on her.
const FEMALE_BODY: &str = "humanoid.body.female";
/// The figures' weapons, throwables and headwear (asset-tooling #517).
const EQUIPMENT: &str = "humanoid.equipment";
/// The loadout items whose sockets the native client poses specially: the Ranger's longbow
/// stowed on the back (#244) and the Rogue's dagger with its belt throwables (#603). Every
/// loadout's items and sockets are the shared `imported::Loadout::attachments` (#1012), found
/// in `ENTRIES`.
const BOW: &str = "equipment.bow.long";
const DAGGER: &str = "equipment.dagger.blackened";
/// The Redbrand Crossbowmen's crossbow and the arrow standing in for its bolt (#607).
const CROSSBOW: &str = "equipment.crossbow";
const ARROW: &str = "equipment.arrow";
/// The Rogue's throwables (`imported::Throwable::item`, #611).
const THROWING_KNIFE: &str = "equipment.throwing-knife";
const VENOM_FLASK: &str = "equipment.venom-flask";
const BLASTING_BOMB: &str = "equipment.blasting-bomb";
/// The bundle outfit whose plates equipped drops wear (`imported::DROP_ARMOR_OUTFIT`).
const DROP_ARMOR_OUTFIT: &str = "outfit.knight";
/// The inn entries the clients draw (`mmorpg_presentation::buildings::INN`).
const INN: [&str; 5] = [
    "greyhaven.inn.shell",
    "greyhaven.inn.furniture",
    "greyhaven.inn.ceiling",
    "greyhaven.inn.roof",
    "greyhaven.inn.door",
];
/// Elden's house entries the clients draw (`mmorpg_presentation::buildings::MARSHAL_HOUSE`).
const MARSHAL_HOUSE: [&str; 5] = [
    "greyhaven.marshal-house.shell",
    "greyhaven.marshal-house.furniture",
    "greyhaven.marshal-house.ceiling",
    "greyhaven.marshal-house.roof",
    "greyhaven.marshal-house.door",
];

/// The crag kit entries the clients place (`mmorpg_presentation::crag::OUTCROPS`): the
/// outcrops the world dressing places (#683, #1195).
const CRAG: [&str; 5] = [
    "crag.kit.outcrop-buttress-1",
    "crag.kit.outcrop-buttress-2",
    "crag.kit.outcrop-spire",
    "crag.kit.outcrop-talus-1",
    "crag.kit.outcrop-talus-2",
];

/// Forces embedding in a dev or test build when set to `1`.
const EMBED_BUNDLES: &str = "MMORPG_EMBED_BUNDLES";

/// Whether `FILES` embeds the bundle bytes (#1326): in release-based profiles (`release`, the
/// packaged game's `dist`, `cargo test --release`), on wasm32, which has no file system, and when
/// [`EMBED_BUNDLES`] is `1`. Dev and test builds otherwise read the files from `web/public/` on
/// first use: every client test binary embedding the bundles made the debug build tens of GB.
fn embed() -> bool {
    !provided()
        && (env::var("PROFILE").as_deref() == Ok("release")
            || env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
            || env::var(EMBED_BUNDLES).as_deref() == Ok("1"))
}

/// Whether the page hands the bundle files over (#1382): the browser's WebGPU renderer
/// (`mmorpg-webgpu`, the `fetched-bundles` feature on wasm32) fetches them from the site, where
/// the three.js client already reads them, instead of carrying 340 MB in its module.
/// [`EMBED_BUNDLES`] still embeds them.
fn provided() -> bool {
    env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && env::var_os("CARGO_FEATURE_FETCHED_BUNDLES").is_some()
        && env::var(EMBED_BUNDLES).as_deref() != Ok("1")
}

/// The site paths (under `web/public/`) of every bundle file [`write`] listed, each with whether
/// its bundle is essential, for `bundle_urls.rs`.
static SITE_PATHS: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());

/// The bundles of `scripts/bundles.json` (#1619), which `scripts/fetch-bundles.sh` fetches into
/// `web/public/<dest>`, looked up by name: the last segment of their `dest`. Every bundle the
/// manifest does not mark `"native": false` must be looked up, so the manifest and this build agree
/// on what the native client embeds ([`Bundles::finish`]).
struct Bundles {
    public: PathBuf,
    /// Each bundle's name, with its `dest` and whether the native client embeds it.
    entries: std::collections::BTreeMap<String, (String, bool)>,
    used: std::collections::BTreeSet<String>,
}

impl Bundles {
    fn read(manifest_dir: &Path) -> Self {
        let path = manifest_dir.join("../../scripts/bundles.json");
        println!("cargo:rerun-if-changed={}", path.display());
        let manifest: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(&path).expect("the bundle manifest is readable"),
        )
        .expect("the bundle manifest is JSON");
        let mut entries = std::collections::BTreeMap::new();
        for bundle in manifest["bundles"]
            .as_array()
            .expect("the manifest lists bundles")
        {
            let dest = bundle["dest"].as_str().expect("a bundle names its dest");
            let native = bundle["native"].as_bool().unwrap_or(true);
            let name = dest
                .rsplit('/')
                .next()
                .expect("a dest has a name")
                .to_owned();
            assert!(
                entries
                    .insert(name.clone(), (dest.to_owned(), native))
                    .is_none(),
                "scripts/bundles.json names two bundles {name}"
            );
        }
        Self {
            public: manifest_dir.join("../../web/public"),
            entries,
            used: Default::default(),
        }
    }

    /// Bundle `name`'s `dest` under `web/public/`.
    fn dest(&mut self, name: &str) -> String {
        let (dest, native) = self
            .entries
            .get(name)
            .unwrap_or_else(|| panic!("scripts/bundles.json lists no bundle {name}"));
        assert!(
            *native,
            "scripts/bundles.json marks {name} \"native\": false, but the native client embeds it"
        );
        self.used.insert(name.to_owned());
        dest.clone()
    }

    /// Kit `name`'s directory: committed in `web/public/kits` when only this game uses it
    /// (`kits/README.md`), else the bundle's.
    fn dir(&mut self, name: &str) -> PathBuf {
        let own = self.public.join("kits").join(name);
        if own.is_dir() {
            return own;
        }
        let dest = self.dest(name);
        self.public.join(dest)
    }

    /// The one directory bundles `names` all sit in.
    fn root(&mut self, names: &[&str]) -> PathBuf {
        let roots: Vec<String> = names
            .iter()
            .map(|name| {
                let dest = self.dest(name);
                dest.rsplit_once('/')
                    .map_or(String::new(), |(root, _)| root.to_owned())
            })
            .collect();
        assert!(
            roots.iter().all(|root| *root == roots[0]),
            "scripts/bundles.json places {names:?} in more than one directory"
        );
        self.public.join(&roots[0])
    }

    /// Fails on a native bundle this build never looked up.
    fn finish(self) {
        let unused: Vec<&String> = self
            .entries
            .iter()
            .filter(|(name, (_, native))| *native && !self.used.contains(*name))
            .map(|(name, _)| name)
            .collect();
        assert!(
            unused.is_empty(),
            "the native client embeds no {unused:?}; mark them \"native\": false in scripts/bundles.json"
        );
    }
}

/// Whether a page holds a bundle's files before it starts a world (#1470,
/// `crate::bundled::Art`): the static world's bundles are essential; a bundle of unit art is
/// optional, and the page fetches a file of it only when the presentation asks.
enum Art {
    Essential,
    Optional {
        /// Each entry's glTF path with the bundle paths decoding it reads.
        closures: Vec<(String, Vec<String>)>,
        /// The bundle paths read without asking per entry, once the base was asked for.
        base: Vec<String>,
    },
}

/// A figure's shared descriptors and animation library, and the files of each worn entry.
fn figure_art(figure: &Downloads, equipment: &Downloads) -> Art {
    let mut closures = Vec::new();
    for source in [figure, equipment] {
        for entry in &source.entries {
            let paths = ["files", "textures"]
                .iter()
                .flat_map(|list| entry[*list].as_array().into_iter().flatten())
                .filter_map(serde_json::Value::as_str)
                .map(|name| format!("{}/{name}", source.directory))
                .collect();
            closures.push((source.file(entry, ".gltf"), paths));
        }
    }
    let entry = figure
        .entry(&figure.directory, "default")
        .expect("the default figure");
    let mut base: Vec<_> = [
        ".humanoid-appearance.json",
        ".humanoid-sockets.json",
        ".humanoid-clips.json",
    ]
    .map(|suffix| figure.file(entry, suffix))
    .into();
    base.extend(figure.families.iter().map(|family| {
        format!(
            "{}/{}",
            figure.directory,
            family["file"].as_str().expect("a clip family file")
        )
    }));
    Art::Optional { closures, base }
}

fn main() {
    println!("cargo:rerun-if-env-changed={EMBED_BUNDLES}");
    println!("cargo::rustc-check-cfg=cfg(mmorpg_embedded_bundles)");
    println!("cargo::rustc-check-cfg=cfg(mmorpg_provided_bundles)");
    if embed() {
        println!("cargo:rustc-cfg=mmorpg_embedded_bundles");
    }
    if provided() {
        println!("cargo:rustc-cfg=mmorpg_provided_bundles");
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let mut bundles = Bundles::read(&manifest_dir);
    // The figures and the kits fitted to them share one directory: the figures' `FILES` are
    // paths relative to it.
    let characters = bundles.root(&[
        CHARACTER,
        FEMALE,
        EQUIPMENT,
        BODY,
        FEMALE_BODY,
        "redbrand.kit",
        "humanoid.clothing",
        "hair.kit",
        "textured-hair.kit",
    ]);
    let equipment = Downloads::read(&characters, EQUIPMENT);
    let male = Downloads::read(&characters, CHARACTER);
    let (mut code, appearance) = figure(&male, &equipment);
    for (name, key) in [
        ("CHARACTER", CHARACTER),
        ("BOW", BOW),
        ("DAGGER", DAGGER),
        ("CROSSBOW", CROSSBOW),
        ("ARROW", ARROW),
        ("THROWING_KNIFE", THROWING_KNIFE),
        ("VENOM_FLASK", VENOM_FLASK),
        ("BLASTING_BOMB", BLASTING_BOMB),
    ] {
        let source = if key == CHARACTER { &male } else { &equipment };
        let path = source.gltf(key, "default");
        code.push_str(&format!("pub const {name}: &str = {path:?};\n"));
    }
    // The class starter outfits (asset-tooling #379): per `class.<id>` preset, its outfit's
    // variant for the preset's skin and its armour, and the drop armour.
    let appearance_path = characters.join(&appearance);
    println!("cargo:rerun-if-changed={}", appearance_path.display());
    let look: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&appearance_path).expect("the Ranger appearance is embedded"),
    )
    .expect("the Ranger appearance is JSON");
    let outfit = |id: &str| {
        look["outfits"]
            .as_array()
            .and_then(|outfits| outfits.iter().find(|outfit| outfit["id"] == id))
            .unwrap_or_else(|| panic!("the Ranger appearance declares {id}"))
    };
    let armor = |outfit: &serde_json::Value| {
        let entry = outfit["armor"]["entry"]
            .as_str()
            .expect("an outfit armour entry");
        male.gltf(entry, "default")
    };
    let drop = armor(outfit(DROP_ARMOR_OUTFIT));
    code.push_str(&format!("pub const DROP_ARMOR: &str = {drop:?};\n"));
    code.push_str("pub const OUTFITS: &[(&str, &str, &str)] = &[\n");
    for preset in look["presets"].as_array().unwrap_or_else(|| {
        panic!(
            "Ranger appearance {} has no presets; refresh the downloaded assets with scripts/fetch-bundles.sh",
            appearance_path.display()
        )
    }) {
        let id = preset["id"].as_str().expect("a preset id");
        if !id.starts_with("class.") {
            continue;
        }
        let worn = outfit(preset["outfit"].as_str().expect("a preset outfit"));
        let variant = worn["skins"]
            .as_array()
            .and_then(|skins| skins.iter().find(|skin| skin["id"] == preset["skin"]))
            .and_then(|skin| skin["variant"].as_str())
            .unwrap_or_else(|| panic!("the preset {id} names its skin's outfit variant"));
        let model = male.gltf(CHARACTER, variant);
        let plates = armor(worn);
        code.push_str(&format!("    ({id:?}, {model:?}, {plates:?}),\n"));
    }
    code.push_str("];\n");
    let files = [male.files(), equipment.files()].concat();
    let art = figure_art(&male, &equipment);
    write("ranger_bundle.rs", &characters, code, files, art);
    // The female figure (#493): Tanner Hilda Brook's outfit, armour and hair.
    let female = Downloads::read(&characters, FEMALE);
    let (code, _) = figure(&female, &equipment);
    let files = [female.files(), equipment.files()].concat();
    let art = figure_art(&female, &equipment);
    write("ranger_female_bundle.rs", &characters, code, files, art);
    // The Redbrand faction kit (#675): every entry and its descriptor. Optional: without it the
    // bandits keep the soldier's outfit.
    optional_kit(
        &characters,
        "redbrand.kit",
        "redbrand-descriptor",
        "redbrand",
        "the bandits keep the soldier's outfit",
    );
    // The man's generic body in underwear (#1332, asset-tooling #846) and the garment library
    // he is dressed from (#1338). The body is his default entry alone: he plays the Ranger's
    // clips by joint name, so its own clip files are not embedded twice. Both optional: without
    // them players keep the Ranger figure.
    generic_body(&characters, BODY, "body_bundle.rs");
    generic_body(&characters, FEMALE_BODY, "female_body_bundle.rs");
    optional_kit(
        &characters,
        "humanoid.clothing",
        "humanoid-clothing-descriptor",
        "clothing",
        "players keep the Ranger figure",
    );
    // The hair and beard kit (#677). Optional: without it the figures keep the Ranger's hair.
    optional_kit(
        &characters,
        "hair.kit",
        "hair-descriptor",
        "hair",
        "the figures keep the Ranger bundle's hair and beards",
    );
    // The textured hair kit (#1373, asset-tooling #557): seven styles fitted to both bodies.
    // Optional: without it players choosing them show their body's default hair.
    optional_kit(
        &characters,
        "textured-hair.kit",
        "textured-hair-descriptor",
        "textured_hair",
        "players with textured hair show their body's default hair",
    );
    streamed_bundle(
        "inn_bundle.rs",
        &bundles.dir("greyhaven.inn"),
        Some(&INN),
        false,
    );
    // Marshal Elden Greywatch's private home (#158).
    streamed_bundle(
        "marshal_house_bundle.rs",
        &bundles.dir("greyhaven.marshal-house"),
        Some(&MARSHAL_HOUSE),
        false,
    );
    streamed_bundle(
        "monuments_bundle.rs",
        &bundles.dir("monuments.kit"),
        Some(&[
            "monuments.kit.mausoleum-walk-in",
            "monuments.kit.mausoleum-walk-in-roof",
        ]),
        false,
    );
    // The cat is installed separately and may be received from the host (#733).
    // The binary holds none of its bytes and no identity of the rolling release (#1158): a
    // guest takes whatever closure the host declares, verified file by file.
    streamed_bundle(
        "ambient_bundle.rs",
        &bundles.dir("greyhaven.ambient-animals"),
        Some(&["greyhaven.ambient.dog", "greyhaven.ambient.rodent"]),
        false,
    );
    // Greyhaven's farm animals (#849), every one.
    streamed_bundle(
        "farm_bundle.rs",
        &bundles.dir("greyhaven.farm-animals"),
        None,
        false,
    );
    // Greyhaven's wildlife (#857), every one.
    streamed_bundle(
        "wild_bundle.rs",
        &bundles.dir("greyhaven.wildlife"),
        None,
        false,
    );
    // Its descriptor, which names each animal's rest clip (#989).
    descriptor(
        &bundles.dir("greyhaven.wildlife"),
        "wildlife-descriptor",
        "wild_descriptor.rs",
    );
    // Greyhaven's monsters (#1704), each with its levels of detail, and their descriptor.
    streamed_bundle(
        "monster_bundle.rs",
        &bundles.dir("greyhaven.monsters"),
        None,
        true,
    );
    descriptor(
        &bundles.dir("greyhaven.monsters"),
        "monsters-descriptor",
        "monster_descriptor.rs",
    );
    // The spell effects' modelled pieces (#894) and their particles' sprites, this game's own
    // (`kits/recipes/spell-sprites.py`).
    static_bundle("spell_effects_bundle.rs", &bundles.dir("spell.effects"));
    pictures(
        "spell_sprites.rs",
        &manifest_dir.join("../../web/public/effects/spells"),
    );
    // The weather kit (#1306), fetched file by file: a page asks for it with its first weather.
    let weather = bundles.dir("weather");
    let files = files_named(&weather, &[".png", ".descriptor.json"]);
    let base = files.clone();
    write(
        "weather_effects.rs",
        &weather,
        String::new(),
        files,
        Art::Optional {
            closures: Vec::new(),
            base,
        },
    );
    // Every module and roof variant of the Outpost building kit (#420).
    streamed_bundle("outpost_bundle.rs", &bundles.dir("outpost.kit"), None, true);
    // Greyhaven's authored fort (`content/greyhaven/authoring/fortifications.py`), each piece
    // with its levels of detail (#1742), and their descriptor.
    let fort = manifest_dir.join("../../web/public/authored/greyhaven-fort");
    streamed_bundle("fort_bundle.rs", &fort, None, true);
    descriptor(&fort, "greyhaven-fort-descriptor", "fort_descriptor.rs");
    // Every prop of the settlement props (#421) and their descriptor, for the placed-kit library.
    let settlement = bundles.dir("settlement.props");
    streamed_bundle("settlement_bundle.rs", &settlement, None, false);
    descriptor(
        &settlement,
        "settlement-descriptor",
        "settlement_descriptor.rs",
    );
    sound_bundle(&bundles.dir("combat-sounds"));
    ability_icons_bundle(&bundles.dir("ability-icons"));
    // Greyhaven's trees, rocks and bushes with every level of detail (#49), and their descriptor.
    let nature = bundles.dir("greyhaven.nature");
    streamed_bundle("nature_bundle.rs", &nature, None, true);
    descriptor(&nature, "nature-descriptor", "nature_descriptor.rs");
    // Greyhaven's ladders, ropes and ivy with every level of detail (#621), and their descriptor.
    let climbing = bundles.dir("climbing.kit");
    streamed_bundle("climbing_bundle.rs", &climbing, None, true);
    descriptor(&climbing, "climbing-descriptor", "climbing_descriptor.rs");
    // The crag kit's rock modules over the highland crags (#668) and its outcrops the world
    // dressing places (#683), with every level of detail, and their descriptor; not its macro
    // texture, which nothing places.
    let crag = bundles.dir("crag.kit");
    streamed_bundle("crag_bundle.rs", &crag, Some(&CRAG), true);
    descriptor(&crag, "crag-descriptor", "crag_descriptor.rs");
    // The basin's ore veins and their spent look (#917, asset-tooling#763), and their descriptor.
    let gatherables = bundles.dir("gatherables.kit");
    streamed_bundle("gatherables_bundle.rs", &gatherables, None, true);
    descriptor(
        &gatherables,
        "gatherables-descriptor",
        "gatherables_descriptor.rs",
    );
    // Every ordinary placed kit of the shared inventory (#683), and their descriptors: the
    // limestone rocks (asset-tooling#536), river stones (asset-tooling#538), meadow, Wolfrun
    // Den, discoveries, Sunken Shrine and any kit registered after them.
    placed_kits(&manifest_dir, &mut bundles);
    // The shared tiling detail normal maps the kits' surfaceDetail blocks name (#1745).
    streamed_bundle(
        "surface_detail_bundle.rs",
        &bundles.dir("surface-detail"),
        None,
        false,
    );
    // Greyhaven's ground layer materials (#525) and their descriptor: mean colours and each
    // layer's sampling (#1676).
    let terrain = bundles.dir("greyhaven.terrain");
    streamed_bundle("terrain_bundle.rs", &terrain, None, false);
    descriptor(&terrain, "terrain-descriptor", "terrain_descriptor.rs");
    bundles.finish();
    let nodes = MOTION_NODES.lock().expect("single build thread");
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets it"));
    fs::write(
        out.join("motion_nodes.rs"),
        format!(
            "const MOTION_NODES: &[(&str, &[usize])] = &[{}];",
            nodes.join(",")
        ),
    )
    .expect("write motion metadata");
    write_site_paths();
}

/// Writes `OUT_DIR/bundle_urls.rs`: every site path [`write`] listed, once each, for the page to
/// fetch when the files are [`provided`]; empty otherwise.
fn write_site_paths() {
    // A file an essential bundle lists is essential, whatever else lists it too.
    let mut paths = std::collections::BTreeMap::new();
    for (path, essential) in std::mem::take(&mut *SITE_PATHS.lock().expect("one thread")) {
        *paths.entry(path).or_insert(false) |= essential;
    }
    let mut code = String::from("pub const SITE_PATHS: &[&str] = &[\n");
    for path in paths.keys() {
        code.push_str(&format!("    {path:?},\n"));
    }
    code.push_str("];\npub const ESSENTIAL: &[&str] = &[\n");
    for (path, _) in paths.iter().filter(|(_, essential)| **essential) {
        code.push_str(&format!("    {path:?},\n"));
    }
    code.push_str("];\n");
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets it")).join("bundle_urls.rs");
    fs::write(out, code).expect("OUT_DIR is writable");
}

/// Every ordinary placed kit of `mmorpg-presentation`'s `placed-kits.json` (#683), embedded as
/// `placed_kit_<n>_bundle.rs` and `placed_kit_<n>_descriptor.rs`, and `placed_kits.rs`: their
/// `KITS` in inventory order, each a kit's glTF entries, files and descriptor JSON.
fn placed_kits(manifest_dir: &Path, bundles: &mut Bundles) {
    let inventory = manifest_dir.join("../mmorpg-presentation/placed-kits.json");
    println!("cargo:rerun-if-changed={}", inventory.display());
    let inventory: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&inventory).expect("the placed-kit inventory is readable"),
    )
    .expect("the placed-kit inventory is JSON");
    let mut code = String::new();
    let mut kits = String::from("pub const KITS: &[Kit] = &[\n");
    let kit_list = inventory["kits"]
        .as_array()
        .expect("the inventory lists kits");
    for (index, kit) in kit_list.iter().enumerate() {
        let bundle = kit["bundle"].as_str().expect("a kit names its bundle");
        let name = kit["descriptor"]
            .as_str()
            .expect("a kit names its descriptor");
        // The inventory names the kit by its place under `web/public/`: a model of this game's
        // own is committed there (`kits/README.md`), any other is a bundle the manifest places.
        let directory = if bundle.starts_with("kits/") {
            bundles.public.join(bundle)
        } else {
            let kit_name = bundle.rsplit('/').next().expect("a bundle path has a name");
            assert_eq!(
                bundles.dest(kit_name),
                bundle,
                "placed-kits.json and scripts/bundles.json place {kit_name} differently"
            );
            bundles.dir(kit_name)
        };
        streamed_bundle(
            &format!("placed_kit_{index}_bundle.rs"),
            &directory,
            None,
            true,
        );
        descriptor(
            &directory,
            name,
            &format!("placed_kit_{index}_descriptor.rs"),
        );
        code.push_str(&format!(
            "mod bundle_{index} {{ include!(concat!(env!(\"OUT_DIR\"), \"/placed_kit_{index}_bundle.rs\")); }}\n\
             mod descriptor_{index} {{ include!(concat!(env!(\"OUT_DIR\"), \"/placed_kit_{index}_descriptor.rs\")); }}\n"
        ));
        kits.push_str(&format!(
            "    Kit {{ entries: bundle_{index}::ENTRIES, files: bundle_{index}::files, descriptor: descriptor_{index}::DESCRIPTOR }},\n"
        ));
    }
    kits.push_str("];\n");
    code.push_str(&kits);
    fs::write(
        PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("placed_kits.rs"),
        code,
    )
    .expect("OUT_DIR is writable");
}

/// The generic body `key` as `name`: `BODY`, the glTF path of its default entry, its
/// `humanoid-appearance` and `humanoid-sockets`, `HAIR`, each hair entry the body authors itself
/// (the woman's long hair and buns, #1371) in its tintable `hair-1` variant as `(key, glTF
/// path)`, and their files and textures; `BODY` is empty when the release was not fetched.
fn generic_body(characters: &Path, key: &str, name: &str) {
    let directory = characters.join(key);
    if !directory
        .join(format!("{}.index.json", key.replace('.', "-")))
        .is_file()
    {
        println!("cargo:rerun-if-changed={}", characters.display());
        println!(
            "cargo:warning=the {key} release is not fetched; players keep the Ranger figure (run scripts/fetch-bundles.sh)"
        );
        write(
            name,
            characters,
            "pub const BODY: &str = \"\";\npub const APPEARANCE: &str = \"\";\n\
             pub const SOCKETS: &str = \"\";\npub const HAIR: &[(&str, &str)] = &[];\n\
             pub const HEAD_SKIN: &str = \"\";\npub const COMPLEXION: &str = \"\";\n\
             pub const LODS: &str = \"\";\npub const LOD_CHAIN: &str = \"\";\n"
                .into(),
            Vec::new(),
            Art::Optional {
                closures: Vec::new(),
                base: Vec::new(),
            },
        );
        return;
    }
    let body = Downloads::read(characters, key);
    let hair: Vec<&serde_json::Value> = body
        .entries
        .iter()
        .filter(|entry| {
            entry["key"]
                .as_str()
                .is_some_and(|entry| entry.starts_with("hair."))
                && entry["variant"] == "hair-1"
        })
        .collect();
    let entry = body
        .entry(key, "default")
        .unwrap_or_else(|| panic!("{key} declares its default entry"));
    // The painted head skins (#1373: the man's stubble), when the body publishes them.
    let head_skin = body.entry("skin.head", "default");
    // The complexion's irises and overlays (#1372), when the body publishes them.
    let complexion = body.entry("skin.complexion", "default");
    let closures: Vec<_> = std::iter::once(entry)
        .chain(hair.iter().copied())
        .chain(head_skin)
        .chain(complexion)
        .map(|entry| {
            let paths: Vec<_> = ["files", "textures"]
                .iter()
                .flat_map(|list| entry[*list].as_array().into_iter().flatten())
                .filter_map(serde_json::Value::as_str)
                .filter(|name| !name.ends_with(".json"))
                .map(|name| format!("{key}/{name}"))
                .collect();
            (body.file(entry, ".gltf"), paths)
        })
        .collect();
    // Its levels of detail (asset-tooling #995, #1735), when the body publishes them: the
    // levels' glTF over the default entry's buffer and its own indices, and the chain.
    let lods_name = format!("{key}.default.lods.gltf");
    let chain = directory.join(format!("{}.lods.json", key.replace('.', "-")));
    let lods = (directory.join(&lods_name).is_file() && chain.is_file()).then(|| {
        let gltf: serde_json::Value = serde_json::from_slice(
            &fs::read(directory.join(&lods_name)).expect("the levels' glTF reads"),
        )
        .expect("the levels' glTF is JSON");
        let paths: Vec<String> = std::iter::once(lods_name.clone())
            .chain(
                ["buffers", "images"]
                    .iter()
                    .flat_map(|list| gltf[*list].as_array().into_iter().flatten())
                    .filter_map(|item| item["uri"].as_str().map(str::to_owned)),
            )
            .map(|name| format!("{key}/{name}"))
            .collect();
        (format!("{key}/{lods_name}"), paths)
    });
    let lods_path = lods
        .as_ref()
        .map(|(path, _)| path.clone())
        .unwrap_or_default();
    let lod_chain = lods.as_ref().map_or_else(
        || "\"\"".to_owned(),
        |_| {
            format!(
                "include_str!({:?})",
                chain
                    .canonicalize()
                    .expect("the chain is a file")
                    .display()
                    .to_string()
            )
        },
    );
    let closures: Vec<_> = closures.into_iter().chain(lods).collect();
    let files = closures
        .iter()
        .flat_map(|(_, paths)| paths.iter().cloned())
        .collect();
    let art = Art::Optional {
        closures,
        base: Vec::new(),
    };
    let path = body.gltf(key, "default");
    let hair: String = hair
        .iter()
        .map(|entry| {
            let hair = entry["key"].as_str().expect("a hair entry has its key");
            format!("({hair:?}, {:?}), ", body.gltf(hair, "hair-1"))
        })
        .collect();
    // Its `humanoid-appearance` (eyebrows, tints, face and physique) and `humanoid-sockets`.
    let descriptor = |kind: &str| {
        directory
            .join(format!("{key}.default.{kind}.json"))
            .canonicalize()
            .unwrap_or_else(|_| panic!("{key} carries its {kind}"))
            .display()
            .to_string()
    };
    write(
        name,
        characters,
        format!(
            "pub const BODY: &str = {path:?};\npub const APPEARANCE: &str = include_str!({:?});\n\
             pub const SOCKETS: &str = include_str!({:?});\npub const HAIR: &[(&str, &str)] = &[{hair}];\n\
             pub const HEAD_SKIN: &str = {:?};\npub const COMPLEXION: &str = {:?};\n\
             pub const LODS: &str = {lods_path:?};\npub const LOD_CHAIN: &str = {lod_chain};\n",
            descriptor("humanoid-appearance"),
            descriptor("humanoid-sockets"),
            head_skin.map_or_else(String::new, |_| body.gltf("skin.head", "default")),
            complexion.map_or_else(String::new, |_| body.gltf("skin.complexion", "default")),
        ),
        files,
        art,
    );
}

/// The optional kit `directory` beside the figures, as `<module>_bundle.rs` and
/// `<module>_descriptor.rs`: every entry and its descriptor attachment `name`, or none of them
/// when the kit was not fetched, and `absent` says what the client keeps.
fn optional_kit(characters: &Path, directory: &str, name: &str, module: &str, absent: &str) {
    let kit = characters.join(directory);
    let bundle = format!("{module}_bundle.rs");
    let description = format!("{module}_descriptor.rs");
    if kit.join("manifest.json").is_file() {
        streamed_bundle(&bundle, &kit, None, true);
        descriptor(&kit, name, &description);
        return;
    }
    println!("cargo:rerun-if-changed={}", characters.display());
    println!(
        "cargo:warning=the {directory} kit is not fetched; {absent} (run scripts/fetch-bundles.sh)"
    );
    write(
        &bundle,
        &kit,
        "pub const ENTRIES: &[(&str, &str)] = &[];\n".into(),
        Vec::new(),
        Art::Optional {
            closures: Vec::new(),
            base: Vec::new(),
        },
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets it"));
    fs::write(
        out.join(description),
        "pub const DESCRIPTOR: &str = \"\";\n",
    )
    .expect("OUT_DIR is writable");
}

/// A bundle's descriptor attachment `name` as `DESCRIPTOR` in `out`: the nature bundle's
/// `nature-descriptor` (#49, its levels of detail and the rocks' collision proxies) or the
/// climbing kit's `climbing-descriptor` (#621).
fn descriptor(bundle: &Path, name: &str, out: &str) {
    let manifest = manifest(bundle);
    let path = manifest["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|asset| asset["attachments"].as_array().into_iter().flatten())
        .find(|attachment| attachment["name"] == name)
        .and_then(|attachment| attachment["path"].as_str())
        .unwrap_or_else(|| panic!("the bundle {} attaches its {name}", bundle.display()));
    let absolute = bundle
        .join(path)
        .canonicalize()
        .unwrap_or_else(|_| panic!("the {name} is in the bundle"));
    let code = format!(
        "pub const DESCRIPTOR: &str = include_str!({:?});\n",
        absolute.display().to_string()
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets it")).join(out);
    fs::write(out, code).expect("OUT_DIR is writable");
}

/// The CC0 combat sounds (#447, asset-tooling#297): `MANIFEST`, the bundle path of its
/// SoundManifest, and every clip and the manifest as `FILES`, keyed by bundle path (the
/// manifest's clip URLs).
fn sound_bundle(bundle: &Path) {
    for watched in ["export.ref.json", "manifest.json"] {
        println!("cargo:rerun-if-changed={}", bundle.join(watched).display());
    }
    let manifest = manifest(bundle);
    let assets = manifest["assets"].as_array().expect("bundle assets");
    let path = |asset: &serde_json::Value| {
        asset["path"]
            .as_str()
            .expect("a bundle asset path")
            .to_owned()
    };
    let sounds = assets
        .iter()
        .find(|asset| asset["key"] == "combat-sounds.sound-manifest")
        .map(path)
        .expect("the bundle declares its SoundManifest");
    let files = assets
        .iter()
        .filter(|asset| asset["source"]["kind"] == "audio")
        .map(path)
        .chain([sounds.clone()])
        .collect();
    write(
        "sound_bundle.rs",
        bundle,
        format!("pub const MANIFEST: &str = {sounds:?};\n"),
        files,
        // The native client's sound: a page plays its own and never asks for these (#1470).
        Art::Optional {
            closures: Vec::new(),
            base: Vec::new(),
        },
    );
}

/// The action bar's ability icons (#1968), the kit's 64 px PNGs keyed by file name
/// (`<ability>-64px.png`).
fn ability_icons_bundle(bundle: &Path) {
    println!("cargo:rerun-if-changed={}", bundle.display());
    let files = fs::read_dir(bundle)
        .unwrap_or_else(|error| panic!("the icons {} are missing ({error})", bundle.display()))
        .filter_map(|entry| {
            let name = entry.expect("a readable entry").file_name();
            let name = name.to_str()?;
            name.strip_suffix("-64px.png")?.parse::<u32>().ok()?;
            Some(name.to_owned())
        })
        .collect();
    write(
        "ability_icons_bundle.rs",
        bundle,
        String::new(),
        files,
        // The native HUD's icons: a page loads its own and never asks for these.
        Art::Optional {
            closures: Vec::new(),
            base: Vec::new(),
        },
    );
}

/// A release `scripts/fetch-bundles.sh` fetches file by file (`fetch_rolling_files`, #866): a
/// Ranger figure or their equipment, with its `asset-downloads-v1` index. Paths are relative to
/// `web/public/characters/`, the root both figures' `FILES` are embedded from.
struct Downloads {
    directory: String,
    entries: Vec<serde_json::Value>,
    /// A figure's per-family clip files (#898, asset-tooling #733); empty without them.
    families: Vec<serde_json::Value>,
}

impl Downloads {
    fn read(characters: &Path, directory: &str) -> Self {
        let bundle = characters.join(directory);
        for watched in ["RELEASE", "DIGESTS"] {
            println!("cargo:rerun-if-changed={}", bundle.join(watched).display());
        }
        let index = bundle.join(format!("{}.index.json", directory.replace('.', "-")));
        let index: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&index).unwrap_or_else(|error| {
                panic!(
                    "{} is missing ({error}); run scripts/fetch-bundles.sh",
                    index.display()
                )
            }))
            .expect("a download index is JSON");
        assert_eq!(index["schema"], "asset-downloads-v1");
        Self {
            directory: directory.to_owned(),
            entries: index["entries"]
                .as_array()
                .expect("download entries")
                .clone(),
            families: index["clips"]["families"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn entry(&self, key: &str, variant: &str) -> Option<&serde_json::Value> {
        self.entries
            .iter()
            .find(|entry| entry["key"] == key && entry["variant"] == variant)
    }

    /// The path of `entry`'s one file ending in `suffix`.
    fn file(&self, entry: &serde_json::Value, suffix: &str) -> String {
        let name = entry["files"]
            .as_array()
            .expect("entry files")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .find(|file| file.ends_with(suffix))
            .unwrap_or_else(|| panic!("the {} entry has its {suffix}", entry["key"]));
        format!("{}/{name}", self.directory)
    }

    /// The glTF path of entry `key` in `variant`.
    fn gltf(&self, key: &str, variant: &str) -> String {
        let entry = self.entry(key, variant).unwrap_or_else(|| {
            panic!(
                "{} declares no {key}/{variant}; run scripts/fetch-bundles.sh",
                self.directory
            )
        });
        self.file(entry, ".gltf")
    }

    /// Every entry's files and textures, and the clip family files, as published.
    fn files(&self) -> Vec<String> {
        self.entries
            .iter()
            .flat_map(|entry| {
                ["files", "textures"]
                    .iter()
                    .flat_map(|list| entry[*list].as_array().into_iter().flatten())
                    .filter_map(serde_json::Value::as_str)
            })
            .chain(
                self.families
                    .iter()
                    .filter_map(|family| family["file"].as_str()),
            )
            .map(|name| format!("{}/{name}", self.directory))
            .collect()
    }

    /// `CLIP_FAMILIES` lines: each family's name, file path and clips with their lengths.
    fn clip_families(&self) -> String {
        self.families
            .iter()
            .map(|family| {
                let clips: String = family["clips"]
                    .as_array()
                    .expect("a family's clips")
                    .iter()
                    .map(|clip| {
                        let name = clip["name"].as_str().expect("a clip name");
                        #[allow(clippy::cast_possible_truncation, reason = "clip lengths in f32")]
                        let duration =
                            clip["durationSeconds"].as_f64().expect("a clip length") as f32;
                        format!("({name:?}, {duration:?}), ")
                    })
                    .collect();
                format!(
                    "    ({:?}, {:?}, &[{clips}]),\n",
                    family["family"].as_str().expect("a family name"),
                    format!(
                        "{}/{}",
                        self.directory,
                        family["file"].as_str().expect("a family file")
                    )
                )
            })
            .collect()
    }

    /// `ENTRIES` lines: each entry's `<key>/<variant>` and glTF path.
    fn entries(&self) -> String {
        self.entries
            .iter()
            .map(|entry| {
                let id = format!(
                    "{}/{}",
                    entry["key"].as_str().expect("an entry key"),
                    entry["variant"].as_str().expect("an entry variant")
                );
                format!("    ({id:?}, {:?}),\n", self.file(entry, ".gltf"))
            })
            .collect()
    }
}

/// A Ranger figure's code (`imported::Figure`): its `SOCKETS`, `CLIP_FAMILIES`, `APPEARANCE`, clip
/// metadata `MOTIONS` and `ENTRIES` (its own and the `equipment`'s), and the appearance path.
fn figure(figure: &Downloads, equipment: &Downloads) -> (String, String) {
    let character = figure.directory.as_str();
    let entry = figure
        .entry(character, "default")
        .unwrap_or_else(|| panic!("{character} declares its default entry"));
    let sockets = figure.file(entry, ".humanoid-sockets.json");
    let appearance = figure.file(entry, ".humanoid-appearance.json");
    assert!(
        figure
            .families
            .iter()
            .any(|family| family["family"] == "base"),
        "{character} publishes its base clip family"
    );
    // The clips' `humanoid-clips` metadata: the bow clips' draw (#556).
    let motions = figure.file(entry, ".humanoid-clips.json");
    let code = format!(
        "pub const SOCKETS: &str = {sockets:?};\npub const CLIP_FAMILIES: &[super::ClipFamily] = &[\n{}];\npub const APPEARANCE: &str = {appearance:?};\npub const MOTIONS: &str = {motions:?};\npub const ENTRIES: &[(&str, &str)] = &[\n{}{}];\n",
        figure.clip_families(),
        figure.entries(),
        equipment.entries()
    );
    (code, appearance)
}

/// A static bundle's drawn entries, every one.
fn static_bundle(name: &str, bundle: &Path) {
    listed_bundle(name, bundle, None, false, false);
}

/// Every picture of `directory`, committed under `web/public`.
fn pictures(name: &str, directory: &Path) {
    let files = files_named(directory, &[".png"]);
    write(name, directory, String::new(), files, Art::Essential);
}

/// The files in `directory` whose names end in one of `ends`.
fn files_named(directory: &Path, ends: &[&str]) -> Vec<String> {
    println!("cargo:rerun-if-changed={}", directory.display());
    fs::read_dir(directory)
        .unwrap_or_else(|error| {
            panic!(
                "{} is not readable ({error}); run scripts/fetch-bundles.sh",
                directory.display()
            )
        })
        .map(|entry| entry.expect("a readable entry").file_name())
        .filter_map(|file| file.into_string().ok())
        .filter(|file| ends.iter().any(|end| file.ends_with(end)))
        .collect()
}

/// A bundle whose entries the presentation asks a page
/// for one by one, each with its own files ([`Art::Optional`]).
fn streamed_bundle(name: &str, bundle: &Path, keys: Option<&[&str]>, variants: bool) {
    listed_bundle(name, bundle, keys, variants, true);
}

static MOTION_NODES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A bundle's drawn entries (`keys`, or every entry) as `ENTRIES` (key, glTF path) and their
/// `FILES`. With `variants`, every other variant of an entry is drawn too, keyed
/// `<key>/<variant>`.
fn listed_bundle(name: &str, bundle: &Path, keys: Option<&[&str]>, variants: bool, streamed: bool) {
    for watched in ["RELEASE", "export.ref.json", "manifest.json"] {
        println!("cargo:rerun-if-changed={}", bundle.join(watched).display());
    }
    let manifest = manifest(bundle);
    let mut code = String::from("pub const ENTRIES: &[(&str, &str)] = &[\n");
    let mut files = Vec::new();
    let mut closures = Vec::new();
    let assets = manifest["assets"].as_array().expect("bundle assets");
    let entries: Vec<&serde_json::Value> = match keys {
        // The listed keys (with every level when `variants`).
        Some(keys) => keys
            .iter()
            .flat_map(|key| {
                let levels: Vec<_> = assets
                    .iter()
                    .filter(|asset| {
                        asset["key"] == *key && (variants || asset["variant"] == "default")
                    })
                    .collect();
                assert!(!levels.is_empty(), "the bundle declares {key}");
                levels
            })
            .collect(),
        None => assets
            .iter()
            .filter(|asset| variants || asset["variant"] == "default")
            .collect(),
    };
    for entry in entries {
        let key = entry["key"].as_str().expect("the entry names its key");
        let key = match entry["variant"].as_str() {
            Some("default") | None => key.to_owned(),
            Some(variant) => format!("{key}/{variant}"),
        };
        let path = entry["path"].as_str().expect("the entry names its glTF");
        if !key.contains('/')
            && path.ends_with(".gltf")
            && entry["observations"]["animations"]
                .as_array()
                .is_none_or(|a| !a.is_empty())
        {
            let gltf: serde_json::Value =
                serde_json::from_slice(&fs::read(bundle.join(path)).expect("listed glTF"))
                    .expect("valid glTF");
            let mut moving = Vec::new();
            for channel in gltf["animations"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|a| a["channels"].as_array().into_iter().flatten())
            {
                let target = &channel["target"];
                if target["path"] == "rotation"
                    && let Some(node) = target["node"].as_u64()
                    && !moving.contains(&node)
                {
                    moving.push(node);
                }
            }
            if !moving.is_empty() {
                MOTION_NODES
                    .lock()
                    .expect("single build thread")
                    .push(format!("({key:?}, &{moving:?})"));
            }
        }
        code.push_str(&format!("    ({key:?}, {path:?}),\n"));
        let mut closure = vec![path.to_owned()];
        for resource in entry["resources"].as_array().into_iter().flatten() {
            closure.push(
                resource["path"]
                    .as_str()
                    .expect("a resource path")
                    .to_owned(),
            );
        }
        files.extend(closure.iter().cloned());
        closures.push((path.to_owned(), closure));
    }
    code.push_str("];\n");
    let art = if streamed {
        Art::Optional {
            closures,
            base: Vec::new(),
        }
    } else {
        Art::Essential
    };
    write(name, bundle, code, files, art);
}

/// Appends `files()` (every bundle file, `crate::bundled::Files`) and the bundle's `ART`
/// (`crate::bundled::Art`) to `code` and writes it to `OUT_DIR/name`: the files embedded when
/// [`embed`], handed over by the page when [`provided`], otherwise read on its first call.
fn write(name: &str, bundle: &Path, mut code: String, mut files: Vec<String>, art: Art) {
    files.sort();
    files.dedup();
    let embed = embed();
    let provided = provided();
    let public = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/public")
        .canonicalize()
        .expect("web/public exists");
    let essential = matches!(art, Art::Essential);
    code.push_str(if embed {
        "const FILES: crate::bundled::Held = &[\n"
    } else if provided {
        "const PATHS: &[(&str, &str)] = &[\n"
    } else {
        "static FILES: std::sync::OnceLock<crate::bundled::Held> = std::sync::OnceLock::new();\n\
         const PATHS: &[(&str, &str)] = &[\n"
    });
    for file in &files {
        let path = bundle.join(file).canonicalize().unwrap_or_else(|error| {
            panic!("bundle file {file} is missing ({error}); run scripts/fetch-bundles.sh")
        });
        let absolute = path.display().to_string();
        code.push_str(&if embed {
            format!("    ({file:?}, include_bytes!({absolute:?})),\n")
        } else if provided {
            let site = path
                .strip_prefix(&public)
                .unwrap_or_else(|_| panic!("bundle file {absolute} is outside web/public"))
                .to_str()
                .expect("bundle paths are UTF-8")
                .replace('\\', "/");
            SITE_PATHS
                .lock()
                .expect("one thread")
                .push((site.clone(), essential));
            format!("    ({file:?}, {site:?}),\n")
        } else {
            format!("    ({file:?}, {absolute:?}),\n")
        });
    }
    code.push_str("];\n");
    // The bundle's directory under `web/public`: its files' site paths, which the load graph
    // names them by (#1810).
    let site = bundle
        .canonicalize()
        .ok()
        .and_then(|bundle| {
            bundle
                .strip_prefix(&public)
                .ok()
                .and_then(|site| site.to_str().map(|site| site.replace('\\', "/")))
        })
        .unwrap_or_default();
    match art {
        Art::Essential => code.push_str(&format!(
            "const ART: crate::bundled::Art = crate::bundled::Art {{ site: {site:?}, ..crate::bundled::Art::ESSENTIAL }};\n"
        )),
        Art::Optional { closures, base } => {
            code.push_str(
                "const ART: crate::bundled::Art = crate::bundled::Art {\n    optional: true,\n    closures: &[\n",
            );
            for (entry, closure) in closures {
                code.push_str(&format!("        ({entry:?}, &{closure:?}),\n"));
            }
            code.push_str(&format!(
                "    ],\n    base: &{base:?},\n    site: {site:?},\n}};\n"
            ));
        }
    }
    code.push_str(if embed {
        "/// Every bundle file by its bundle path, embedded.\n\
         pub fn files() -> crate::bundled::Files {\n    crate::bundled::Files::held(FILES, &ART)\n}\n"
    } else if provided {
        "/// Every bundle file by its bundle path, as the page hands them over.\n\
         pub fn files() -> crate::bundled::Files {\n    crate::bundled::Files::site(PATHS, &ART)\n}\n"
    } else {
        "/// Every bundle file by its bundle path, read from `web/public/` on the first call.\n\
         pub fn files() -> crate::bundled::Files {\n    crate::bundled::Files::held(FILES.get_or_init(|| crate::bundled::read(PATHS)), &ART)\n}\n"
    });
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets it")).join(name);
    fs::write(out, code).expect("OUT_DIR is writable");
}

/// A fetched bundle's `manifest.json`; a missing bundle names the fetch script.
fn manifest(bundle: &Path) -> serde_json::Value {
    let manifest = fs::read_to_string(bundle.join("manifest.json")).unwrap_or_else(|error| {
        panic!(
            "the bundle {} is missing ({error}); run scripts/fetch-bundles.sh",
            bundle.display()
        )
    });
    serde_json::from_str(&manifest).expect("the bundle manifest is JSON")
}
