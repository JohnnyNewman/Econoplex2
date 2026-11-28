//! Paying for the war (docs/design/war-ideas.md, idea 8).
//!
//! - **Mercenaries.** A pool of companies (`war_finance.companies`) is for
//!   hire. A company costs a day's pay per man in the hiring town's coin:
//!   `pay` in the common unit, raised by the share of the pool already
//!   hired (`demand`) and divided by what the town's coin is worth, so a
//!   weak coin pays more of itself. It takes `bounty_days` of pay up front.
//!   A company marches with its town's raids, and defends its town while
//!   it is at home, as a squad of its own on the field. Its dead are not
//!   the town's people: the town counts them apart, and the price-of-battle
//!   ticker names them "mercenary". It takes no coin worth less than
//!   `accept_coin`, and leaves once it is owed `desert_days` of pay. What
//!   it is paid it holds abroad, which weighs on the coin's exchange rate
//!   (`market::exchange_rates`), and spends a share of each day buying the
//!   town's goods, which leave with it.
//! - **War bonds.** A ruler borrows its own coin from its residents'
//!   savings, at a yearly rate over a term, repaid in instalments with
//!   interest. Each lends a share of their savings above `savings_floor`
//!   that grows with the town's trust and the rate. An instalment the
//!   treasury cannot pay is a default, and costs trust.
//! - **Trust.** Each town's citizens' trust in their rulers, 1 at the
//!   start. A war lost costs it (a defence lost, the town conquered, its
//!   ruler killed or taken leading in person) and knocks the coin's value
//!   down at once (`coin_shock` per trust lost). It comes back slowly. Its
//!   coin's exchange rate aims lower while it is short of 1
//!   (`trust_weight`), its people are less happy, and they lend less.
//!
//! All rates are per day or per year, scaled by the calendar.

use crate::coin::Coin;
use crate::db::Db;
use crate::firms::Loan;
use crate::policy::Order;
use crate::store::{Activity, AgentStore};
use crate::world::{Params, SimClock, Town, Towns};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use sim_data::dims::state;

/// A company in the pool for hire.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CompanyDef {
    /// Its name in orders (one word).
    pub id: String,
    pub name: String,
    pub men: u32,
    /// What each man carries (goods' ids).
    pub kit: Vec<String>,
    /// Skill with their weapons (the economy's skill level, roughly 0..1).
    pub skill: f32,
}

/// How AI governors hire mercenaries and borrow.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FinanceAi {
    pub enabled: bool,
    /// Hire a company while the largest army next door is more than this
    /// many times the town's soldiers and mercenaries.
    pub hire_ratio: f32,
    /// Let one go once the rest are at least this many times that army.
    pub dismiss_ratio: f32,
    pub max_companies: u32,
    /// No hiring with the town's coin worth less than this.
    pub min_coin: f32,
    /// No hiring or borrowing with trust below this.
    pub min_trust: f32,
    /// War bonds: days of the companies' pay to borrow, at a yearly rate,
    /// repaid over a term in days.
    pub bond_days: f32,
    pub bond_rate: f32,
    pub bond_term: f32,
}

impl Default for FinanceAi {
    fn default() -> Self {
        FinanceAi {
            enabled: true,
            hire_ratio: 1.5,
            dismiss_ratio: 1.2,
            max_companies: 2,
            min_coin: 0.7,
            min_trust: 0.4,
            bond_days: 120.0,
            bond_rate: 0.08,
            bond_term: 720.0,
        }
    }
}

/// `war_finance` in `models.ron`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct WarFinanceParams {
    pub companies: Vec<CompanyDef>,
    /// A man's pay per day, in the common unit.
    pub pay: f32,
    /// Pay rises by this share at the whole pool hired.
    pub demand: f32,
    /// Days of pay a company takes when hired.
    pub bounty_days: f32,
    /// They take no coin worth less than this in the common unit.
    pub accept_coin: f32,
    /// They leave once owed this many days of pay.
    pub desert_days: f32,
    /// A company down to fewer men breaks up.
    pub min_men: u32,
    pub morale: f32,
    /// Their morale's factor while they are owed pay.
    pub unpaid_morale: f32,
    pub drill: f32,
    /// Daily share of what they hold of a town's coin they spend on its goods.
    pub spend: f32,
    /// War bonds: the share of their savings above the floor residents lend
    /// at full trust, more per unit of yearly rate, and at most.
    pub bond_uptake: f32,
    pub bond_rate_pull: f32,
    pub bond_max_share: f32,
    /// Coin each resident keeps back from lending.
    pub savings_floor: f32,
    /// Trust lost with a defence lost, the town conquered, its ruler lost,
    /// and a bond instalment unpaid.
    pub trust_defence: f32,
    pub trust_conquest: f32,
    pub trust_ruler: f32,
    pub trust_default: f32,
    /// Daily share of the gap to full trust that comes back.
    pub trust_recovery: f32,
    /// The coin's value lost at once per trust lost.
    pub coin_shock: f32,
    /// The coin's exchange rate aims at trust to this power of where it
    /// would.
    pub trust_weight: f32,
    /// Happiness lost per day at no trust (in proportion to trust short of 1).
    pub trust_mood: f32,
    /// The bond issue the governance panel offers, in coin per resident.
    pub bond_per_head: f32,
    pub ai: FinanceAi,
}

impl Default for WarFinanceParams {
    fn default() -> Self {
        let c = |id: &str, name: &str, men, kit: &[&str], skill| CompanyDef {
            id: id.into(),
            name: name.into(),
            men,
            kit: kit.iter().map(|s| s.to_string()).collect(),
            skill,
        };
        WarFinanceParams {
            companies: vec![
                c("grey", "Grey Company", 20, &["pike", "padded_coat"], 0.6),
                c(
                    "lances",
                    "Free Lances",
                    12,
                    &["lance", "mail", "horse"],
                    0.7,
                ),
                c("bolts", "Red Bolts", 16, &["crossbow", "padded_coat"], 0.6),
                c(
                    "axes",
                    "Iron Axes",
                    16,
                    &["war_axe", "rimmed_shield", "mail"],
                    0.7,
                ),
            ],
            pay: 1.5,
            demand: 1.0,
            bounty_days: 10.0,
            accept_coin: 0.5,
            desert_days: 15.0,
            min_men: 5,
            morale: 0.7,
            unpaid_morale: 0.6,
            drill: 0.8,
            spend: 0.02,
            bond_uptake: 0.2,
            bond_rate_pull: 2.0,
            bond_max_share: 0.5,
            savings_floor: 20.0,
            trust_defence: 0.1,
            trust_conquest: 0.25,
            trust_ruler: 0.2,
            trust_default: 0.15,
            trust_recovery: 0.002,
            coin_shock: 0.2,
            trust_weight: 1.0,
            trust_mood: 0.002,
            bond_per_head: 5.0,
            ai: FinanceAi::default(),
        }
    }
}

/// A company a town has hired.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Company {
    /// Its entry in `war_finance.companies`.
    pub def: u16,
    pub men: u32,
    pub battles: u16,
    /// Pay owed, in the hiring town's coin.
    pub owed: f32,
}

/// War bonds a town owes its residents.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bond {
    /// What is left to repay, the yearly rate and the days left.
    pub loan: Loan,
    /// Who lent, and their share of it.
    pub holders: Vec<(u32, f32)>,
    /// An instalment went unpaid (trust is lost once per issue).
    #[serde(default)]
    pub missed: bool,
}

/// An order about war finance, carried out by `finance` with the whole
/// world at hand.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum FinanceOrder {
    /// Hire this company of the pool (`None`: the first free one).
    Hire(Option<u16>),
    /// Let the last company hired go.
    Dismiss,
    /// Borrow `amount` from residents at a yearly `rate` over `days`.
    Bonds { amount: f32, rate: f32, days: f32 },
}

/// A war lost, as it costs trust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    Defence,
    Conquest,
    Ruler,
}

/// A town's war finance.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Finance {
    /// Citizens' trust in their rulers, 0..1.
    pub trust: f32,
    pub companies: Vec<Company>,
    pub bonds: Vec<Bond>,
    /// This town's coin that companies hold (paid to them, not yet spent).
    pub purse: Coin,
    pub orders: Vec<FinanceOrder>,
    /// Since the start: companies hired, companies that left unpaid,
    /// mercenaries fallen or taken in its battles, pay given them, coin
    /// raised by bonds and paid back on them (with interest), and bond
    /// instalments missed.
    pub hires: u32,
    pub deserted: u32,
    pub fallen: u32,
    pub paid: f32,
    pub raised: f32,
    pub repaid: f32,
    pub defaults: u32,
}

impl Default for Finance {
    fn default() -> Self {
        Finance {
            trust: 1.0,
            companies: Vec::new(),
            bonds: Vec::new(),
            purse: Coin::ZERO,
            orders: Vec::new(),
            hires: 0,
            deserted: 0,
            fallen: 0,
            paid: 0.0,
            raised: 0.0,
            repaid: 0.0,
            defaults: 0,
        }
    }
}

impl Finance {
    /// Bond principal still owed.
    pub fn debt(&self) -> f32 {
        self.bonds.iter().map(|b| b.loan.left).sum()
    }

    pub fn men(&self) -> u32 {
        self.companies.iter().map(|c| c.men).sum()
    }
}

/// The pool's companies no town has hired.
pub fn available(towns: &Towns, fp: &WarFinanceParams) -> Vec<u16> {
    (0..fp.companies.len() as u16)
        .filter(|&d| {
            !towns
                .0
                .iter()
                .any(|t| t.finance.companies.iter().any(|c| c.def == d))
        })
        .collect()
}

/// The share of the pool hired.
pub fn hired_share(towns: &Towns, fp: &WarFinanceParams) -> f32 {
    let hired: usize = towns.0.iter().map(|t| t.finance.companies.len()).sum();
    hired as f32 / fp.companies.len().max(1) as f32
}

/// A man's pay per day in a town whose coin is worth `coin_value`, with
/// `share` of the pool hired.
pub fn man_day(fp: &WarFinanceParams, share: f32, coin_value: f32) -> f32 {
    fp.pay * (1.0 + fp.demand * share.clamp(0.0, 1.0)) / coin_value.max(0.01)
}

/// Hire a company for town `t`: it takes its bounty up front (a town that
/// only holds coin needs it in the treasury). Returns it, or why not.
fn hire(towns: &mut Towns, t: usize, which: Option<u16>, params: &Params) -> Result<u16, String> {
    let fp = &params.war_finance;
    let free = available(towns, fp);
    let def = match which {
        Some(d) if free.contains(&d) => d,
        Some(_) => return Err("that company is hired already".into()),
        None => *free.first().ok_or("no company is free")?,
    };
    let share = hired_share(towns, fp);
    let town = &mut towns.0[t];
    if town.coin_value < fp.accept_coin {
        return Err("they take no coin worth so little".into());
    }
    let men = fp.companies[def as usize].men;
    let bounty = man_day(fp, share, town.coin_value) * men as f32 * fp.bounty_days;
    if town.spendable(&params.market) < bounty {
        return Err("the treasury cannot pay the bounty".into());
    }
    let c = Coin::from_coins(bounty);
    town.treasury -= c;
    town.ledger
        .add(crate::ledger::Flow::TradePurchases, c.coins());
    town.finance.purse += c;
    town.finance.paid += c.coins();
    town.finance.hires += 1;
    town.war.mercs_hired += 1;
    town.finance.companies.push(Company {
        def,
        men,
        battles: 0,
        owed: 0.0,
    });
    Ok(def)
}

/// Borrow from town `t`'s residents: each lends a share of their savings
/// above the floor, more with trust and the rate, up to `amount` in all.
/// Returns what was raised.
pub fn issue_bonds(
    town: &mut Town,
    store: &mut AgentStore,
    fp: &WarFinanceParams,
    amount: f32,
    rate: f32,
    days: f32,
) -> f32 {
    let share = (fp.bond_uptake * town.finance.trust * (1.0 + fp.bond_rate_pull * rate.max(0.0)))
        .clamp(0.0, fp.bond_max_share);
    let offers: Vec<(u32, f32)> = town
        .residents
        .iter()
        .filter(|&&i| {
            let i = i as usize;
            store.alive[i] && !matches!(store.activity[i], Activity::Child | Activity::Captive)
        })
        .map(|&i| {
            let spare = store.wealth[i as usize].coins() - fp.savings_floor;
            (i, share * spare.max(0.0))
        })
        .filter(|o| o.1 > 0.0)
        .collect();
    let offered: f32 = offers.iter().map(|o| o.1).sum();
    if offered <= 0.0 || amount <= 0.0 {
        return 0.0;
    }
    let k = (amount / offered).min(1.0);
    let mut lent: Vec<(u32, Coin)> = Vec::with_capacity(offers.len());
    for (i, o) in offers {
        let c = Coin::from_coins(o * k);
        if c.0 > 0 {
            store.wealth[i as usize] -= c;
            town.treasury += c;
            town.ledger.add(crate::ledger::Flow::WarBonds, c.coins());
            lent.push((i, c));
        }
    }
    let raised: Coin = lent.iter().map(|l| l.1).sum();
    if raised.0 <= 0 {
        return 0.0;
    }
    let total = raised.coins_f64();
    town.finance.bonds.push(Bond {
        loan: Loan {
            left: raised.coins(),
            rate: rate.max(0.0),
            days_left: days.max(1.0),
        },
        holders: lent
            .into_iter()
            .map(|(i, c)| (i, (c.coins_f64() / total) as f32))
            .collect(),
        missed: false,
    });
    town.finance.raised += raised.coins();
    raised.coins()
}

/// A war lost by town `t`: trust falls, and (with towns issuing their own
/// coin) the coin's value with it.
pub fn lose_war(town: &mut Town, loss: Loss, params: &Params) {
    let fp = &params.war_finance;
    let hit = match loss {
        Loss::Defence => fp.trust_defence,
        Loss::Conquest => fp.trust_conquest,
        Loss::Ruler => fp.trust_ruler,
    };
    let before = town.finance.trust;
    town.finance.trust = (before - hit).clamp(0.0, 1.0);
    if params.market.treasury == crate::config::Treasury::Issues {
        let fall = (fp.coin_shock * (before - town.finance.trust)).clamp(0.0, 0.9);
        town.coin_value = (town.coin_value * (1.0 - fall)).max(0.01);
    }
}

/// Where a town's coin's exchange rate aims, against where it would
/// without its citizens' trust.
pub fn trust_factor(town: &Town, fp: &WarFinanceParams) -> f32 {
    town.finance.trust.clamp(0.01, 1.0).powf(fp.trust_weight)
}

/// Each step, after the raids: orders, the companies' pay and spending,
/// bond instalments, and trust coming back.
pub fn finance(
    mut towns: ResMut<Towns>,
    mut store: ResMut<AgentStore>,
    db: Res<Db>,
    params: Res<Params>,
    clock: Res<SimClock>,
) {
    let fp = &params.war_finance;
    let cal = clock.calendar();
    let store = &mut *store;
    let n = towns.0.len();
    for t in 0..n {
        let orders = std::mem::take(&mut towns.0[t].finance.orders);
        for o in orders {
            match o {
                FinanceOrder::Hire(which) => {
                    let _ = hire(&mut towns, t, which, &params);
                }
                FinanceOrder::Dismiss => {
                    towns.0[t].finance.companies.pop();
                }
                FinanceOrder::Bonds { amount, rate, days } => {
                    issue_bonds(&mut towns.0[t], store, fp, amount, rate, days);
                }
            }
        }
    }
    let share = hired_share(&towns, fp);
    for town in towns.0.iter_mut() {
        pay_companies(town, fp, &params.market, share, cal);
        spend_purse(town, &db, fp, cal);
        repay_bonds(town, store, fp, &params.market, cal);
        let f = &mut town.finance;
        f.trust += (1.0 - f.trust) * cal.share(fp.trust_recovery);
        let down = cal.flow(fp.trust_mood * (1.0 - f.trust));
        if down > 0.0 {
            for &i in &town.residents {
                let h = &mut store.state[i as usize][state::HAPPINESS];
                *h = (*h - down).max(0.0);
            }
        }
    }
}

/// This step's pay for each company; one owed too much leaves.
fn pay_companies(
    town: &mut Town,
    fp: &WarFinanceParams,
    mp: &crate::config::MarketParams,
    share: f32,
    cal: crate::calendar::Calendar,
) {
    if town.finance.companies.is_empty() {
        return;
    }
    let rate = man_day(fp, share, town.coin_value);
    let takes = town.coin_value >= fp.accept_coin;
    let mut companies = std::mem::take(&mut town.finance.companies);
    companies.retain_mut(|c| {
        let daily = rate * c.men as f32;
        c.owed += cal.flow(daily);
        if takes {
            let pay = c.owed.min(town.spendable(mp)).max(0.0);
            let coin = Coin::from_coins(pay);
            town.treasury -= coin;
            town.ledger
                .add(crate::ledger::Flow::TradePurchases, coin.coins());
            town.finance.purse += coin;
            town.finance.paid += coin.coins();
            c.owed = (c.owed - coin.coins()).max(0.0);
        }
        let stays = c.owed <= fp.desert_days * daily;
        if !stays {
            town.finance.deserted += 1;
        }
        stays
    });
    town.finance.companies = companies;
}

/// Companies spend a share of the town's coin they hold on its goods (not
/// food, buildings, tools or weapons), which leave the town with them.
fn spend_purse(town: &mut Town, db: &Db, fp: &WarFinanceParams, cal: crate::calendar::Calendar) {
    let budget = town.finance.purse.coins() * cal.share(fp.spend);
    if budget <= 0.0 {
        return;
    }
    let goods: Vec<usize> = (0..town.stock.len().min(db.content.products.len()))
        .filter(|&p| {
            let cat = db.category(p as u32);
            !db.is_food[p]
                && db.coin[p] == 0.0
                && cat != sim_data::Category::Building
                && !cat.is_item()
                && town.stock[p] >= 1.0
                && town.price[p] > 0.0
        })
        .collect();
    let worth: f32 = goods.iter().map(|&p| town.stock[p] * town.price[p]).sum();
    if worth <= 0.0 {
        return;
    }
    let k = (budget / worth).min(0.5);
    let mut spent = 0.0f32;
    for p in goods {
        let q = town.stock[p] * k;
        town.stock[p] -= q;
        town.flows.add(crate::goods::Flow::Bought, p, q);
        spent += q * town.price[p];
    }
    let c = Coin::from_coins(spent).min(town.finance.purse);
    town.finance.purse -= c;
    town.treasury += c;
    town.ledger.add(crate::ledger::Flow::TradeSales, c.coins());
}

/// This step's instalments on the town's bonds, to those who lent who are
/// still alive (a dead lender's share stays in the treasury). An
/// instalment the treasury cannot pay in full is a default.
fn repay_bonds(
    town: &mut Town,
    store: &mut AgentStore,
    fp: &WarFinanceParams,
    mp: &crate::config::MarketParams,
    cal: crate::calendar::Calendar,
) {
    if town.finance.bonds.is_empty() {
        return;
    }
    let mut bonds = std::mem::take(&mut town.finance.bonds);
    for b in bonds.iter_mut() {
        let (interest, principal) = b.loan.due(cal);
        let due = interest + principal;
        let can = due.min(town.spendable(mp)).max(0.0);
        if can < due * 0.999 && !b.missed {
            b.missed = true;
            town.finance.defaults += 1;
            town.finance.trust = (town.finance.trust - fp.trust_default).max(0.0);
        }
        // What is paid goes to principal in proportion.
        let part = if due > 0.0 { can / due } else { 1.0 };
        for &(i, s) in &b.holders {
            let i = i as usize;
            if i < store.alive.len() && store.alive[i] {
                let c = Coin::from_coins(can * s);
                town.treasury -= c;
                store.wealth[i] += c;
                town.ledger
                    .add(crate::ledger::Flow::BondRepayments, c.coins());
                town.finance.repaid += c.coins();
            }
        }
        b.loan.left = (b.loan.left - principal * part).max(0.0);
        b.loan.days_left = (b.loan.days_left - cal.days()).max(0.0);
    }
    bonds.retain(|b| b.loan.left > 1e-3 && b.loan.days_left > 0.0);
    town.finance.bonds = bonds;
}

/// Town `t`'s companies that fight with it: all of them in its raids
/// (`marching`), those at home when it is attacked.
pub fn fighting(town: &Town, marching: bool) -> Vec<Company> {
    if marching || town.raid.is_none() {
        town.finance.companies.clone()
    } else {
        Vec::new()
    }
}

/// Company `c` as a squad on `side` (placed later).
pub fn squad(
    c: &Company,
    side: u8,
    db: &Db,
    fp: &WarFinanceParams,
) -> Option<crate::battle::SquadSpec> {
    use crate::battle::{Kit, Member, Rank, SquadSpec};
    let def = fp.companies.get(c.def as usize)?;
    if c.men == 0 {
        return None;
    }
    let goods: Vec<usize> = def
        .kit
        .iter()
        .filter_map(|id| db.content.product(id))
        .map(|p| p as usize)
        .collect();
    let gear: Vec<&sim_data::FightDef> = goods
        .iter()
        .filter_map(|&p| db.content.products[p].fight.as_ref())
        .collect();
    let mut kit = Kit::from_gear(&def.name, std::slice::from_ref(&gear));
    kit.weight = goods.iter().map(|&p| db.content.products[p].kg).sum();
    let members = (0..c.men)
        .map(|_| Member {
            health: 1.0,
            skill: def.skill,
            experience: c.battles as f32,
            fatigue: 0.0,
            kit: 0,
            captured: false,
            rank: Rank::Soldier,
        })
        .collect();
    // Owed more than a coin: a company's pay is in arrears.
    let morale = if c.owed >= 1.0 {
        fp.morale * fp.unpaid_morale
    } else {
        fp.morale
    };
    Some(SquadSpec {
        name: def.name.clone(),
        side,
        kit: kit.clone(),
        kits: vec![kit],
        members,
        drill: fp.drill,
        morale: morale.clamp(0.1, 1.0),
        pos: (0.0, 0.0),
        behind_wall: false,
    })
}

/// Each side's companies (`hired`) onto the field as squads of their own,
/// with no townsfolk in their groups (`groups`: each squad's side and
/// people). Returns whether any came.
pub fn field_companies(
    specs: &mut Vec<crate::battle::SquadSpec>,
    groups: &mut Vec<(u8, Vec<u32>)>,
    hired: [&[Company]; 2],
    db: &Db,
    params: &Params,
) -> bool {
    let mut any = false;
    for (side, companies) in hired.into_iter().enumerate() {
        for c in companies {
            if let Some(s) = squad(c, side as u8, db, &params.war_finance) {
                specs.push(s);
                groups.push((side as u8, Vec::new()));
                any = true;
            }
        }
    }
    any
}

/// After a battle: each side's companies (the squads with no townsfolk, in
/// order) lose who fell or was taken; one down to too few men breaks up.
/// `towns_of`: each side's town; `marching`: whether each side's
/// companies marched with a raid.
pub fn after_battle(
    b: &crate::battle::Battle,
    groups: &[(u8, Vec<u32>)],
    towns: &mut Towns,
    towns_of: [usize; 2],
    params: &Params,
) {
    let fp = &params.war_finance;
    for side in 0..2u8 {
        let t = towns_of[side as usize];
        let marching = side == 0;
        if !(marching || towns.0[t].raid.is_none()) {
            continue;
        }
        let squads: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter(|(_, (s, people))| *s == side && people.is_empty())
            .map(|(g, _)| g)
            .collect();
        let f = &mut towns.0[t].finance;
        for (c, g) in f.companies.iter_mut().zip(squads) {
            let lost = b.members(g).iter().filter(|m| !m.fights()).count() as u32;
            c.men = c.men.saturating_sub(lost);
            c.battles = c.battles.saturating_add(1);
            f.fallen += lost;
        }
        f.companies.retain(|c| c.men >= fp.min_men.max(1));
    }
}

/// A mercenary as a battle's fighter, for the price-of-battle card: no
/// townsperson, so no week's work lost.
pub fn fighter(q: usize, k: usize, battles: u16) -> crate::battle::Fighter {
    let id = 0x4d00_0000u32 ^ ((q as u32) << 12) ^ k as u32;
    crate::battle::Fighter {
        id: u32::MAX,
        name: crate::names::given(id, false).to_string(),
        trade: "mercenary".into(),
        battles: battles.saturating_add(1),
        weekly: 0.0,
    }
}

/// What an AI governor does about war finance for town `t`: hire a
/// company while a larger army is next door, let one go once the danger
/// has passed or the coin is too weak, and borrow from its people to pay
/// them while money is `short` (prices rising, or the treasury low).
pub fn advise(towns: &Towns, t: usize, params: &Params, short: bool) -> Vec<(Order, String)> {
    let fp = &params.war_finance;
    let ai = &fp.ai;
    let mut orders = Vec::new();
    if !ai.enabled || fp.companies.is_empty() {
        return orders;
    }
    let town = &towns.0[t];
    let f = &town.finance;
    let tid = t as u16;
    let mine = (town.squad.len() as u32 + f.men()) as f32;
    let threat = town.threat;
    let free = available(towns, fp);
    if town.ruler.is_none()
        && f.orders.is_empty()
        && (f.companies.len() as u32) < ai.max_companies
        && threat > ai.hire_ratio * mine.max(1.0)
        && town.coin_value >= ai.min_coin.max(fp.accept_coin)
        && f.trust >= ai.min_trust
    {
        if let Some(&d) = free.first() {
            orders.push((
                Order::Hire {
                    town: tid,
                    company: Some(d),
                },
                format!(
                    "hired the {}: {:.0} soldiers next door to our {:.0}",
                    fp.companies[d as usize].name, threat, mine
                ),
            ));
        }
    } else if let Some(c) = f.companies.last() {
        let rest = mine - c.men as f32;
        let weak = town.coin_value < ai.min_coin.max(fp.accept_coin);
        if rest >= ai.dismiss_ratio * threat || weak || town.ruler.is_some() {
            orders.push((
                Order::Dismiss { town: tid },
                format!(
                    "let the {} go: {}",
                    fp.companies
                        .get(c.def as usize)
                        .map_or("company", |d| d.name.as_str()),
                    if weak {
                        "our coin is too weak to pay them"
                    } else {
                        "the danger has passed"
                    }
                ),
            ));
        }
    }
    if !f.companies.is_empty() && short && f.bonds.is_empty() && f.trust >= ai.min_trust {
        let daily = man_day(fp, hired_share(towns, fp), town.coin_value) * f.men() as f32;
        let amount = (daily * ai.bond_days).round();
        if amount > 0.0 {
            orders.push((
                Order::Bonds {
                    town: tid,
                    amount,
                    rate: Some(ai.bond_rate),
                    days: Some(ai.bond_term),
                },
                format!(
                    "issued {amount:.0} in war bonds at {:.0}%: to pay the mercenaries",
                    ai.bond_rate * 100.0
                ),
            ));
        }
    }
    orders
}

/// War finance as a view sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FinanceView {
    pub trust: f32,
    /// Each hired company: "Grey Company, 18 men".
    pub companies: Vec<String>,
    /// The next free company's name and day's pay in the town's coin (none
    /// free: empty and 0).
    pub next: String,
    pub next_pay: f32,
    pub bond_debt: f32,
    /// The bond issue the governance panel offers.
    pub bond_offer: f32,
}

impl FinanceView {
    /// "Grey Company, 20 men; next: Free Lances, 27/day", as the
    /// governance panels show the mercenaries.
    pub fn mercenaries_words(&self) -> String {
        let hired = if self.companies.is_empty() {
            "none hired".to_string()
        } else {
            self.companies.join("; ")
        };
        if self.next.is_empty() {
            format!("{hired}; none free")
        } else {
            format!("{hired}; next: {}, {:.0}/day", self.next, self.next_pay)
        }
    }

    /// "owed 1200, trust 85%; issue 1500", as the panels show war bonds.
    pub fn bonds_words(&self) -> String {
        format!(
            "owed {:.0}, trust {:.0}%; issue {:.0}",
            // No "-0" for a debt rounded to nothing.
            self.bond_debt.max(0.0) + 0.0,
            self.trust * 100.0,
            self.bond_offer
        )
    }
}

pub fn view(towns: &Towns, t: usize, params: &Params) -> FinanceView {
    let fp = &params.war_finance;
    let town = &towns.0[t];
    let f = &town.finance;
    let share = hired_share(towns, fp);
    let (next, next_pay) = available(towns, fp)
        .first()
        .map(|&d| {
            let def = &fp.companies[d as usize];
            (
                def.name.clone(),
                man_day(fp, share, town.coin_value) * def.men as f32,
            )
        })
        .unwrap_or_default();
    FinanceView {
        trust: f.trust,
        companies: f
            .companies
            .iter()
            .map(|c| {
                let name = fp
                    .companies
                    .get(c.def as usize)
                    .map_or("Company", |d| d.name.as_str());
                if c.owed >= 0.5 {
                    format!("{name}, {} men, owed {:.0}", c.men, c.owed)
                } else {
                    format!("{name}, {} men", c.men)
                }
            })
            .collect(),
        next,
        next_pay,
        bond_debt: f.debt(),
        bond_offer: (fp.bond_per_head * town.residents.len() as f32).round(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pay_rises_with_demand_and_a_weak_coin() {
        let fp = WarFinanceParams::default();
        let base = man_day(&fp, 0.0, 1.0);
        assert!((base - fp.pay).abs() < 1e-6);
        assert!(man_day(&fp, 0.5, 1.0) > base);
        assert!((man_day(&fp, 0.0, 0.5) - 2.0 * base).abs() < 1e-5);
    }

    #[test]
    fn a_bond_is_repaid_with_interest() {
        let mut l = Loan {
            left: 100.0,
            rate: 0.1,
            days_left: 360.0,
        };
        let cal = crate::calendar::Calendar::of(30, 12, 1);
        let mut paid = 0.0;
        while l.left > 1e-3 && l.days_left > 0.0 {
            let (i, p) = l.due(cal);
            paid += i + p;
            l.left -= p;
            l.days_left -= cal.days();
        }
        assert!(paid > 100.0 && paid < 110.0, "{paid}");
    }
}
