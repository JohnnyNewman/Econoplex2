//! Yearly statistics: population, specialization, diversity and economic complexity.

use crate::db::Db;
use crate::store::AgentStore;
use crate::world::{SimClock, Towns, WorkLog};
use bevy_ecs::prelude::*;
use sim_data::dims::{mind, MIND_DIM};
use sim_data::Category;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TownStats {
    pub name: String,
    pub population: usize,
    pub adults: usize,
    pub food_per_capita: f32,
    /// Months of its residents' food the town holds as the year closes (at
    /// the end of winter): in the market, the granary, its firms and its
    /// households' larders.
    #[serde(default)]
    pub reserve_months: f32,
    /// Shares of last year's worker-days spent on the food chain (recipes
    /// that take or make something edible: farming, milling, baking,
    /// brewing) and on farming (food from nature, with no inputs).
    #[serde(default)]
    pub food_work_share: f32,
    #[serde(default)]
    pub farm_work_share: f32,
    /// Share of residents' months (simulated days) spent starving this year.
    pub starving: f32,
    /// Products made last year.
    pub diversity: usize,
    /// Products with revealed comparative advantage >= 1.
    pub rca_products: usize,
    /// Economic complexity index (method of reflections, standardized across towns).
    pub eci: f32,
    /// Mean specialization of adults: 1 - normalized entropy of their skill profile.
    pub specialization: f32,
    /// Mean best-skill proficiency of adults.
    pub mean_top_skill: f32,
    pub masters: usize,
    pub guild_members: usize,
    /// Mean of the ideological mind axes.
    pub ideology: [f32; MIND_DIM - mind::IDEOLOGY_START],
    pub ideology_spread: f32,
    /// Longswords in the armory or carried by soldiers, by level 1, 2, 3.
    pub swords: [u32; 3],
    /// Pieces of armour and shields in the armory or worn by soldiers.
    #[serde(default)]
    pub armour: u32,
    pub tools_in_use: usize,
    /// Value of last year's production (at base prices), and the part of it
    /// made while the town already held more than its target stock of the
    /// good: made, paid for, and piling up unsold.
    pub production_value: f32,
    pub glut_value: f32,
    /// Worker-days last year, and those spent on goods already glutted.
    pub work_days: f32,
    pub glut_work_days: f32,
    /// Use (at base prices) last year: goods households consumed (food eaten,
    /// tools, household goods) and inputs the town's trades used up.
    pub household_use: f32,
    pub input_use: f32,
    /// Residents' mean happiness, 0..1.
    pub happiness: f32,
    /// Kinds of goods the town made at least once in the last five years.
    pub capability: usize,
    pub treasury: f32,
    pub buildings: usize,
    pub soldiers: usize,
    /// Pieces of the town's wall standing at year end, and in its ring (0
    /// while it has laid out none).
    #[serde(default)]
    pub walls: (usize, usize),
    pub war: crate::world::WarCounters,
    pub moves: crate::world::MoveCounters,
    /// The town this one pays tribute to at year end.
    pub ruler: Option<u16>,
    /// Money the treasury paid out to people (issued), took by right (taxed) and
    /// took in at its market (spent), and money in from and out to other towns.
    pub issued: f32,
    pub taxed: f32,
    pub spent: f32,
    pub external_in: f32,
    pub external_out: f32,
    pub minted: f32,
    /// The town's own coin in circulation as the year closes: what its
    /// residents and firms hold, and what other towns hold of it.
    #[serde(default)]
    pub money: f32,
    /// What one of its coins is worth in the common unit.
    #[serde(default)]
    pub coin_value: f32,
    /// Citizens' trust in their rulers, war bonds owed, and mercenary
    /// companies hired (`war_finance.rs`), as the year closes.
    #[serde(default)]
    pub public_trust: f32,
    #[serde(default)]
    pub bond_debt: f32,
    #[serde(default)]
    pub companies: usize,
    /// Latest technology era of anything the town made this year.
    pub era: u8,
    /// Price volatility this year per price class (essential, commodity, labour):
    /// mean and 95th percentile of the absolute daily change of the log price.
    #[serde(default)]
    pub price_vol: [(f32, f32); 3],
    /// Consumer price indices and sub-indices (see `price_index`).
    #[serde(default)]
    pub cpi: crate::price_index::TownIndex,
    /// 100 / chained CPI.
    #[serde(default)]
    pub purchasing_power: f32,
    /// The world basket's cost here over its cost at world prices (above 1: dearer).
    #[serde(default)]
    pub real_exchange_rate: f32,
    /// Treasury plus residents' wealth.
    #[serde(default)]
    pub money_stock: f32,
    /// Residents' market spending this year / money stock.
    #[serde(default)]
    pub velocity: f32,
    /// Coin struck this year / money stock.
    #[serde(default)]
    pub minted_share: f32,
    /// Chained CPI of the empire this town belongs to (itself and the towns paying
    /// its ruler tribute), weighted by nominal consumption.
    #[serde(default)]
    pub empire_cpi: f32,
    /// Workshops as firms (see `firms`): their cash at year end, and last year's
    /// flows by `firms::FirmFlow` (sales, direct sales, inputs, wages, dividends,
    /// profit tax, grants).
    #[serde(default)]
    pub firm_cash: f32,
    #[serde(default)]
    pub firm_flows: [f32; crate::firms::FIRM_FLOWS],
    /// Loans to firms: principal outstanding at year end, and written off this year.
    #[serde(default)]
    pub loans_outstanding: f32,
    #[serde(default)]
    pub loan_defaults: f32,
    /// Trade credit: owed on account at year end, and written off this year.
    #[serde(default)]
    pub trade_credit: f32,
    #[serde(default)]
    pub credit_defaults: f32,
    /// Food import debts: what this town owes others, and what others owe it.
    #[serde(default)]
    pub debt_owed: f32,
    #[serde(default)]
    pub debt_lent: f32,
    /// Mean wealth of residents.
    pub mean_wealth: f32,
    /// Mean total trust adults place in others (positive ties only).
    pub trust: f32,
    /// Share of adults' positive ties that are to members of their own guild.
    pub trade_ties: f32,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct YearStats {
    pub year: u64,
    pub population: usize,
    pub success_rate: f32,
    /// Agents' wealth plus treasuries; constant when the money loop is closed.
    pub total_money: f64,
    pub towns: Vec<TownStats>,
}

#[derive(Resource, Default, serde::Serialize, serde::Deserialize)]
pub struct Metrics {
    pub years: Vec<YearStats>,
    /// Price-index state per town (see `price_index`).
    #[serde(default)]
    pub index: Vec<crate::price_index::IndexState>,
    last_attempts: u64,
    last_successes: u64,
}

impl Metrics {
    pub fn latest(&self) -> Option<&YearStats> {
        self.years.last()
    }
}

/// Share of a year's production value an era's goods need for the town to count
/// as having reached that era.
pub const ERA_SHARE: f32 = 0.02;

/// The latest technology era whose goods made up at least [`ERA_SHARE`] of what a
/// town produced (by value at base prices). Raw materials belong to era 0, so an
/// era counts once the town works its materials, not when it merely digs them up.
///
/// The era is a label for the player only; no system reads it.
pub fn town_era(db: &Db, produced: &[f32]) -> u8 {
    let n = db.content.eras.len().max(1);
    let mut value = vec![0.0f32; n];
    for (p, &q) in produced.iter().enumerate() {
        if db.coin[p] > 0.0 {
            continue;
        }
        let e = (db.content.products[p].era as usize).min(n - 1);
        value[e] += q * db.base_price[p];
    }
    let total: f32 = value.iter().sum();
    (0..n)
        .rev()
        .find(|&e| total > 0.0 && value[e] >= ERA_SHARE * total)
        .unwrap_or(0) as u8
}

/// 1 - normalized entropy of a nonnegative profile (0 = generalist, 1 = one skill only).
pub fn specialization(profile: &[f32]) -> f32 {
    let total: f32 = profile.iter().sum();
    if total <= 1e-6 || profile.len() < 2 {
        return 0.0;
    }
    let h: f32 = profile
        .iter()
        .filter(|&&x| x > 0.0)
        .map(|&x| {
            let p = x / total;
            -p * p.ln()
        })
        .sum();
    1.0 - h / (profile.len() as f32).ln()
}

/// ECI by the method of reflections on the binary town x product RCA matrix.
/// Returns (rca matrix, eci per town).
pub fn economic_complexity(x: &[Vec<f32>]) -> (Vec<Vec<bool>>, Vec<f32>) {
    let nt = x.len();
    let np = if nt == 0 { 0 } else { x[0].len() };
    let total: f32 = x.iter().flatten().sum();
    let town_tot: Vec<f32> = x.iter().map(|r| r.iter().sum()).collect();
    let prod_tot: Vec<f32> = (0..np).map(|p| x.iter().map(|r| r[p]).sum()).collect();
    let m: Vec<Vec<bool>> = (0..nt)
        .map(|t| {
            (0..np)
                .map(|p| {
                    if x[t][p] <= 0.0 || town_tot[t] <= 0.0 || prod_tot[p] <= 0.0 {
                        return false;
                    }
                    (x[t][p] / town_tot[t]) / (prod_tot[p] / total) >= 1.0
                })
                .collect()
        })
        .collect();
    let kc0: Vec<f32> = m
        .iter()
        .map(|r| r.iter().filter(|b| **b).count() as f32)
        .collect();
    let kp0: Vec<f32> = (0..np)
        .map(|p| m.iter().filter(|r| r[p]).count() as f32)
        .collect();
    // kp1: average diversity of the towns making product p; kc2: average kp1 over a town's products.
    let kp1: Vec<f32> = (0..np)
        .map(|p| {
            if kp0[p] > 0.0 {
                (0..nt).filter(|&t| m[t][p]).map(|t| kc0[t]).sum::<f32>() / kp0[p]
            } else {
                0.0
            }
        })
        .collect();
    let kc2: Vec<f32> = (0..nt)
        .map(|t| {
            if kc0[t] > 0.0 {
                (0..np).filter(|&p| m[t][p]).map(|p| kp1[p]).sum::<f32>() / kc0[t]
            } else {
                0.0
            }
        })
        .collect();
    // Combine diversity with the reflection so towns with equal kc2 still rank by breadth.
    let raw: Vec<f32> = (0..nt).map(|t| kc2[t] * kc0[t].max(1.0).ln_1p()).collect();
    let mean = raw.iter().sum::<f32>() / nt.max(1) as f32;
    let sd = (raw.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / nt.max(1) as f32).sqrt();
    let eci = raw
        .iter()
        .map(|v| if sd > 1e-6 { (v - mean) / sd } else { 0.0 })
        .collect();
    (m, eci)
}

#[allow(clippy::too_many_arguments)]
pub fn record(
    store: Res<AgentStore>,
    mut towns: ResMut<Towns>,
    db: Res<Db>,
    clock: Res<SimClock>,
    log: Res<WorkLog>,
    params: Res<crate::world::Params>,
    mut metrics: ResMut<Metrics>,
    weapons: Query<&crate::components::Product>,
) {
    if clock.tick == 0 || clock.day_of_year() != 0 {
        return;
    }
    let dpy = clock.months_per_year;
    for t in towns.0.iter_mut() {
        t.work_days = [0.0, t.work_days[0]];
        t.glut_work_days = [0.0, t.glut_work_days[0]];
        t.recipe_days_last_year = std::mem::take(&mut t.recipe_days_this_year);
        // The year just finished, counted from 1.
        let year = clock.year() as u32;
        t.last_made.resize(t.produced_this_year.len(), 0);
        for (p, &q) in t.produced_this_year.iter().enumerate() {
            if q > 0.0 {
                t.last_made[p] = year;
            }
        }
        let n = t.produced_last_year.len();
        t.glut_made_last_year = std::mem::replace(&mut t.glut_made_this_year, vec![0.0; n]);
        t.produced_last_year = std::mem::replace(
            &mut t.produced_this_year,
            vec![0.0; t.produced_last_year.len()],
        );
    }

    // Production value matrix (towns x non-building products).
    let products: Vec<usize> = (0..db.content.products.len())
        // Coin is money, not a product.
        .filter(|&p| db.category(p as u32) != Category::Building && db.coin[p] == 0.0)
        .collect();
    let x: Vec<Vec<f32>> = towns
        .0
        .iter()
        .map(|t| {
            products
                .iter()
                .map(|&p| t.produced_last_year[p] * db.base_price[p])
                .collect()
        })
        .collect();
    let (m, eci) = economic_complexity(&x);
    let sword_ids: Vec<Option<u32>> = ["longsword_1", "longsword_2", "longsword_3"]
        .iter()
        .map(|s| db.content.product(s))
        .collect();

    // Price indices: the year's average prices and baskets per town.
    let np = db.content.products.len();
    let essential: Vec<bool> = db
        .content
        .products
        .iter()
        .map(|p| p.price_class() == crate::pricing::PriceClass::Essential)
        .collect();
    let year_prices: Vec<crate::price_index::YearPrices> = towns
        .0
        .iter()
        .map(|t| {
            let days = t.index_year.price_days.max(1) as f64;
            let mut price: Vec<f32> = (0..np)
                .map(|p| {
                    t.index_year
                        .price_sum
                        .get(p)
                        .map_or(t.price[p], |s| (s / days) as f32)
                })
                .collect();
            if t.index_year.price_days == 0 {
                price = t.price.clone();
            }
            let pad = |v: &Vec<f32>| {
                let mut v = v.clone();
                v.resize(np, 0.0);
                v
            };
            crate::price_index::YearPrices {
                price,
                consumed: pad(&t.index_year.consumed),
                inputs: pad(&t.index_year.inputs),
                wage: t.ledger.last_year[crate::ledger::Flow::Wages as usize]
                    / t.index_year.worker_days.max(1e-6),
            }
        })
        .collect();
    metrics.index.resize(towns.0.len(), Default::default());
    let indices: Vec<crate::price_index::TownIndex> = year_prices
        .iter()
        .zip(metrics.index.iter_mut())
        .map(|(y, st)| st.update(y, &essential))
        .collect();
    let (world_p, world_q) = crate::price_index::world_prices(&year_prices);
    // Empires: each town's ruler, or itself.
    let root = |t: usize| towns.0[t].ruler.map_or(t, |r| r as usize);
    let mut empire = vec![(0.0f64, 0.0f64); towns.0.len()];
    for (t, y) in year_prices.iter().enumerate() {
        let w: f64 = y
            .price
            .iter()
            .zip(&y.consumed)
            .map(|(p, q)| *p as f64 * *q as f64)
            .sum();
        let e = &mut empire[root(t)];
        e.0 += w * indices[t].fisher as f64;
        e.1 += w;
    }

    let mut ys = YearStats {
        year: clock.year(),
        ..Default::default()
    };
    let attempts = log.attempts - metrics.last_attempts;
    ys.success_rate = (log.successes - metrics.last_successes) as f32 / attempts.max(1) as f32;
    metrics.last_attempts = log.attempts;
    metrics.last_successes = log.successes;

    for (ti, town) in towns.0.iter().enumerate() {
        let mut s = TownStats {
            name: town.name.clone(),
            population: town.residents.len(),
            ..Default::default()
        };
        s.food_per_capita = town.food_stock(&db) / s.population.max(1) as f32;
        let held = crate::world::food_held(&store, town, &db);
        let month = params.needs.hunger_per_day * clock.days_per_month as f32;
        s.reserve_months = held / (s.population.max(1) as f32 * month).max(1e-6);
        let worked: f32 = town.recipe_days_last_year.iter().sum();
        let share = |keep: &dyn Fn(usize) -> bool| {
            town.recipe_days_last_year
                .iter()
                .enumerate()
                .filter(|&(r, _)| keep(r))
                .map(|(_, d)| d)
                .sum::<f32>()
                / worked.max(1e-6)
        };
        // The food chain: recipes that take or make something edible (grain
        // to flour, flour to bread); farming: those that grow it.
        let edible = |p: u32| db.is_food[p as usize];
        let rec = |r: usize| &db.recipes[r];
        s.food_work_share = share(&|r| {
            rec(r).outputs.iter().any(|o| edible(o.0)) || rec(r).inputs.iter().any(|i| edible(i.0))
        });
        s.farm_work_share =
            share(&|r| rec(r).inputs.is_empty() && rec(r).outputs.iter().any(|o| edible(o.0)));
        s.production_value = products
            .iter()
            .map(|&p| town.produced_last_year[p] * db.base_price[p])
            .sum();
        s.work_days = town.work_days[1];
        for &p in &products {
            let base = db.base_price[p] as f64;
            s.household_use +=
                (town.index_year.consumed.get(p).copied().unwrap_or(0.0) as f64 * base) as f32;
            s.input_use +=
                (town.index_year.inputs.get(p).copied().unwrap_or(0.0) as f64 * base) as f32;
        }
        let happy: f32 = town
            .residents
            .iter()
            .map(|&i| store.state[i as usize][sim_data::dims::state::HAPPINESS])
            .sum();
        s.happiness = happy / town.residents.len().max(1) as f32;
        let year = clock.year() as u32; // the year just finished, counted from 1
        s.capability = products
            .iter()
            .filter(|&&p| {
                let last = town.last_made.get(p).copied().unwrap_or(0);
                last > 0 && last + 5 > year
            })
            .count();
        s.glut_work_days = town.glut_work_days[1];
        s.glut_value = products
            .iter()
            .map(|&p| town.glut_made_last_year.get(p).copied().unwrap_or(0.0) * db.base_price[p])
            .sum();
        s.diversity = products
            .iter()
            .filter(|&&p| town.produced_last_year[p] > 0.0)
            .count();
        s.rca_products = m[ti].iter().filter(|b| **b).count();
        s.eci = eci[ti];
        let mut ideo_sum = [0.0; MIND_DIM - mind::IDEOLOGY_START];
        let mut spec_sum = 0.0;
        let mut top_sum = 0.0;
        let (mut trust_sum, mut ties, mut same_trade) = (0.0, 0u32, 0u32);
        for &i in &town.residents {
            let i = i as usize;
            for (k, v) in ideo_sum.iter_mut().enumerate() {
                *v += store.mind[i][mind::IDEOLOGY_START + k];
            }
            if let Some(g) = store.guild[i] {
                s.guild_members += 1;
                if g.role == crate::store::Role::Master {
                    s.masters += 1;
                }
            }
            if store.equipped[i].is_some() {
                s.tools_in_use += 1;
            }
            if store.age_years(i, dpy) < params.life.adult_age {
                continue;
            }
            s.adults += 1;
            let my_guild = store.guild[i].map(|g| g.domain);
            for tie in &store.ties[i] {
                if tie.value <= 0.0 || tie.other == u32::MAX {
                    continue;
                }
                trust_sum += tie.value;
                ties += 1;
                let theirs = store.guild[tie.other as usize].map(|g| g.domain);
                if my_guild.is_some() && theirs == my_guild {
                    same_trade += 1;
                }
            }
            let profile = db.skill_profile(&store.cap[i]);
            spec_sum += specialization(&profile);
            top_sum += profile.iter().copied().fold(0.0, f32::max);
        }
        let n = s.population.max(1) as f32;
        s.trust = trust_sum / s.adults.max(1) as f32;
        s.trade_ties = same_trade as f32 / ties.max(1) as f32;
        s.treasury = town.treasury.coins();
        s.money = crate::world::money_supply(&store, &towns, ti);
        s.coin_value = town.coin_value;
        s.public_trust = town.finance.trust;
        s.bond_debt = town.finance.debt();
        s.companies = town.finance.companies.len();
        s.era = town_era(&db, &town.produced_last_year);
        {
            use crate::ledger::Group;
            let l = &town.ledger;
            s.issued = l.last_year_group(Group::Issued);
            s.taxed = l.last_year_group(Group::Taxed);
            s.spent = l.last_year_group(Group::Spent);
            s.external_in = l.last_year_group(Group::ExternalIn);
            s.external_out = l.last_year_group(Group::ExternalOut);
            s.minted = l.last_year_group(Group::Minted);
        }
        s.buildings = town.buildings.len();
        s.soldiers = town.squad.len();
        s.walls = town.walls.standing();
        s.war = town.war;
        s.moves = town.moves;
        s.ruler = town.ruler;
        s.starving =
            town.starving as f32 / (s.population.max(1) * clock.months_per_year as usize) as f32;
        for (k, v) in town.price_vol.iter().enumerate().take(3) {
            s.price_vol[k] = (v.mean(), v.p95());
        }
        s.cpi = indices[ti];
        s.firm_cash = town.firms.iter().map(|f| f.cash.coins()).sum();
        s.firm_flows = crate::firms::last_year_totals(&town.firms);
        s.loans_outstanding = crate::firms::outstanding(&town.firms);
        s.loan_defaults = town.loan_defaults;
        s.trade_credit = town.firms.iter().map(|f| f.owed()).sum();
        s.credit_defaults = town.credit_defaults;
        s.debt_owed = town.debts.iter().sum();
        s.debt_lent = towns.0.iter().filter_map(|o| o.debts.get(ti)).sum();
        s.purchasing_power = 100.0 / indices[ti].fisher.max(1e-6);
        s.real_exchange_rate =
            crate::price_index::real_exchange_rate(&year_prices[ti].price, &world_p, &world_q);
        // The treasury, residents' purses and other towns' coin it holds (at
        // face value, as the world's total counts it).
        let money = town.treasury.coins()
            + town
                .residents
                .iter()
                .map(|&i| store.wealth[i as usize].coins())
                .sum::<f32>()
            + town.foreign.iter().map(|c| c.coins()).sum::<f32>()
            + town.metal.coins()
            // Its coin its mercenaries hold (war_finance.rs).
            + town.finance.purse.coins();
        s.money_stock = money;
        // With no money (residents in debt for tools), velocity is undefined: 0.
        let per_money = |x: f32| if money > 1.0 { x / money } else { 0.0 };
        s.velocity = per_money(town.ledger.last_year_group(crate::ledger::Group::Spent));
        s.minted_share = per_money(town.ledger.last_year_group(crate::ledger::Group::Minted));
        let e = empire[root(ti)];
        s.empire_cpi = if e.1 > 0.0 {
            (e.0 / e.1) as f32
        } else {
            indices[ti].fisher
        };
        s.mean_wealth = town
            .residents
            .iter()
            .map(|&i| store.wealth[i as usize].coins())
            .sum::<f32>()
            / n;
        s.ideology = ideo_sum.map(|v| v / n);
        let mut spread = 0.0;
        for &i in &town.residents {
            for k in 0..s.ideology.len() {
                spread +=
                    (store.mind[i as usize][mind::IDEOLOGY_START + k] - s.ideology[k]).powi(2);
            }
        }
        s.ideology_spread = (spread / n).sqrt();
        s.specialization = spec_sum / s.adults.max(1) as f32;
        s.mean_top_skill = top_sum / s.adults.max(1) as f32;
        let carried = town.squad.iter().filter_map(|&s| store.weapon[s as usize]);
        for e in town.armory.iter().copied().chain(carried) {
            if let Ok(p) = weapons.get(e) {
                for (lvl, id) in sword_ids.iter().enumerate() {
                    if *id == Some(p.def) {
                        s.swords[lvl] += 1;
                    }
                }
            }
        }
        use crate::goods::Slot;
        let st: &AgentStore = &store;
        let worn = town.squad.iter().flat_map(|&i| {
            [Slot::Armour, Slot::Shield]
                .into_iter()
                .filter_map(move |slot| crate::goods::gear(st, i as usize, slot))
        });
        for e in town.armory.iter().copied().chain(worn) {
            if let Ok(p) = weapons.get(e) {
                let def = &db.content.products[p.def as usize];
                if matches!(Slot::of(def), Some(Slot::Armour | Slot::Shield)) {
                    s.armour += 1;
                }
            }
        }
        ys.population += s.population;
        ys.towns.push(s);
    }
    ys.total_money = crate::world::total_money(&store, &towns);
    metrics.years.push(ys);
    for t in towns.0.iter_mut() {
        t.war = Default::default();
        t.moves = Default::default();
        t.starving = 0;
        t.price_vol.clear();
        t.index_year.consumed.clear();
        t.index_year.inputs.clear();
        t.index_year.price_sum.clear();
        t.index_year.price_days = 0;
        t.index_year.worker_days = 0.0;
        t.loan_defaults = 0.0;
        t.credit_defaults = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specialization_bounds() {
        assert!(specialization(&[1.0, 1.0, 1.0, 1.0]) < 1e-5);
        assert!((specialization(&[1.0, 0.0, 0.0, 0.0]) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn diverse_town_with_rare_products_ranks_highest() {
        // Town 0 makes everything, town 1 only common goods.
        let x = vec![
            vec![10.0, 10.0, 10.0, 10.0],
            vec![30.0, 0.0, 0.0, 0.0],
            vec![10.0, 20.0, 0.0, 0.0],
        ];
        let (_, eci) = economic_complexity(&x);
        assert!(eci[0] > eci[1]);
    }
}
