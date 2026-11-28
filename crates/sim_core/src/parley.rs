//! Talks in the middle of a battle (docs/design/war-ideas.md, idea 4).
//!
//! While a battle is fought, one side may offer the other terms:
//!
//! - **Tribute**: one side pays the other coin in its own currency, at once
//!   or in daily instalments over so many days;
//! - **a prisoner swap**: everyone either side has taken goes home;
//! - **a ceasefire**: the fighting stops and the raiders go home;
//! - **giving up the town**: the defenders' town becomes the raiders'
//!   tributary, without a fight to the end.
//!
//! Every accepted term ends the battle where it stands ([`Battle::stop`]):
//! nobody holds the field, each side carries off its own fallen, the
//! wounded live, the raiders go home without plunder, and each side keeps
//! the prisoners it took unless the terms swap them.
//!
//! **The decision.** The side offered terms weighs how much it wants the
//! fighting to end against what the terms give or take:
//!
//! - `w_odds` × (½ − its chance of winning if the fighting goes on),
//! - `w_losses` × the share of its fighters already out of the fight,
//! - `w_morale` × (1 − the morale of its squads still fighting),
//! - `w_hardship` × how badly its town is doing: what its coin has lost
//!   against the common unit, what its citizens' trust has lost, and how
//!   far its food reserve is below `food_months`,
//! - less `pride`,
//!
//! plus the value of the terms to it: tribute in the common unit against
//! the battle's stake (`stake_days` of pay for everyone on the field),
//! tribute paid over time worth `later` of that, its men coming home in a
//! swap against those it gives back (`prisoner_value` for all of them), and
//! a town gained or given up (`yield_value`). It accepts at a score of 0 or
//! more.
//!
//! **The odds.** In a battle the player fights, the win chance is the
//! forecast's (`battle::forecast`, `runs` runs from where the battle
//! stands). In auto-resolved battles, and for when the AI offers terms,
//! a quick estimate from the fighters still standing is used: their
//! health, skill and their squads' morale.
//!
//! **The AI.** A side clearly losing (estimated odds under `ai.losing_below`
//! with at least `ai.min_lost` of its fighters out) looks every
//! `ai.check_seconds` of battle time for the cheapest terms both sides
//! would agree to: a ceasefire, a prisoner swap, tribute of each of
//! `offers` stakes, then (the defenders) giving up the town. In an
//! auto-resolved battle the other side answers at once; in the player's
//! battle the offer waits for the player.

use crate::battle::{Battle, SquadState};
use crate::ledger::Flow;
use crate::world::{Params, SimClock, Town, Towns};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

/// The talks' parameters (`parley` in models.ron).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ParleyParams {
    /// The battle's stake: this many days of a soldier's pay for everyone
    /// on the field, which tribute is weighed against.
    pub stake_days: f32,
    /// Tribute paid over time is worth this share of tribute paid at once.
    pub later: f32,
    /// What getting all of one's men back is worth, in stakes.
    pub prisoner_value: f32,
    /// What a town gained, or given up, is worth, in stakes.
    pub yield_value: f32,
    pub w_odds: f32,
    pub w_losses: f32,
    pub w_morale: f32,
    pub w_hardship: f32,
    /// A side turns down terms worth nothing to it unless it wants the
    /// fighting to end by this much.
    pub pride: f32,
    /// A food reserve below this many months is a hardship.
    pub food_months: f32,
    /// Forecast runs behind a decision in a battle the player fights.
    pub runs: u32,
    /// Tribute offered in these many stakes (the panels and the AI).
    pub offers: Vec<f32>,
    /// Tribute over time is paid over this many days.
    pub tribute_days: f32,
    pub ai: ParleyAi,
}

impl Default for ParleyParams {
    fn default() -> Self {
        Self {
            stake_days: 30.0,
            later: 0.8,
            prisoner_value: 0.6,
            yield_value: 0.8,
            w_odds: 1.0,
            w_losses: 0.6,
            w_morale: 0.4,
            w_hardship: 0.3,
            pride: 0.3,
            food_months: 3.0,
            runs: 20,
            offers: vec![0.25, 0.5, 0.75, 1.0],
            tribute_days: 120.0,
            ai: ParleyAi::default(),
        }
    }
}

/// When the AI offers terms.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ParleyAi {
    /// Whether AI sides offer terms at all.
    pub enabled: bool,
    /// Battle seconds between looks at whether to offer terms.
    pub check_seconds: f32,
    /// No terms before this many battle seconds.
    pub min_seconds: f32,
    /// A side offers terms when its estimated win chance is below this…
    pub losing_below: f32,
    /// …and at least this share of its fighters is out of the fight.
    pub min_lost: f32,
}

impl Default for ParleyAi {
    fn default() -> Self {
        Self {
            enabled: true,
            check_seconds: 10.0,
            min_seconds: 20.0,
            losing_below: 0.15,
            min_lost: 0.4,
        }
    }
}

/// What one side offers the other.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Term {
    /// Side `from` pays `coins` of its own coin to the other, at once
    /// (`days` 0) or in daily instalments over `days`.
    Tribute { from: u8, coins: f32, days: f32 },
    /// Everyone either side has taken goes home.
    Swap,
    /// The fighting stops and the raiders go home.
    Ceasefire,
    /// The defenders' town becomes the raiders' tributary.
    Yield,
}

impl Term {
    /// "Ashford pays 120 at once", with each side's name (raiders first).
    pub fn words(&self, names: [&str; 2]) -> String {
        match *self {
            Term::Tribute { from, coins, days } => {
                let when = if days > 0.0 {
                    format!("over {days:.0} days")
                } else {
                    "at once".to_string()
                };
                format!("{} pays {coins:.0} {when}", names[(from as usize).min(1)])
            }
            Term::Swap => "a prisoner swap".to_string(),
            Term::Ceasefire => format!("a ceasefire: {} goes home", names[0]),
            Term::Yield => format!("{} yields to {}", names[1], names[0]),
        }
    }

    /// Its kind, for the tallies: tribute, swap, ceasefire, yield.
    pub fn kind(&self) -> usize {
        match self {
            Term::Tribute { .. } => 0,
            Term::Swap => 1,
            Term::Ceasefire => 2,
            Term::Yield => 3,
        }
    }
}

impl Term {
    /// Terms in words offered by side `by`: `ceasefire`, `swap`, `yield`,
    /// `pay N [DAYS]` (side `by` pays N of its coin, at once or over DAYS
    /// days) or `demand N [DAYS]` (the other side pays).
    pub fn parse(text: &str, by: u8) -> Result<Term, String> {
        let w: Vec<&str> = text.split_whitespace().collect();
        let num = |k: usize, what: &str| -> Result<f32, String> {
            w.get(k).map_or(Ok(0.0), |x| {
                x.parse::<f32>()
                    .map_err(|_| format!("{what} `{x}` is not a number"))
            })
        };
        match w.first().copied() {
            Some("ceasefire") => Ok(Term::Ceasefire),
            Some("swap") => Ok(Term::Swap),
            Some("yield") => Ok(Term::Yield),
            Some(k @ ("pay" | "demand")) => {
                let coins = num(1, "amount")?;
                if coins <= 0.0 {
                    return Err(format!("{k} needs an amount of coin"));
                }
                Ok(Term::Tribute {
                    from: if k == "pay" { by } else { 1 - by.min(1) },
                    coins,
                    days: num(2, "days")?.max(0.0),
                })
            }
            _ => Err(format!(
                "terms are ceasefire, swap, yield, pay N [DAYS] or demand N [DAYS], not `{text}`"
            )),
        }
    }
}

/// Terms, and who offers them (0 the raiders, 1 the defenders).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub by: u8,
    pub term: Term,
}

/// What the player says in talks (`military::parley_live_battle`), as both
/// clients' Parley panels send it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Say {
    /// Open the panel: the battle waits.
    Open,
    /// Close it (refusing what the other side offers).
    Close,
    Offer(Term),
    /// The answer to what the other side offers.
    Answer(bool),
}

/// How a side's town is doing, for its decision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Economy {
    /// Its coin's value in the common unit.
    pub coin: f32,
    /// Its citizens' trust in their rulers (`war_finance.rs`).
    pub trust: f32,
    /// Its food reserve, in months.
    pub food_months: f32,
    /// A soldier's day's pay, in the common unit.
    pub pay: f32,
}

impl Economy {
    /// A town doing well: coin at par, full trust, a year's food.
    pub fn sound(pay: f32) -> Self {
        Self {
            coin: 1.0,
            trust: 1.0,
            food_months: 12.0,
            pay,
        }
    }

    /// Town `t` as it is now.
    pub fn of(
        towns: &Towns,
        t: usize,
        store: &crate::AgentStore,
        db: &crate::Db,
        params: &Params,
    ) -> Self {
        let town = &towns.0[t];
        let held = crate::world::food_held(store, town, db);
        let month = params.needs.hunger_per_day * 30.0;
        Self {
            coin: town.coin_value,
            trust: town.finance.trust,
            food_months: held / (town.residents.len().max(1) as f32 * month).max(1e-6),
            pay: params.military.soldier_pay * town.coin_value,
        }
    }

    /// How badly the town is doing: what its coin and its citizens' trust
    /// have lost, and how far its food is short of `food_months`.
    pub fn hardship(&self, p: &ParleyParams) -> f32 {
        (1.0 - self.coin).max(0.0)
            + (1.0 - self.trust).max(0.0)
            + (1.0 - self.food_months / p.food_months.max(1e-6)).clamp(0.0, 1.0)
    }
}

/// How a side stands in the battle now.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Standing {
    /// Its chance of winning if the fighting goes on.
    pub win: f32,
    /// The share of its fighters out of the fight.
    pub lost: f32,
    /// The morale of its squads still fighting (0 with none).
    pub morale: f32,
    /// Its fighters at the start.
    pub men: u32,
    /// The other side's fighters it holds prisoner.
    pub held: u32,
}

/// Each side's standing in `b`, with the raiders' win chance `win`.
pub fn standings(b: &Battle, win: f32) -> [Standing; 2] {
    let mut s = [Standing::default(); 2];
    let mut out = [0u32; 2];
    let mut morale = [(0.0f32, 0.0f32); 2];
    let mut q = 0;
    while let Some(side) = b.side(q) {
        let k = (side as usize).min(1);
        let members = b.members(q);
        s[k].men += members.len() as u32;
        out[k] += members.iter().filter(|m| !m.fights()).count() as u32;
        s[1 - k].held += members.iter().filter(|m| m.captured).count() as u32;
        if b.state(q) == SquadState::Fighting {
            let standing = members.iter().filter(|m| m.fights()).count() as f32;
            morale[k].0 += b.morale(q) * standing;
            morale[k].1 += standing;
        }
        q += 1;
    }
    for k in 0..2 {
        s[k].lost = out[k] as f32 / s[k].men.max(1) as f32;
        s[k].morale = morale[k].0 / morale[k].1.max(1e-6);
    }
    s[0].win = win;
    s[1].win = 1.0 - win;
    s
}

/// Whether the sides can still talk: the battle goes on and each side has
/// a squad still fighting (a side broken and running has nothing left to
/// bargain with).
pub fn can_talk(b: &Battle) -> bool {
    if b.finished() {
        return false;
    }
    let mut fighting = [false; 2];
    let mut q = 0;
    while let Some(side) = b.side(q) {
        if b.state(q) == SquadState::Fighting {
            fighting[(side as usize).min(1)] = true;
        }
        q += 1;
    }
    fighting == [true; 2]
}

/// A quick estimate of the raiders' chance of winning from here: each
/// side's strength is what its fighters still standing in squads still
/// fighting have left (health, skill) times their squad's morale, and the
/// chance goes as the square of the strengths.
pub fn quick_odds(b: &Battle) -> f32 {
    let mut strength = [0.0f32; 2];
    let mut q = 0;
    while let Some(side) = b.side(q) {
        if b.state(q) == SquadState::Fighting {
            let s: f32 = b
                .members(q)
                .iter()
                .filter(|m| m.fights())
                .map(|m| m.health.clamp(0.0, 1.0) * (0.5 + m.skill))
                .sum();
            strength[(side as usize).min(1)] += s * (0.3 + b.morale(q));
        }
        q += 1;
    }
    let (a, d) = (strength[0].powi(2), strength[1].powi(2));
    if a + d <= 0.0 {
        0.5
    } else {
        a / (a + d)
    }
}

/// The raiders' chance of winning from here by the forecast (`runs` runs of
/// the rest on the squad model, the orders as given).
pub fn forecast_odds(b: &Battle, runs: u32) -> f32 {
    b.snapshot(0)
        .forecast(crate::battle::forecast::Proposal::AsOrdered, 0, runs.max(1))
        .chance()
}

/// The battle's stake in the common unit: `stake_days` of pay for everyone
/// on the field.
pub fn stake(p: &ParleyParams, st: &[Standing; 2], econ: &[Economy; 2]) -> f32 {
    let pay = 0.5 * (econ[0].pay + econ[1].pay);
    (p.stake_days * pay * (st[0].men + st[1].men) as f32).max(1e-3)
}

/// The talks as one side weighs them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub accept: bool,
    /// How much it wants the fighting to end, and what the terms are worth
    /// to it (in stakes); it accepts when they add up to 0 or more.
    pub wish: f32,
    pub value: f32,
    /// Its chance of winning if the fighting goes on.
    pub odds: f32,
}

impl Answer {
    pub fn score(&self) -> f32 {
        self.wish + self.value
    }

    /// "likely to accept (their odds 30%)", for side `who`.
    pub fn words(&self, who: &str) -> String {
        format!(
            "{who} would {} (their odds {:.0}%)",
            if self.accept { "accept" } else { "refuse" },
            100.0 * self.odds
        )
    }
}

/// How much side `d` wants the fighting to end.
pub fn wish(p: &ParleyParams, st: &Standing, econ: &Economy) -> f32 {
    p.w_odds * (0.5 - st.win)
        + p.w_losses * st.lost
        + p.w_morale * (1.0 - st.morale).clamp(0.0, 1.0)
        + p.w_hardship * econ.hardship(p)
        - p.pride
}

/// What `term` is worth to side `d`, in stakes.
pub fn value(p: &ParleyParams, term: &Term, d: u8, st: &[Standing; 2], econ: &[Economy; 2]) -> f32 {
    let d = (d as usize).min(1);
    let o = 1 - d;
    match *term {
        Term::Tribute { from, coins, days } => {
            let payer = (from as usize).min(1);
            let worth = coins.max(0.0) * econ[payer].coin / stake(p, st, econ)
                * if days > 0.0 { p.later } else { 1.0 };
            if payer == d {
                -worth
            } else {
                worth
            }
        }
        Term::Swap => {
            let back = st[o].held as f32 - st[d].held as f32;
            p.prisoner_value * back / st[d].men.max(1) as f32
        }
        Term::Ceasefire => 0.0,
        Term::Yield => {
            if d == 0 {
                p.yield_value
            } else {
                -p.yield_value
            }
        }
    }
}

/// Side `d`'s answer to `term`.
pub fn answer(
    p: &ParleyParams,
    term: &Term,
    d: u8,
    st: &[Standing; 2],
    econ: &[Economy; 2],
) -> Answer {
    let k = (d as usize).min(1);
    let wish = wish(p, &st[k], &econ[k]);
    let value = value(p, term, d, st, econ);
    Answer {
        accept: wish + value >= 0.0,
        wish,
        value,
        odds: st[k].win,
    }
}

/// The terms side `by` can offer: a ceasefire, a swap (with anyone held),
/// tribute each way of each of `offers` stakes (at once, and the middle one
/// over `tribute_days`), and the defenders' town. `cap`: the most each side
/// can pay of its own coin.
pub fn menu(p: &ParleyParams, st: &[Standing; 2], econ: &[Economy; 2], cap: [f32; 2]) -> Vec<Term> {
    let mut terms = vec![Term::Ceasefire];
    if st[0].held + st[1].held > 0 {
        terms.push(Term::Swap);
    }
    let stake = stake(p, st, econ);
    for from in 0..2u8 {
        let k = from as usize;
        for (i, &x) in p.offers.iter().enumerate() {
            let coins = (x * stake / econ[k].coin.max(1e-3)).min(cap[k]).round();
            if coins < 1.0 {
                continue;
            }
            terms.push(Term::Tribute {
                from,
                coins,
                days: 0.0,
            });
            if i == p.offers.len() / 2 {
                terms.push(Term::Tribute {
                    from,
                    coins,
                    days: p.tribute_days,
                });
            }
        }
    }
    terms.push(Term::Yield);
    terms
}

/// What a clearly losing side `by` offers: the first terms, cheapest
/// first, that both it and the other side would accept (`None`: it is not
/// losing clearly enough, or nothing would do).
pub fn propose(
    p: &ParleyParams,
    by: u8,
    st: &[Standing; 2],
    econ: &[Economy; 2],
    cap: [f32; 2],
) -> Option<Offer> {
    let k = (by as usize).min(1);
    if !p.ai.enabled || st[k].win >= p.ai.losing_below || st[k].lost < p.ai.min_lost {
        return None;
    }
    let other = 1 - by;
    let mut terms = menu(p, st, econ, cap);
    // Its own terms only: it pays, or gives up its own town.
    terms.retain(|t| match t {
        Term::Tribute { from, .. } => *from == by,
        Term::Yield => by == 1,
        _ => true,
    });
    // Cheapest first: what it costs the side offering.
    terms.sort_by(|a, b| {
        let cost = |t: &Term| -value(p, t, by, st, econ);
        cost(a).total_cmp(&cost(b))
    });
    terms
        .into_iter()
        .find(|t| answer(p, t, by, st, econ).accept && answer(p, t, other, st, econ).accept)
        .map(|term| Offer { by, term })
}

/// Talks in a battle fought to its end at once: every `ai.check_seconds`
/// from `ai.min_seconds` on, a clearly losing side offers terms, and the
/// other answers on the quick odds. Ask it after each step
/// ([`Battle::run_with`]); it returns the terms agreed, once.
pub struct AutoTalks<'a> {
    pub params: &'a ParleyParams,
    pub econ: [Economy; 2],
    pub cap: [f32; 2],
    next: f32,
    pub agreed: Option<Offer>,
}

impl<'a> AutoTalks<'a> {
    pub fn new(params: &'a ParleyParams, econ: [Economy; 2], cap: [f32; 2]) -> Self {
        Self {
            params,
            econ,
            cap,
            next: params.ai.min_seconds,
            agreed: None,
        }
    }

    /// Whether the sides agree to end `b` here.
    pub fn stop(&mut self, b: &Battle) -> bool {
        if self.agreed.is_some()
            || !self.params.ai.enabled
            || b.seconds() < self.next
            || !can_talk(b)
        {
            return false;
        }
        self.next = b.seconds() + self.params.ai.check_seconds.max(1.0);
        let st = standings(b, quick_odds(b));
        for by in 0..2u8 {
            if let Some(o) = propose(self.params, by, &st, &self.econ, self.cap) {
                self.agreed = Some(o);
                return true;
            }
        }
        false
    }
}

/// The talks in a live battle (`LiveBattle::talks`).
#[derive(Clone, Debug, Default)]
pub struct Talks {
    /// The panel is open: the battle waits while the sides talk.
    pub open: bool,
    /// Terms the AI side offers the player, waiting for an answer.
    pub ai_offer: Option<Offer>,
    /// Terms both sides agreed: the battle is over.
    pub agreed: Option<Offer>,
    /// The raiders' forecast win chance, and the battle time it is for.
    pub odds: Option<(f32, f32)>,
    /// Every offer made, when, and whether it was accepted.
    pub log: Vec<(f32, Offer, bool)>,
    /// Battle time of the AI side's next look at offering terms.
    pub next_check: f32,
}

/// A term with the other side's likely answer, as the Parley panel shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OfferView {
    pub term: Term,
    /// "Ashford pays 120 at once".
    pub words: String,
    /// What the side answering it would likely say.
    pub likely: bool,
    pub score: f32,
}

/// The Parley panel of a live battle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct ParleyView {
    /// The other side's town.
    pub other: String,
    /// The player's side's forecast win chance, and the runs behind it.
    pub odds: f32,
    pub runs: u32,
    /// Terms the player can offer, each with the other side's likely answer.
    pub offers: Vec<OfferView>,
    /// Terms the other side offers the player (`likely`: whether the
    /// player's own side would gain by them).
    pub ai_offer: Option<OfferView>,
    /// The last answer: "Ashford refused a ceasefire: Ashford go home".
    pub last: Option<String>,
}

impl ParleyView {
    /// The panel's heading: "Parley with Ashford (your odds 35%, 20 runs)".
    pub fn heading(&self) -> String {
        format!(
            "Parley with {} (your odds {:.0}%, forecast of {} runs)",
            self.other,
            100.0 * self.odds,
            self.runs
        )
    }

    /// The other side's offer: "Ashford offer: Ashford pays 120 at once
    /// (you would gain by it)".
    pub fn offer_line(&self, o: &OfferView) -> String {
        format!(
            "{} offer: {} ({})",
            self.other,
            o.words,
            if o.likely {
                "worth it for you, by your odds"
            } else {
                "not worth it for you, by your odds"
            }
        )
    }

    /// One row: "Ashford pays 120 at once: likely yes".
    pub fn row(o: &OfferView) -> String {
        format!(
            "{}: likely {}",
            o.words,
            if o.likely { "yes" } else { "no" }
        )
    }
}

/// The panel for the player on side `me`: their terms with the other side's
/// likely answers, and the other side's offer.
pub fn view(
    p: &ParleyParams,
    talks: &Talks,
    b: &Battle,
    me: u8,
    names: [&str; 2],
    econ: &[Economy; 2],
    cap: [f32; 2],
) -> ParleyView {
    let win = talks.odds.map_or_else(|| quick_odds(b), |o| o.1);
    let st = standings(b, win);
    let other = 1 - me.min(1);
    let row = |term: Term, d: u8| {
        let a = answer(p, &term, d, &st, econ);
        OfferView {
            term,
            words: term.words(names),
            likely: a.accept,
            score: a.score(),
        }
    };
    ParleyView {
        other: names[other as usize].to_string(),
        odds: st[me.min(1) as usize].win,
        runs: if talks.odds.is_some() { p.runs } else { 0 },
        offers: menu(p, &st, econ, cap)
            .into_iter()
            .map(|t| row(t, other))
            .collect(),
        ai_offer: talks.ai_offer.map(|o| row(o.term, me)),
        last: talks.log.last().map(|(_, o, yes)| {
            let who = names[(1 - o.by.min(1)) as usize];
            format!(
                "{who} {} {}",
                if *yes { "accepted" } else { "refused" },
                o.term.words(names)
            )
        }),
    }
}

/// A town's talks: tribute it owes by terms, and its tallies.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TownTalks {
    /// Tribute owed by terms, paid daily.
    pub dues: Vec<Due>,
    /// Battles it fought that ended by terms, by kind (tribute, swap,
    /// ceasefire, yield).
    pub ended: [u32; 4],
    /// Terms it offered, and of those, how many were turned down.
    pub offered: u32,
    pub refused: u32,
    /// Tribute it paid and received by terms, in its own coin and in the
    /// payer's.
    pub paid: f32,
    pub received: f32,
}

/// Tribute owed to town `to` by terms: `left` of the payer's coin, `per_day`
/// a day.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Due {
    pub to: u16,
    pub left: f32,
    pub per_day: f32,
}

/// Tribute by terms: `coins` of town `from`'s coin to town `to`, booked as
/// tribute.
pub fn pay(towns: &mut Towns, from: usize, to: usize, coins: f32, params: &Params) {
    if coins <= 0.0 || from == to {
        return;
    }
    let coins = coins.min(towns.0[from].spendable(&params.market));
    let (home, paid) =
        crate::systems::market::pay_abroad(towns, from, to, coins, params.market.treasury);
    towns.0[from].ledger.add(Flow::TributePaid, paid);
    towns.0[to].ledger.add(Flow::TributeReceived, home);
    towns.0[from].war.tribute_paid += coins;
    towns.0[to].war.tribute_received += coins;
    towns.0[from].talks.paid += coins;
    towns.0[to].talks.received += coins;
}

/// Tribute agreed in terms: at once, or owed in daily instalments.
pub fn owe(towns: &mut Towns, from: usize, to: usize, coins: f32, days: f32, params: &Params) {
    if days > 0.0 {
        towns.0[from].talks.dues.push(Due {
            to: to as u16,
            left: coins,
            per_day: coins / days,
        });
    } else {
        pay(towns, from, to, coins, params);
    }
}

/// What town `t` can pay of its own coin in terms now.
pub fn cap(town: &Town, params: &Params) -> f32 {
    match params.market.treasury {
        crate::config::Treasury::Issues => f32::INFINITY,
        crate::config::Treasury::Holds => town.treasury.coins().max(0.0),
    }
}

/// Each step, every town pays its tribute owed by terms.
pub fn pay_dues(mut towns: ResMut<Towns>, params: Res<Params>, clock: Res<SimClock>) {
    let cal = clock.calendar();
    for t in 0..towns.0.len() {
        let dues = std::mem::take(&mut towns.0[t].talks.dues);
        let mut kept = Vec::with_capacity(dues.len());
        for mut d in dues {
            let due = cal.flow(d.per_day).min(d.left);
            pay(&mut towns, t, d.to as usize, due, &params);
            d.left -= due;
            if d.left > 1e-3 {
                kept.push(d);
            }
        }
        towns.0[t].talks.dues = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn even() -> ([Standing; 2], [Economy; 2]) {
        let s = Standing {
            win: 0.5,
            lost: 0.1,
            morale: 0.8,
            men: 30,
            held: 0,
        };
        ([s, s], [Economy::sound(0.8); 2])
    }

    #[test]
    fn a_side_losing_wants_the_fighting_to_end_more() {
        let p = ParleyParams::default();
        let (mut st, econ) = even();
        let base = answer(&p, &Term::Ceasefire, 1, &st, &econ).score();
        st[1].win = 0.1;
        let losing = answer(&p, &Term::Ceasefire, 1, &st, &econ).score();
        st[1].lost = 0.6;
        let hurt = answer(&p, &Term::Ceasefire, 1, &st, &econ).score();
        st[1].morale = 0.2;
        let shaken = answer(&p, &Term::Ceasefire, 1, &st, &econ).score();
        assert!(losing > base && hurt > losing && shaken > hurt);
    }

    #[test]
    fn more_tribute_and_a_weaker_economy_win_a_yes() {
        let p = ParleyParams::default();
        let (mut st, mut econ) = even();
        st[1].win = 0.8;
        let s = stake(&p, &st, &econ);
        let little = Term::Tribute {
            from: 0,
            coins: 0.1 * s,
            days: 0.0,
        };
        let much = Term::Tribute {
            from: 0,
            coins: 1.0 * s,
            days: 0.0,
        };
        assert!(!answer(&p, &little, 1, &st, &econ).accept);
        assert!(answer(&p, &much, 1, &st, &econ).accept);
        let later = Term::Tribute {
            from: 0,
            coins: 1.0 * s,
            days: 90.0,
        };
        assert!(
            answer(&p, &later, 1, &st, &econ).score() < answer(&p, &much, 1, &st, &econ).score()
        );
        let before = answer(&p, &little, 1, &st, &econ).score();
        econ[1].trust = 0.4;
        econ[1].food_months = 0.5;
        assert!(answer(&p, &little, 1, &st, &econ).score() > before);
    }

    #[test]
    fn a_losing_raider_offers_tribute_to_be_let_go() {
        let p = ParleyParams::default();
        let (mut st, econ) = even();
        st[0].win = 0.1;
        st[1].win = 0.9;
        st[0].lost = 0.6;
        st[0].morale = 0.3;
        let o = propose(&p, 0, &st, &econ, [f32::INFINITY; 2]).expect("an offer");
        assert_eq!(o.by, 0);
        assert!(matches!(o.term, Term::Tribute { from: 0, .. }), "{o:?}");
        // Winning, it offers nothing.
        assert!(propose(&p, 1, &st, &econ, [f32::INFINITY; 2]).is_none());
    }
}
