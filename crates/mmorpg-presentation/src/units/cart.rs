//! A merchant's handcart (#992): a merchant whose projected posture is
//! [`mmorpg_core::PostureView::Hauling`] pushes a two-wheeled cart of wares in front of it, the
//! `greyhaven-workings` kit's ([`super::workings`]). The cart follows the merchant's rendered
//! feet and heading, and its wheels turn with the ground it covers, so both clients draw the same
//! cart from the projection alone.
use super::kit::{Frame, child, qa};
use super::workings::{self, Pieces};

/// Wheel radius in metres.
const WHEEL: f64 = 0.38;
/// The cart's middle ahead of the merchant, its shafts reaching back to the hands (metres).
const AHEAD: f64 = 1.45;

/// The handcart of the merchant standing at `feet` (metres) facing `yaw` (radians, 0 facing +Z,
/// turning toward +X), its wheels turned for `travelled` metres.
pub(super) fn handcart(
    pieces: &mut Pieces<'_>,
    id: &str,
    feet: [f64; 3],
    yaw: f64,
    travelled: f64,
) {
    let root = Frame {
        p: feet,
        q: qa(1, yaw),
    };
    let body = child(root, [0., 0., AHEAD], qa(1, 0.));
    pieces.put(|| format!("{id}-cart-bed"), workings::HANDCART, body);
    for (side, x) in [("l", -0.62), ("r", 0.62)] {
        // The wheel's axle runs across the cart; it rolls with the ground covered.
        pieces.put(
            || format!("{id}-cart-wheel-{side}"),
            workings::CART_WHEEL,
            child(body, [x, WHEEL, 0.05], qa(0, travelled / WHEEL)),
        );
    }
}
