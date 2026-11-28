//! Battles a player watches and commands while the simulation waits.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_live_battle(
    raid: &Raid,
    attacker: usize,
    towns: &Towns,
    store: &AgentStore,
    db: &Db,
    params: &Params,
    fight: &CapVec,
    gear_defs: &Query<&Product, Without<Stored>>,
    terrain: &crate::terrain::Terrain,
    rng: &mut ChaCha8Rng,
    player: u16,
) -> Option<LiveBattle> {
    let mp = &params.military;
    let loyalty = params.trust.loyalty;
    let d = raid.target as usize;
    let attack = squad_power(store, &raid.soldiers, fight, loyalty);
    let defense = total_defense(store, towns, d, fight, mp, loyalty);
    let away: Vec<u32> = towns.0[d]
        .raid
        .as_ref()
        .map_or(Vec::new(), |r| r.soldiers.clone());
    let mut defenders: Vec<u32> = towns.0[d]
        .squad
        .iter()
        .copied()
        .filter(|s| !away.contains(s))
        .collect();
    let militia = muster_militia(store, &towns.0[d], &defenders, mp);
    let hired = [
        crate::war_finance::fighting(&towns.0[attacker], true),
        crate::war_finance::fighting(&towns.0[d], false),
    ];
    let seed = rng.random::<u64>();
    // Fought in the town, among its buildings and houses.
    let (field, at, facing) = crate::layout::battle_field(towns, d, attacker, db, terrain);
    let Setup::Battle(battle, groups) = setup_field_battle(
        store,
        db,
        params,
        params.battle.live_model,
        field,
        fight,
        gear_defs,
        &raid.soldiers,
        &defenders,
        &militia,
        [&hired[0], &hired[1]],
        [
            towns.0[attacker].policy.doctrine,
            towns.0[d].policy.doctrine,
        ],
        seed,
    ) else {
        return None;
    };
    defenders.extend(militia);
    let people = fighters(store, db, params, &groups, &battle);
    Some(LiveBattle {
        battle: *battle,
        groups,
        people,
        attacker,
        target: d,
        defenders,
        attack,
        defense,
        at,
        facing,
        player_side: if player as usize == attacker { 0 } else { 1 },
        started: false,
        talks: crate::parley::Talks {
            next_check: params.parley.ai.min_seconds,
            ..Default::default()
        },
    })
}

/// The battle waiting for the player, as the game shows it.
pub fn live_battle_view(world: &World) -> Option<crate::battle::LiveView> {
    let live = world.get_resource::<PendingBattle>()?.0.as_ref()?;
    let mut v = live
        .battle
        .live_view(live.target as u16, live.at, live.facing, live.player_side);
    v.deploying = !live.started;
    v.people = live.people.clone();
    v.attacker = Some(live.attacker as u16);
    // Once it is over, what the side holding the field will gather.
    if let (true, Some(store), Some(db), Some(params)) = (
        live.battle.finished(),
        world.get_resource::<AgentStore>(),
        world.get_resource::<Db>(),
        world.get_resource::<Params>(),
    ) {
        let def_of = |e: Entity| world.get::<Product>(e).map(|p| p.def);
        let left = super::loot::left_on_field(
            &live.battle,
            &live.groups,
            store,
            &def_of,
            params.military.loot_broken,
        );
        v.gathered = super::loot::gathered(&live.battle, &left, db);
    }
    // Talks (parley.rs): the panel while it is open, and the terms agreed.
    if let Some((econ, cap, names)) = talk_sides(world, live) {
        let names = [names[0].as_str(), names[1].as_str()];
        if live.talks.open {
            if let Some(params) = world.get_resource::<Params>() {
                v.parley = Some(crate::parley::view(
                    &params.parley,
                    &live.talks,
                    &live.battle,
                    live.player_side,
                    names,
                    &econ,
                    cap,
                ));
            }
        }
        v.terms = live.talks.agreed.map(|o| o.term.words(names));
    }
    Some(v)
}

/// Each side's economy, what it can pay, and its town's name, for talks in
/// the waiting battle.
type TalkSides = ([crate::parley::Economy; 2], [f32; 2], [String; 2]);

fn talk_sides(world: &World, live: &LiveBattle) -> Option<TalkSides> {
    let towns = world.get_resource::<Towns>()?;
    let store = world.get_resource::<AgentStore>()?;
    let db = world.get_resource::<Db>()?;
    let params = world.get_resource::<Params>()?;
    let sides = [live.attacker, live.target];
    Some((
        sides.map(|t| crate::parley::Economy::of(towns, t, store, db, params)),
        sides.map(|t| crate::parley::cap(&towns.0[t], params)),
        sides.map(|t| towns.0[t].name.clone()),
    ))
}

/// The waiting battle, with what talks in it need: the talks' parameters
/// and each side's economy and purse.
fn with_talks<R>(
    world: &mut World,
    talking: bool,
    f: impl FnOnce(&mut LiveBattle, &crate::parley::ParleyParams, &TalkSides) -> R,
) -> Result<R, String> {
    let sides = {
        let live = world
            .get_resource::<PendingBattle>()
            .and_then(|p| p.0.as_ref())
            .ok_or("no battle is waiting")?;
        talk_sides(world, live).ok_or("no world to talk in")?
    };
    let params = world
        .get_resource::<Params>()
        .ok_or("no parameters")?
        .parley
        .clone();
    let mut pending = world
        .get_resource_mut::<PendingBattle>()
        .ok_or("no battle is waiting")?;
    let live = pending.0.as_mut().ok_or("no battle is waiting")?;
    if live.battle.finished() {
        return Err("the battle is over".into());
    }
    if talking && !crate::parley::can_talk(&live.battle) {
        return Err("one side is broken: there is nobody left to talk to".into());
    }
    Ok(f(live, &params, &sides))
}

/// The raiders' forecast win chance where the battle stands, run once for
/// each battle time (the talks hold the battle still).
fn forecast_odds(live: &mut LiveBattle, p: &crate::parley::ParleyParams) -> f32 {
    let t = live.battle.seconds();
    match live.talks.odds {
        Some((at, win)) if at == t => win,
        _ => {
            let win = crate::parley::forecast_odds(&live.battle, p.runs);
            live.talks.odds = Some((t, win));
            win
        }
    }
}

/// What the player says in talks, from either client's Parley panel.
pub fn parley_live_battle(world: &mut World, say: crate::parley::Say) -> Result<(), String> {
    use crate::parley::Say;
    match say {
        Say::Open => open_parley(world),
        Say::Close => close_parley(world),
        Say::Offer(term) => offer_terms(world, term).map(|_| ()),
        Say::Answer(yes) => answer_terms(world, yes),
    }
}

/// Open the Parley panel: the battle waits while the sides talk, and the
/// other side's likely answers rest on the forecast from here.
pub fn open_parley(world: &mut World) -> Result<(), String> {
    with_talks(world, true, |live, p, _| {
        forecast_odds(live, p);
        live.talks.open = true;
    })
}

/// Close the Parley panel (refusing terms the other side offered): the
/// battle goes on.
pub fn close_parley(world: &mut World) -> Result<(), String> {
    with_talks(world, false, |live, p, _| {
        if let Some(o) = live.talks.ai_offer.take() {
            live.talks.log.push((live.battle.seconds(), o, false));
            live.talks.next_check = live.battle.seconds() + p.ai.check_seconds;
        }
        live.talks.open = false;
    })
}

/// The player offers the other side `term`. It answers from its odds by the
/// forecast, its losses and morale, its town's economy and what the terms
/// are worth to it; accepted, the battle ends here and the next economy
/// step carries the terms out.
pub fn offer_terms(
    world: &mut World,
    term: crate::parley::Term,
) -> Result<crate::parley::Answer, String> {
    with_talks(world, true, |live, p, (econ, _, _)| {
        let win = forecast_odds(live, p);
        let st = crate::parley::standings(&live.battle, win);
        let other = 1 - live.player_side.min(1);
        let a = crate::parley::answer(p, &term, other, &st, econ);
        let offer = crate::parley::Offer {
            by: live.player_side,
            term,
        };
        live.talks
            .log
            .push((live.battle.seconds(), offer, a.accept));
        if a.accept {
            live.talks.agreed = Some(offer);
            live.talks.ai_offer = None;
            live.talks.open = false;
            live.battle.stop();
        }
        a
    })
}

/// The player answers the terms the other side offered (`Talks::ai_offer`):
/// yes ends the battle on them, no fights on.
pub fn answer_terms(world: &mut World, accept: bool) -> Result<(), String> {
    if !accept {
        return close_parley(world);
    }
    with_talks(world, true, |live, _, _| {
        let o = live.talks.ai_offer.take().ok_or("nothing is offered")?;
        live.talks.log.push((live.battle.seconds(), o, true));
        live.talks.agreed = Some(o);
        live.talks.open = false;
        live.battle.stop();
        Ok(())
    })?
}

/// Ends the deployment: the waiting battle steps from now on.
pub fn start_live_battle(world: &mut World) {
    if let Some(live) = world
        .get_resource_mut::<PendingBattle>()
        .and_then(|p| p.into_inner().0.as_mut())
    {
        live.started = true;
    }
}

/// Advances the waiting battle by `seconds` (whole steps), once the player
/// has started it (`start_live_battle`); before that it waits for them to
/// deploy.
pub fn step_live_battle(world: &mut World, seconds: f32) {
    // While the sides talk, the battle holds still. A side of the AI's
    // that is clearly losing offers terms every `parley.ai.check_seconds`
    // (`parley::propose`), and the battle holds for the player's answer.
    let _ = with_talks(world, false, |live, p, (econ, cap, _)| {
        if !live.started || live.talks.open {
            return;
        }
        let steps = (seconds / live.battle.params().dt.max(1e-3))
            .round()
            .max(1.0) as usize;
        let ai = 1 - live.player_side.min(1);
        for _ in 0..steps {
            live.battle.step();
            let t = live.battle.seconds();
            if t < live.talks.next_check || !crate::parley::can_talk(&live.battle) {
                continue;
            }
            live.talks.next_check = t + p.ai.check_seconds.max(1.0);
            let st =
                crate::parley::standings(&live.battle, crate::parley::quick_odds(&live.battle));
            if let Some(o) = crate::parley::propose(p, ai, &st, econ, *cap) {
                live.talks.ai_offer = Some(o);
                live.talks.open = true;
                forecast_odds(live, p);
                break;
            }
        }
    });
}

/// What the player tells one of their squads in the waiting battle: orders
/// carried out in turn, a stance, or (before it starts) where to deploy
/// (`Battle::command`). An error says why it was not done.
pub fn command_live_battle(
    world: &mut World,
    squad: usize,
    command: crate::battle::Command,
) -> Result<(), String> {
    let mut pending = world
        .get_resource_mut::<PendingBattle>()
        .ok_or("no battle is waiting")?;
    let live = pending.0.as_mut().ok_or("no battle is waiting")?;
    if live.battle.side(squad) != Some(live.player_side) {
        return Err("not the player's squad".into());
    }
    live.battle.command(squad, command)
}

/// Fights the waiting battle to its end at once (auto-resolve), deployed or
/// not.
pub fn resolve_live_battle(world: &mut World) {
    let Some(mut pending) = world.get_resource_mut::<PendingBattle>() else {
        return;
    };
    if let Some(live) = pending.0.as_mut() {
        live.started = true;
        while !live.battle.finished() {
            live.battle.step();
        }
    }
}

/// Whether a battle waits for the player (the game holds the clock until it
/// is over).
pub fn live_battle_waiting(world: &World) -> bool {
    world
        .get_resource::<PendingBattle>()
        .and_then(|p| p.0.as_ref())
        .is_some_and(|b| !b.battle.finished())
}

/// Keep a win-chance forecast (`battle::forecast`) up to date for the battle
/// waiting for the player: feed `f` a snapshot of it, for the player's
/// side, every `Forecaster::EVERY` battle seconds from the end of the
/// deployment; forget it once no battle is being fought. Both clients call this where they step the battle.
pub fn feed_forecast(world: &World, f: &mut crate::battle::forecast::Forecaster) {
    let live = world
        .get_resource::<PendingBattle>()
        .and_then(|p| p.0.as_ref())
        .filter(|l| l.started && !l.battle.finished());
    match live {
        Some(l) => {
            let t = l.battle.seconds();
            if f.wants(t) {
                f.feed(l.battle.snapshot(l.player_side));
            }
        }
        None => f.clear(),
    }
}
