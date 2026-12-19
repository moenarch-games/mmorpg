//! Walk-in buildings (#158): where both clients draw asset-tooling's walk-in building bundles,
//! the Greyhaven inn (`greyhaven-inn-v1`) and Marshal Elden Greywatch's private home
//! (`greyhaven-marshal-house`), and how their doors and interior look follow the zone.
//!
//! Each building's entries are authored in one frame (origin at the footprint's base centre,
//! door on +Z) that the zone places at its content origin, turned by quarter turns about +Y and
//! lifted by the presentation relief like every unit. The door leaf hangs on its hinge and
//! eases toward the replicated state over [`SWING_SECONDS`]; the roof and ceiling are hidden
//! while the viewer stands inside the room. Presentation only: the zone's door bodies and
//! building colliders decide everything.
use mmorpg_core::{
    DoorId,
    greyhaven_vale::{cottages, inn, marshal_house, structures},
};
use mmorpg_scenery::Scenery;

use crate::{
    geometry::matrix,
    geometry::metres,
    geometry::{compose, ry, translate},
};

/// A full swing between closed and open.
pub const SWING_SECONDS: f64 = 0.4;
/// A flipped door waits this long before its leaf swings: `Door_Push` and `Door_Pull`'s
/// `doorPushSeconds[0]`, when the palm meets the door (#619).
pub const CONTACT_SECONDS: f64 = 0.228;
const OPEN_ANGLE: f64 = std::f64::consts::FRAC_PI_2;

/// One walk-in building's bundle and placement.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    /// The bundle directory under `web/public/buildings` and its entry prefix.
    pub bundle: &'static str,
    /// The entries clients draw, in draw order; a building can have any number of parts.
    pub entries: &'static [&'static str],
    /// Entries hidden from an indoor viewer.
    pub hidden: &'static [&'static str],
    /// Room, camera obstacles and lighting in the building's own frame.
    pub interior: Interior,
    /// The door this building presents.
    pub door: Option<DoorId>,
    /// The frame's origin in the zone, units.
    origin: [i32; 3],
    /// Quarter turns about +Y (+Z toward +X) from the frame to the zone.
    quarters: u8,
    /// The walk-in cottage (#843) this is, by its house collider: the Outpost kit draws it, and
    /// clients hide its roof parts (`outpost_kit::cottage_roofs`) while the viewer is inside.
    pub cottage: Option<u32>,
    /// The descriptor's hinge mount in the frame, metres; the leaf opens inward about +Y.
    hinge: [f64; 3],
}

impl Spec {
    /// The door leaf entry.
    #[must_use]
    pub fn door_entry(&self) -> Option<&'static str> {
        self.door.and_then(|_| self.entries.last().copied())
    }

    fn hidden_inside(&self, key: &str) -> bool {
        self.hidden.contains(&key)
    }
}

/// A descriptor box in the building's authored frame, metres.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Volume {
    pub center: [f64; 3],
    pub size: [f64; 3],
}

impl Volume {
    fn from_bounds((min, max): ([i32; 3], [i32; 3])) -> Self {
        Self {
            center: std::array::from_fn(|i| metres(min[i] + max[i]) / 2.),
            size: std::array::from_fn(|i| metres(max[i] - min[i])),
        }
    }

    fn contains(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| (p[i] - self.center[i]).abs() <= self.size[i] / 2. + 1e-6)
    }
}

/// Real room bounds and authored camera obstacles, independent of gameplay collision.
#[derive(Clone, Debug, PartialEq)]
pub struct Interior {
    pub volume: Volume,
    pub obstacles: Vec<Volume>,
    lighting: RoomLighting,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RoomLighting {
    Daylight,
    OccupiedLamp,
    Enclosed,
}

impl Interior {
    /// The two door bundles use generated descriptor boxes, loaded at placement.
    const fn dwelling([x, _, z]: [i32; 3], ceiling: i32) -> Self {
        Self {
            volume: Volume {
                center: [0., metres(ceiling - 10) / 2., 0.],
                size: [metres(2 * x), metres(ceiling + 10), metres(2 * z)],
            },
            obstacles: Vec::new(),
            lighting: RoomLighting::Daylight,
        }
    }
}

impl Spec {
    /// A placed two-part mausoleum, from the monuments kit's actual descriptor attachment.
    /// Live placements and the camera tests use the same generated kit descriptor.
    pub fn mausoleum(descriptor: &str, origin: [i32; 3], quarters: u8) -> Result<Self, String> {
        #[derive(serde::Deserialize)]
        struct Room {
            roof: String,
            volume: Volume,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Asset {
            key: String,
            interior: Option<Room>,
            #[serde(default)]
            collision_proxies: Vec<Volume>,
        }
        #[derive(serde::Deserialize)]
        struct Descriptor {
            assets: Vec<Asset>,
        }
        let descriptor: Descriptor = serde_json::from_str(descriptor).map_err(|e| e.to_string())?;
        let body = descriptor
            .assets
            .into_iter()
            .find(|a| a.key == "monuments.kit.mausoleum-walk-in")
            .ok_or("missing walk-in mausoleum")?;
        let room = body.interior.ok_or("missing mausoleum interior")?;
        if room.roof != "mausoleum-walk-in-roof" {
            return Err("unexpected mausoleum roof".into());
        }
        if std::iter::once(&room.volume)
            .chain(&body.collision_proxies)
            .any(|v| {
                !v.center.iter().all(|x| x.is_finite())
                    || !v.size.iter().all(|x| x.is_finite() && *x > 0.)
            })
        {
            return Err("invalid mausoleum volume".into());
        }
        Ok(Self {
            bundle: "monuments.kit",
            entries: &[
                "monuments.kit.mausoleum-walk-in",
                "monuments.kit.mausoleum-walk-in-roof",
            ],
            hidden: &["monuments.kit.mausoleum-walk-in-roof"],
            door: None,
            interior: Interior {
                volume: room.volume,
                obstacles: body.collision_proxies,
                lighting: RoomLighting::Enclosed,
            },
            origin,
            quarters: quarters % 4,
            hinge: [0.; 3],
            cottage: None,
        })
    }

    /// A walk-in cottage (#843) or farmhouse (#886): no bundle of its own (the Outpost kit and the settlement props
    /// draw it), its room the space inside the kit's walls up to the roof, and its walls and
    /// furniture the camera's obstacles.
    #[must_use]
    pub fn cottage(cottage: &cottages::Cottage) -> Self {
        let [hx, hz] = cottage.plan.half();
        let wall = cottages::WALL;
        Self {
            bundle: "",
            entries: &[],
            hidden: &[],
            interior: Interior {
                volume: Volume::from_bounds((
                    [-hx + wall, -30, -hz + wall],
                    [hx - wall, 330, hz - wall],
                )),
                obstacles: cottage
                    .plan
                    .boxes()
                    .into_iter()
                    .map(Volume::from_bounds)
                    .collect(),
                lighting: RoomLighting::OccupiedLamp,
            },
            door: None,
            origin: [cottage.centre[0], 0, cottage.centre[1]],
            quarters: cottage.quarters,
            hinge: [0.; 3],
            cottage: Some(cottage.house),
        }
    }
}

// Emitted with the authoritative meshes by collision.py. These positions are absolute,
// like a cottage's floor, so the presentation must not add relief a second time.
const KIT_ROOMS: &str = include_str!("../../../content/greyhaven/kit-rooms.json");

fn kit_rooms(scenery: &Scenery) -> impl Iterator<Item = Spec> + '_ {
    #[derive(serde::Deserialize)]
    struct Placement {
        asset: String,
        position: [i32; 3],
        quarters: u8,
    }
    #[derive(serde::Deserialize)]
    struct Rooms {
        placements: Vec<Placement>,
    }

    let rooms: Rooms = serde_json::from_str(KIT_ROOMS).expect("generated kit room placements");
    rooms.placements.into_iter().map(|room| {
        let [x, y, z] = room.position;
        let origin = [x, y - scenery.height_at(x, z), z];
        match room.asset.as_str() {
            "monuments.kit.mausoleum-walk-in" => Spec::mausoleum(KIT_ROOMS, origin, room.quarters)
                .expect("generated mausoleum interior"),
            other => panic!("unknown walk-in room {other}"),
        }
    })
}

/// Every walk-in building: [`BUILDINGS`], then the walk-in cottages (#843) and kit rooms, in the order
/// clients present them; none outside Greyhaven Vale.
#[must_use]
pub fn specs(scenery: &Scenery) -> Vec<Spec> {
    if !scenery.greyhaven() {
        return Vec::new();
    }
    BUILDINGS
        .iter()
        .cloned()
        .chain(cottages::cottages().iter().map(|cottage| {
            // `WalkIn::new` lifts the origin by the ground there; the floor is the cottage's own.
            let mut spec = Spec::cottage(cottage);
            spec.origin[1] =
                cottage.floor - scenery.height_at(cottage.centre[0], cottage.centre[1]);
            spec
        }))
        .chain(kit_rooms(scenery))
        .collect()
}

/// The Greyhaven inn, unrotated at [`inn::ORIGIN`].
pub const INN: Spec = Spec {
    bundle: "greyhaven.inn",
    entries: &[
        "greyhaven.inn.shell",
        "greyhaven.inn.furniture",
        "greyhaven.inn.ceiling",
        "greyhaven.inn.roof",
        "greyhaven.inn.door",
    ],
    hidden: &["greyhaven.inn.ceiling", "greyhaven.inn.roof"],
    interior: Interior::dwelling(inn::FOOTPRINT_HALF_EXTENTS, inn::CEILING_UNDERSIDE),
    door: Some(inn::DOOR),
    origin: inn::ORIGIN,
    quarters: 0,
    hinge: [-0.6, 0., 4.53],
    cottage: None,
};

/// Elden's house on house 103, turned half a turn so its door faces the square.
pub const MARSHAL_HOUSE: Spec = Spec {
    bundle: "greyhaven.marshal-house",
    entries: &[
        "greyhaven.marshal-house.shell",
        "greyhaven.marshal-house.furniture",
        "greyhaven.marshal-house.ceiling",
        "greyhaven.marshal-house.roof",
        "greyhaven.marshal-house.door",
    ],
    hidden: &[
        "greyhaven.marshal-house.ceiling",
        "greyhaven.marshal-house.roof",
    ],
    interior: Interior::dwelling(
        marshal_house::FOOTPRINT_HALF_EXTENTS,
        marshal_house::CEILING_UNDERSIDE,
    ),
    door: Some(marshal_house::DOOR),
    origin: marshal_house::ORIGIN,
    quarters: 2,
    hinge: [-0.58, 0.01, 2.88],
    cottage: None,
};

/// Every walk-in building, in the order clients present them.
pub const BUILDINGS: [Spec; 2] = [INN, MARSHAL_HOUSE];

/// One drawn building entry this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub key: &'static str,
    /// Column-major entry-to-world matrix, metres.
    pub model: [f32; 16],
    pub visible: bool,
}

/// Every walk-in building on a scenery, asked together (#1286): each per-frame question (parts,
/// camera, interior look, lamps, rooms stood in) is one call for all of them, so a client that
/// crosses a boundary to ask, like the browser, does so a fixed handful of times a frame.
#[derive(Clone, Debug)]
pub struct WalkInSet {
    buildings: Vec<WalkIn>,
}

impl WalkInSet {
    /// Every walk-in building on `scenery`, in [`specs`] order.
    #[must_use]
    pub fn all(scenery: &Scenery) -> Self {
        Self {
            buildings: WalkIn::all(scenery),
        }
    }

    /// The buildings, in [`specs`] order.
    #[must_use]
    pub fn buildings(&self) -> &[WalkIn] {
        &self.buildings
    }

    /// Each building's parts this frame, in order, with the building's index: its door eased
    /// toward whether `open` says its door is open; see [`WalkIn::frame`].
    pub fn frame(
        &mut self,
        open: impl Fn(Option<DoorId>) -> bool,
        viewer: Option<[f64; 3]>,
        dt: f64,
        reduced_motion: bool,
    ) -> Vec<(usize, Part)> {
        self.buildings
            .iter_mut()
            .enumerate()
            .flat_map(|(index, building)| {
                let open = open(building.spec.door);
                building
                    .frame(open, viewer, dt, reduced_motion)
                    .into_iter()
                    .map(move |part| (index, part))
            })
            .collect()
    }

    /// The eye after every building's indoor boom pulled it in; see [`WalkIn::camera`].
    pub fn camera(
        &mut self,
        viewer: [f64; 3],
        eye: [f64; 3],
        target: [f64; 3],
        dt: f64,
        reduced: bool,
    ) -> [f64; 3] {
        self.buildings.iter_mut().fold(eye, |eye, building| {
            building.camera(viewer, eye, target, dt, reduced)
        })
    }

    /// The strongest interior look at `viewer`; see [`WalkIn::lighting`].
    #[must_use]
    pub fn lighting(&self, viewer: [f64; 3]) -> f32 {
        self.buildings
            .iter()
            .fold(0., |value, building| value.max(building.lighting(viewer)))
    }

    /// The lit buildings' lamps, in building order; see [`WalkIn::light`].
    pub fn lights(&self) -> impl Iterator<Item = crate::lights::PointLight> + '_ {
        self.buildings.iter().filter_map(WalkIn::light)
    }

    /// The walk-in cottages (#843), by house collider, whose room feet at `viewer` stand in.
    pub fn cottages_inside(&self, viewer: [f64; 3]) -> impl Iterator<Item = u32> + '_ {
        self.buildings
            .iter()
            .filter_map(move |building| building.spec.cottage.filter(|_| building.inside(viewer)))
    }
}

/// One building's presented door swing and interior state.
#[derive(Clone, Debug)]
pub struct WalkIn {
    spec: Spec,
    origin: [f64; 3],
    angle: f64,
    settled: bool,
    /// The door state last seen and how long until its leaf starts to swing (#619).
    open: bool,
    hold: f64,
    camera_ratio: f64,
    /// Whether the viewer stood inside at the last [`Self::frame`]: a cottage lights its lamp
    /// only then, since the light passes through its walls.
    occupied: bool,
}

impl WalkIn {
    /// `spec`'s building on `scenery`'s relief, door closed until the first frame says otherwise.
    #[must_use]
    pub fn new(mut spec: Spec, scenery: &Scenery) -> Self {
        if spec.door.is_some() {
            spec.interior.obstacles = structures::walk_in_parts(spec.bundle)
                .iter()
                .map(|part| Volume::from_bounds(part.bounds()))
                .collect();
        }
        let [x, y, z] = spec.origin;
        Self {
            spec,
            origin: [metres(x), metres(y + scenery.height_at(x, z)), metres(z)],
            angle: 0.,
            settled: false,
            open: false,
            hold: 0.,
            camera_ratio: 1.,
            occupied: false,
        }
    }

    /// Every walk-in building on `scenery`, in [`specs`] order; none outside Greyhaven
    /// Vale.
    #[must_use]
    pub fn all(scenery: &Scenery) -> Vec<Self> {
        specs(scenery)
            .into_iter()
            .map(|spec| Self::new(spec, scenery))
            .collect()
    }

    #[must_use]
    pub const fn spec(&self) -> &Spec {
        &self.spec
    }

    /// Whether the viewer's feet are in the room, including its vertical bounds.
    #[must_use]
    pub fn inside(&self, position: [f64; 3]) -> bool {
        self.spec.interior.volume.contains(self.local(position))
    }

    /// The entries this frame: the door eased `dt` seconds toward `open` (snapped on the first
    /// frame and under reduced motion), the roof and ceiling hidden while `viewer` (feet,
    /// metres) is inside.
    pub fn frame(
        &mut self,
        open: bool,
        viewer: Option<[f64; 3]>,
        dt: f64,
        reduced_motion: bool,
    ) -> Vec<Part> {
        let goal = if open { OPEN_ANGLE } else { 0. };
        if open != self.open {
            self.open = open;
            self.hold = CONTACT_SECONDS;
        }
        if !self.settled || reduced_motion {
            self.angle = goal;
            self.settled = true;
            self.hold = 0.;
        } else {
            let waited = dt.max(0.).min(self.hold);
            self.hold -= waited;
            let step = OPEN_ANGLE * ((dt.max(0.) - waited) / SWING_SECONDS);
            self.angle += (goal - self.angle).clamp(-step, step);
        }
        let interior = viewer.is_some_and(|feet| self.inside(feet));
        self.occupied = interior;
        let building = matrix(self.frame_transform());
        let door = matrix(self.leaf());
        let spec = &self.spec;
        spec.entries
            .iter()
            .map(|&key| Part {
                key,
                model: if Some(key) == spec.door_entry() {
                    door
                } else {
                    building
                },
                visible: !(interior && spec.hidden_inside(key)),
            })
            .collect()
    }

    fn local(&self, p: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = std::array::from_fn(|i| p[i] - self.origin[i]);
        match self.spec.quarters % 4 {
            0 => [x, y, z],
            1 => [-z, y, x],
            2 => [-x, y, -z],
            _ => [z, y, -x],
        }
    }

    /// Pull in before an authored wall or furnishing, retaining orbit heading/pitch and zoom.
    /// Obstruction retracts immediately so no frame looks through stone; recovery eases out.
    /// Called outside too, to smoothly restore the user's chosen distance on leaving.
    pub fn camera(
        &mut self,
        viewer: [f64; 3],
        eye: [f64; 3],
        target: [f64; 3],
        dt: f64,
        reduced: bool,
    ) -> [f64; 3] {
        let mut safe: f64 = 1.;
        if self.inside(viewer) {
            let room = &self.spec.interior;
            let start = self.local(target);
            let end = self.local(eye);
            let ray: [f64; 3] = std::array::from_fn(|i| end[i] - start[i]);
            let length = ray.iter().map(|x| x * x).sum::<f64>().sqrt();
            for obstacle in &room.obstacles {
                if obstacle.contains(start) {
                    continue;
                }
                let mut enter: f64 = 0.;
                let mut exit: f64 = 1.;
                for i in 0..3 {
                    let low = obstacle.center[i] - obstacle.size[i] / 2.;
                    let high = obstacle.center[i] + obstacle.size[i] / 2.;
                    if ray[i].abs() < 1e-9 {
                        if start[i] < low || start[i] > high {
                            exit = -1.;
                        }
                    } else {
                        let a = (low - start[i]) / ray[i];
                        let b = (high - start[i]) / ray[i];
                        enter = enter.max(a.min(b));
                        exit = exit.min(a.max(b));
                    }
                }
                if enter <= exit {
                    safe = safe.min((enter - 0.3 / length.max(1e-6)).max(0.));
                }
            }
        }
        let blend = if reduced {
            1.
        } else {
            1. - (-12. * dt.max(0.)).exp()
        };
        self.camera_ratio = (self.camera_ratio + (safe - self.camera_ratio) * blend).min(safe);
        std::array::from_fn(|i| target[i] + (eye[i] - target[i]) * self.camera_ratio)
    }

    /// Interior sky occlusion / eye adaptation, following the player's feet: 1 in an enclosed
    /// room that no daylight reaches (the mausoleum), where the scene is lit as in a cave. A
    /// walk-in cottage or farmhouse answers 0 (#1878): its roof is cut away for the camera and
    /// its doorway and windows stand open, so most of what the viewer sees from inside is the
    /// world outside, which keeps its light, exposure and grade as the viewer steps in or out.
    #[must_use]
    pub fn lighting(&self, viewer: [f64; 3]) -> f32 {
        if self.spec.interior.lighting == RoomLighting::Enclosed && self.inside(viewer) {
            1.
        } else {
            0.
        }
    }

    /// A warm steady lamp above the room, in the building's actual frame.
    #[must_use]
    pub fn light(&self) -> Option<crate::lights::PointLight> {
        let room = &self.spec.interior;
        match room.lighting {
            RoomLighting::Daylight => return None,
            RoomLighting::OccupiedLamp if !self.occupied => return None,
            RoomLighting::OccupiedLamp | RoomLighting::Enclosed => {}
        }
        let mut position = room.volume.center;
        position[1] += room.volume.size[1] * 0.25;
        Some(crate::lights::PointLight {
            position: crate::geometry::point(self.frame_transform(), position),
            lumens: 1800.,
            range: 8.,
            ..crate::lights::LAMP
        })
    }

    fn frame_transform(&self) -> crate::geometry::Affine {
        let [x, y, z] = self.origin;
        compose(&[
            translate(x, y, z),
            ry(f64::from(self.spec.quarters) * std::f64::consts::FRAC_PI_2),
        ])
    }

    fn leaf(&self) -> crate::geometry::Affine {
        let [hx, hy, hz] = self.spec.hinge;
        compose(&[
            self.frame_transform(),
            translate(hx, hy, hz),
            ry(self.angle),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn building(spec: Spec) -> WalkIn {
        WalkIn::new(spec, &mmorpg_scenery::greyhaven_vale_scenery())
    }

    #[test]
    fn barrowdown_tomb_has_one_frame_for_the_roof_and_the_room() {
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let mut buildings = WalkIn::all(&scenery);
        let room = buildings
            .iter_mut()
            .find(|room| room.spec.bundle == "monuments.kit")
            .unwrap();
        assert_eq!(scenery.height_at(43_740, 58_600), 0);
        assert!(
            !scenery
                .collision_surfaces
                .iter()
                .any(|mesh| mesh.id == 65_500)
        );
        let feet = [437.4, 6.81, 586.];
        assert!(room.inside(feet));
        assert_eq!(room.lighting(feet), 1.);
        let parts = room.frame(false, Some(feet), 0., true);
        assert!(parts[0].visible && !parts[1].visible);
        assert_eq!(parts[0].model, parts[1].model);
        assert!(room.frame(false, Some([435., 6.81, 586.]), 0., true)[1].visible);
    }

    #[test]
    fn mausoleum_room_hides_only_the_roof_and_clears_the_camera_with_a_lamp() {
        let mut room = building(Spec::mausoleum(KIT_ROOMS, [0; 3], 0).unwrap());
        let feet = [1.5, 0.28, -0.6];
        assert!(room.inside(feet));
        assert!(!room.inside([0., 0.28, 2.8])); // porch, still on the stepped footprint
        assert!(!room.inside([1.5, 4., -0.6])); // above the room
        assert_eq!(room.spec().door, None);
        let parts = room.frame(false, Some(feet), 0., false);
        assert_eq!(parts.len(), 2);
        assert!(parts[0].visible);
        assert!(!parts[1].visible);
        assert_eq!(parts[0].model, parts[1].model); // pieces share their authored frame
        let target = [1.5, 1.5, -0.6];
        let eye = [1.5, 6., -12.];
        let close = room.camera(feet, eye, target, 1. / 60., false);
        assert!(close[2] > -3.09); // in front of the back wall's inner face
        assert!(close[2] < target[2]);
        let leaving = room.camera([10., 0., 0.], eye, target, 1. / 60., false);
        assert!(leaving[2] < close[2] && leaving[2] > eye[2]);
        assert_eq!(room.camera([10., 0., 0.], eye, target, 0., true), eye);
        assert_eq!(room.lighting(feet), 1.);
        assert_eq!(room.lighting([0., 0.28, 2.8]), 0.);
        let light = room.light().unwrap();
        assert!(room.inside(light.position));
        assert!(light.lumens > 0. && light.range >= 5.);
        let mut turned = building(Spec::mausoleum(KIT_ROOMS, [1000, 200, 1000], 1).unwrap());
        let floor = turned.origin[1] + 0.28;
        assert!(turned.inside([9.4, floor, 8.5]));
        assert!(!turned.inside([12.8, floor, 10.]));
        assert!(!turned.frame(false, Some([9.4, floor, 8.5]), 0., false)[1].visible);
        assert_eq!(turned.light().unwrap().position[0], 9.4);
    }

    /// Stepping into a cottage or farmhouse leaves the world's light alone (#1878): only its
    /// lamp comes on.
    #[test]
    fn a_cottage_keeps_the_worlds_daylight_and_lights_its_lamp_inside() {
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let mut set = WalkInSet::all(&scenery);
        let mut cottages = 0;
        for index in 0..set.buildings.len() {
            let Some(house) = set.buildings[index].spec.cottage else {
                continue;
            };
            cottages += 1;
            // The middle of the room, at floor height.
            let room = set.buildings[index].spec.interior.clone();
            let mut centre = room.volume.center;
            centre[1] = 0.;
            let feet = crate::geometry::point(set.buildings[index].frame_transform(), centre);
            assert!(set.buildings[index].inside(feet), "cottage {house}");
            assert_eq!(set.buildings[index].lighting(feet), 0., "cottage {house}");
            assert_eq!(set.lighting(feet), 0., "cottage {house}");
            assert!(set.cottages_inside(feet).any(|inside| inside == house));
            assert!(set.buildings[index].light().is_none(), "unlit while empty");
            set.buildings[index].frame(false, Some(feet), 0., false);
            assert!(set.buildings[index].light().is_some(), "lit while occupied");
        }
        assert!(cottages > 0);
    }

    #[test]
    fn the_door_eases_open_over_its_swing_and_hides_the_roof_inside() {
        let mut inn = building(INN);
        inn.frame(false, None, 0., false);
        // The leaf waits for the palm to meet it (#619).
        inn.frame(true, None, CONTACT_SECONDS, false);
        assert_eq!(inn.angle, 0.);
        inn.frame(true, None, SWING_SECONDS / 2., false);
        assert!((inn.angle - OPEN_ANGLE / 2.).abs() < 1e-9);
        inn.frame(true, None, SWING_SECONDS, false);
        assert_eq!(inn.angle, OPEN_ANGLE);
        let inside = inn.frame(true, Some([15., 0., -1.]), 0., false);
        assert!(inside.iter().all(|part| part.visible
            != matches!(part.key, "greyhaven.inn.roof" | "greyhaven.inn.ceiling")));
        assert!(
            inn.frame(true, Some([15., 0., 6.]), 0., false)
                .iter()
                .all(|part| part.visible)
        );
        // Standing above the attic is outside even when horizontally within the building.
        assert!(
            inn.frame(true, Some([15., 6., 0.]), 0., false)
                .iter()
                .all(|part| part.visible)
        );
    }

    #[test]
    fn both_door_bundles_retract_the_camera_at_the_back_wall_in_daylight() {
        for spec in BUILDINGS {
            let mut room = building(spec);
            let [x, y, z] = room.origin;
            let feet = [x, y, z];
            let target = [x, y + 1.6, z];
            let eye = [
                x,
                y + 1.6,
                z + if room.spec.quarters == 0 { -9. } else { 9. },
            ];
            let safe = room.camera(feet, eye, target, 0., true);
            assert!((safe[2] - z).abs() < room.spec.interior.volume.size[2] / 2.);
            assert_eq!(room.lighting(feet), 0.);
            assert!(room.light().is_none());
        }
    }

    #[test]
    fn eldens_house_turns_its_door_toward_the_square() {
        let mut house = building(MARSHAL_HOUSE);
        let parts = house.frame(false, Some([-24., 0., 37.]), 0., false);
        assert!(parts.iter().all(|part| part.visible
            != matches!(
                part.key,
                "greyhaven.marshal-house.roof" | "greyhaven.marshal-house.ceiling"
            )));
        assert!(
            house
                .frame(false, Some([-24., 5.5, 36.]), 0., false)
                .iter()
                .all(|part| part.visible)
        );
        // The closed leaf's hinge sits on the north (−Z) front, east of the doorway's centre.
        let door = parts[4].model;
        assert!((f64::from(door[12]) - (-24. + 0.58)).abs() < 1e-4);
        assert!((f64::from(door[14]) - (36. - 2.88)).abs() < 1e-4);
    }
}
