//! Riding along with one soldier (war-ideas.md, idea 9): `J`, or the button
//! above the price ticker, takes the camera down into the selected squad
//! (the soldier under the pointer, if one of yours is) and follows them at
//! eye level through the fight. When they fall it rides on with the comrade
//! nearest them; `J` again, the button, or the battle leaving the field
//! brings back the strategy camera, looking at where the ride ended.
//! `--rts-demo ride` starts a ride by itself, for screenshots. The picking,
//! the following and the card are `sim_core::battle::ride`, shared with the
//! 2D client.

use crate::battle_input::{BattleControls, Demo};
use crate::battles::Geo;
use crate::camera::{world_camera, UiCapture, WorldCamera};
use crate::live::LiveSim;
use crate::tiltshift::TiltShift;
use crate::World3d;
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts, EguiPrimaryContextPass};
use sim_core::battle::ride::Ride;
use sim_core::battle::rts;

pub struct RidePlugin;

impl Plugin for RidePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Riding>()
            .add_systems(Update, (ride_keys, ride_camera.after(world_camera)).chain())
            .add_systems(EguiPrimaryContextPass, ride_card);
    }
}

/// The ride, if one is on.
#[derive(Resource, Default)]
pub struct Riding {
    pub ride: Option<Ride>,
    /// The card's button was pressed.
    pressed: bool,
    /// Where the camera is and looks (smoothed), while riding.
    eye: Option<(Vec3, Vec3)>,
    /// The camera's near plane and blur before the ride, to put back.
    kept: Option<(f32, f32)>,
    /// Where the ride ended, for the strategy camera to look at.
    ended: Option<Vec3>,
}

/// Start, follow and end the ride.
fn ride_keys(
    keys: Res<ButtonInput<KeyCode>>,
    ui: Res<UiCapture>,
    live: Res<LiveSim>,
    mut controls: ResMut<BattleControls>,
    mut riding: ResMut<Riding>,
) {
    let pressed = std::mem::take(&mut riding.pressed);
    let Some(v) = live.live_battle() else {
        riding.ride = None;
        return;
    };
    let toggle = pressed || (!ui.keyboard && keys.just_pressed(KeyCode::KeyJ));
    let demo = controls.demo == Some(Demo::Ride)
        && riding.ride.is_none()
        && !v.deploying
        && v.frame.t > 3.0;
    if riding.ride.is_some() && toggle {
        riding.ride = None;
    } else if toggle || demo {
        let mine: Vec<usize> = (0..v.squads.len())
            .filter(|&q| rts::selectable(&v, q))
            .collect();
        let sel = &controls.rts.selection.squads;
        let sel = if demo && sel.is_empty() { &mine } else { sel };
        let at = controls.pointer.and_then(|p| p.field);
        riding.ride = Ride::start(&v, sel, at);
        if demo && riding.ride.is_some() {
            controls.demo = None;
        }
    }
    let over = riding.ride.as_mut().is_some_and(|r| !r.follow(&v));
    if over {
        riding.ride = None;
    }
}

/// While riding, the camera sits at the rider's eyes and looks their way,
/// eased so that it glides down into the ranks and from one comrade to the
/// next; after, the strategy camera takes over again (camera.rs).
fn ride_camera(
    time: Res<Time<Real>>,
    live: Res<LiveSim>,
    world: Res<World3d>,
    mut riding: ResMut<Riding>,
    mut cams: Query<
        (
            &mut Transform,
            &mut Projection,
            &mut WorldCamera,
            Option<&mut TiltShift>,
        ),
        With<Camera3d>,
    >,
) {
    let Ok((mut tf, mut projection, mut cam, tilt)) = cams.single_mut() else {
        return;
    };
    let v = live.live_battle();
    let eye = v
        .as_deref()
        .and_then(|v| Some((v, riding.ride.as_ref()?.eye(v)?)));
    let Some((v, eye)) = eye else {
        // The ride is over: put the camera back as it was, looking at where
        // it ended.
        if let Some((near, blur)) = riding.kept.take() {
            if let Projection::Perspective(p) = &mut *projection {
                p.near = near;
            }
            if let Some(mut t) = tilt {
                t.strength = blur;
            }
            if let Some(at) = riding.ended.take() {
                cam.focus = at;
                *tf = cam.transform();
            }
        }
        riding.eye = None;
        return;
    };
    if riding.kept.is_none() {
        let near = match &mut *projection {
            Projection::Perspective(p) => std::mem::replace(&mut p.near, 0.01),
            _ => 0.1,
        };
        let blur = tilt.map_or(0.0, |mut t| std::mem::replace(&mut t.strength, 0.0));
        riding.kept = Some((near, blur));
    }
    let geo = Geo::of(v);
    let ground = geo.point_3d(&world.terrain, eye.at);
    let ahead = geo.dir_3d(eye.facing);
    // At their figure's eyes (its head is 0.66 up, a rider's figure 1.35
    // times the size: crowd.rs, battles.rs), a little ahead so as not to
    // look out through it, and a little down.
    let size = if eye.mounted { 1.35 } else { 1.0 };
    let at = ground + Vec3::Y * 0.64 * size + ahead * 0.16 * size;
    let look = (ahead - Vec3::Y * 0.08).normalize();
    let (from, from_look) = riding.eye.unwrap_or((tf.translation, *tf.forward()));
    let ease = 1.0 - (-4.0 * time.delta_secs()).exp();
    let now = from.lerp(at, ease);
    let now_look = from_look.lerp(look, ease).normalize_or(look);
    riding.eye = Some((now, now_look));
    riding.ended = Some(ground);
    *tf = Transform::from_translation(now).looking_to(now_look, Vec3::Y);
}

/// Above the price ticker in a live battle: the button to ride along with
/// a soldier of the selected squad, or while riding, their card and the way
/// back.
fn ride_card(
    mut contexts: EguiContexts,
    live: Res<LiveSim>,
    controls: Res<BattleControls>,
    mut riding: ResMut<Riding>,
) {
    let Some(v) = live.live_battle() else { return };
    let Ok(ctx) = contexts.ctx_mut() else { return };
    let card = riding.ride.as_ref().map(|r| r.card(&v));
    if card.is_none() && (controls.rts.selection.squads.is_empty() || v.finished) {
        return;
    }
    egui::Area::new(egui::Id::new("ride along"))
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -112.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| match &card {
                Some(card) => {
                    ui.label(card);
                    if ui.button("Back to the field (J)").clicked() {
                        riding.pressed = true;
                    }
                }
                None => {
                    if ui.button("Ride along with a soldier (J)").clicked() {
                        riding.pressed = true;
                    }
                }
            });
        });
}
