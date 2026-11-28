//! Paying for the war (war-ideas.md idea 8, `war_finance.rs`): mercenaries,
//! war bonds, and what a war lost costs a town's coin and its citizens'
//! trust.

use sim_core::war_finance::{self, Company, Loss};
use sim_core::{AssetPaths, Simulation};
use std::path::Path;

fn root() -> AssetPaths {
    AssetPaths::from_root(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

/// The default world, with the AI governors' war finance on or off.
fn world(seed: u64, ai: bool) -> Simulation {
    let (db, mut params, mut scenario) = sim_core::load(&root()).unwrap();
    scenario.seed = seed;
    params.war_finance.ai.enabled = ai;
    Simulation::new(db, params, &scenario)
}

fn town(s: &Simulation, name: &str) -> usize {
    s.world
        .resource::<sim_core::Towns>()
        .0
        .iter()
        .position(|t| t.name == name)
        .unwrap()
}

fn money(s: &Simulation) -> sim_core::Coin {
    let towns = s.world.resource::<sim_core::Towns>();
    let minted: sim_core::Coin = towns.0.iter().map(|t| t.minted).sum();
    sim_core::world::total_coin(s.world.resource::<sim_core::AgentStore>(), towns) - minted
}

#[test]
fn every_company_carries_goods_the_content_has() {
    let (db, params, _) = sim_core::load(&root()).unwrap();
    assert!(!params.war_finance.companies.is_empty());
    for c in &params.war_finance.companies {
        for id in &c.kit {
            assert!(
                db.content.product(id).is_some(),
                "{}: no good `{id}`",
                c.name
            );
        }
    }
}

#[test]
fn orders_hire_dismiss_and_borrow() {
    let mut s = world(1, false);
    let t = town(&s, "Greenvale");
    let pay_before = s.world.resource::<sim_core::Towns>().0[t].treasury;
    s.order("hire Greenvale grey").unwrap();
    s.order("hire Greenvale").unwrap();
    assert!(s.order("hire Greenvale nobody").is_err());
    s.step();
    {
        let towns = s.world.resource::<sim_core::Towns>();
        let f = &towns.0[t].finance;
        assert_eq!(f.companies.len(), 2, "both companies hired");
        assert_eq!(f.companies[0].def, 0, "the Grey Company first");
        assert!(f.paid > 0.0 && f.purse.0 > 0, "their bounty paid and held");
        assert!(towns.0[t].treasury < pay_before);
        assert_eq!(towns.0[t].war.mercs_hired, 2);
    }
    s.order("dismiss Greenvale").unwrap();
    s.order("bonds Greenvale 200 0.1 360").unwrap();
    s.step();
    let f = &s.world.resource::<sim_core::Towns>().0[t].finance;
    assert_eq!(f.companies.len(), 1, "the last one let go");
    assert_eq!(f.bonds.len(), 1);
    assert!(
        f.raised > 0.0 && f.raised <= 200.0 + 1e-3,
        "raised {}",
        f.raised
    );
}

#[test]
fn money_is_conserved_with_mercenaries_and_war_bonds() {
    // Pay goes to the companies' purse, which spends it back on the town's
    // goods; bonds move savings to the treasury and back: none of it makes
    // or destroys coin.
    let mut s = world(4, true);
    s.order("hire Greenvale grey").unwrap();
    s.order("hire Ironhold bolts").unwrap();
    s.order("bonds Greenvale 300 0.1 120").unwrap();
    let before = money(&s);
    for day in 0..60 {
        s.step();
        assert_eq!(money(&s), before, "money changed on step {day}");
    }
    let towns = s.world.resource::<sim_core::Towns>();
    assert!(towns.0.iter().any(|t| t.finance.paid > 0.0));
}

#[test]
fn mercenaries_who_are_not_paid_desert() {
    // They take no coin worth less than `accept_coin`: hold Greenvale's
    // coin below it and they go unpaid until they leave.
    let mut s = world(2, false);
    let t = town(&s, "Greenvale");
    s.order("hire Greenvale grey").unwrap();
    s.step();
    let (accept, desert) = {
        let p = s.world.resource::<sim_core::world::Params>();
        (p.war_finance.accept_coin, p.war_finance.desert_days)
    };
    let days = s
        .world
        .resource::<sim_core::world::Params>()
        .calendar()
        .month_days();
    let steps = (desert / days).ceil() as usize + 3;
    for _ in 0..steps {
        s.world.resource_mut::<sim_core::Towns>().0[t].coin_value = accept * 0.5;
        s.step();
    }
    let f = &s.world.resource::<sim_core::Towns>().0[t].finance;
    assert!(f.companies.is_empty(), "still there: {:?}", f.companies);
    assert_eq!(f.deserted, 1);
}

#[test]
fn a_weak_coin_and_demand_raise_the_price_of_a_company() {
    // A man's day's pay in the common unit, for Greenvale's next company.
    let per_man = |s: &Simulation| {
        let towns = s.world.resource::<sim_core::Towns>();
        let p = s.world.resource::<sim_core::world::Params>();
        let g = town(s, "Greenvale");
        let free = war_finance::available(towns, &p.war_finance);
        let men = p.war_finance.companies[free[0] as usize].men as f32;
        (
            war_finance::view(towns, g, p).next_pay / men,
            towns.0[g].coin_value,
        )
    };
    let mut s = world(3, false);
    let g = town(&s, "Greenvale");
    let (base, coin) = per_man(&s);
    assert!(base > 0.0);
    s.world.resource_mut::<sim_core::Towns>().0[g].coin_value = coin * 0.5;
    let (weak, _) = per_man(&s);
    assert!(
        weak > 1.9 * base,
        "a coin worth half pays {weak} a man against {base}"
    );
    s.world.resource_mut::<sim_core::Towns>().0[g].coin_value = coin;
    s.order("hire Ironhold grey").unwrap();
    s.step();
    let (busy, coin2) = per_man(&s);
    assert!(
        busy * coin2 > base * coin * 1.1,
        "{} a man with a company hired, {} before",
        busy * coin2,
        base * coin
    );
}

#[test]
fn mercenaries_fight_and_win_battles_for_their_town() {
    // 20 swordsmen against 20; the defenders with the Iron Axes beside them
    // win far more often.
    let (db, params, _) = sim_core::load(&root()).unwrap();
    let fp = &params.war_finance;
    let axes = fp.companies.iter().position(|c| c.id == "axes").unwrap() as u16;
    let company = Company {
        def: axes,
        men: fp.companies[axes as usize].men,
        battles: 0,
        owed: 0.0,
    };
    let wins = |hired: bool| {
        (0..10u64)
            .filter(|&seed| {
                let (field, mut specs) =
                    sim_core::battle::parse_lineup("swordsmen*20 vs swordsmen*20").unwrap();
                if hired {
                    specs.push(war_finance::squad(&company, 1, &db, fp).unwrap());
                    let n = specs.iter().filter(|s| s.side == 1).count() as f32;
                    let mut k = 0.0;
                    let x = specs.iter().find(|s| s.side == 1).unwrap().pos.0;
                    for s in specs.iter_mut().filter(|s| s.side == 1) {
                        s.pos = (x, field.height * (k + 0.5) / n);
                        k += 1.0;
                    }
                }
                let mut b =
                    sim_core::battle::Battle::new(params.battle.clone(), field, specs, seed);
                b.run().winner == Some(1)
            })
            .count()
    };
    let (alone, with) = (wins(false), wins(true));
    assert!(
        with >= alone + 3 && with >= 8,
        "won {alone} alone, {with} with the company"
    );
}

#[test]
fn mercenaries_fall_as_mercenaries_not_as_townsfolk() {
    // Every town hires a company and every battle is recorded: a company's
    // dead show in the price of the battle as "mercenary", work lost nil,
    // and the towns count them apart from their own fallen.
    let mut s = Simulation::from_paths(&root()).unwrap();
    let names: Vec<String> = s
        .world
        .resource::<sim_core::Towns>()
        .0
        .iter()
        .map(|t| t.name.clone())
        .collect();
    let ids = ["grey", "lances", "bolts", "axes"];
    for (n, id) in names.iter().zip(ids) {
        s.order(&format!("hire {n} {id}")).unwrap();
    }
    let dpy = s.world.resource::<sim_core::SimClock>().months_per_year;
    let mut found = false;
    for _ in 0..15 * dpy {
        s.step();
        // Keep every town's companies on the books.
        let missing: Vec<(usize, &str)> = {
            let towns = s.world.resource::<sim_core::Towns>();
            names
                .iter()
                .enumerate()
                .zip(ids)
                .filter(|((t, _), _)| towns.0[*t].finance.companies.is_empty())
                .map(|((t, _), id)| (t, id))
                .collect()
        };
        for (t, id) in missing {
            let _ = s.order(&format!("hire {} {id}", names[t]));
        }
        let log = s.world.resource::<sim_core::battle::BattleLog>();
        if log.costs.iter().any(|c| {
            c.losses
                .iter()
                .any(|l| l.trades.iter().any(|(t, n)| t == "mercenary" && *n > 0))
        }) {
            found = true;
            break;
        }
    }
    assert!(found, "no mercenary fell in 15 years of battles");
    let towns = s.world.resource::<sim_core::Towns>();
    assert!(towns.0.iter().any(|t| t.finance.fallen > 0));
}

#[test]
fn war_bonds_borrow_savings_and_repay_them_with_interest() {
    let mut s = world(5, false);
    let t = town(&s, "Greenvale");
    let days = s
        .world
        .resource::<sim_core::world::Params>()
        .calendar()
        .month_days();
    // A year in, people have savings to lend.
    let dpy = s.world.resource::<sim_core::SimClock>().months_per_year;
    for _ in 0..dpy {
        s.step();
    }
    s.order("bonds Greenvale 400 0.2 180").unwrap();
    s.step();
    let raised = s.world.resource::<sim_core::Towns>().0[t].finance.raised;
    assert!(raised > 50.0, "raised only {raised}");
    for _ in 0..(200.0 / days).ceil() as usize {
        s.step();
    }
    let f = &s.world.resource::<sim_core::Towns>().0[t].finance;
    assert!(f.bonds.is_empty(), "not repaid in its term");
    assert!(
        f.repaid > raised * 1.02,
        "repaid {} on {raised} borrowed at 20% over half a year",
        f.repaid
    );
    assert_eq!(f.defaults, 0, "a town that issues its coin always pays");
}

#[test]
fn citizens_lend_more_to_rulers_they_trust() {
    let raise = |trust: f32| {
        let mut s = world(6, false);
        let t = town(&s, "Greenvale");
        s.world.resource_mut::<sim_core::Towns>().0[t].finance.trust = trust;
        s.order("bonds Greenvale 100000 0.05 360").unwrap();
        s.step();
        s.world.resource::<sim_core::Towns>().0[t].finance.raised
    };
    let (high, low) = (raise(1.0), raise(0.3));
    assert!(high > 2.0 * low, "lent {high} at full trust, {low} at 0.3");
}

#[test]
fn a_war_lost_costs_trust_the_coin_and_happiness() {
    let mut a = world(7, false);
    let mut b = world(7, false);
    let t = town(&a, "Timberwick");
    let coin0 = a.world.resource::<sim_core::Towns>().0[t].coin_value;
    {
        let params = b.world.resource::<sim_core::world::Params>().clone();
        let mut towns = b.world.resource_mut::<sim_core::Towns>();
        war_finance::lose_war(&mut towns.0[t], Loss::Conquest, &params);
        war_finance::lose_war(&mut towns.0[t], Loss::Ruler, &params);
        let f = &towns.0[t].finance;
        assert!((f.trust - 0.55).abs() < 1e-5, "trust {}", f.trust);
        assert!(
            towns.0[t].coin_value < coin0 * 0.95,
            "the coin knocked down"
        );
    }
    let happy = |s: &Simulation| {
        let store = s.world.resource::<sim_core::AgentStore>();
        let towns = s.world.resource::<sim_core::Towns>();
        let r = &towns.0[t].residents;
        r.iter()
            .map(|&i| store.state[i as usize][sim_data::dims::state::HAPPINESS])
            .sum::<f32>()
            / r.len().max(1) as f32
    };
    // A day on, its people are less happy than their twins'.
    a.step();
    b.step();
    assert!(happy(&b) < happy(&a), "its people are less happy");
    let dpy = a.world.resource::<sim_core::SimClock>().months_per_year;
    for _ in 1..dpy {
        a.step();
        b.step();
    }
    let (ta, tb) = {
        let (x, y) = (
            a.world.resource::<sim_core::Towns>(),
            b.world.resource::<sim_core::Towns>(),
        );
        assert!(
            y.0[t].finance.trust < x.0[t].finance.trust,
            "trust comes back slowly"
        );
        (x.0[t].coin_value, y.0[t].coin_value)
    };
    assert!(
        tb < ta,
        "a year on, the coin is still worth less: {tb} vs {ta}"
    );
}

#[test]
fn an_outnumbered_ai_town_hires_mercenaries() {
    // Timberwick disbands its army; with soldiers next door it hires.
    let mut s = world(8, true);
    let t = town(&s, "Timberwick");
    s.order("army Timberwick 0").unwrap();
    let dpy = s.world.resource::<sim_core::SimClock>().months_per_year;
    for _ in 0..dpy {
        s.step();
        // The governor would raise the army again; keep it at none.
        let _ = s.order("army Timberwick 0");
    }
    let f = &s.world.resource::<sim_core::Towns>().0[t].finance;
    assert!(f.hires > 0, "no company hired");
}
