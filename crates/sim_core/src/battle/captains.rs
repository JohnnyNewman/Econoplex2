//! Commanders as people (war-ideas.md, idea 6): each side's captains are
//! drawn from its fighters, the most seasoned first. A captain steadies the
//! squads around them, and their fall shakes them. A ruler who leads in
//! person steadies and shakes more, and their town pays if they are lost
//! (`systems::military`).
//!
//! The rules are shared by both models:
//!
//! - **Aura.** Each second, everyone of a captain's side within `radius`
//!   metres of them gets `aura` morale back, up to the morale they came
//!   with (a rate, scaled by the model's step). On the squad model, a squad
//!   is within reach when its centre is within `radius` of the captain's
//!   squad's centre. A squad's morale is one number there, so the lift
//!   reaches all of it at once; at a town's wall, where the losses come
//!   slowly on both sides, the full lift outruns them and a squad would
//!   never break, so there every squad gets `wall_aura` of it (the soldier
//!   model needs no such share: there each man's morale sinks and is lifted
//!   on its own).
//! - **Fall.** When a captain goes down or is taken, everyone of their side
//!   within `shock_radius` loses `shock` morale at once (more for the
//!   steadier). A ruler's fall shakes their whole side.

use super::{Member, SquadSpec};
use serde::{Deserialize, Serialize};

/// A fighter's rank.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rank {
    #[default]
    Soldier,
    Captain,
    /// The ruler of their side's town, leading in person.
    Ruler,
}

impl Rank {
    /// "Captain", "Ruler", or nothing for a soldier.
    pub fn title(self) -> Option<&'static str> {
        match self {
            Self::Soldier => None,
            Self::Captain => Some("Captain"),
            Self::Ruler => Some("Ruler"),
        }
    }

    /// "a soldier", "a captain" or "the ruler", for a line-up's sheet.
    pub fn a(self) -> &'static str {
        match self {
            Self::Soldier => "a soldier",
            Self::Captain => "a captain",
            Self::Ruler => "the ruler",
        }
    }

    pub fn commands(self) -> bool {
        self != Self::Soldier
    }
}

/// How many captains a side gets and what they do (`battle.captains` in
/// models.ron).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptainParams {
    /// A captain per this many fighters of a side (rounded up), at most one
    /// per squad; 0: no captains.
    pub per: f32,
    /// Morale per second a captain gives back to those within `radius`
    /// metres, up to the morale each came with.
    pub aura: f32,
    pub radius: f32,
    /// On the squad model, the share of the aura a squad gets on a field
    /// with a town's wall.
    pub wall_aura: f32,
    /// Morale lost at once by those within `shock_radius` metres when a
    /// captain falls or is taken.
    pub shock: f32,
    pub shock_radius: f32,
    /// A ruler leading in person: their aura and its reach, times these,
    /// and the morale their whole side loses when they fall.
    pub ruler_aura: f32,
    pub ruler_reach: f32,
    pub ruler_shock: f32,
    /// Happiness every resident of a ruler's town loses when the ruler is
    /// killed or taken (and its tributaries go free).
    pub ruler_unrest: f32,
}

impl Default for CaptainParams {
    fn default() -> Self {
        Self {
            per: 25.0,
            aura: 0.008,
            radius: 25.0,
            wall_aura: 0.45,
            shock: 0.15,
            shock_radius: 30.0,
            ruler_aura: 2.0,
            ruler_reach: 1.5,
            ruler_shock: 0.3,
            ruler_unrest: 0.15,
        }
    }
}

impl CaptainParams {
    /// Morale per second, and its reach in metres, of a commander of `rank`.
    pub fn aura_of(&self, rank: Rank) -> (f32, f32) {
        match rank {
            Rank::Soldier => (0.0, 0.0),
            Rank::Captain => (self.aura, self.radius),
            Rank::Ruler => (self.aura * self.ruler_aura, self.radius * self.ruler_reach),
        }
    }

    /// Morale lost when a commander of `rank` falls, and its reach in
    /// metres (a ruler's: everyone on the field).
    pub fn shock_of(&self, rank: Rank) -> (f32, f32) {
        match rank {
            Rank::Soldier => (0.0, 0.0),
            Rank::Captain => (self.shock, self.shock_radius),
            Rank::Ruler => (self.ruler_shock, f32::INFINITY),
        }
    }
}

/// Whether any member of `specs` already has a rank (set by the war system,
/// or a battle's snapshot).
pub fn appointed(specs: &[SquadSpec]) -> bool {
    specs
        .iter()
        .any(|s| s.members.iter().any(|m| m.rank.commands()))
}

/// Appoints each side's captains: the side's best by `score` (a member's
/// squad, place and self), at most one per squad, a captain per `p.per`
/// fighters still able to fight. With `ruler[side]`, that side's best
/// leads as its ruler instead of a captain.
pub fn appoint(
    specs: &mut [SquadSpec],
    p: &CaptainParams,
    ruler: [bool; 2],
    score: impl Fn(usize, usize, &Member) -> f32,
) {
    for side in 0..2u8 {
        let mut best: Vec<(f32, usize, usize)> = Vec::new();
        let mut fighters = 0;
        for (q, s) in specs.iter().enumerate().filter(|(_, s)| s.side == side) {
            fighters += s.members.iter().filter(|m| m.fights()).count();
            let top = s
                .members
                .iter()
                .enumerate()
                .filter(|(_, m)| m.fights())
                .map(|(k, m)| (score(q, k, m), q, k))
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.2.cmp(&a.2)));
            best.extend(top);
        }
        let n = if p.per > 0.0 {
            (fighters as f32 / p.per).ceil() as usize
        } else {
            0
        };
        let n = n.max(ruler[side as usize] as usize);
        best.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for (i, &(_, q, k)) in best.iter().take(n).enumerate() {
            specs[q].members[k].rank = if i == 0 && ruler[side as usize] {
                Rank::Ruler
            } else {
                Rank::Captain
            };
        }
    }
}

/// The commanders of `specs`: squad, place and rank.
pub fn roster(specs: &[SquadSpec]) -> Vec<(usize, usize, Rank)> {
    let mut out = Vec::new();
    for (q, s) in specs.iter().enumerate() {
        for (k, m) in s.members.iter().enumerate() {
            if m.rank.commands() {
                out.push((q, k, m.rank));
            }
        }
    }
    out
}

/// A member's score for a captaincy in a line-up: battles survived, then
/// skill.
pub fn seasoned(_q: usize, _k: usize, m: &Member) -> f32 {
    m.experience + 0.5 * m.skill
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::parse_lineup;

    #[test]
    fn each_side_gets_its_most_seasoned_as_captains() {
        let (_, mut specs) = parse_lineup("swordsmen*30,archers*20 vs spearmen*10").unwrap();
        specs[0].members[7].experience = 5.0;
        specs[1].members[3].experience = 2.0;
        let p = CaptainParams::default();
        appoint(&mut specs, &p, [false, false], seasoned);
        // 50 fighters: two captains, one per squad; 10: one.
        assert_eq!(
            roster(&specs),
            vec![
                (0, 7, Rank::Captain),
                (1, 3, Rank::Captain),
                (2, 0, Rank::Captain)
            ]
        );
        assert!(appointed(&specs));
    }

    #[test]
    fn a_ruler_leads_their_side_and_none_means_none() {
        let (_, mut specs) = parse_lineup("swordsmen*30 vs spearmen*10").unwrap();
        specs[1].members[4].experience = 3.0;
        let p = CaptainParams {
            per: 0.0,
            ..CaptainParams::default()
        };
        appoint(&mut specs, &p, [false, true], seasoned);
        assert_eq!(roster(&specs), vec![(1, 4, Rank::Ruler)]);
        let (a, ra) = p.aura_of(Rank::Ruler);
        let (c, rc) = p.aura_of(Rank::Captain);
        assert!(a > c && ra > rc);
        assert!(p.shock_of(Rank::Ruler).1.is_infinite());
    }

    use crate::battle::{Battle, BattleModel, BattleParams, EventKind};

    /// The attackers' mean seconds until they break (or the battle ends),
    /// over `seeds`, with their member 0 made `rank`, of `health`.
    fn holding(model: BattleModel, rank: Rank, health: f32, seeds: u64) -> f32 {
        let mut sum = 0.0;
        for seed in 0..seeds {
            let (field, mut specs) = parse_lineup("swordsmen*25 vs swordsmen*35").unwrap();
            specs[0].members[0].rank = rank;
            specs[0].members[0].health = health;
            let params = BattleParams {
                model,
                captains: CaptainParams {
                    per: 0.0,
                    ..CaptainParams::default()
                },
                ..BattleParams::default()
            };
            let r = Battle::new(params, field, specs, seed).run();
            let broke = r.events.iter().find(|e| e.kind == EventKind::Routing(0));
            sum += broke.map_or(r.seconds, |e| e.t);
        }
        sum / seeds as f32
    }

    #[test]
    fn a_captain_holds_the_line_longer_and_a_ruler_longer_still() {
        for model in [BattleModel::Squads, BattleModel::Soldiers] {
            // Member 0 near unkillable, so the aura lasts the battle.
            let none = holding(model, Rank::Soldier, 100.0, 12);
            let captain = holding(model, Rank::Captain, 100.0, 12);
            let ruler = holding(model, Rank::Ruler, 100.0, 12);
            assert!(captain > none, "{model:?}: {captain} vs {none}");
            assert!(ruler > captain, "{model:?}: {ruler} vs {captain}");
        }
    }

    #[test]
    fn a_captains_fall_breaks_the_line_sooner_and_a_rulers_sooner_still() {
        for model in [BattleModel::Squads, BattleModel::Soldiers] {
            // Member 0 falls to the first blow that finds them.
            let none = holding(model, Rank::Soldier, 0.01, 12);
            let captain = holding(model, Rank::Captain, 0.01, 12);
            let ruler = holding(model, Rank::Ruler, 0.01, 12);
            assert!(captain < none, "{model:?}: {captain} vs {none}");
            assert!(ruler < captain, "{model:?}: {ruler} vs {captain}");
        }
    }
}
