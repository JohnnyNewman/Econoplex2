//! Sieges through the economy (war-ideas.md idea 5, `siege.rs`): a town
//! cut off eats its stores, a starving one gives up, siege works breach
//! the wall, and no caravan reaches a town under siege.

use sim_core::siege::Stance;
use sim_core::{AssetPaths, Simulation};
use std::path::Path;

fn root() -> AssetPaths {
    AssetPaths::from_root(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

/// The default world, with no sally or relief (unless `fights`), so a
/// siege runs its course.
fn world(seed: u64, fights: bool) -> Simulation {
    let (db, mut params, mut scenario) = sim_core::load(&root()).unwrap();
    scenario.seed = seed;
    if !fights {
        params.siege.sally_ratio = 1e6;
        params.siege.sally_hunger = 2.0;
        params.siege.relief_ratio = 1e6;
    }
    Simulation::new(db, params, &scenario)
}

/// Town `t`'s whole ring up at once, a palisade at its full hit points.
fn wall_up(s: &mut Simulation, t: usize) {
    let pieces = {
        let towns = s.world.resource::<sim_core::Towns>();
        let db = s.world.resource::<sim_core::Db>();
        let terrain = s.world.resource::<sim_core::terrain::Terrain>();
        let (stretch, gate) = sim_core::walls::palisade(db).unwrap();
        let mut pieces = sim_core::walls::plan(towns, t, db, terrain);
        for p in &mut pieces {
            let k = if p.gate { gate } else { stretch };
            p.built = Some(k);
            p.hp = db.wall[k as usize].unwrap().hp;
        }
        pieces
    };
    let mut towns = s.world.resource_mut::<sim_core::Towns>();
    towns.0[t].walls.pieces = pieces;
    towns.0[t].policy.walls = true;
}

/// Town `t`'s food: none at all, or a great store of grain.
fn food(s: &mut Simulation, t: usize, plenty: bool) {
    let foods: Vec<u32> = s
        .world
        .resource::<sim_core::Db>()
        .foods
        .iter()
        .map(|f| f.0)
        .collect();
    let grain = s
        .world
        .resource::<sim_core::Db>()
        .content
        .product("grain")
        .unwrap() as usize;
    let residents = s.world.resource::<sim_core::Towns>().0[t].residents.clone();
    {
        let mut towns = s.world.resource_mut::<sim_core::Towns>();
        let town = &mut towns.0[t];
        for &f in &foods {
            town.stock[f as usize] = 0.0;
            if let Some(g) = town.granary.get_mut(f as usize) {
                *g = 0.0;
            }
            for firm in town.firms.iter_mut() {
                if let Some(q) = firm.stock.get_mut(f as usize) {
                    *q = 0.0;
                }
            }
        }
        if plenty {
            town.stock[grain] = 1e6;
        }
    }
    let mut store = s.world.resource_mut::<sim_core::AgentStore>();
    for i in residents {
        store.larder[i as usize].clear();
    }
}

/// Raid `a` on `d` under `stance`, stepped until the raid reaches the wall
/// (with `d`'s food, while it marches, as `stores` says: see [`food`]);
/// returns whether a siege began.
fn march_on(s: &mut Simulation, a: usize, d: usize, stance: Stance, stores: Option<bool>) -> bool {
    let (an, dn, names) = {
        let towns = s.world.resource::<sim_core::Towns>();
        let names: Vec<String> = towns.0.iter().map(|t| t.name.clone()).collect();
        (names[a].clone(), names[d].clone(), names)
    };
    s.order(&format!("army {an} 0.15")).unwrap();
    // Nobody else's raid gets in the way.
    for n in &names {
        s.order(&format!("war {n} defend")).unwrap();
    }
    s.order(&format!("siege {an} {}", stance.word())).unwrap();
    for _ in 0..4 {
        s.step();
    }
    for _ in 0..20 {
        if s.world.resource::<sim_core::Towns>().0[a].raid.is_none() {
            break;
        }
        s.step();
    }
    s.order(&format!("raid {an} {dn}")).unwrap();
    let spd = s
        .world
        .resource::<sim_core::world::SimClock>()
        .steps_per_day;
    for _ in 0..10 * spd {
        if let Some(plenty) = stores {
            food(s, d, plenty);
        }
        s.step_tick();
        let towns = s.world.resource::<sim_core::Towns>();
        if let Some(r) = &towns.0[a].raid {
            if r.siege.is_some() {
                return true;
            }
            if r.fought {
                return false;
            }
        }
    }
    false
}

/// Town `t`'s war tallies since the start: the years reported and this
/// one so far.
fn tally(s: &Simulation, t: usize, f: impl Fn(&sim_core::world::WarCounters) -> u32) -> u32 {
    let years: u32 = s
        .world
        .resource::<sim_core::metrics::Metrics>()
        .years
        .iter()
        .map(|y| f(&y.towns[t].war))
        .sum();
    years + f(&s.world.resource::<sim_core::Towns>().0[t].war)
}

/// Days until town `d` gives up to `a`'s siege, within `days` (`None`: it
/// held, or the siege ended otherwise).
fn surrender_within(s: &mut Simulation, a: usize, d: usize, days: f32) -> Option<f32> {
    let month = s
        .world
        .resource::<sim_core::world::Params>()
        .calendar()
        .month_days();
    let surrenders = |s: &Simulation| tally(s, d, |w| w.surrenders);
    let before = surrenders(s);
    let mut waited = 0.0;
    while waited < days {
        s.step();
        waited += month;
        if surrenders(s) > before {
            let towns = s.world.resource::<sim_core::Towns>();
            assert_eq!(towns.0[d].ruler, Some(a as u16), "surrender conquers");
            return Some(waited);
        }
        if s.world.resource::<sim_core::Towns>().0[a]
            .raid
            .as_ref()
            .is_none_or(|r| r.siege.is_none())
        {
            return None;
        }
    }
    None
}

#[test]
fn orders_set_the_siege_stance_and_a_sally() {
    let mut s = world(1, false);
    s.order("siege Greenvale starve").unwrap();
    s.order("sally Ironhold").unwrap();
    assert!(s.order("siege Greenvale sometimes").is_err());
    s.step();
    let towns = s.world.resource::<sim_core::Towns>();
    let g = towns.0.iter().position(|t| t.name == "Greenvale").unwrap();
    assert_eq!(towns.0[g].policy.siege, Stance::Starve);
    // A sally order with no siege to sally against waits for one.
    let i = towns.0.iter().position(|t| t.name == "Ironhold").unwrap();
    assert!(towns.0[i].policy.sally);
}

#[test]
fn a_starving_town_surrenders_sooner_and_a_stocked_one_holds() {
    let days = 80.0;
    let mut hungry = world(2, false);
    wall_up(&mut hungry, 1);
    assert!(
        march_on(&mut hungry, 0, 1, Stance::Starve, None),
        "no siege"
    );
    food(&mut hungry, 1, false);
    let fell = surrender_within(&mut hungry, 0, 1, days);
    assert!(fell.is_some(), "a town with no food held {days} days");

    let mut stocked = world(2, false);
    wall_up(&mut stocked, 1);
    assert!(
        march_on(&mut stocked, 0, 1, Stance::Starve, None),
        "no siege"
    );
    food(&mut stocked, 1, true);
    let held = surrender_within(&mut stocked, 0, 1, fell.unwrap() + 30.0);
    assert!(held.is_none(), "a stocked town gave up after {held:?} days");
    // Hungry, its coin aims lower and its citizens' trust ebbs.
    let towns = hungry.world.resource::<sim_core::Towns>();
    let full = stocked.world.resource::<sim_core::Towns>();
    assert!(
        towns.0[1].finance.trust < full.0[1].finance.trust,
        "trust {} starving against {} stocked",
        towns.0[1].finance.trust,
        full.0[1].finance.trust
    );
}

#[test]
fn an_ai_raid_besieges_a_town_that_will_starve_and_storms_a_stocked_one() {
    let mut hungry = world(3, false);
    wall_up(&mut hungry, 1);
    assert!(
        march_on(&mut hungry, 0, 1, Stance::Auto, Some(false)),
        "did not besiege"
    );

    let mut stocked = world(3, false);
    wall_up(&mut stocked, 1);
    assert!(
        !march_on(&mut stocked, 0, 1, Stance::Auto, Some(true)),
        "besieged"
    );
}

#[test]
fn siege_works_speed_breaching() {
    // Days until the wall has a breach, with the materials for the works at
    // home or without them.
    let breach = |materials: bool| {
        let mut s = world(4, false);
        // A ram that outpaces the town's repairs, so the test is quick
        // (the default one is slow, to give hunger its time).
        s.world
            .resource_mut::<sim_core::world::Params>()
            .0
            .siege
            .ram_batter = 25.0;
        wall_up(&mut s, 1);
        assert!(march_on(&mut s, 0, 1, Stance::Starve, None), "no siege");
        food(&mut s, 1, true);
        if materials {
            let db = s.world.resource::<sim_core::Db>();
            let goods: Vec<usize> = ["wood", "beam", "thatch"]
                .iter()
                .map(|g| db.content.product(g).unwrap() as usize)
                .collect();
            let mut towns = s.world.resource_mut::<sim_core::Towns>();
            for g in goods {
                towns.0[0].stock[g] += 500.0;
            }
        } else {
            let db = s.world.resource::<sim_core::Db>();
            let beam = db.content.product("beam").unwrap() as usize;
            let mut towns = s.world.resource_mut::<sim_core::Towns>();
            towns.0[0].stock[beam] = 0.0;
            towns.0[0].policy.procurement.clear();
        }
        let month = s
            .world
            .resource::<sim_core::world::Params>()
            .calendar()
            .month_days();
        let mut days = 0.0;
        for _ in 0..6 {
            s.step();
            days += month;
            let towns = s.world.resource::<sim_core::Towns>();
            let open = towns.0[1]
                .walls
                .pieces
                .iter()
                .any(|p| p.built.is_some() && p.hp <= 0.0);
            // The besiegers storm a breach at once; a fight means it opened.
            let stormed = towns.0[0].raid.as_ref().is_none_or(|r| r.fought);
            if open || stormed {
                return (Some(days), tally(&s, 0, |w| w.siege_works));
            }
        }
        (None, tally(&s, 0, |w| w.siege_works))
    };
    let (with, works) = breach(true);
    assert!(works >= 2, "camp and ram built: {works}");
    assert!(with.is_some(), "no breach with a ram");
    let (without, _) = breach(false);
    assert!(
        without.is_none_or(|w| w > with.unwrap()),
        "breached in {without:?} days without works, {with:?} with"
    );
}

#[test]
fn a_siege_cuts_the_town_off_from_caravans() {
    use sim_core::ledger::Flow;
    let mut s = world(5, false);
    wall_up(&mut s, 1);
    assert!(march_on(&mut s, 0, 1, Stance::Starve, None), "no siege");
    food(&mut s, 1, true);
    let trade = |s: &Simulation| {
        let t = &s.world.resource::<sim_core::Towns>().0[1];
        t.ledger.total[Flow::TradeSales as usize] + t.ledger.total[Flow::TradePurchases as usize]
    };
    let before = trade(&s);
    for _ in 0..4 {
        s.step();
        assert!(
            s.world.resource::<sim_core::Towns>().0[0]
                .raid
                .as_ref()
                .is_some_and(|r| r.siege.is_some()),
            "the siege ended"
        );
    }
    assert_eq!(trade(&s), before, "caravans came and went under siege");
}

#[test]
fn a_strong_garrison_sallies_and_breaks_the_siege() {
    // With sallies on and a garrison far stronger than the besiegers.
    let mut s = world(6, true);
    wall_up(&mut s, 1);
    {
        let mut p = s.world.resource_mut::<sim_core::world::Params>();
        p.0.siege.sally_ratio = 0.0;
    }
    march_on(&mut s, 0, 1, Stance::Starve, None);
    for _ in 0..6 {
        s.step();
        if s.world.resource::<sim_core::Towns>().0[0]
            .raid
            .as_ref()
            .is_none_or(|r| r.siege.is_none())
        {
            break;
        }
    }
    assert!(tally(&s, 1, |w| w.sallies) >= 1, "no sally");
}
