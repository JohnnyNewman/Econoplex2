//! Captains in a raid's battle (`battle::captains`, war-ideas.md idea 6):
//! who leads each side, and what a town pays when its ruler, leading in
//! person, is killed or taken.

use super::*;
use crate::battle::{Battle, Rank, SquadSpec};

/// Each side's captains from its people: the most battles fought, then the
/// most skill. A side whose town's doctrine has the ruler lead gets its
/// best as its ruler (`groups`: each squad's side and people, squad order).
pub(super) fn appoint(
    specs: &mut [SquadSpec],
    groups: &[(u8, Vec<u32>)],
    store: &AgentStore,
    params: &Params,
    ruler_leads: [bool; 2],
) {
    crate::battle::captains::appoint(specs, &params.battle.captains, ruler_leads, |q, k, m| {
        // A mercenary (no townsperson) commands only where no townsperson
        // can, and never as the ruler.
        let battles = groups
            .get(q)
            .and_then(|g| g.1.get(k))
            .map_or(-1000.0, |&i| store.battles[i as usize] as f32);
        battles + m.skill
    });
}

/// After a battle: a ruler who led in person and was killed or taken costs
/// their town. Its people lose `battle.captains.ruler_unrest` happiness, and
/// the towns it ruled go free in the turmoil (each counts a revolt).
/// `towns_of`: each side's town. Returns the towns that lost their ruler.
pub(super) fn ruler_fate(
    b: &Battle,
    groups: &[(u8, Vec<u32>)],
    towns: &mut Towns,
    store: &mut AgentStore,
    params: &Params,
    towns_of: [usize; 2],
) -> Vec<usize> {
    let mut lost = Vec::new();
    for (g, (side, people)) in groups.iter().enumerate() {
        if people.is_empty() {
            continue;
        }
        for (k, m) in b.members(g).iter().enumerate() {
            if m.rank == Rank::Ruler && (m.captured || b.dies(g, k)) {
                lost.push(towns_of[(*side as usize).min(1)]);
            }
        }
    }
    let unrest = params.battle.captains.ruler_unrest;
    for &t in &lost {
        for i in 0..store.alive.len() {
            if store.alive[i] && store.town[i] as usize == t {
                let h = &mut store.state[i][state::HAPPINESS];
                *h = (*h - unrest).max(0.0);
            }
        }
        for town in towns.0.iter_mut() {
            if town.ruler == Some(t as u16) {
                town.ruler = None;
                town.war.revolts += 1;
            }
        }
        towns.0[t].war.rulers_lost += 1;
        crate::war_finance::lose_war(&mut towns.0[t], crate::war_finance::Loss::Ruler, params);
    }
    lost
}
