//! Deterministic work of the native client's crowd frame (#1421), printed as the `operations`
//! part of `coding-tooling/work-evidence/v1` for `.performance/contract.json`
//! (`scripts/operation-work.py` merges it with the others): `Presentation::frame` over a crowd of
//! players on the Outpost plaza's spawn rows, as `outpost_frame_time`'s `crowd` view stands
//! them, counted on one warm frame. Nothing here is timed and no GPU is needed.
// The counting allocator is the workspace's one opt-in to unsafe code (Atlas 7.1.i1055).
#![allow(unsafe_code)]

use mmorpg_client::{camera::CameraView, presentation::Presentation, world::WorldScene};
use mmorpg_core::{ZoneCommand, ZoneId, ZoneSimulation, greyhaven_vale};
use mmorpg_scenery::greyhaven_vale_scenery;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Counts the heap allocations (and reallocations) the process makes.
struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: forwards every call to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's layout contract is the system allocator's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `alloc` or `realloc` with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: as for `dealloc` and `alloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// `outpost_frame_time`'s `crowd` view: the plaza's first two spawn rows.
const CROWD_VIEW: CameraView = CameraView {
    field_of_view_degrees: 50.0,
    eye: [0.0, 9.0, 32.0],
    target: [0.0, 1.0, 13.0],
};

/// Warm-up frames before the counted one: every look is dressed and every model imported.
const WARM_FRAMES: u64 = 3;

/// One warm frame's counts over a crowd of `players`.
struct CrowdWork {
    skins: usize,
    unit_draws: usize,
    palette_matrices: usize,
    largest_palette: usize,
    skeleton_walks: u64,
    allocations: u64,
}

fn crowd(players: u32, world: &WorldScene) -> CrowdWork {
    let content = greyhaven_vale::content();
    let scenery = greyhaven_vale_scenery();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))
        .expect("Greyhaven's zone starts");
    for player in 1..=players {
        zone.add_player(player).expect("the plaza takes the crowd");
        let [class, sex] = [player % 7, player / 7 % 2].map(|code| code as u8);
        zone.apply_command(player, 1, ZoneCommand::ChooseClass { class, sex })
            .expect("every class and sex is chosen");
    }
    zone.advance_tick().expect("the crowd's tick advances");
    let start = Instant::now();
    let mut presentation =
        Presentation::new(1, scenery, Arc::clone(&content), start).expect("the presentation");
    presentation
        .push(zone.snapshot_for_player(1).expect("a projection"), start)
        .expect("the projection is presented");
    let at = |frame: u64| start + Duration::from_millis(16 * frame);
    for frame in 0..WARM_FRAMES {
        let _ = presentation.frame(world, at(frame), CROWD_VIEW);
    }
    let walks = mmorpg_client::presentation::skeleton_walks();
    let allocations = ALLOCATIONS.load(Ordering::Relaxed);
    let frame = presentation.frame(world, at(WARM_FRAMES), CROWD_VIEW);
    let allocations = ALLOCATIONS.load(Ordering::Relaxed) - allocations;
    let skeleton_walks = mmorpg_client::presentation::skeleton_walks() - walks;
    let skinned: Vec<_> = frame
        .draws
        .iter()
        .filter_map(|draw| draw.skin.as_ref())
        .collect();
    let mut palettes = BTreeSet::new();
    let (mut palette_matrices, mut largest_palette) = (0, 0);
    for skin in &skinned {
        if palettes.insert(Arc::as_ptr(&skin.palette).cast::<f32>() as usize) {
            palette_matrices += skin.palette.len();
            largest_palette = largest_palette.max(skin.palette.len());
        }
    }
    CrowdWork {
        skins: palettes.len(),
        unit_draws: skinned.len(),
        palette_matrices,
        largest_palette,
        skeleton_walks,
        allocations,
    }
}

fn main() {
    let scenery = greyhaven_vale_scenery();
    let world = WorldScene::new(&scenery);
    let samples: Vec<String> = [8, 16, 32, 64]
        .into_iter()
        .map(|players| {
            let work = crowd(players, &world);
            format!(
                "{{\"dimensions\":{{\"players\":{players}}},\"metrics\":{{\"skins\":{},\"skinned_draws\":{},\"skeleton_walks\":{},\"extra_skeleton_walks\":{},\"palette_matrices\":{},\"largest_palette\":{},\"warm_frame_allocations\":{}}}}}",
                work.skins,
                work.unit_draws,
                work.skeleton_walks,
                work.skeleton_walks.saturating_sub(work.skins as u64),
                work.palette_matrices,
                work.largest_palette,
                work.allocations,
            )
        })
        .collect();
    let static_levels:Vec<_> = [16,128,1024].into_iter().map(|placements| {
        let before=ALLOCATIONS.load(Ordering::Relaxed);
        let mut nearest=mmorpg_client::nature::NearestLevels::default();
        for index in (0..placements).rev() {
            nearest.consider((index%37,0),index as f32);
        }
        let candidates=nearest.keys().count();
        let allocations=ALLOCATIONS.load(Ordering::Relaxed)-before;
        serde_json::json!({"dimensions":{"placements":placements},"metrics":{"candidate_levels":candidates,"queue_allocations":allocations}})
    }).collect();
    println!(
        "{{\"operations\":[{{\"id\":\"native-crowd-frame\",\"samples\":[{}]}},{{\"id\":\"webgpu-static-levels\",\"samples\":{}}}]}}",
        samples.join(","),
        serde_json::Value::Array(static_levels)
    );
}
