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
    Some(v)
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
    let Some(mut pending) = world.get_resource_mut::<PendingBattle>() else {
        return;
    };
    let Some(live) = pending.0.as_mut().filter(|l| l.started) else {
        return;
    };
    let steps = (seconds / live.battle.params().dt.max(1e-3))
        .round()
        .max(1.0) as usize;
    for _ in 0..steps {
        live.battle.step();
    }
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
