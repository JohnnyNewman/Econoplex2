//! Carrying out terms agreed in a battle (`crate::parley`, war-ideas.md
//! idea 4), through the systems that already move coin, people and towns.

use super::*;
use crate::parley::{Offer, Term};

/// The battle `b` ended by `offer`: carry it out. Each side keeps the
/// prisoners it took, unless the terms swap them; tribute is paid at once
/// or owed (`parley::owe`); a town given up becomes the raiders'
/// tributary (`conquer`). The raiders take no plunder. Returns the terms in
/// words.
#[allow(clippy::too_many_arguments)]
pub(super) fn carry_out(
    commands: &mut Commands,
    raid: &mut Raid,
    attacker: usize,
    towns: &mut Towns,
    store: &mut AgentStore,
    rng: &mut ChaCha8Rng,
    b: &crate::battle::Battle,
    groups: &[(u8, Vec<u32>)],
    offer: Offer,
    params: &Params,
    fallen: [u32; 2],
) -> String {
    let d = raid.target as usize;
    let sides = [attacker, d];
    let words = offer
        .term
        .words([towns.0[attacker].name.as_str(), towns.0[d].name.as_str()]);
    if offer.term != Term::Swap {
        // Side 0 took side 1's people, and side 1 side 0's.
        for captors in 0..2u8 {
            let taken = super::fight::captured(b, groups, 1 - captors);
            hand_over(commands, raid, attacker, towns, store, rng, taken, captors);
        }
    }
    match offer.term {
        Term::Tribute { from, coins, days } => {
            let from = (from as usize).min(1);
            crate::parley::owe(towns, sides[from], sides[1 - from], coins, days, params);
        }
        Term::Yield => {
            if towns.0[attacker].ruler == Some(d as u16) {
                // A tributary's ruler gives it up: it is free.
                towns.0[attacker].ruler = None;
                towns.0[attacker].war.revolts += 1;
            } else {
                super::fight::conquer(towns, attacker, d, params);
            }
        }
        Term::Swap | Term::Ceasefire => {}
    }
    for &t in &sides {
        towns.0[t].talks.ended[offer.term.kind()] += 1;
    }
    towns.0[sides[(offer.by as usize).min(1)]].talks.offered += 1;
    towns.0[attacker].war.terms += 1;
    towns.0[d].war.attacked += 1;
    towns.0[attacker].war.fallen += fallen[0];
    towns.0[d].war.fallen += fallen[1];
    words
}
