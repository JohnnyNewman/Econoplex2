//! Talks in the middle of a battle (war-ideas.md idea 4, `parley.rs`):
//! each kind of terms carried out, the AI offering terms, and which way
//! the decision moves.

use sim_core::battle::{parse_lineup, Battle};
use sim_core::parley::{self, Economy, ParleyParams, Say, Term};
use sim_core::systems::military::{
    live_battle_view, live_battle_waiting, offer_terms, parley_live_battle, start_live_battle,
    step_live_battle, LiveBattles, PendingBattle,
};
use sim_core::{AssetPaths, Simulation};
use std::path::Path;

fn root() -> AssetPaths {
    AssetPaths::from_root(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

/// The default world, with the talks' parameters changed by `tune`.
fn world(tune: impl FnOnce(&mut ParleyParams)) -> Simulation {
    let (db, mut params, scenario) = sim_core::load(&root()).unwrap();
    tune(&mut params.parley);
    Simulation::new(db, params, &scenario)
}

/// The player's town raids its neighbour, and the battle waits for the
/// player, started and fought `seconds`. Returns the raiders' and the
/// defenders' towns.
fn live_raid(s: &mut Simulation, seconds: f32) -> (usize, usize) {
    s.world.insert_resource(LiveBattles(true));
    let player = s
        .world
        .resource::<sim_core::policy::PlayerTown>()
        .0
        .expect("the scenario has a player town") as usize;
    let (me, them) = {
        let towns = s.world.resource::<sim_core::Towns>();
        let other = (0..towns.0.len()).find(|&t| t != player).unwrap();
        (towns.0[player].name.clone(), towns.0[other].name.clone())
    };
    // Nobody else raids, so the battle that waits is the player's.
    let others: Vec<String> = {
        let towns = s.world.resource::<sim_core::Towns>();
        (0..towns.0.len())
            .filter(|&t| t != player)
            .map(|t| towns.0[t].name.clone())
            .collect()
    };
    for name in others {
        s.order(&format!("war {name} defend")).unwrap();
    }
    s.order(&format!("army {me} 0.15")).unwrap();
    s.order(&format!("doctrine {me} aggressive capture"))
        .unwrap();
    for _ in 0..4 {
        s.step();
    }
    s.order(&format!("raid {me} {them}")).unwrap();
    for _ in 0..20 {
        s.step();
        if live_battle_waiting(&s.world) {
            start_live_battle(&mut s.world);
            step_live_battle(&mut s.world, seconds);
            let p = s.world.resource::<PendingBattle>();
            let live = p.0.as_ref().unwrap();
            // The player's own raid (not a raid on the player's town).
            assert_eq!(live.attacker, player);
            return (player, live.target);
        }
    }
    panic!("the player's raid never reached a battle");
}

fn ledger(s: &Simulation, t: usize, f: sim_core::ledger::Flow) -> f32 {
    s.world.resource::<sim_core::Towns>().0[t].ledger.total[f as usize] as f32
}

/// Agreed terms of kind `kind` (`Term::kind`) are settled by the next
/// step: the raid goes home.
fn settle(s: &mut Simulation, raiders: usize, kind: usize) {
    assert!(!live_battle_waiting(&s.world), "the battle did not end");
    let ended = |s: &Simulation| -> u32 {
        s.world.resource::<sim_core::Towns>().0[raiders].talks.ended[kind]
    };
    let before = ended(s);
    s.step();
    assert_eq!(ended(s), before + 1);
    let towns = s.world.resource::<sim_core::Towns>();
    assert!(
        towns.0[raiders].raid.as_ref().is_none_or(|r| r.back),
        "the raiders did not turn home"
    );
    let log = s.world.resource::<sim_core::battle::BattleLog>();
    assert!(log.costs.last().unwrap().terms.is_some());
}

#[test]
fn tribute_at_once_ends_the_battle_and_is_paid() {
    let mut s = world(|_| {});
    let (a, d) = live_raid(&mut s, 10.0);
    let before = ledger(&s, d, sim_core::ledger::Flow::TributeReceived);
    let looted = ledger(&s, d, sim_core::ledger::Flow::LootLost);
    // A generous offer: ten stakes.
    let term = Term::Tribute {
        from: 0,
        coins: 1e6,
        days: 0.0,
    };
    let answer = offer_terms(&mut s.world, term).unwrap();
    assert!(answer.accept, "{answer:?}");
    let v = live_battle_view(&s.world).unwrap();
    assert!(v.finished && v.terms.is_some(), "{:?}", v.terms);
    settle(&mut s, a, 0);
    let towns = s.world.resource::<sim_core::Towns>();
    assert!(towns.0[a].talks.paid > 0.0);
    assert!(towns.0[d].talks.received > 0.0);
    assert!(ledger(&s, d, sim_core::ledger::Flow::TributeReceived) > before);
    // No plunder was taken.
    assert_eq!(ledger(&s, d, sim_core::ledger::Flow::LootLost), looted);
}

#[test]
fn tribute_over_time_is_paid_in_daily_instalments() {
    let mut s = world(|p| p.pride = -10.0);
    let (a, d) = live_raid(&mut s, 10.0);
    // Over three steps.
    let days = s
        .world
        .resource::<sim_core::SimClock>()
        .calendar()
        .month_days();
    let term = Term::Tribute {
        from: 0,
        coins: 600.0,
        days: 3.0 * days,
    };
    assert!(offer_terms(&mut s.world, term).unwrap().accept);
    settle(&mut s, a, 0);
    let owed = |s: &Simulation| -> f32 {
        s.world.resource::<sim_core::Towns>().0[a]
            .talks
            .dues
            .iter()
            .map(|d| d.left)
            .sum()
    };
    let first = owed(&s);
    assert!(first > 0.0 && first <= 600.0, "{first}");
    s.step();
    let next = owed(&s);
    assert!(next < first, "nothing was paid: {first} then {next}");
    // Paid off within the term.
    s.step();
    assert_eq!(owed(&s), 0.0);
    let towns = s.world.resource::<sim_core::Towns>();
    assert!(
        (towns.0[a].talks.paid - 600.0).abs() < 1.0,
        "{}",
        towns.0[a].talks.paid
    );
    assert!(towns.0[d].talks.received > 599.0, "{:?}", towns.0[d].talks);
}

#[test]
fn a_ceasefire_sends_the_raiders_home_without_plunder_or_captives() {
    let mut s = world(|p| p.pride = -10.0);
    let (a, d) = live_raid(&mut s, 10.0);
    let (people, won) = {
        let towns = s.world.resource::<sim_core::Towns>();
        (towns.0[d].residents.len(), towns.0[a].war.raids_won)
    };
    let looted = ledger(&s, d, sim_core::ledger::Flow::LootLost);
    assert!(offer_terms(&mut s.world, Term::Ceasefire).unwrap().accept);
    settle(&mut s, a, 2);
    let towns = s.world.resource::<sim_core::Towns>();
    assert_eq!(ledger(&s, d, sim_core::ledger::Flow::LootLost), looted);
    // (The year's tallies may have closed in between.)
    assert!(towns.0[a].war.raids_won <= won);
    // No townsfolk carried off (at most a few taken on the field).
    assert!(towns.0[d].residents.len() + 3 >= people);
    assert_eq!(towns.0[d].ruler, None);
}

#[test]
fn a_town_given_up_becomes_the_raiders_tributary() {
    let mut s = world(|p| p.pride = -10.0);
    let (a, d) = live_raid(&mut s, 10.0);
    let (trust, was_ruled) = {
        let towns = s.world.resource::<sim_core::Towns>();
        (towns.0[d].finance.trust, towns.0[a].ruler == Some(d as u16))
    };
    assert!(offer_terms(&mut s.world, Term::Yield).unwrap().accept);
    settle(&mut s, a, 3);
    let towns = s.world.resource::<sim_core::Towns>();
    if was_ruled {
        // A tributary's ruler gave it up: it is free.
        assert_eq!(towns.0[a].ruler, None);
    } else {
        assert_eq!(towns.0[d].ruler, Some(a as u16));
    }
    assert!(
        was_ruled || towns.0[d].finance.trust < trust,
        "a town given up costs trust"
    );
}

/// Fights the waiting battle on until someone is taken while both sides
/// still fight; false if nobody is.
fn until_taken(s: &mut Simulation) -> bool {
    for _ in 0..300 {
        let held = {
            let p = s.world.resource::<PendingBattle>();
            let b = &p.0.as_ref().unwrap().battle;
            if !parley::can_talk(b) {
                return false;
            }
            let st = parley::standings(b, 0.5);
            st[0].held + st[1].held
        };
        if held > 0 {
            return true;
        }
        step_live_battle(&mut s.world, 1.0);
    }
    false
}

#[test]
fn prisoners_go_to_their_captors_unless_the_terms_swap_them() {
    for swap in [false, true] {
        let mut taken = false;
        for seed in 1..8u64 {
            let (db, mut params, mut scenario) = sim_core::load(&root()).unwrap();
            params.parley.pride = -10.0;
            params.parley.ai.enabled = false;
            scenario.seed = seed;
            let mut s = Simulation::new(db, params, &scenario);
            let (a, d) = live_raid(&mut s, 1.0);
            if !until_taken(&mut s) {
                continue;
            }
            taken = true;
            // Who is held, and by whom.
            let held: Vec<(u32, usize)> = {
                let p = s.world.resource::<PendingBattle>();
                let live = p.0.as_ref().unwrap();
                let v = live_battle_view(&s.world).unwrap();
                let mut out = Vec::new();
                for (q, people) in v.people.iter().enumerate() {
                    for (k, f) in people.iter().enumerate() {
                        if live.battle.members(q)[k].captured {
                            let side = v.squads[q].side;
                            out.push((f.id, if side == 0 { d } else { a }));
                        }
                    }
                }
                out
            };
            assert!(!held.is_empty());
            let homes: Vec<u16> = {
                let store = s.world.resource::<sim_core::AgentStore>();
                held.iter().map(|&(i, _)| store.town[i as usize]).collect()
            };
            let term = if swap { Term::Swap } else { Term::Ceasefire };
            assert!(offer_terms(&mut s.world, term).unwrap().accept);
            settle(&mut s, a, term.kind());
            let store = s.world.resource::<sim_core::AgentStore>();
            for (&(i, captors), &home) in held.iter().zip(&homes) {
                if !store.alive[i as usize] {
                    continue;
                }
                let now = store.town[i as usize];
                if swap {
                    assert_eq!(now, home, "a swapped prisoner did not go home");
                } else {
                    assert_eq!(now as usize, captors, "a prisoner was not kept");
                }
            }
            break;
        }
        assert!(taken, "nobody was taken in any battle tried");
    }
}

#[test]
fn a_losing_ai_side_offers_the_player_terms_and_the_battle_waits() {
    // Every side counts as clearly losing at once, and takes anything.
    let mut s = world(|p| {
        p.pride = -10.0;
        p.ai.losing_below = 1.1;
        p.ai.min_lost = 0.0;
        p.ai.min_seconds = 0.0;
    });
    let (a, _) = live_raid(&mut s, 5.0);
    let v = live_battle_view(&s.world).unwrap();
    let pv = v.parley.expect("the panel opened with the AI's offer");
    let offer = pv.ai_offer.expect("the AI offered terms");
    // The cheapest terms there are.
    assert_eq!(offer.term, Term::Ceasefire);
    // The battle holds while the offer waits.
    let t = v.frame.t;
    step_live_battle(&mut s.world, 5.0);
    assert_eq!(live_battle_view(&s.world).unwrap().frame.t, t);
    parley_live_battle(&mut s.world, Say::Answer(true)).unwrap();
    settle(&mut s, a, 2);
}

#[test]
fn the_panel_shows_the_offers_and_the_other_sides_likely_answers() {
    let mut s = world(|_| {});
    live_raid(&mut s, 10.0);
    parley_live_battle(&mut s.world, Say::Open).unwrap();
    let pv = live_battle_view(&s.world).unwrap().parley.unwrap();
    assert_eq!(pv.runs, ParleyParams::default().runs);
    assert!(pv.offers.iter().any(|o| o.term == Term::Ceasefire));
    assert!(pv.offers.iter().any(|o| o.term == Term::Yield));
    // The more tribute offered, the likelier a yes.
    let pays: Vec<&parley::OfferView> = pv
        .offers
        .iter()
        .filter(|o| matches!(o.term, Term::Tribute { from: 0, days, .. } if days == 0.0))
        .collect();
    assert!(pays.len() >= 2);
    assert!(pays.windows(2).all(|w| w[0].score < w[1].score));
    // Its answer is what an offer gets.
    let o = pv.offers[0].clone();
    let a = offer_terms(&mut s.world, o.term).unwrap();
    assert_eq!(a.accept, o.likely);
    // Closing it lets the battle go on.
    if !a.accept {
        parley_live_battle(&mut s.world, Say::Close).unwrap();
        let t = live_battle_view(&s.world).unwrap().frame.t;
        step_live_battle(&mut s.world, 2.0);
        assert!(live_battle_view(&s.world).unwrap().frame.t > t);
    }
}

/// A line-up fought with the AI's talks: the battle's end time, and the
/// terms agreed with the offering side's quick odds then.
fn auto(lineup: &str, seed: u64) -> Option<(parley::Offer, f32)> {
    let p = ParleyParams::default();
    let (field, specs) = parse_lineup(lineup).unwrap();
    let mut b = Battle::new(
        sim_core::battle::BattleParams::default(),
        field,
        specs,
        seed,
    );
    let mut talks = parley::AutoTalks::new(&p, [Economy::sound(0.8); 2], [f32::INFINITY; 2]);
    let mut odds = 0.5;
    b.run_with(&mut |b| {
        let stop = talks.stop(b);
        if stop {
            odds = parley::quick_odds(b);
        }
        stop
    });
    talks.agreed.map(|o| (o, odds))
}

#[test]
fn auto_resolved_battles_can_end_in_terms_offered_by_the_side_losing() {
    let lineups = [
        "swordsmen*30,archers*10 vs spearmen*30,levy*20",
        "cavalry*15,swordsmen*20 vs spearmen*25,archers*10",
    ];
    let mut ended = 0;
    for l in lineups {
        for seed in 1..6 {
            if let Some((o, raiders)) = auto(l, seed) {
                ended += 1;
                let theirs = if o.by == 0 { raiders } else { 1.0 - raiders };
                assert!(
                    theirs < ParleyParams::default().ai.losing_below,
                    "{o:?} at {theirs}"
                );
            }
        }
    }
    assert!(ended > 0, "no battle ended in terms");
    // With the AI's talks off, none does.
    let (field, specs) = parse_lineup(lineups[0]).unwrap();
    let mut b = Battle::new(sim_core::battle::BattleParams::default(), field, specs, 1);
    let p = ParleyParams {
        ai: parley::ParleyAi {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut talks = parley::AutoTalks::new(&p, [Economy::sound(0.8); 2], [f32::INFINITY; 2]);
    b.run_with(&mut |b| talks.stop(b));
    assert!(talks.agreed.is_none());
}

#[test]
fn the_decision_moves_the_right_way_in_a_real_battle() {
    let p = ParleyParams::default();
    let (field, specs) = parse_lineup("swordsmen*30 vs spearmen*30").unwrap();
    let mut b = Battle::new(sim_core::battle::BattleParams::default(), field, specs, 3);
    for _ in 0..200 {
        b.step();
    }
    let econ = [Economy::sound(0.8); 2];
    let stake = |st: &[parley::Standing; 2]| parley::stake(&p, st, &econ);
    let pay = |coins: f32| Term::Tribute {
        from: 0,
        coins,
        days: 0.0,
    };
    // Against their odds: the worse they stand, the readier they are.
    let good = parley::standings(&b, 0.2);
    let bad = parley::standings(&b, 0.8);
    let s = stake(&good);
    let at = |st: &[parley::Standing; 2], term: &Term| parley::answer(&p, term, 1, st, &econ);
    assert!(at(&bad, &Term::Ceasefire).score() > at(&good, &Term::Ceasefire).score());
    // More tribute, more willing.
    assert!(at(&good, &pay(s)).score() > at(&good, &pay(0.1 * s)).score());
    // Tribute in a weak coin is worth less to them.
    let mut weak = econ;
    weak[0].coin = 0.5;
    assert!(
        parley::answer(&p, &pay(s), 1, &good, &weak).value
            < parley::answer(&p, &pay(s), 1, &good, &econ).value
    );
    // A town short of food and trust wants it over sooner.
    let mut hard = econ;
    hard[1].food_months = 0.5;
    hard[1].trust = 0.5;
    assert!(
        parley::answer(&p, &Term::Ceasefire, 1, &good, &hard).score()
            > at(&good, &Term::Ceasefire).score()
    );
    // Giving up their town is worth less to them than a ceasefire, and to
    // the raiders more.
    assert!(at(&good, &Term::Yield).value < at(&good, &Term::Ceasefire).value);
    assert!(parley::answer(&p, &Term::Yield, 0, &good, &econ).value > 0.0);
}

#[test]
fn terms_read_from_words() {
    assert_eq!(Term::parse("ceasefire", 0), Ok(Term::Ceasefire));
    assert_eq!(Term::parse("swap", 1), Ok(Term::Swap));
    assert_eq!(Term::parse("yield", 1), Ok(Term::Yield));
    assert_eq!(
        Term::parse("pay 120", 1),
        Ok(Term::Tribute {
            from: 1,
            coins: 120.0,
            days: 0.0
        })
    );
    assert_eq!(
        Term::parse("demand 50 90", 0),
        Ok(Term::Tribute {
            from: 1,
            coins: 50.0,
            days: 90.0
        })
    );
    assert!(Term::parse("pay", 0).is_err());
    assert!(Term::parse("surrender", 0).is_err());
}
