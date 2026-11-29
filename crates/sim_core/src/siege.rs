//! Sieges through the economy (docs/design/war-ideas.md, idea 5).
//!
//! A raid that reaches a walled town can storm it as before, or sit down
//! before it and starve it out, or turn for home (`Policy::siege`; an AI
//! town, or one left on `auto`, chooses, see [`choose`]).
//!
//! - **The town cut off.** While a siege lasts no caravan goes to or from the
//!   town and it gets no food imports (`market.rs`), and its people work no
//!   field, wood or quarry outside the wall (`work::teams`). It eats what its
//!   market, granary, firms and larders hold, through the usual eating and
//!   nutrition. Its starving share, smoothed over `hunger_days`, is the
//!   siege's hunger.
//! - **Its coin.** A hungry town's coin aims lower (`coin_hunger` at full
//!   hunger, `market::exchange_rates`), and its citizens' trust in their
//!   rulers ebbs (`trust_hunger` a day at full hunger, `war_finance.rs`),
//!   which lowers the coin further.
//! - **Surrender.** At `surrender_at` hunger the town gives up: it is
//!   conquered, plundered and pays tribute as if stormed, with nobody
//!   fallen.
//! - **The camp's upkeep.** Each day the besiegers eat from their packs,
//!   which their home town tops up from its granary and market (the supply
//!   train); each is paid `camp_pay` of a soldier's pay on top. A camp whose
//!   packs run dry goes home.
//! - **Siege works** (`works`), from the home town's building materials, one
//!   at a time, each taking `days` of the camp's work once its materials are
//!   there: a camp (the camp pay falls by `camp_saves`), a ram (batters the
//!   wall, `ram_batter` hit points a day off the weakest standing piece, so a
//!   breach opens: a palisade gate in days, a stone wall in months; the town
//!   mends it as any damage) and
//!   ladders (a storm meets `ladders_cut` less of the wall's cover and higher
//!   ground).
//! - **Sally and relief.** The garrison sallies when its soldiers at home are
//!   `sally_ratio` of the besiegers, or when hunger passes `sally_hunger`; an
//!   allied army (the town's ruler, its tributaries, or a town of the same
//!   ruler) with `relief_ratio` of the besiegers at home marches to relieve it,
//!   arriving after the road's days. Either fights the besiegers on the open
//!   field outside the wall; if the besiegers lose, the siege is lifted.
//! - **Storm.** An AI siege storms once the ram has opened a breach (or the
//!   wall is down below `min_wall` of its ring), unless the town's food runs
//!   out within `starve_soon` days; or once the siege has lasted `max_days`
//!   (and goes home instead if the town is stronger than it is).
//!
//! All rates are per day, scaled by the calendar.

use crate::db::Db;
use crate::store::AgentStore;
use crate::world::{Town, Towns};
use serde::{Deserialize, Serialize};
use sim_data::dims::state;

/// What a town does with a walled town its raid reaches (`siege` order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stance {
    /// Choose each time (the AI towns).
    #[default]
    Auto,
    /// Sit down before it and starve it out.
    Starve,
    /// Storm it at once (and a siege under way storms now).
    Storm,
    /// Turn for home (and a siege under way is lifted).
    Leave,
}

impl Stance {
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Auto, Self::Starve, Self::Storm, Self::Leave]
            .into_iter()
            .find(|s| s.word().eq_ignore_ascii_case(word))
    }

    /// The next stance, as the panels' button steps through them.
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Starve,
            Self::Starve => Self::Storm,
            Self::Storm => Self::Leave,
            Self::Leave => Self::Auto,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Starve => "starve",
            Self::Storm => "storm",
            Self::Leave => "leave",
        }
    }
}

/// A siege work: what it is made of and how long the camp takes over it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WorkDef {
    pub name: String,
    /// Building materials, by product id, and how many.
    pub materials: Vec<(String, f32)>,
    /// Days of the camp's work once its materials are there.
    pub days: f32,
}

/// `siege` in models.ron.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SiegeParams {
    /// Siege works in the order a camp builds them: the camp, the ram,
    /// the ladders.
    pub camp: WorkDef,
    pub ram: WorkDef,
    pub ladders: WorkDef,
    /// Starving share of a town, smoothed over these days, is its hunger.
    pub hunger_days: f32,
    /// A town gives up at this hunger.
    pub surrender_at: f32,
    /// Its coin aims this share lower at full hunger.
    pub coin_hunger: f32,
    /// Trust lost a day at full hunger.
    pub trust_hunger: f32,
    /// Each besieger's pay a day on top of a soldier's, as a share of it.
    pub camp_pay: f32,
    /// The share of the camp pay a built camp saves.
    pub camp_saves: f32,
    /// Hit points a ram batters off a piece a day.
    pub ram_batter: f32,
    /// Ladders take this share off the wall's cover and higher ground.
    pub ladders_cut: f32,
    /// The garrison sallies with soldiers at home this many times the
    /// besiegers', or once hunger passes `sally_hunger`.
    pub sally_ratio: f32,
    pub sally_hunger: f32,
    /// An ally relieves the town with soldiers at home this many times the
    /// besiegers'.
    pub relief_ratio: f32,
    /// Besiegers storm (or, weaker than the town, go home) after this many
    /// days.
    pub max_days: f32,
    /// A wall is worth besieging with this share of its ring standing.
    pub min_wall: f32,
    /// Days of food the supply train keeps in the camp's packs.
    pub supply_days: f32,
    /// An AI raid goes home from a walled town it cannot starve when its
    /// strength is below this share of the town's.
    pub leave_below: f32,
    /// An AI town besieges a walled town whose food lasts at most this many
    /// days and that its own stores could feed the camp for; otherwise it
    /// storms.
    pub starve_within: f32,
    /// An AI siege storms a breach unless the town's food runs out within
    /// this many days: then it waits for the surrender.
    pub starve_soon: f32,
}

impl Default for SiegeParams {
    fn default() -> Self {
        let work = |name: &str, materials: &[(&str, f32)], days: f32| WorkDef {
            name: name.into(),
            materials: materials.iter().map(|&(p, q)| (p.into(), q)).collect(),
            days,
        };
        Self {
            camp: work("camp", &[("wood", 20.0), ("thatch", 10.0)], 2.0),
            ram: work("ram", &[("beam", 6.0), ("wood", 10.0)], 4.0),
            ladders: work("ladders", &[("wood", 15.0)], 2.0),
            hunger_days: 3.0,
            surrender_at: 0.3,
            coin_hunger: 0.5,
            trust_hunger: 0.02,
            camp_pay: 0.5,
            camp_saves: 0.5,
            ram_batter: 25.0,
            ladders_cut: 0.5,
            sally_ratio: 1.2,
            sally_hunger: 0.15,
            relief_ratio: 1.0,
            max_days: 150.0,
            min_wall: 0.75,
            supply_days: 15.0,
            leave_below: 0.8,
            starve_within: 120.0,
            starve_soon: 20.0,
        }
    }
}

/// A raid's siege of its target.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Siege {
    /// Days it has lasted.
    pub days: f32,
    /// The town's hunger: its starving share, smoothed.
    pub hunger: f32,
    /// Works finished: camp, ram, ladders.
    pub camp: bool,
    pub ram: bool,
    pub ladders: bool,
    /// Days of work on the work under way, with its materials in.
    pub work: f32,
    pub stocked: bool,
    /// An ally's army on the road to relieve the town: its town and the
    /// days left until it arrives.
    pub relief: Option<(u16, f32)>,
    /// An ally has come (once a siege), and the garrison has sallied (once,
    /// unless ordered again).
    pub relieved: bool,
    pub sallied: bool,
}

impl Siege {
    /// The work under way, if any.
    pub fn next_work<'a>(&self, sp: &'a SiegeParams) -> Option<(usize, &'a WorkDef)> {
        [
            (!self.camp, &sp.camp),
            (!self.ram, &sp.ram),
            (!self.ladders, &sp.ladders),
        ]
        .into_iter()
        .enumerate()
        .find(|(_, (todo, _))| *todo)
        .map(|(k, (_, w))| (k, w))
    }

    /// "12 days, hunger 8%; camp, ram; ladders 1/2 days".
    pub fn words(&self, sp: &SiegeParams) -> String {
        let built: Vec<&str> = [
            (self.camp, sp.camp.name.as_str()),
            (self.ram, sp.ram.name.as_str()),
            (self.ladders, sp.ladders.name.as_str()),
        ]
        .into_iter()
        .filter(|w| w.0)
        .map(|w| w.1)
        .collect();
        let mut s = format!("{:.0} days, hunger {:.0}%", self.days, self.hunger * 100.0);
        if !built.is_empty() {
            s += &format!("; {}", built.join(", "));
        }
        if let Some((_, w)) = self.next_work(sp) {
            if self.stocked {
                s += &format!("; {} {:.0}/{:.0} days", w.name, self.work, w.days);
            } else {
                s += &format!("; {} wants materials", w.name);
            }
        }
        s
    }
}

/// The town besieging town `d`, and its siege, if any.
pub fn besieger(towns: &Towns, d: usize) -> Option<(usize, &Siege)> {
    towns.0.iter().enumerate().find_map(|(t, town)| {
        let r = town.raid.as_ref()?;
        (r.target as usize == d).then_some(())?;
        r.siege.as_ref().map(|s| (t, s))
    })
}

/// Whether each town is under siege.
pub fn besieged(towns: &Towns) -> Vec<bool> {
    let mut out = vec![false; towns.0.len()];
    for town in &towns.0 {
        if let Some(r) = town.raid.as_ref().filter(|r| r.siege.is_some()) {
            if let Some(b) = out.get_mut(r.target as usize) {
                *b = true;
            }
        }
    }
    out
}

/// Town `d`'s hunger under siege (0 when not besieged).
pub fn hunger(towns: &Towns, d: usize) -> f32 {
    besieger(towns, d).map_or(0.0, |(_, s)| s.hunger)
}

/// What a besieged town's coin aims at, as a share of where it would.
pub fn coin_factor(towns: &Towns, d: usize, sp: &SiegeParams) -> f32 {
    (1.0 - sp.coin_hunger * hunger(towns, d)).clamp(0.05, 1.0)
}

/// Food value town `town` holds: its market, granary, firms and its
/// people's larders.
pub fn food_held(town: &Town, store: &AgentStore, db: &Db) -> f32 {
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

/// Days town `town`'s food would feed its people.
pub fn food_days(town: &Town, store: &AgentStore, db: &Db, hunger_per_day: f32) -> f32 {
    let need = town.residents.len() as f32 * hunger_per_day;
    if need <= 0.0 {
        return f32::INFINITY;
    }
    food_held(town, store, db) / need
}

/// The share of town `town`'s people starving now.
pub fn starving_share(town: &Town, store: &AgentStore) -> f32 {
    let n = town.residents.len();
    if n == 0 {
        return 0.0;
    }
    let starving = town
        .residents
        .iter()
        .filter(|&&i| store.state[i as usize][state::HUNGER] > 1.0)
        .count();
    starving as f32 / n as f32
}

/// Whether a raid that reaches town `town` meets a wall worth besieging:
/// `min_wall` of its ring standing.
pub fn walled(town: &Town, sp: &SiegeParams) -> bool {
    let (up, all) = town.walls.standing();
    all > 0 && up as f32 >= sp.min_wall * all as f32
}

/// What the governance panels show of a town's sieges: the one it lays,
/// and the one it suffers.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SiegeView {
    pub stance: String,
    /// "besieging Ironhold: 12 days, hunger 8%; camp", or empty.
    pub laying: String,
    /// "besieged by Greenvale: 12 days, hunger 8%, 20 days of food", or
    /// empty.
    pub under: String,
}

impl SiegeView {
    /// One line for the panels.
    pub fn words(&self) -> String {
        let mut parts = vec![format!("stance {}", self.stance)];
        if !self.laying.is_empty() {
            parts.push(self.laying.clone());
        }
        if !self.under.is_empty() {
            parts.push(self.under.clone());
        }
        parts.join("; ")
    }
}

/// Town `t`'s sieges as the panels show them (its days of food only with
/// the people's `store`).
pub fn view(
    towns: &Towns,
    store: Option<&AgentStore>,
    db: &Db,
    t: usize,
    params: &crate::world::Params,
) -> SiegeView {
    let sp = &params.siege;
    let town = &towns.0[t];
    let laying = town
        .raid
        .as_ref()
        .and_then(|r| r.siege.as_ref().map(|s| (r.target, s)))
        .map_or(String::new(), |(d, s)| {
            format!("besieging {}: {}", towns.0[d as usize].name, s.words(sp))
        });
    let under = besieger(towns, t).map_or(String::new(), |(b, s)| {
        let food = store.map_or(String::new(), |store| {
            let days = food_days(town, store, db, params.needs.hunger_per_day);
            format!(", {:.0} days of food", days.min(9999.0))
        });
        format!(
            "besieged by {}: {:.0} days, hunger {:.0}%{food}",
            towns.0[b].name,
            s.days,
            s.hunger * 100.0,
        )
    });
    SiegeView {
        stance: town.policy.siege.word().into(),
        laying,
        under,
    }
}
