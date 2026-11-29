//! Global simulation resources and world setup from a scenario.

use crate::components::*;
use crate::config::{ModelParams, Scenario};
use crate::db::Db;
use crate::models::Models;
use crate::store::{AgentStore, NewAgent};
use bevy_ecs::prelude::*;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_data::dims::*;
use sim_data::Category;

/// Active model parameters.
#[derive(Resource, Clone)]
pub struct Params(pub ModelParams);

impl std::ops::Deref for Params {
    type Target = ModelParams;
    fn deref(&self) -> &ModelParams {
        &self.0
    }
}

impl Params {
    pub fn mastery(&self) -> f32 {
        match self.learning {
            crate::config::LearningParams::Diminishing { mastery, .. } => mastery,
        }
    }
}

/// The scenario the world was set up from (kept for saving).
#[derive(Resource, Debug, Clone)]
pub struct ScenarioSpec(pub Scenario);

/// The town the scenario hands to the player, if any.
pub fn player_town(scenario: &Scenario) -> crate::policy::PlayerTown {
    crate::policy::PlayerTown(scenario.player.as_ref().map(|name| {
        scenario
            .towns
            .iter()
            .position(|t| &t.name == name)
            .unwrap_or_else(|| panic!("scenario: player town `{name}` is not a town"))
            as u16
    }))
}

/// Simulation clock. A year is `months_per_year` simulated days, one per
/// month, each standing for `days_per_month` days (see [`crate::calendar`]).
/// Each simulated day is cut into `steps_per_day` economy steps; `tick`
/// counts simulated days (months) and `step` is the step within the day.
/// Every step runs the whole economy. See `env` for hours, seasons and weather.
#[derive(Resource, Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct SimClock {
    /// Simulated days started so far (day 1 is the first day the economy runs).
    pub tick: u64,
    /// Simulated days (months) in a year.
    pub months_per_year: u32,
    /// Days each simulated day stands for.
    pub days_per_month: u32,
    /// Economy steps in a simulated day.
    pub steps_per_day: u32,
    /// Step within the current day, 0 .. steps_per_day. Before the first day
    /// it is the last step of day 0, so the first step starts day 1.
    pub step: u32,
}

impl SimClock {
    pub fn new(time: &crate::env::TimeParams) -> Self {
        let spd = time.steps_per_day.max(1);
        SimClock {
            tick: 0,
            months_per_year: time.months_per_year.max(1),
            days_per_month: time.days_per_month.max(1),
            steps_per_day: spd,
            step: spd - 1,
        }
    }
    /// Simulated days started so far (the same as `tick`).
    pub fn day(&self) -> u64 {
        self.tick
    }
    /// Steps run so far, counting the current one: a number for each step,
    /// for random streams and for timers counted in steps.
    pub fn steps(&self) -> u64 {
        self.tick.saturating_sub(1) * self.steps_per_day.max(1) as u64 + self.step as u64 + 1
    }
    /// Hour at the middle of the current step, 0 .. 24.
    pub fn hour(&self) -> f32 {
        crate::env::hour(self)
    }
    /// The calendar this clock runs on: how long a step is.
    pub fn calendar(&self) -> crate::calendar::Calendar {
        crate::calendar::Calendar::of(
            self.days_per_month,
            self.months_per_year,
            self.steps_per_day,
        )
    }
    /// Whether this step is the first of its simulated day (the month's
    /// things happen then).
    pub fn day_start(&self) -> bool {
        self.step == 0
    }
    /// Whether this is the first step of a simulated day whose number is a
    /// multiple of `months`: the step that events counted in months happen on.
    /// Never for `months == 0`.
    pub fn every_months(&self, months: u32) -> bool {
        months > 0 && self.day_start() && self.tick.is_multiple_of(months as u64)
    }
    /// The day of time step `step` of the simulated day falls in: the day is
    /// cut into `days_per_month` equal stretches of hours, whatever the
    /// step, so a day of time is the same span of game time at any step size.
    fn day_of_time_at(&self, step: u32) -> u64 {
        step as u64 * self.days_per_month.max(1) as u64 / self.steps_per_day.max(1) as u64
    }
    /// The first step of the day of time `d` (or `steps_per_day` past the last).
    fn first_step_of(&self, d: u64) -> u32 {
        let (dpm, spd) = (
            self.days_per_month.max(1) as u64,
            self.steps_per_day.max(1) as u64,
        );
        (d * spd).div_ceil(dpm).min(spd) as u32
    }
    /// Steps in the day of time this step is in (at least one): the pace of
    /// the slow processes (wear, fuel, body, forgetting, ties fading), which
    /// run once a day as they did when a step was a day.
    pub fn steps_per_day_of_time(&self) -> u32 {
        let d = self.day_of_time_at(self.step);
        (self.first_step_of(d + 1) - self.first_step_of(d)).max(1)
    }
    /// On the first step of each day of time, the calendar of that day (its
    /// steps taken together); `None` on the other steps.
    pub fn day_of_time(&self) -> Option<crate::calendar::Calendar> {
        self.work_day_start()
            .then(|| self.calendar().every(self.steps_per_day_of_time()))
    }
    /// Whether this step starts a day of time within the simulated day.
    /// People choose their work then, once a day of time, as when a step was
    /// a day.
    pub fn work_day_start(&self) -> bool {
        self.step == 0 || self.day_of_time_at(self.step) != self.day_of_time_at(self.step - 1)
    }
    /// Whether this step ends a day of time (the teams break up after it).
    pub fn work_day_end(&self) -> bool {
        self.day_done() || self.day_of_time_at(self.step + 1) != self.day_of_time_at(self.step)
    }
    /// Whether this step is the last of its day (a whole day has run).
    pub fn day_done(&self) -> bool {
        self.step + 1 >= self.steps_per_day.max(1)
    }
    pub fn year(&self) -> u64 {
        self.tick / self.months_per_year.max(1) as u64
    }
    /// Simulated day of the year, which is its month: 0 .. months_per_year.
    pub fn day_of_year(&self) -> u32 {
        (self.tick % self.months_per_year.max(1) as u64) as u32
    }
}

/// World seed. Each system derives its own stream per step, so results do not
/// depend on system scheduling.
#[derive(Resource, Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct SimSeed(pub u64);

/// A tiny counter-based generator (SplitMix64) for per-agent streams in parallel
/// loops: seeding costs a few multiplications, unlike a ChaCha key setup, and the
/// numbers depend only on seed, tick, stream and agent, never on thread timing.
#[derive(Debug, Clone)]
pub struct AgentRng(u64);

impl rand::RngCore for AgentRng {
    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn fill_bytes(&mut self, dst: &mut [u8]) {
        for chunk in dst.chunks_mut(8) {
            let v = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
    }
}

impl SimSeed {
    /// Agent `i`'s own stream of `stream` for this tick.
    pub fn agent_rng(&self, tick: u64, stream: u64, i: usize) -> AgentRng {
        let mut s = self.0 ^ 0xA076_1D64_78BD_642F;
        s = s.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(tick);
        s = s.wrapping_mul(0xBF58_476D_1CE4_E5B9).wrapping_add(stream);
        s = s.wrapping_mul(0x94D0_49BB_1331_11EB).wrapping_add(i as u64);
        let mut r = AgentRng(s);
        // Mix the seed once so neighbouring agents' streams decorrelate.
        let _ = rand::RngCore::next_u64(&mut r);
        r
    }

    pub fn rng(&self, tick: u64, stream: u64) -> ChaCha8Rng {
        let mut s = self.0 ^ 0x5DEE_CE66_D1CE_4E5B;
        s = s.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(tick);
        s = s.wrapping_mul(0xBF58_476D_1CE4_E5B9).wrapping_add(stream);
        ChaCha8Rng::seed_from_u64(s)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Town {
    pub name: String,
    pub pos: (f32, f32),
    pub org: Entity,
    pub stock: Vec<f32>,
    pub quality: Vec<f32>,
    pub price: Vec<f32>,
    /// In the town's own coin (each town issues its own: `coin_value`).
    pub treasury: crate::coin::Coin,
    /// What one of this town's coins is worth in the common unit that coins
    /// are exchanged by (1 at the start).
    #[serde(default = "one")]
    pub coin_value: f32,
    /// Other towns' coin this town holds, by issuing town: paid to it in
    /// trade, and spendable only on that town's goods or exchanged.
    #[serde(default)]
    pub foreign: Vec<crate::coin::Coin>,
    /// Metal coin the town's mints struck (silver, copper or iron), worth its
    /// face value in the common unit everywhere: what a town that issues its
    /// own coin pays abroad with before its own.
    #[serde(default)]
    pub metal: crate::coin::Coin,
    /// Each food's share of what the town has eaten (food value), refreshed
    /// once a day: how the market splits its days of food among the foods.
    #[serde(default)]
    pub food_share: Vec<f32>,
    /// Houses the town has, by product (only house products count).
    #[serde(default)]
    pub houses: Vec<u32>,
    /// The wall round the town, once it has laid one out (`walls.rs`).
    pub walls: crate::walls::TownWalls,
    /// All the coin this town's mints have struck, to the unit.
    #[serde(default)]
    pub minted: crate::coin::Coin,
    /// (building product def, entity, position)
    pub buildings: Vec<(u32, Entity, (f32, f32))>,
    pub nature_sites: Vec<Entity>,
    /// Items stored in the town (tools and weapons).
    pub armory: Vec<Entity>,
    /// Guild organization per skill domain.
    pub guilds: Vec<Entity>,
    pub residents: Vec<u32>,
    pub produced_this_year: Vec<f32>,
    pub produced_last_year: Vec<f32>,
    /// Per good: what the town made this year, and last year (units), while
    /// it already held more than its target stock of the good at its floor
    /// price: made and paid for, but only piling up. A diagnostic (metrics'
    /// `glut`).
    #[serde(default)]
    pub glut_made_this_year: Vec<f32>,
    #[serde(default)]
    pub glut_made_last_year: Vec<f32>,
    /// Worker-days of finished work this year, and the part spent on recipes
    /// whose every output was glutted (over target, at its floor price): labour
    /// that only piles goods up. Diagnostics; `[this year, last year]`.
    #[serde(default)]
    pub work_days: [f32; 2],
    #[serde(default)]
    pub glut_work_days: [f32; 2],
    /// Per recipe: worker-days of finished work this year, and last year. A
    /// diagnostic (metrics' food and farm shares of the work).
    #[serde(default)]
    pub recipe_days_this_year: Vec<f32>,
    #[serde(default)]
    pub recipe_days_last_year: Vec<f32>,
    /// Per good: the last year (counted from 1) the town made any of it; 0 =
    /// never. For capability: what the town can make (see metrics).
    #[serde(default)]
    pub last_made: Vec<u32>,
    /// Share of each building type's slots in use, averaged over about a month
    /// (indexed by product).
    pub building_load: Vec<f32>,
    /// Buildings put up by construction so far.
    pub built: u32,
    /// Plots of land still free to clear or plant, and plots opened so far.
    pub free_land: u32,
    pub cleared: u32,
    /// The town's squad organization and its soldiers (store indices).
    pub squad_org: Entity,
    pub squad: Vec<u32>,
    pub raid: Option<Raid>,
    /// No new raid before this tick.
    pub raid_ready: u64,
    /// The largest army among the towns a road leads to (soldiers), recounted
    /// at each muster; kit is kept to match it (`military::kit_reserve`).
    #[serde(default)]
    pub threat: f32,
    /// Food stock yesterday and its daily change, averaged over about two months.
    pub food_last: f32,
    pub food_trend: f32,
    /// Person-days spent starving since the last yearly report.
    pub starving: u32,
    /// Person-days spent cold (less than half the heat needed) since the start
    /// (with the needs ladder).
    #[serde(default)]
    pub cold_days: u32,
    pub war: WarCounters,
    /// The town this one was conquered by and pays tribute to, if any.
    pub ruler: Option<u16>,
    /// People who moved in or out since the last yearly report.
    pub moves: MoveCounters,
    /// Levers the town's government has set (see `policy.rs`).
    pub policy: crate::policy::Policy,
    /// What a worker-day at each recipe has paid here lately (public knowledge; a
    /// moving average of realised pay, failures included).
    #[serde(default)]
    pub pay_rate: Vec<f32>,
    /// Runs under way per recipe when the teams broke up at the end of the
    /// last working day (inputs already in): the next team on that recipe
    /// carries them on, so work longer than a day is not lost.
    #[serde(default)]
    pub wip: Vec<f32>,
    /// Each good's current price cap, as a factor of its base price (see
    /// `market.scarcity_cap`). Empty: `max_price_factor` for all.
    #[serde(default)]
    pub price_cap: Vec<f32>,
    /// Inputs the town's trades took today, and their daily average over about a
    /// month, by product (see `market.pricing`).
    #[serde(default)]
    pub input_today: Vec<f32>,
    #[serde(default)]
    pub input_use: Vec<f32>,
    /// Smoothed price pressure per product (for `pricing::Inertia::Smoothed`).
    #[serde(default)]
    pub pressure: Vec<f32>,
    /// Daily price changes this year, per price class (essential, commodity,
    /// labour); see `pricing::Volatility`.
    #[serde(default)]
    pub price_vol: Vec<crate::pricing::Volatility>,
    /// This year so far, for the price indices (see `price_index`).
    #[serde(default)]
    pub index_year: IndexYear,
    /// The town's workshops as firms, one per `Db::firm_keys` (see `firms`; only
    /// active with `market.firms: Workshops`).
    #[serde(default)]
    pub firms: Vec<crate::firms::Firm>,
    /// Loan principal written off this year (firms that closed owing it).
    #[serde(default)]
    pub loan_defaults: f32,
    /// Household goods bought today, and their daily average over about a month.
    /// Trade credit written off this year (firms that closed owing it).
    #[serde(default)]
    pub credit_defaults: f32,
    /// The town's money stock (treasury, residents, firms) per resident,
    /// yesterday (for `market.mint_money_per_capita`).
    #[serde(default)]
    pub money_per_capita: f32,
    /// What this town owes each other town for food imported on credit.
    #[serde(default)]
    pub debts: Vec<f32>,
    #[serde(default)]
    pub goods_today: Vec<f32>,
    #[serde(default)]
    pub goods_use: Vec<f32>,
    /// Market factor on the base wage share, per recipe (see `decision::wages`).
    #[serde(default)]
    pub wage_factor: Vec<f32>,
    /// Share of each job's places offered to apprentices (see `decision::matching`).
    #[serde(default)]
    pub apprentice_share: Vec<f32>,
    /// Places each trade (domain) left unfilled at the day's choices, averaged
    /// over about a month: a trade that is recruiting.
    #[serde(default)]
    pub vacancies: Vec<f32>,
    /// Adults each trade may still take in from other trades (banked).
    #[serde(default)]
    pub intake: Vec<f32>,
    /// Daily rent each adult resident pays (see `decision::crowding`).
    #[serde(default)]
    pub rent: f32,
    /// The town's culture, one value per ideological axis; follows its residents
    /// slowly (see `decision::culture`). Empty until first set.
    #[serde(default)]
    pub culture: Vec<f32>,
    /// Goods delivered for government orders since the start, by product.
    #[serde(default)]
    pub procured: Vec<f32>,
    /// Food kept out of the market by the town (`granary.rs`), by product.
    #[serde(default)]
    pub granary: Vec<f32>,
    /// Today's share of each stockpile target that applies (`granary.rs`):
    /// below 1 for crops between harvests. Empty: 1 for every good.
    #[serde(default)]
    pub stockpile_scale: Vec<f32>,
    /// What the town makes and uses of each good through the year (`granary.rs`).
    #[serde(default)]
    pub flow_profile: FlowProfile,
    /// Goods made, used and lost in this town since the start (`goods.rs`).
    #[serde(default)]
    pub flows: crate::goods::GoodsFlows,
    /// Payments into and out of the treasury, by kind (see `ledger.rs`).
    #[serde(default)]
    pub ledger: crate::ledger::Ledger,
    /// Mercenaries, war bonds and citizens' trust (`war_finance.rs`).
    #[serde(default)]
    pub finance: crate::war_finance::Finance,
    /// Tribute owed by terms agreed in battle, and the talks' tallies
    /// (`parley.rs`).
    #[serde(default)]
    pub talks: crate::parley::TownTalks,
}

/// A squad on the march: out to `target`, battle on arrival, then home.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Raid {
    pub target: u16,
    pub soldiers: Vec<u32>,
    pub fought: bool,
    /// People taken in battle, marched home with the squad.
    pub captives: Vec<u32>,
    /// Goods carried home (indexed by product).
    pub loot: Vec<f32>,
    /// The squad the soldiers march as (`goods::Squads`).
    #[serde(default)]
    pub squad: Option<u32>,
    /// Share of the road behind it, 0 at home .. 1 at the target.
    #[serde(default)]
    pub progress: f32,
    /// Fought and marching home.
    #[serde(default)]
    pub back: bool,
    /// Sitting down before a walled target (`siege.rs`).
    #[serde(default)]
    pub siege: Option<crate::siege::Siege>,
}

/// A town's tallies for the price indices this year so far (see
/// `price_index`); cleared at each yearly report.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct IndexYear {
    /// What residents consumed and trades used, by product.
    pub consumed: Vec<f32>,
    pub inputs: Vec<f32>,
    /// The sum of daily prices, by product, and the days counted.
    pub price_sum: Vec<f64>,
    pub price_days: u32,
    /// Worker-days paid.
    pub worker_days: f32,
}

/// Per good and month: made minus used per day, learned over the years
/// (`granary.rs`), and the ledger's running net it was last taken from.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FlowProfile {
    /// Indexed by good x 12 + month.
    pub per_month: Vec<f32>,
    pub seen: Vec<f64>,
    pub seen_day: u32,
}

/// Military events since the last yearly report.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct WarCounters {
    pub raids: u32,
    pub raids_won: u32,
    pub raids_lost: u32,
    pub attacked: u32,
    pub defended: u32,
    pub fallen: u32,
    /// People this town carried off, and people carried off from it.
    pub captives_taken: u32,
    pub captives_lost: u32,
    /// Soldiers this town's squads took prisoner in battle (counted in
    /// `captives_taken` too).
    pub prisoners_taken: u32,
    /// Towns this one conquered, and times it was conquered.
    pub conquests: u32,
    pub conquered: u32,
    /// Times this town threw off its ruler.
    pub revolts: u32,
    /// Times its ruler, leading in person, was killed or taken in battle
    /// (`battle::captains`).
    #[serde(default)]
    pub rulers_lost: u32,
    /// Mercenary companies hired (`war_finance.rs`).
    #[serde(default)]
    pub mercs_hired: u32,
    /// Raids of this town's that ended by terms (`parley.rs`).
    #[serde(default)]
    pub terms: u32,
    /// Sieges (`siege.rs`): laid by this town, suffered, given up to (the
    /// town's surrenders), sallies by its garrison, sieges of its allies it
    /// relieved, and siege works it built.
    #[serde(default)]
    pub sieges: u32,
    #[serde(default)]
    pub besieged: u32,
    #[serde(default)]
    pub surrenders: u32,
    #[serde(default)]
    pub sallies: u32,
    #[serde(default)]
    pub reliefs: u32,
    #[serde(default)]
    pub siege_works: u32,
    pub tribute_paid: f32,
    pub tribute_received: f32,
    /// Wall pieces this town put up (new and mended), and what the market
    /// paid for them.
    pub wall_pieces: u32,
    pub wall_spent: f32,
}

/// Migration since the last yearly report.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct MoveCounters {
    pub arrived: u32,
    pub left: u32,
}

impl Town {
    /// People the town's houses hold.
    pub fn house_room(&self, db: &Db) -> u32 {
        self.houses
            .iter()
            .enumerate()
            .filter_map(|(p, &n)| db.house.get(p).copied().flatten().map(|h| n * h.0))
            .sum()
    }

    /// How well the town's houses shelter its people (0..1): residents fill
    /// the best houses first; whoever finds no room has no shelter.
    pub fn shelter(&self, db: &Db) -> f32 {
        let people = self.residents.len() as f32;
        if people <= 0.0 {
            return 1.0;
        }
        let mut kinds: Vec<(f32, f32)> = self
            .houses
            .iter()
            .enumerate()
            .filter_map(|(p, &n)| {
                db.house
                    .get(p)
                    .copied()
                    .flatten()
                    .map(|(room, q)| ((n * room) as f32, q))
            })
            .collect();
        kinds.sort_by(|a, b| b.1.total_cmp(&a.1));
        let (mut left, mut sum) = (people, 0.0f32);
        for (room, q) in kinds {
            let n = room.min(left);
            sum += n * q;
            left -= n;
            if left <= 0.0 {
                break;
            }
        }
        sum / people
    }

    /// How much of town `issuer`'s coin this town holds.
    pub fn holds(&self, issuer: usize) -> crate::coin::Coin {
        self.foreign.get(issuer).copied().unwrap_or_default()
    }

    /// Adds `amount` of town `issuer`'s coin to what this town holds
    /// (negative: takes it away).
    pub fn hold(&mut self, issuer: usize, amount: crate::coin::Coin) {
        if self.foreign.len() <= issuer {
            self.foreign.resize(issuer + 1, crate::coin::Coin::ZERO);
        }
        self.foreign[issuer] += amount;
    }

    /// Open government orders that take food, or what food is made from (grain,
    /// flour, wood for the ovens), while the town holds less food per resident
    /// than its market aims for. Orders are never capped; this is the warning.
    pub fn orders_eating_food(&self, db: &Db, params: &crate::config::ModelParams) -> Vec<u32> {
        let per_capita = self.food_stock(db) / self.residents.len().max(1) as f32;
        if per_capita >= crate::systems::decide::market_food_target(db, self, params) {
            return Vec::new();
        }
        let feeds = |p: usize| {
            db.is_food[p]
                || (0..db.recipes.len()).any(|r| {
                    crate::systems::decide::makes_food(db, r)
                        && db.recipes[r].inputs.iter().any(|i| i.0 as usize == p)
                })
        };
        self.policy
            .procurement
            .iter()
            .filter(|o| o.1 > 0.0 && feeds(o.0 as usize))
            .map(|o| o.0)
            .collect()
    }

    /// The stockpile target for good `p` today: the ruler's amount, scaled by
    /// the season (`granary.rs`).
    pub fn stockpile_target(&self, p: usize) -> f32 {
        self.policy.stockpiled(p) * self.stockpile_scale.get(p).copied().unwrap_or(1.0)
    }

    pub fn food_stock(&self, db: &Db) -> f32 {
        db.foods
            .iter()
            .map(|(p, f)| self.stock[*p as usize] * f)
            .sum()
    }

    /// Unsold stock of good `p` held by the town's firms.
    pub fn firm_stock(&self, p: usize) -> f32 {
        self.firms
            .iter()
            .map(|f| f.stock.get(p).copied().unwrap_or(0.0))
            .sum()
    }

    pub fn building_count(&self, def: u32) -> usize {
        self.buildings.iter().filter(|b| b.0 == def).count()
    }

    /// Where the next constructed building goes: rings outside the starting ones.
    pub fn next_building_pos(&self) -> (f32, f32) {
        self.building_pos(self.built)
    }

    /// Where the town's building number `n` goes (a ring of eight around
    /// the centre, then the next ring further out).
    pub fn building_pos(&self, n: u32) -> (f32, f32) {
        let ring = (n / 8) as f32;
        let a = (n % 8) as f32 / 8.0 * std::f32::consts::TAU + 0.39 * (ring + 1.0);
        let r = 105.0 + 30.0 * ring;
        (self.pos.0 + r * a.cos(), self.pos.1 + r * a.sin())
    }

    /// What the treasury can pay its own people and its own market today:
    /// everything if the town issues its coin (`market.treasury`), else what
    /// it holds.
    pub fn spendable(&self, mp: &crate::config::MarketParams) -> f32 {
        match mp.treasury {
            crate::config::Treasury::Issues => f32::INFINITY,
            crate::config::Treasury::Holds => self.treasury.coins().max(0.0),
        }
    }

    /// Whether the town wants new coin: by policy, or on automatic while its
    /// treasury holds less than `mint_below_per_capita` per resident.
    pub fn mint_wanted(&self, mp: &crate::config::MarketParams) -> bool {
        match self.policy.minting {
            crate::policy::Minting::On => true,
            crate::policy::Minting::Off => false,
            crate::policy::Minting::Auto if mp.treasury == crate::config::Treasury::Issues => {
                // A town that issues its own coin wants metal to pay abroad with.
                let n = self.residents.len().max(1) as f32;
                self.metal.coins() < mp.mint_below_per_capita * n
            }
            crate::policy::Minting::Auto => {
                let n = self.residents.len().max(1) as f32;
                self.treasury.coins() < mp.mint_below_per_capita * n
                    || (mp.mint_money_per_capita > 0.0
                        && self.money_per_capita < mp.mint_money_per_capita)
            }
        }
    }

    pub fn building(&self, def: u32) -> Option<(Entity, (f32, f32))> {
        self.buildings
            .iter()
            .find(|b| b.0 == def)
            .map(|b| (b.1, b.2))
    }
}

#[derive(Resource, Default)]
pub struct Towns(pub Vec<Town>);

/// All money in the world: agents' wealth plus town treasuries. Every transfer
/// moves money between these, so this stays constant over a run.
pub fn total_money(store: &AgentStore, towns: &Towns) -> f64 {
    total_coin(store, towns).coins_f64()
}

/// All the money there is, to the unit: what living people hold, the
/// treasuries and the firms' cash.
pub fn total_coin(store: &AgentStore, towns: &Towns) -> crate::coin::Coin {
    let agents: crate::coin::Coin = (0..store.len())
        .filter(|&i| store.alive[i])
        .map(|i| store.wealth[i])
        .sum();
    let towns: crate::coin::Coin = towns
        .0
        .iter()
        .map(|t| {
            t.treasury
                + t.firms.iter().map(|f| f.cash).sum::<crate::coin::Coin>()
                + t.foreign.iter().copied().sum::<crate::coin::Coin>()
                + t.metal
                + t.finance.purse
        })
        .sum();
    agents + towns
}

/// Town `t`'s own coin in circulation: what its residents and firms hold,
/// and what other towns hold of it.
pub fn money_supply(store: &AgentStore, towns: &Towns, t: usize) -> f32 {
    let town = &towns.0[t];
    let home: crate::coin::Coin = town
        .residents
        .iter()
        .map(|&i| store.wealth[i as usize])
        .sum::<crate::coin::Coin>()
        + town.firms.iter().map(|f| f.cash).sum::<crate::coin::Coin>();
    let abroad: crate::coin::Coin = towns
        .0
        .iter()
        .enumerate()
        .filter(|&(o, _)| o != t)
        .map(|(_, o)| o.holds(t))
        .sum::<crate::coin::Coin>()
        + town.finance.purse;
    (home + abroad).coins()
}

/// Choices made in the decide step, consumed by assign.
#[derive(Resource, Default, serde::Serialize, serde::Deserialize)]
pub struct Decisions {
    /// (agent, recipe)
    pub jobs: Vec<(u32, u32)>,
    /// Agents who took their job as apprentices (paid `apprentice_wage`).
    #[serde(default)]
    pub apprentices: Vec<u32>,
}

/// One finished work step, consumed by learn and socialize.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkEvent {
    pub recipe: u32,
    pub town: u16,
    pub workers: Vec<u32>,
    pub apprentices: Vec<u32>,
    pub success: bool,
    pub quality: f32,
    /// Days of practice the run gave its team: one per run as it would have
    /// gone day by day (a month of short runs is a month of practice).
    pub days: f32,
}

#[derive(Resource, Default, serde::Serialize, serde::Deserialize)]
pub struct WorkLog {
    pub events: Vec<WorkEvent>,
    pub next_serial: u64,
    /// Lifetime counters.
    pub attempts: u64,
    pub successes: u64,
    /// Completed runs per recipe (all towns), lifetime.
    pub runs: Vec<u64>,
    /// Times each recipe was chosen in the decide step, lifetime.
    pub chosen: Vec<u64>,
}

pub const STARTING_SKILL_NOISE: f32 = 0.12;

/// Build the world: lookup tables, models, towns, buildings, nature and agents.
pub fn setup(world: &mut World, mut db: Db, params: ModelParams, scenario: &Scenario) {
    db.group_firms(params.market.firms.grouping());
    // A world generated from the seed, if the scenario asks for one.
    let resolved = crate::worldgen::resolve(scenario, &db);
    let scenario = &resolved;
    let models = Models::from_params(&params);
    let per_year = params.time.months_per_year.max(1);
    let params_time = params.time.clone();
    let seed = SimSeed(scenario.seed);
    let mut rng = seed.rng(0, 0xC0FFEE);
    let np = db.content.products.len();
    let nr = db.recipes.len();

    let mut store = AgentStore::default();
    let mut towns = Towns::default();

    for (ti, spec) in scenario.towns.iter().enumerate() {
        let t = ti as u16;
        let (tx, ty) = spec.position;
        let org = world
            .spawn((
                Organization {
                    kind: OrgKind::Town,
                    name: spec.name.clone(),
                    domain: None,
                },
                TownId(t),
                Pos { x: tx, y: ty },
            ))
            .id();

        let mut stock = vec![0.0; np];
        for (p, q) in &spec.stock {
            let i = db
                .content
                .product(p)
                .unwrap_or_else(|| panic!("scenario: unknown product `{p}`"));
            stock[i as usize] = *q;
        }
        // A steady-state start: stocks and pipelines as if running.
        let steady = crate::start::market_stock(&db, &params, spec.population as f32);
        for (s, &q) in stock.iter_mut().zip(&steady) {
            *s = s.max(q);
        }
        let flows = crate::goods::GoodsFlows::seeded(&stock);
        // Buildings on a ring around the town center.
        let mut buildings = Vec::new();
        for (bi, b) in spec.buildings.iter().enumerate() {
            let def = db
                .content
                .product(b)
                .unwrap_or_else(|| panic!("scenario: unknown building `{b}`"));
            assert_eq!(
                db.category(def),
                Category::Building,
                "scenario: `{b}` is not a building"
            );
            let a = bi as f32 / spec.buildings.len() as f32 * std::f32::consts::TAU;
            let pos = (tx + 70.0 * a.cos(), ty + 70.0 * a.sin());
            let e = world
                .spawn((
                    Product { def, quality: 0.6 },
                    Structure {
                        footprint: db.content.products[def as usize]
                            .footprint
                            .unwrap_or_default(),
                    },
                    TownId(t),
                    Pos { x: pos.0, y: pos.1 },
                ))
                .id();
            buildings.push((def, e, pos));
        }
        // Nature sites scattered further out.
        let mut nature_sites = Vec::new();
        for (kind, count) in &spec.nature {
            let k = db
                .content
                .nature_kind(kind)
                .unwrap_or_else(|| panic!("scenario: unknown nature `{kind}`"));
            let def = &db.content.nature[k as usize];
            for _ in 0..*count {
                let a = rng.random::<f32>() * std::f32::consts::TAU;
                let r = 140.0 + rng.random::<f32>() * 120.0;
                let e = world
                    .spawn((
                        NaturalResource {
                            kind: k,
                            amount: def.capacity,
                            capacity: def.capacity,
                            regrowth: def.regrowth,
                        },
                        TownId(t),
                        Pos {
                            x: tx + r * a.cos(),
                            y: ty + r * a.sin(),
                        },
                    ))
                    .id();
                nature_sites.push(e);
            }
        }
        let guilds = db
            .content
            .domains
            .iter()
            .enumerate()
            .map(|(d, name)| {
                world
                    .spawn((
                        Organization {
                            kind: OrgKind::Guild,
                            name: format!("{} {} guild", spec.name, name),
                            domain: Some(d as u32),
                        },
                        TownId(t),
                    ))
                    .id()
            })
            .collect();

        towns.0.push(Town {
            name: spec.name.clone(),
            pos: (tx, ty),
            org,
            stock,
            quality: vec![0.5; np],
            price: db.base_price.clone(),
            treasury: crate::coin::Coin::from_coins(params.market.starting_coins),
            minted: crate::coin::Coin::ZERO,
            buildings,
            nature_sites,
            armory: Vec::new(),
            guilds,
            residents: Vec::new(),
            produced_this_year: vec![0.0; np],
            produced_last_year: vec![0.0; np],
            glut_made_this_year: vec![0.0; np],
            glut_made_last_year: vec![0.0; np],
            work_days: [0.0; 2],
            glut_work_days: [0.0; 2],
            recipe_days_this_year: Vec::new(),
            recipe_days_last_year: Vec::new(),
            last_made: vec![0; np],
            building_load: vec![0.0; np],
            built: 0,
            free_land: params.market.free_land,
            cleared: 0,
            squad_org: world
                .spawn((
                    Organization {
                        kind: OrgKind::Squad,
                        name: format!("{} squad", spec.name),
                        domain: None,
                    },
                    TownId(t),
                ))
                .id(),
            squad: Vec::new(),
            raid: None,
            raid_ready: 0,
            threat: 0.0,
            food_last: 0.0,
            food_trend: 0.0,
            starving: 0,
            cold_days: 0,
            war: WarCounters::default(),
            ruler: None,
            moves: MoveCounters::default(),
            policy: crate::policy::Policy {
                doctrine: params.military.doctrine,
                ..crate::policy::Policy::new(db.content.products.len(), db.content.domains.len())
            },
            ledger: crate::ledger::Ledger::new(scenario.towns.len()),
            procured: vec![0.0; db.content.products.len()],
            granary: Vec::new(),
            stockpile_scale: Vec::new(),
            flow_profile: FlowProfile::default(),
            flows,
            pay_rate: vec![0.0; db.recipes.len()],
            wip: vec![0.0; db.recipes.len()],
            price_cap: Vec::new(),
            input_today: Vec::new(),
            input_use: Vec::new(),
            pressure: Vec::new(),
            price_vol: Vec::new(),
            index_year: IndexYear::default(),
            firms: crate::firms::new_firms(&db),
            loan_defaults: 0.0,
            credit_defaults: 0.0,
            money_per_capita: 0.0,
            debts: Vec::new(),
            coin_value: 1.0,
            foreign: Vec::new(),
            houses: Vec::new(),
            walls: Default::default(),
            food_share: Vec::new(),
            metal: crate::coin::Coin::ZERO,
            goods_today: Vec::new(),
            goods_use: Vec::new(),
            wage_factor: vec![1.0; db.recipes.len()],
            apprentice_share: vec![0.0; db.recipes.len()],
            vacancies: vec![0.0; db.domain_dirs.len()],
            intake: vec![0.0; db.domain_dirs.len()],
            rent: 0.0,
            culture: spec.culture.clone().unwrap_or_default(),
            finance: Default::default(),
            talks: Default::default(),
        });

        // Starting trades follow what the town can actually run, with food work weighted
        // up so a new town can feed itself while the labor market finds its balance.
        let runnable: Vec<bool> = db
            .recipes
            .iter()
            .map(|m| {
                let has_building = m.building.is_none_or(|b| {
                    spec.buildings
                        .iter()
                        .any(|n| db.content.product(n) == Some(b))
                });
                let has_nature = m.nature.is_none_or(|k| {
                    spec.nature
                        .iter()
                        .any(|(n, c)| *c > 0 && db.content.nature_kind(n) == Some(k))
                });
                has_building && has_nature
            })
            .collect();
        // Food taken straight from the land (farming, hunting, fishing) shares one
        // weight, the largest such recipe's: where there is game or fish, some of
        // the founders who would have farmed hunt or fish instead.
        let raw_food = |m: &crate::db::RecipeMeta| {
            m.nature.is_some() && m.inputs.is_empty() && m.food_out > 0.0
        };
        let (raw_max, raw_sum) = db
            .recipes
            .iter()
            .zip(&runnable)
            .filter(|(m, &ok)| ok && raw_food(m))
            .fold((0.0f32, 0.0f32), |(mx, sm), (m, _)| {
                (mx.max(m.food_out), sm + m.food_out)
            });
        let trade_weights: Vec<f32> = db
            .recipes
            .iter()
            .zip(&runnable)
            .map(|(m, &ok)| {
                if !ok {
                    0.1
                } else if raw_food(m) {
                    1.0 + params.life.starting_food_bias * m.food_out * raw_max / raw_sum
                } else {
                    1.0 + params.life.starting_food_bias * m.food_out
                }
            })
            .collect();
        let weight_sum: f32 = trade_weights.iter().sum();

        for _ in 0..spec.population {
            let age_years = rng.random_range(0.0..50.0f32);
            let female = rng.random_bool(0.5);
            let potential: PhysVec = std::array::from_fn(|_| rng.random_range(0.35..0.95));
            let temperament: MindVec = std::array::from_fn(|_| rng.random::<f32>());
            let mut mind = temperament;
            // Each town starts with its own cultural center on the ideological axes.
            for (k, m) in mind.iter_mut().enumerate().skip(mind::IDEOLOGY_START) {
                let center = spec
                    .culture
                    .as_ref()
                    .and_then(|c| c.get(k - mind::IDEOLOGY_START).copied())
                    .unwrap_or_else(|| 0.5 + 0.25 * ((ti * 3 + k) as f32 * 1.7).sin());
                *m = (center + rng.random_range(-0.15..0.15f32)).clamp(0.0, 1.0);
            }
            let mut cap = vec![0.0; db.cap_dim];
            for x in cap.iter_mut() {
                *x = rng.random::<f32>() * STARTING_SKILL_NOISE;
            }
            // Adults start with some experience in one family trade.
            let mut family_trade = None;
            if age_years >= params.life.adult_age {
                let mut x = rng.random::<f32>() * weight_sum;
                let mut r = 0;
                while r + 1 < trade_weights.len() && x >= trade_weights[r] {
                    x -= trade_weights[r];
                    r += 1;
                }
                let amount = rng.random_range(0.2..0.6f32) * (age_years / 40.0).min(1.0);
                for (c, s) in cap.iter_mut().zip(db.recipes[r].skill.iter()) {
                    *c += amount * s;
                }
                family_trade = Some(r);
            }
            // What they know (only drawn with knowledge on, so runs without it
            // are unchanged).
            let known = if params.knowledge.enabled && age_years >= params.life.adult_age {
                crate::knowledge::founder(&params.knowledge, &db, family_trade, &runnable, &mut rng)
            } else {
                Vec::new()
            };
            let age_factor = crate::systems::body::age_curve(age_years, &params.physique);
            let phys: PhysVec = std::array::from_fn(|k| {
                potential[k] * age_factor * params.physique.untrained_level.max(0.6)
            });
            let entity = world.spawn_empty().id();
            let target = (
                tx + rng.random_range(-40.0..40.0f32),
                ty + rng.random_range(-40.0..40.0f32),
            );
            let idx = store.push(
                NewAgent {
                    entity,
                    town: t,
                    female,
                    age_months: (age_years * per_year as f32) as u32,
                    cap,
                    mind,
                    phys,
                    potential,
                    temperament,
                    aptitude: rng.random_range(0.6..1.4),
                    parents: None,
                    target,
                    wealth: crate::coin::Coin::from_coins(20.0),
                },
                age_years >= params.life.adult_age,
            );
            if !known.is_empty() {
                store.known.resize(store.len(), Vec::new());
                store.known[idx as usize] = known;
            }
            world.entity_mut(entity).insert((Agent { idx }, TownId(t)));
        }
    }

    for (i, &t) in store.town.iter().enumerate() {
        towns.0[t as usize].residents.push(i as u32);
    }
    crate::start::households(&mut towns, &mut store, &db, &params);
    crate::start::houses(&mut towns, &db);
    // Every job shows what it would pay at the starting prices, so the first
    // day's choices see pay (the rate otherwise starts at nothing and only
    // drifts up after the first day has been chosen, idle, at no pay). With
    // posted pay off (`posted_pay_days` 0) only realised pay shows.
    let posted = params.decision.valuation.posted_pay_days > 0.0;
    for town in towns.0.iter_mut().filter(|_| posted) {
        town.pay_rate = (0..db.recipes.len())
            .map(|r| crate::systems::work::posted_pay(town, &db, &params, r))
            .collect();
    }

    let goal = crate::goal::MatchState::new(scenario.goal.as_ref(), &db, scenario.towns.len())
        .unwrap_or_else(|e| panic!("{e}"));
    world.insert_resource(goal);
    world.insert_resource(store);
    world.insert_resource(towns);
    world.insert_resource(db);
    world.insert_resource(models);
    world.insert_resource(crate::decision::DecisionModels::from_model_params(&params));
    world.insert_resource(Params(params));
    world.insert_resource(crate::terrain::Terrain::build(scenario));
    world.insert_resource(crate::profile::Profile::default());
    world.insert_resource(crate::policy::OrderQueue::default());
    world.insert_resource(player_town(scenario));
    world.insert_resource(ScenarioSpec(scenario.clone()));
    world.insert_resource(crate::governor::Governors::new(scenario.towns.len()));
    world.insert_resource(crate::history::History::default());
    world.insert_resource(SimClock::new(&params_time));
    world.insert_resource(crate::env::Environment::default());
    world.insert_resource(crate::goods::Squads::default());
    world.insert_resource(crate::battle::BattleLog::default());
    world.insert_resource(crate::systems::military::PendingBattle::default());
    world.insert_resource(seed);
    world.insert_resource(Decisions::default());
    world.insert_resource(WorkLog {
        runs: vec![0; nr],
        chosen: vec![0; nr],
        ..Default::default()
    });
    world.insert_resource(crate::metrics::Metrics::default());
}

fn one() -> f32 {
    1.0
}

/// How well a town's people are fed, need by need (0..1): calories (the share
/// not starving), then protein, fat and vitamins (a store half full counts as
/// enough).
/// Food value the town holds in all its stores: the market, the granary,
/// firms' unsold stock and its residents' larders. Fresh food is not kept in
/// the market for long (it rots), so this, not the market alone, is what
/// parents and movers count on.
pub fn food_held(store: &AgentStore, town: &Town, db: &Db) -> f32 {
    let firms: f32 = db
        .foods
        .iter()
        .map(|&(f, v)| town.firm_stock(f as usize) * v)
        .sum();
    let larders: f32 = town
        .residents
        .iter()
        .flat_map(|&i| store.larder[i as usize].iter())
        .map(|&(f, q)| q * db.food_value[f as usize])
        .sum();
    town.food_stock(db) + crate::granary::held(town, db) + firms + larders
}

pub fn town_nutrition(store: &AgentStore, town: &Town) -> [f32; 4] {
    use sim_data::dims::state::HUNGER;
    let n = town.residents.len();
    if n == 0 {
        return [1.0; 4];
    }
    let mut parts = [0.0f32; 4];
    for &r in &town.residents {
        let i = r as usize;
        parts[0] += if store.state[i][HUNGER] <= 1.0 {
            1.0
        } else {
            0.0
        };
        let nu = store.nutrition.get(i).copied().unwrap_or([1.0; 3]);
        for k in 0..3 {
            parts[k + 1] += (nu[k] / 0.5).min(1.0);
        }
    }
    parts.map(|x| x / n as f32)
}

/// One food score (0..1) from the four parts of [`town_nutrition`]: half the
/// weakest, half the mean, so one need going short shows clearly.
pub fn food_score(parts: &[f32; 4]) -> f32 {
    let min = parts.iter().copied().fold(1.0f32, f32::min);
    let mean = parts.iter().sum::<f32>() / 4.0;
    0.5 * min + 0.5 * mean
}
