//! Riding along with one soldier (war-ideas.md, idea 9), for both clients:
//! which soldier to ride with, where their eyes are and which way they look,
//! who to ride with next when they fall, and the card that names them.
//!
//! On the soldier model the camera rides with the soldier themself; on the
//! squad model, which has no soldiers of its own on the field, it rides in
//! the middle of their squad, looking where its front faces.

use super::{FighterState, LiveView};

/// The soldier the camera rides with: squad `q`, member `k`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ride {
    pub q: usize,
    pub k: usize,
    /// Who the camera rode with before, when they fell: for the card.
    pub fell: Option<String>,
}

/// Where a rider's eyes are: a point of the field (metres) and the way
/// they look (unit), and whether they sit a horse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub at: (f32, f32),
    pub facing: (f32, f32),
    pub mounted: bool,
}

/// Whether member `k` of squad `q` is still in the fight (on their feet, or
/// running but still on the field).
pub fn up(v: &LiveView, q: usize, k: usize) -> bool {
    if let Some(s) = v.frame.soldiers.get(q).and_then(|s| s.get(k)) {
        return matches!(s.state, FighterState::Standing | FighterState::Routing);
    }
    let on_field = v.frame.squads.get(q).is_some_and(|f| f.2 > 0);
    let in_fight = v
        .lost
        .get(q)
        .map_or(k < v.sheets.get(q).map_or(0, Vec::len), |l| {
            l.get(k) == Some(&false)
        });
    on_field && in_fight
}

/// Where member `k` of squad `q` stands, metres on the field: themself on
/// the soldier model, their squad on the squad model.
fn place(v: &LiveView, q: usize, k: usize) -> Option<(f32, f32)> {
    match v.frame.soldiers.get(q) {
        Some(s) => s.get(k).map(|s| s.pos()),
        None => v.frame.squads.get(q).map(|f| (f.0, f.1)),
    }
}

impl Ride {
    /// Who to ride with: the soldier of yours nearest field point `at` (the
    /// pointer) within 3 m, else the one nearest the middle of the first
    /// selected squad still in the fight. `None` with nothing to pick.
    pub fn start(v: &LiveView, sel: &[usize], at: Option<(f32, f32)>) -> Option<Self> {
        let mine = |q: usize| v.squads.get(q).is_some_and(|s| s.side == v.player_side);
        if let Some((q, k)) = at
            .and_then(|at| super::rts::soldier_at(v, at, 3.0))
            .filter(|&(q, _)| mine(q))
        {
            return Some(Self { q, k, fell: None });
        }
        sel.iter().filter(|&&q| mine(q)).find_map(|&q| {
            let mid = v.frame.squads.get(q).map(|f| (f.0, f.1))?;
            let k = nearest(v, mid, (q..=q).collect::<Vec<_>>().as_slice())?.1;
            Some(Self { q, k, fell: None })
        })
    }

    /// Keep riding: when the soldier is down or has left the field, go on
    /// with the comrade nearest them, of their squad if any is still up,
    /// else of their side. `false` when nobody of theirs is left (the ride
    /// is over).
    pub fn follow(&mut self, v: &LiveView) -> bool {
        if up(v, self.q, self.k) {
            return true;
        }
        let Some(side) = v.squads.get(self.q).map(|s| s.side) else {
            return false;
        };
        let from = place(v, self.q, self.k).unwrap_or((0.0, 0.0));
        let others: Vec<usize> = (0..v.squads.len())
            .filter(|&q| q != self.q && v.squads[q].side == side)
            .collect();
        let Some((q, k)) = nearest(v, from, &[self.q]).or_else(|| nearest(v, from, &others)) else {
            return false;
        };
        self.fell = Some(self.name(v));
        (self.q, self.k) = (q, k);
        true
    }

    /// Where the rider's eyes are now.
    pub fn eye(&self, v: &LiveView) -> Option<Eye> {
        let mounted = v.squads.get(self.q)?.mounted;
        let facing = match v.frame.soldiers.get(self.q) {
            Some(s) => s.get(self.k)?.facing(),
            None => v.lines.get(self.q)?.facing,
        };
        Some(Eye {
            at: place(v, self.q, self.k)?,
            facing,
            mounted,
        })
    }

    /// Who they are: "Mara, baker, 3 battles", or "a soldier of
    /// swordsmen1" for a line-up's.
    pub fn name(&self, v: &LiveView) -> String {
        v.fighter_words(self.q, self.k).unwrap_or_else(|| {
            let squad = v.squads.get(self.q).map_or("", |s| s.name.as_str());
            format!("{} of {squad}", v.rank(self.q, self.k).a())
        })
    }

    /// The card the clients show while riding: who, their squad and how they
    /// fare, and who fell before them.
    pub fn card(&self, v: &LiveView) -> String {
        let mut lines = vec![format!("Riding with {}", self.name(v))];
        if let (Some(squad), Some(sheet)) = (
            v.squads.get(self.q),
            v.sheets.get(self.q).and_then(|s| s.get(self.k)),
        ) {
            let how = match v.frame.soldiers.get(self.q).and_then(|s| s.get(self.k)) {
                Some(s) if s.state == FighterState::Routing => ", running",
                _ => "",
            };
            lines.push(format!(
                "{}: HP {}/{}{how}",
                squad.name, sheet.hp, sheet.max_hp
            ));
        }
        if let Some(fell) = &self.fell {
            lines.push(format!("{fell} fell; riding on with a comrade"));
        }
        lines.join("\n")
    }
}

/// The soldier still in the fight of squads `qs` nearest field point `at`.
fn nearest(v: &LiveView, at: (f32, f32), qs: &[usize]) -> Option<(usize, usize)> {
    let mut best: Option<((usize, usize), f32)> = None;
    for &q in qs {
        let n = v
            .frame
            .soldiers
            .get(q)
            .map_or_else(|| v.sheets.get(q).map_or(0, Vec::len), Vec::len);
        for k in (0..n).filter(|&k| up(v, q, k)) {
            let Some(p) = place(v, q, k) else { continue };
            let d2 = (p.0 - at.0).powi(2) + (p.1 - at.1).powi(2);
            if best.is_none_or(|(_, b)| d2 < b) {
                best = Some(((q, k), d2));
            }
        }
    }
    best.map(|(qk, _)| qk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::{parse_lineup, Battle, BattleModel, BattleParams};

    fn battle(model: BattleModel, lineup: &str) -> Battle {
        let (field, specs) = parse_lineup(lineup).unwrap();
        let params = BattleParams {
            model,
            ..BattleParams::default()
        };
        Battle::new(params, field, specs, 3)
    }

    fn view(b: &Battle) -> LiveView {
        b.live_view(0, (0.0, 0.0), (1.0, 0.0), 0)
    }

    #[test]
    fn a_ride_starts_with_a_soldier_of_the_selected_squad() {
        for model in [BattleModel::Squads, BattleModel::Soldiers] {
            let v = view(&battle(model, "swordsmen*20,archers*10 vs spearmen*20"));
            let r = Ride::start(&v, &[1], None).expect("a rider");
            assert_eq!(r.q, 1, "{model:?}");
            assert!(up(&v, r.q, r.k));
            // The enemy's squads are not ridden with, nor nothing selected.
            assert_eq!(Ride::start(&v, &[2], None), None, "{model:?}");
            assert_eq!(Ride::start(&v, &[], None), None, "{model:?}");
            let eye = r.eye(&v).unwrap();
            let len = (eye.facing.0.powi(2) + eye.facing.1.powi(2)).sqrt();
            assert!((len - 1.0).abs() < 0.05, "{model:?}: {eye:?}");
            let card = r.card(&v);
            assert!(
                card.starts_with("Riding with a ") && card.contains(" of archers"),
                "{card}"
            );
        }
    }

    #[test]
    fn the_pointer_picks_the_soldier_under_it() {
        let v = view(&battle(
            BattleModel::Soldiers,
            "swordsmen*20 vs spearmen*20",
        ));
        let at = v.frame.soldiers[0][7].pos();
        let r = Ride::start(&v, &[], Some(at)).unwrap();
        assert_eq!((r.q, r.k), (0, 7));
        // Not an enemy's.
        let theirs = v.frame.soldiers[1][3].pos();
        assert_eq!(Ride::start(&v, &[], Some(theirs)), None);
    }

    /// Member `k` of squad `q` out of the fight, as the view would say it.
    fn fell(v: &mut LiveView, q: usize, k: usize) {
        v.lost[q][k] = true;
        if let Some(s) = v.frame.soldiers.get_mut(q) {
            s[k].state = FighterState::Down;
        }
    }

    #[test]
    fn when_the_rider_falls_the_ride_goes_on_with_a_comrade() {
        for model in [BattleModel::Squads, BattleModel::Soldiers] {
            let mut v = view(&battle(model, "swordsmen*3,archers*2 vs spearmen*5"));
            let mut r = Ride::start(&v, &[0], None).unwrap();
            assert!(r.follow(&v), "{model:?}");
            assert_eq!(r.fell, None);
            // Their squad first, while any of it is up.
            for _ in 0..2 {
                let was = (r.q, r.k);
                fell(&mut v, r.q, r.k);
                assert!(r.follow(&v), "{model:?}");
                assert_eq!(r.q, 0, "{model:?}");
                assert_ne!((r.q, r.k), was, "{model:?}");
                assert!(up(&v, r.q, r.k), "{model:?}");
                assert!(r.card(&v).contains("fell; riding on"), "{model:?}");
            }
            // Then the rest of their side.
            fell(&mut v, r.q, r.k);
            assert!(r.follow(&v), "{model:?}");
            assert_eq!(r.q, 1, "{model:?}");
            // With nobody of theirs left, the ride is over.
            fell(&mut v, 1, 0);
            fell(&mut v, 1, 1);
            assert!(!r.follow(&v), "{model:?}");
        }
    }

    #[test]
    fn a_ride_follows_a_soldier_through_a_battle() {
        let mut b = battle(BattleModel::Soldiers, "swordsmen*10 vs swordsmen*40");
        let mut r = Ride::start(&view(&b), &[0], None).unwrap();
        let mut moved = 0.0;
        let mut last = r.eye(&view(&b)).unwrap().at;
        for _ in 0..200 {
            b.step();
            let v = view(&b);
            if !r.follow(&v) {
                break;
            }
            assert!(up(&v, r.q, r.k));
            let at = r.eye(&v).unwrap().at;
            moved += ((at.0 - last.0).powi(2) + (at.1 - last.1).powi(2)).sqrt();
            last = at;
        }
        assert!(moved > 1.0, "the rider stood still: {moved}");
    }
}
