//! Captains in a live battle (war-ideas.md, idea 6): a banner over each
//! commander still in the fight, on a pole above their figure (on the squad
//! model, above their squad), in their side's colour, a ruler's in gold.
//! The pointer on them names them by rank, "Captain Mara, baker, 5 battles"
//! (`rts::inspect`, through the battle tip). The rules are
//! `sim_core::battle::captains`, shared with the 2D client.

use crate::battles::Geo;
use crate::live::LiveSim;
use crate::World3d;
use bevy::prelude::*;
use sim_core::battle::ride;
use sim_core::battle::{LiveView, Rank};

pub struct CaptainsPlugin;

impl Plugin for CaptainsPlugin {
    fn build(&self, app: &mut App) {
        app.init_gizmo_group::<BannerGizmos>()
            .add_systems(Startup, configure_banners)
            .add_systems(Update, draw_banners);
    }
}

#[derive(Default, Reflect, GizmoConfigGroup)]
struct BannerGizmos;

fn configure_banners(mut store: ResMut<GizmoConfigStore>) {
    let (config, _) = store.config_mut::<BannerGizmos>();
    config.line.width = 3.0;
}

/// Where each commander still in the fight stands (field metres), their
/// side and rank.
pub(crate) fn standing(v: &LiveView) -> Vec<((f32, f32), u8, Rank)> {
    v.captains
        .iter()
        .filter(|&&(q, k, _)| ride::up(v, q, k))
        .filter_map(|&(q, k, rank)| {
            let at = match v.frame.soldiers.get(q) {
                Some(s) => s.get(k)?.pos(),
                None => v.frame.squads.get(q).map(|f| (f.0, f.1))?,
            };
            Some((at, v.squads.get(q)?.side, rank))
        })
        .collect()
}

fn draw_banners(mut gizmos: Gizmos<BannerGizmos>, live: Res<LiveSim>, world: Res<World3d>) {
    let Some(v) = live.live_battle() else { return };
    let geo = Geo::of(&v);
    for (at, side, rank) in standing(&v) {
        let colour = match (rank, side) {
            (Rank::Ruler, _) => Color::srgb(1.0, 0.82, 0.2),
            (_, 0) => Color::srgb(0.95, 0.25, 0.2),
            _ => Color::srgb(0.3, 0.5, 1.0),
        };
        // A pole twice a figure's height, and a pennant off its top.
        let foot = geo.point_3d(&world.terrain, at);
        let tall = if rank == Rank::Ruler { 1.9 } else { 1.5 };
        let top = foot + Vec3::Y * tall;
        gizmos.line(foot, top, Color::srgb(0.25, 0.18, 0.1));
        let along = geo.dir_3d((0.0, 1.0)) * 0.6;
        for s in 0..6 {
            let h = s as f32 * 0.06;
            let a = top - Vec3::Y * h;
            gizmos.line(a, a + along * (1.0 - h / 0.4), colour);
        }
    }
}
