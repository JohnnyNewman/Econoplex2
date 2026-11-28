//! Riding along with one soldier (war-ideas.md, idea 9), the 2D client's
//! way: `J`, or the button at the lower right, picks a soldier of the
//! selected squad (the one under the pointer, if one of yours is) and the
//! camera closes in on them and follows them through the fight, ringed and
//! with the way they face marked, their card (name, trade, battles, hit
//! points) at the lower right. When they fall it rides on with the
//! comrade nearest them; `J` again, the button, or the battle leaving the
//! field puts the camera back where it was. `--rts-demo ride` starts a ride by
//! itself, for screenshots. The picking, the following and the card are
//! `sim_core::battle::ride`, shared with the 3D client.

use crate::battle_input::{BattleControls, Demo};
use crate::live_battle::LiveBattle;
use crate::ui_compat::Interaction;
use crate::view::WorldCamera;
use bevy::prelude::*;
use sim_core::battle::ride::Ride;
use sim_core::battle::{rts, MAP_PER_METRE};

pub struct RidePlugin;

impl Plugin for RidePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Riding>()
            .add_systems(Startup, spawn_ride_card)
            .add_systems(
                Update,
                (
                    ride_keys,
                    ride_camera
                        .after(crate::view::camera_controls)
                        .after(crate::view::follow_selected),
                    draw_rider.after(crate::live_battle::draw_live_battle),
                    update_ride_card,
                )
                    .chain(),
            );
    }
}

/// How close the camera rides: near enough to tell soldiers apart (the
/// soldier model), or the squad's block (the squad model).
const RIDE_ZOOM: f32 = 0.06;
const RIDE_ZOOM_SQUADS: f32 = 0.35;

/// The ride, if one is on.
#[derive(Resource, Default)]
pub struct Riding {
    pub ride: Option<Ride>,
    /// The camera before the ride, to put back.
    kept: Option<Transform>,
}

#[derive(Component)]
struct RideCard;

#[derive(Component)]
struct RideText;

#[derive(Component)]
struct RideLabel;

#[derive(Component)]
struct RideButton;

/// Start, follow and end the ride.
fn ride_keys(
    keys: Res<ButtonInput<KeyCode>>,
    live: Res<LiveBattle>,
    mut controls: ResMut<BattleControls>,
    mut riding: ResMut<Riding>,
    mut follow: ResMut<crate::view::Follow>,
    button: Query<&Interaction, (Changed<Interaction>, With<RideButton>)>,
) {
    let Some(v) = &live.view else {
        riding.ride = None;
        return;
    };
    let pressed = button.iter().any(|i| *i == Interaction::Pressed);
    let toggle = pressed || keys.just_pressed(KeyCode::KeyJ);
    let demo = controls.demo == Some(Demo::Ride)
        && riding.ride.is_none()
        && !v.deploying
        && v.frame.t > 3.0;
    if riding.ride.is_some() && toggle {
        riding.ride = None;
    } else if toggle || demo {
        let mine: Vec<usize> = (0..v.squads.len())
            .filter(|&q| rts::selectable(v, q))
            .collect();
        let sel = &controls.rts.selection.squads;
        let sel = if demo && sel.is_empty() { &mine } else { sel };
        let at = controls.pointer.and_then(|p| p.field);
        riding.ride = Ride::start(v, sel, at);
        if demo && riding.ride.is_some() {
            controls.demo = None;
        }
    }
    let over = riding.ride.as_mut().is_some_and(|r| !r.follow(v));
    if over {
        riding.ride = None;
    }
    if riding.ride.is_some() {
        follow.0 = false;
    }
}

/// While riding, the camera closes in on the rider and keeps them in the
/// middle, eased; after, it goes back to where it was.
fn ride_camera(
    time: Res<Time<Real>>,
    live: Res<LiveBattle>,
    mut riding: ResMut<Riding>,
    mut camera: Single<&mut Transform, With<WorldCamera>>,
) {
    let eye = live
        .view
        .as_ref()
        .and_then(|v| Some((v, riding.ride.as_ref()?.eye(v)?)));
    let Some((v, eye)) = eye else {
        if let Some(kept) = riding.kept.take() {
            **camera = kept;
        }
        return;
    };
    if riding.kept.is_none() {
        riding.kept = Some(**camera);
    }
    let to_map = crate::battles::field_to_map(v.at, v.facing, v.field);
    let at = to_map(Vec2::from(eye.at));
    let zoom = if v.on_soldiers() {
        RIDE_ZOOM
    } else {
        RIDE_ZOOM_SQUADS
    };
    let ease = 1.0 - (-4.0 * time.delta_secs()).exp();
    let now = camera.translation.truncate().lerp(at, ease);
    let z = camera.scale.x + (zoom - camera.scale.x) * ease;
    camera.translation.x = now.x;
    camera.translation.y = now.y;
    camera.scale = Vec3::new(z, z, 1.0);
}

/// A ring round the rider and a line the way they face.
fn draw_rider(mut gizmos: Gizmos, live: Res<LiveBattle>, riding: Res<Riding>) {
    let Some(v) = &live.view else { return };
    let Some(eye) = riding.ride.as_ref().and_then(|r| r.eye(v)) else {
        return;
    };
    let to_map = crate::battles::field_to_map(v.at, v.facing, v.field);
    let at = to_map(Vec2::from(eye.at));
    let ahead = to_map(Vec2::from(eye.at) + Vec2::from(eye.facing) * 2.5);
    let gold = Color::srgb(1.0, 0.85, 0.3);
    let r = if v.on_soldiers() { 1.1 } else { 6.0 } * MAP_PER_METRE;
    gizmos
        .circle_2d(Isometry2d::from_translation(at), r, gold)
        .resolution(16);
    gizmos.line_2d(at, ahead, gold);
}

fn spawn_ride_card(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(16.0),
                bottom: Val::Px(16.0),
                ..default()
            },
            bevy::picking::Pickable::IGNORE,
            Visibility::Hidden,
            RideCard,
        ))
        .with_children(|p| {
            p.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.75)),
            ))
            .with_children(|c| {
                c.spawn((
                    Text::new(""),
                    TextFont {
                        font_size: FontSize::Px(14.0),
                        ..default()
                    },
                    TextColor(Color::srgb(1.0, 0.95, 0.8)),
                    RideText,
                ));
                c.spawn((
                    crate::ui_compat::button(),
                    Node {
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
                        margin: UiRect::top(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.22, 0.24, 0.22)),
                    RideButton,
                ))
                .with_children(|b| {
                    b.spawn((
                        Text::new(""),
                        TextFont {
                            font_size: FontSize::Px(12.0),
                            ..default()
                        },
                        RideLabel,
                    ));
                });
            });
        });
}

/// The card while riding; just the button while a squad of yours is
/// selected; else nothing.
fn update_ride_card(
    live: Res<LiveBattle>,
    controls: Res<BattleControls>,
    riding: Res<Riding>,
    mut card: Single<&mut Visibility, With<RideCard>>,
    mut text: Single<&mut Text, (With<RideText>, Without<RideLabel>)>,
    mut button: Single<&mut Text, (With<RideLabel>, Without<RideText>)>,
) {
    let view = live.view.as_ref();
    let words = view.and_then(|v| match &riding.ride {
        Some(r) => Some((r.card(v), "Back to the field (J)")),
        None if !controls.rts.selection.squads.is_empty() && !v.finished => {
            Some((String::new(), "Ride along with a soldier (J)"))
        }
        None => None,
    });
    let Some((card_words, label)) = words else {
        card.set_if_neq(Visibility::Hidden);
        return;
    };
    card.set_if_neq(Visibility::Inherited);
    if text.0 != card_words {
        text.0 = card_words;
    }
    if button.0 != label {
        button.0 = label.to_string();
    }
}
