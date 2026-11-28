//! A raid's siege of a walled town, step by step (`crate::siege` has the
//! rules and the parameters).

use super::*;
use crate::siege::{Siege, SiegeParams, Stance};

/// What a raid at its target does next.
pub(super) enum Go {
    /// Storm the town now (the battle as before).
    Storm,
    /// Keep the siege up.
    Wait,
    /// Go home without (another) battle.
    Home,
    /// The town has given up.
    Surrender,
}

/// Whether town `a` would send an army to relieve town `d`: `d`'s ruler,
/// a tributary of `d`, or a town of the same ruler.
fn ally(towns: &Towns, a: usize, d: usize) -> bool {
    let (ta, td) = (&towns.0[a], &towns.0[d]);
    a != d
        && (td.ruler == Some(a as u16)
            || ta.ruler == Some(d as u16)
            || (ta.ruler.is_some() && ta.ruler == td.ruler))
}

/// A raid from town `t` reaches town `d`: storm it, sit down before it, or
/// go home (always from a town another raid besieges), as the town's
/// stance says (`auto`: storm a town with no wall or a breach in it;
/// besiege one whose food runs out within `starve_within` days while the
/// raiders' home could feed the camp as long; go home from one stronger
/// than the raiders; otherwise storm).
#[allow(clippy::too_many_arguments)]
pub(super) fn arrive(
    raid: &Raid,
    t: usize,
    towns: &Towns,
    store: &AgentStore,
    db: &Db,
    params: &Params,
    fight: &CapVec,
) -> Go {
    let d = raid.target as usize;
    // A town another raid besieges is that raid's.
    if crate::siege::besieger(towns, d).is_some_and(|(b, _)| b != t) {
        return Go::Home;
    }
    if !crate::siege::walled(&towns.0[d], &params.siege) {
        return Go::Storm;
    }
    match towns.0[t].policy.siege {
        Stance::Storm => Go::Storm,
        Stance::Leave => Go::Home,
        Stance::Starve => Go::Wait,
        // A breach still open from an earlier fight: in through it.
        Stance::Auto if breached(&towns.0[d]) => Go::Storm,
        Stance::Auto => {
            let sp = &params.siege;
            let hunger = params.needs.hunger_per_day;
            let theirs = crate::siege::food_days(&towns.0[d], store, db, hunger);
            let camp = raid.soldiers.len().max(1) as f32 * hunger;
            let ours = crate::siege::food_held(&towns.0[t], store, db) / camp.max(1e-6);
            if theirs <= sp.starve_within && ours >= theirs {
                return Go::Wait;
            }
            let mp = &params.military;
            let loyalty = params.trust.loyalty;
            let attack = squad_power(store, &raid.soldiers, fight, loyalty);
            let defense = total_defense(store, towns, d, fight, mp, loyalty);
            if attack < sp.leave_below * defense {
                Go::Home
            } else {
                Go::Storm
            }
        }
    }
}

/// Raid `raid` from town `t` sits down before its target.
pub(super) fn begin(raid: &mut Raid, t: usize, towns: &mut Towns) {
    raid.siege = Some(Siege::default());
    towns.0[t].war.sieges += 1;
    towns.0[raid.target as usize].war.besieged += 1;
}

/// Raid `raid` from town `t` goes home: a siege it laid is lifted, a
/// defence the town held.
pub(super) fn lift(raid: &mut Raid, t: usize, towns: &mut Towns) {
    if raid.siege.take().is_some() {
        let d = raid.target as usize;
        towns.0[t].war.raids_lost += 1;
        towns.0[d].war.defended += 1;
        towns.0[d].war.attacked += 1;
    }
}

/// A step of the siege raid `raid` from town `t` lays: the town's hunger,
/// the camp's upkeep and works, the ram, sallies and relief, and what comes
/// next.
#[allow(clippy::too_many_arguments)]
pub(super) fn step(
    raid: &mut Raid,
    t: usize,
    towns: &mut Towns,
    store: &mut AgentStore,
    squads: &mut crate::goods::Squads,
    db: &Db,
    params: &Params,
    fight: &CapVec,
    gear_defs: &Query<&Product, Without<Stored>>,
    rng: &mut ChaCha8Rng,
    clock: &SimClock,
    terrain: &crate::terrain::Terrain,
) -> Go {
    let sp = &params.siege;
    let mp = &params.military;
    let cal = clock.calendar();
    let d = raid.target as usize;
    let Some(mut s) = raid.siege.take() else {
        return Go::Storm;
    };
    s.days += cal.days();

    // The camp's pay on top of the soldiers' own.
    let rate = mp.soldier_pay * sp.camp_pay * if s.camp { 1.0 - sp.camp_saves } else { 1.0 };
    for &i in &raid.soldiers {
        let pay = cal.flow(rate).min(towns.0[t].spendable(&params.market));
        if pay <= 0.0 {
            break;
        }
        towns.0[t].treasury -= crate::coin::Coin::from_coins(pay);
        towns.0[t].ledger.add(crate::ledger::Flow::SoldierPay, pay);
        store.wealth[i as usize] += crate::coin::Coin::from_coins(pay);
    }

    // The ram batters the weakest standing piece.
    if s.ram {
        batter(&mut towns.0[d], cal.flow(sp.ram_batter));
    }
    if let Some((_, left)) = s.relief.as_mut() {
        *left -= cal.days();
    }

    let mut go = Go::Wait;
    if clock.day_start() {
        // Once a simulated day: the calendar of its steps together.
        let day = cal.every(cal.steps);
        // The town's hunger, and its citizens' trust with it.
        let starving = crate::siege::starving_share(&towns.0[d], store);
        s.hunger += (starving - s.hunger) * day.smoothing(sp.hunger_days);
        let fin = &mut towns.0[d].finance;
        fin.trust = (fin.trust - day.flow(sp.trust_hunger) * s.hunger).clamp(0.0, 1.0);

        // The supply train tops the camp's packs up; a camp with nothing
        // left to eat goes home.
        let days = sp.supply_days.max(1.0);
        if let Some(id) = raid.squad {
            supply(
                id,
                t,
                raid.soldiers.len(),
                days,
                towns,
                store,
                squads,
                db,
                params,
            );
            let packed = pack_food(squads, id, db);
            let need = params.needs.hunger_per_day * raid.soldiers.len() as f32;
            if packed < need * day.days() * 0.5 {
                go = Go::Home;
            }
        }

        // Works: the next one's materials from home, then the camp's days.
        works(&mut s, t, towns, db, sp, day.days());

        // An ally on the way, or one setting out.
        if s.relief.is_none() && !s.relieved {
            let need = sp.relief_ratio * raid.soldiers.len() as f32;
            let helper = (0..towns.0.len())
                .filter(|&a| a != t && ally(towns, a, d) && towns.0[a].raid.is_none())
                .filter(|&a| terrain.road(a, d).is_finite())
                .filter(|&a| at_home(&towns.0[a]).len() as f32 >= need.max(1.0))
                .min_by(|&a, &b| terrain.road(a, d).total_cmp(&terrain.road(b, d)));
            if let Some(a) = helper {
                let days = terrain.road(a, d) / mp.march_speed.max(1.0);
                s.relief = Some((a as u16, days));
            }
        }
    }

    // Relief arrives: it fights the besiegers on the open field.
    if matches!(go, Go::Wait) && s.relief.is_some_and(|(_, left)| left <= 0.0) {
        let (a, _) = s.relief.take().expect("checked");
        s.relieved = true;
        let a = a as usize;
        let relievers = at_home(&towns.0[a]);
        let hired = crate::war_finance::fighting(&towns.0[a], false);
        if open_battle(
            raid, t, a, &relievers, &hired, towns, store, db, params, fight, gear_defs, rng,
        ) {
            towns.0[a].war.reliefs += 1;
            go = Go::Home;
        }
    }

    // The garrison sallies: when strong enough, or hungry enough, or ordered.
    let ordered = std::mem::take(&mut towns.0[d].policy.sally);
    if matches!(go, Go::Wait) && clock.day_start() && (!s.sallied || ordered) {
        let garrison = at_home(&towns.0[d]);
        let strong = !garrison.is_empty()
            && garrison.len() as f32 >= sp.sally_ratio * raid.soldiers.len() as f32;
        let hungry = s.hunger >= sp.sally_hunger && !garrison.is_empty();
        if ordered || strong || hungry {
            s.sallied = true;
            let hired = crate::war_finance::fighting(&towns.0[d], false);
            towns.0[d].war.sallies += 1;
            if open_battle(
                raid, t, d, &garrison, &hired, towns, store, db, params, fight, gear_defs, rng,
            ) {
                go = Go::Home;
            }
        }
    }

    if matches!(go, Go::Wait) {
        go = if s.hunger >= sp.surrender_at {
            Go::Surrender
        } else {
            match towns.0[t].policy.siege {
                Stance::Storm => Go::Storm,
                Stance::Leave => Go::Home,
                Stance::Starve => Go::Wait,
                // The AI decides once a day.
                Stance::Auto if !clock.day_start() => Go::Wait,
                Stance::Auto => {
                    let breach = breached(&towns.0[d]);
                    let hunger = params.needs.hunger_per_day;
                    let soon = || {
                        crate::siege::food_days(&towns.0[d], store, db, hunger) <= sp.starve_soon
                    };
                    if (breach || !crate::siege::walled(&towns.0[d], &params.siege)) && !soon() {
                        Go::Storm
                    } else if s.days >= sp.max_days {
                        let loyalty = params.trust.loyalty;
                        let attack = squad_power(store, &raid.soldiers, fight, loyalty);
                        let defense = total_defense(store, towns, d, fight, mp, loyalty);
                        if attack >= defense {
                            Go::Storm
                        } else {
                            Go::Home
                        }
                    } else {
                        Go::Wait
                    }
                }
            }
        };
    }
    if raid.soldiers.is_empty() {
        go = Go::Home;
    }
    raid.siege = Some(s);
    go
}

/// Whether some built piece of town `town`'s wall is battered down.
fn breached(town: &crate::world::Town) -> bool {
    town.walls
        .pieces
        .iter()
        .any(|p| p.built.is_some() && p.hp <= 0.0)
}

/// `amount` hit points off town `town`'s weakest standing piece of wall.
fn batter(town: &mut crate::world::Town, amount: f32) {
    let weakest = town
        .walls
        .pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| p.built.is_some() && p.hp > 0.0)
        .min_by(|a, b| a.1.hp.total_cmp(&b.1.hp).then(a.0.cmp(&b.0)))
        .map(|(k, _)| k);
    if let Some(k) = weakest {
        let p = &mut town.walls.pieces[k];
        p.hp = (p.hp - amount).max(0.0);
    }
}

/// Food value in squad `id`'s packs.
fn pack_food(squads: &crate::goods::Squads, id: u32, db: &Db) -> f32 {
    squads.list.get(id as usize).map_or(0.0, |s| {
        s.stacks
            .iter()
            .map(|&(g, q)| q * db.food_value[g as usize])
            .sum()
    })
}

/// Tops squad `id`'s packs up to `days` of food for `n` from its home
/// town's granary, then its market.
#[allow(clippy::too_many_arguments)]
fn supply(
    id: u32,
    t: usize,
    n: usize,
    days: f32,
    towns: &mut Towns,
    store: &mut AgentStore,
    squads: &mut crate::goods::Squads,
    db: &Db,
    params: &Params,
) {
    use crate::goods::Holder;
    let mut need = params.needs.hunger_per_day * n as f32 * days - pack_food(squads, id, db);
    let mut foods = db.foods.clone();
    foods.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    for (food, value) in foods {
        for from in [Holder::Granary(t as u16), Holder::Market(t as u16)] {
            if need <= 0.0 || value <= 0.0 {
                return;
            }
            let moved = crate::goods::move_stack(
                from,
                Holder::Squad(id),
                food as usize,
                (need / value).ceil(),
                towns,
                store,
                squads,
                db,
            );
            need -= moved * value;
        }
    }
}

/// The next siege work: its materials from the home town's market once it
/// holds them all, then `days` of the camp's work on it.
fn works(s: &mut Siege, t: usize, towns: &mut Towns, db: &Db, sp: &SiegeParams, days: f32) {
    let Some((k, w)) = s.next_work(sp) else {
        return;
    };
    if !s.stocked {
        let wants: Option<Vec<(usize, f32)>> = w
            .materials
            .iter()
            .map(|(id, q)| db.content.product(id).map(|p| (p as usize, *q)))
            .collect();
        let Some(wants) = wants else {
            return;
        };
        let town = &mut towns.0[t];
        if wants.iter().all(|&(p, q)| town.stock[p] >= q) {
            for &(p, q) in &wants {
                town.stock[p] -= q;
                town.flows.add(crate::goods::Flow::Built, p, q);
            }
            s.stocked = true;
            s.work = 0.0;
        }
        return;
    }
    s.work += days;
    if s.work >= w.days {
        match k {
            0 => s.camp = true,
            1 => s.ram = true,
            _ => s.ladders = true,
        }
        s.stocked = false;
        s.work = 0.0;
        towns.0[t].war.siege_works += 1;
    }
}

/// `soldiers` of town `a` (with `hired` companies) fight raid `raid`'s
/// besiegers on the open field outside the wall. Returns whether they won.
#[allow(clippy::too_many_arguments)]
fn open_battle(
    raid: &mut Raid,
    t: usize,
    a: usize,
    soldiers: &[u32],
    hired: &[crate::war_finance::Company],
    towns: &mut Towns,
    store: &mut AgentStore,
    db: &Db,
    params: &Params,
    fight: &CapVec,
    gear_defs: &Query<&Product, Without<Stored>>,
    rng: &mut ChaCha8Rng,
) -> bool {
    if soldiers.is_empty() && hired.is_empty() {
        return false;
    }
    let theirs = crate::war_finance::fighting(&towns.0[t], true);
    let seed = rng.random::<u64>();
    // Fought out, with no talks (`parley.rs`).
    let mut params = params.clone();
    params.0.parley.ai.enabled = false;
    let talks = (
        [
            crate::parley::Economy::of(towns, a, store, db, &params),
            crate::parley::Economy::of(towns, t, store, db, &params),
        ],
        [0.0, 0.0],
    );
    let (won, fallen_a, fallen_t, fought, _) = field_battle(
        store,
        db,
        &params,
        fight,
        gear_defs,
        soldiers,
        &raid.soldiers,
        &[],
        [hired, &theirs],
        crate::battle::Field::default(),
        [towns.0[a].policy.doctrine, towns.0[t].policy.doctrine],
        seed,
        talks,
        None,
    );
    if let Some((b, groups)) = &fought {
        crate::war_finance::after_battle(b, groups, towns, [a, t], &params);
    }
    towns.0[a].war.fallen += fallen_a;
    towns.0[t].war.fallen += fallen_t;
    raid.soldiers
        .retain(|&s| store.state[s as usize][state::HEALTH] > 0.0);
    won
}
