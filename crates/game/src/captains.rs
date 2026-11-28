//! Captains in a live battle (war-ideas.md, idea 6), the 2D client's way: a
//! banner (a pole and a pennant) by each commander still in the fight, at
//! their dot (on the squad model, or zoomed out, at their squad), in their
//! side's colour, a ruler's in gold. The pointer on them names them by
//! rank, "Captain Mara, baker, 5 battles" (`rts::inspect`, through the
//! battle tip). The rules are `sim_core::battle::captains`, shared with the
//! 3D client.

use crate::live_battle::LiveBattle;
use crate::view::WorldCamera;
use bevy::prelude::*;
use sim_core::battle::{ride, LiveView, Rank, MAP_PER_METRE};

pub struct CaptainsPlugin;

impl Plugin for CaptainsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            draw_banners.after(crate::live_battle::draw_live_battle),
        );
    }
}

/// Where each commander still in the fight stands (field metres), their
/// side and rank: at their soldier when the dots show, else at their squad.
fn standing(v: &LiveView, dots: bool) -> Vec<((f32, f32), u8, Rank)> {
    v.captains
        .iter()
        .filter(|&&(q, k, _)| ride::up(v, q, k))
        .filter_map(|&(q, k, rank)| {
            let at = match v.frame.soldiers.get(q).filter(|_| dots) {
                Some(s) => s.get(k)?.pos(),
                None => v.frame.squads.get(q).map(|f| (f.0, f.1))?,
            };
            Some((at, v.squads.get(q)?.side, rank))
        })
        .collect()
}

fn draw_banners(
    mut gizmos: Gizmos,
    live: Res<LiveBattle>,
    camera: Single<&Transform, With<WorldCamera>>,
) {
    let Some(v) = &live.view else { return };
    let zoom = camera.scale.x;
    let dots = crate::live_battle::shows_soldiers(v, zoom);
    let to_map = crate::battles::field_to_map(v.at, v.facing, v.field);
    // As tall as three metres, and never under 28 pixels.
    let tall = (3.0 * MAP_PER_METRE).max(28.0 * zoom);
    for (at, side, rank) in standing(v, dots) {
        let colour = match (rank, side) {
            (Rank::Ruler, _) => Color::srgb(1.0, 0.82, 0.2),
            (_, 0) => Color::srgb(1.0, 0.35, 0.3),
            _ => Color::srgb(0.4, 0.6, 1.0),
        };
        let tall = if rank == Rank::Ruler {
            tall * 1.3
        } else {
            tall
        };
        let foot = to_map(Vec2::from(at));
        let top = foot + Vec2::Y * tall;
        gizmos.line_2d(foot, top, Color::srgb(0.85, 0.75, 0.55));
        let tip = top + Vec2::new(0.6 * tall, -0.2 * tall);
        let low = top - Vec2::Y * 0.4 * tall;
        gizmos.linestrip_2d([top, tip, low], colour);
        // Filled in with a few strokes.
        for s in 1..4 {
            let u = s as f32 / 4.0;
            gizmos.line_2d(top.lerp(low, u), tip, colour);
        }
    }
}
