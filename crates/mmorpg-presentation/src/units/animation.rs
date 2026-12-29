//! Cosmetic locomotion of the units both clients draw.
use std::f64::consts::{PI, TAU};
/// A unit's speed along its facing, across it and up (m/s), and how fast it turns (rad/s).
#[derive(Clone, Copy)]
pub struct Locomotion {
    pub forward: f64,
    pub right: f64,
    pub vertical: f64,
    pub turn: f64,
}
#[derive(Default)]
pub struct Animator {
    yaw: Option<f64>,
}
impl Animator {
    pub fn update(&mut self, yaw: f64, v: [f64; 3], dt: f64) -> Locomotion {
        let last = self.yaw.replace(yaw).unwrap_or(yaw);
        let turned = (yaw - last + PI).rem_euclid(TAU) - PI;
        Locomotion {
            forward: v[0] * yaw.sin() + v[2] * yaw.cos(),
            right: -v[0] * yaw.cos() + v[2] * yaw.sin(),
            vertical: v[1],
            turn: if dt > 0. { turned / dt } else { 0. },
        }
    }
}
