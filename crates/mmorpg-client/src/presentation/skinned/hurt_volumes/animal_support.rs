//! Measure contact on the actual skin. A paw may be driven by an IK helper
//! outside the hit geometry, so a lower-leg capsule is not a footprint.
use super::*;

fn soles(kind: Kind, clip: &'static str, at: f32, feet: &[&str]) -> Vec<[f32; 3]> {
    let model = &asset(kind).model;
    let points = posed(kind, model, clip, at);
    feet.iter()
        .map(|name| {
            points
                .iter()
                .filter(|(_, bone)| bone == name)
                .map(|(p, _)| *p)
                .min_by(|a, b| a[1].total_cmp(&b[1]))
                .unwrap_or_else(|| panic!("{kind:?} has no sole vertices on {name}"))
        })
        .collect()
}

struct GaitCheck<'a> {
    ticks: f64,
    landing: &'a [usize],
    reach: std::ops::Range<f32>,
}

fn inspect(kind: Kind, feet: &[&str], walk: GaitCheck<'_>, run: GaitCheck<'_>) {
    let model = &asset(kind).model;
    for (gait, check) in [(Gait::Walk, walk), (Gait::Run, run)] {
        assert_eq!(feet.len(), check.landing.len());
        let (clip, rate) = creature_gait(
            kind.clips(),
            &|c| model.clips.get(c).is_some(),
            gait,
            GaitPace::of_phased(kind.body_plan()),
        );
        let duration = model.clips.get(clip).unwrap().duration;
        let cycle = mmorpg_core::hurt::loop_cycle(duration);
        let ticks = f64::from(cycle) / f64::from(rate);
        assert!((ticks - check.ticks).abs() < 0.5, "{clip} cadence {ticks}");
        let mut samples = Vec::new();
        for i in 0..60_u16 {
            samples.push(soles(kind, clip, duration * f32::from(i) / 60., feet));
        }
        println!(
            "{kind:?} {clip} ticks {:.1}",
            f64::from(cycle) / f64::from(rate)
        );
        for (i, name) in feet.iter().enumerate() {
            let span = |axis: usize| {
                let v = samples.iter().map(|s| s[i][axis]);
                (
                    v.clone().fold(f32::MAX, f32::min),
                    v.fold(f32::MIN, f32::max),
                )
            };
            let (lo, hi) = span(1);
            let (back, front) = span(2);
            // Touchdown is the first descent into the bottom 15% of each
            // limb's excursion. At rest the spider's tips have a long flat arc.
            let contact = |index: usize| samples[index % 60][i][1] < lo + 0.15 * (hi - lo);
            let phase = (0..60).find(|j| contact(*j) && !contact(*j + 59)).unwrap();
            assert!(lo.abs() < 21. && hi - lo > 30.);
            let error = phase.abs_diff(check.landing[i]);
            assert!(
                error.min(60 - error) <= 2,
                "{clip} {name} landed at {phase}/60"
            );
            assert!(
                check.reach.contains(&(front - back)),
                "{clip} {name} reach {}",
                front - back
            );
            assert!(samples.iter().all(|s| s[i].iter().all(|v| v.is_finite())));
            println!(
                "{name} low {lo:.1} high {hi:.1} phase {phase} reach {:.1}",
                front - back
            );
        }
    }
}

#[test]
fn walk_and_run() {
    mmorpg_greyhaven::install();
    // These phase windows and ranges in thousandths of body height come
    // from the shipped feet, including the wolf's longer rear stride.
    inspect(
        Kind::Wolf,
        &["FF.L", "FF.R", "FFB.L", "FFB.R"],
        GaitCheck {
            ticks: 46.9,
            landing: &[34, 5, 25, 56],
            reach: 400.0..670.0,
        },
        GaitCheck {
            ticks: 28.5,
            landing: &[0, 11, 28, 35],
            reach: 800.0..1000.0,
        },
    );
    let alternating = &[29, 59, 59, 29, 29, 59, 59, 29];
    inspect(
        Kind::Spider,
        &[
            "ShinL1", "ShinR1", "ShinL2", "ShinR2", "ShinL3", "ShinR3", "ShinL4", "ShinR4",
        ],
        GaitCheck {
            ticks: 22.5,
            landing: alternating,
            reach: 300.0..350.0,
        },
        GaitCheck {
            ticks: 21.9,
            landing: alternating,
            reach: 480.0..520.0,
        },
    );
}
