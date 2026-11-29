use super::borrowed::Best;
use crate::{
    engine::{Command, NpcDecisionChanges},
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    player_view::PlayerView,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rank {
    pub(super) score: i64,
    pub(super) count: usize,
}

impl Default for Rank {
    fn default() -> Self {
        Self {
            score: i64::MIN,
            count: 0,
        }
    }
}

impl Rank {
    pub(super) fn combine(self, other: Self) -> Self {
        use std::cmp::Ordering;
        match self.score.cmp(&other.score) {
            Ordering::Less => other,
            Ordering::Greater => self,
            Ordering::Equal => Self {
                score: self.score,
                count: self.count + other.count,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    Hold,
    Work,
    Move,
    Attack,
    Known,
    Paradrop,
    Conditional,
}

impl Family {
    pub(super) const ALL: [Self; 7] = [
        Self::Hold,
        Self::Work,
        Self::Move,
        Self::Attack,
        Self::Known,
        Self::Paradrop,
        Self::Conditional,
    ];

    pub(super) fn mask(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Debug, Default)]
pub(in crate::policy) struct SelectionWork {
    pub(super) updates: usize,
    pub(super) rebuilds: usize,
    pub(super) knowledge_invalidations: usize,
    pub(super) displaced_participants: usize,
    pub(super) roster_units: usize,
    pub(super) holds: usize,
    pub(super) work: usize,
    pub(super) attacks: usize,
    pub(super) tactics: usize,
    pub(super) navigation: usize,
    pub(super) movement_scores: usize,
    pub(super) bounded_navigation: usize,
    pub(super) production_cities: usize,
    pub(super) production_items: usize,
    pub(super) purchase_cities: usize,
    pub(super) purchase_items: usize,
}

struct UnitCandidates {
    dirty: u8,
    eligible: bool,
    families: [Best; Family::ALL.len()],
}

impl Default for UnitCandidates {
    fn default() -> Self {
        Self {
            dirty: u8::MAX,
            eligible: false,
            families: std::array::from_fn(|_| Best::default()),
        }
    }
}

#[derive(Clone, Copy)]
enum Group {
    Unit(Family),
    Shared(usize),
}

// A decision usually has only a few units still requesting orders. Keep
// that list in unit ID order and rank its valid candidates directly.
pub(super) struct Tournament {
    pub(super) units: Vec<UnitId>,
    ready: Vec<usize>,
    unique_units: bool,
    candidates: Vec<UnitCandidates>,
    shared: [Best; Self::SHARED_LEAVES],
    plots: Vec<PlotId>,
}
impl Tournament {
    const SHARED_LEAVES: usize = 5;
    pub(super) const DIRECT: usize = 0;
    pub(super) const DESTINATION: usize = 1;
    pub(super) const STRIKES: usize = 2;
    pub(super) const QUESTS: usize = 3;
    pub(super) const PRODUCTION: usize = 4;

    const ADVERTISEMENT_ORDER: [Group; Family::ALL.len() + Self::SHARED_LEAVES] = [
        Group::Shared(Self::DIRECT),
        Group::Unit(Family::Hold),
        Group::Shared(Self::DESTINATION),
        Group::Unit(Family::Work),
        Group::Unit(Family::Move),
        Group::Unit(Family::Attack),
        Group::Unit(Family::Known),
        Group::Unit(Family::Paradrop),
        Group::Unit(Family::Conditional),
        Group::Shared(Self::STRIKES),
        Group::Shared(Self::QUESTS),
        Group::Shared(Self::PRODUCTION),
    ];

    pub(super) fn for_view(view: &PlayerView<'_>) -> Self {
        let mut units: Vec<_> = view.owned_units().collect();
        units.sort_unstable_by_key(|&(id, _)| id);
        let mut tournament = Self::new(units.iter().map(|&(id, _)| id).collect());
        tournament.plots = units.iter().map(|&(_, unit)| unit.plot).collect();
        tournament.ready.retain(|&index| {
            let (_, unit) = units[index];
            unit.hp > 0 && unit.needs_orders()
        });
        tournament
    }

    fn new(units: Vec<UnitId>) -> Self {
        let unit_count = units.len();
        Self {
            unique_units: !units.windows(2).any(|pair| pair[0] == pair[1]),
            units,
            ready: (0..unit_count).collect(),
            candidates: (0..unit_count).map(|_| UnitCandidates::default()).collect(),
            shared: std::array::from_fn(|_| Best::default()),
            plots: Vec::new(),
        }
    }

    pub(super) fn ready_len(&self) -> usize {
        self.ready.len()
    }

    pub(super) fn ready_unit(&self, position: usize) -> (usize, UnitId) {
        let index = self.ready[position];
        (index, self.units[index])
    }

    pub(super) fn eligible(&self, index: usize) -> bool {
        self.candidates[index].eligible
    }

    pub(super) fn set_eligible(&mut self, index: usize, eligible: bool) {
        self.candidates[index].eligible = eligible;
        if !eligible {
            self.invalidate_unit(index, u8::MAX);
        }
    }

    pub(super) fn eligible_units(&self) -> impl Iterator<Item = UnitId> + Clone + '_ {
        self.ready
            .iter()
            .filter(|&&index| self.eligible(index))
            .map(|&index| self.units[index])
    }

    // The engine's change list includes placed unit insertions, removals and
    // edits, even when the selected order itself was stopped or rejected.
    // Rebuild on membership changes instead of shifting candidate indices.
    pub(super) fn apply_writes(
        &mut self,
        view: &PlayerView<'_>,
        mut changes: NpcDecisionChanges,
        stats: Option<&mut SelectionWork>,
    ) -> bool {
        debug_assert_eq!(changes.sight.actor, view.player());
        let contacts_changed = changes.sight.contacts;
        let map_changed = !changes.sight.plots.is_empty();
        let mut stats = stats;
        if let Some(stats) = stats.as_deref_mut() {
            stats.updates += 1;
            stats.knowledge_invalidations += usize::from(map_changed || contacts_changed);
        }
        if !self.unique_units {
            return false;
        }

        changes.units.sort_unstable();
        changes.units.dedup();
        let facts = view.npc_policy_facts();
        let geometry = facts.geometry();
        let tactics = Family::Known.mask() | Family::Paradrop.mask() | Family::Conditional.mask();
        let mut displaced = false;
        for id in changes.units {
            let unit = view.owned_unit(id);
            let Ok(index) = self.units.binary_search(&id) else {
                if unit.is_some() {
                    return false;
                }
                continue;
            };
            let Some(unit) = unit else {
                return false;
            };
            self.invalidate_unit(index, u8::MAX);
            if let Some(group) = facts.escort_group(id) {
                for member in group.members() {
                    if let Ok(index) = self.units.binary_search(&member) {
                        self.invalidate_unit(index, u8::MAX);
                    }
                }
            }
            match (
                self.ready.binary_search(&index),
                unit.hp > 0 && unit.needs_orders(),
            ) {
                (Ok(position), false) => {
                    self.ready.remove(position);
                }
                (Err(position), true) => self.ready.insert(position, index),
                _ => {}
            }
            let from = self.plots[index];
            let to = unit.plot;
            self.plots[index] = to;
            if from != to {
                displaced = true;
                if let Some(stats) = stats.as_deref_mut() {
                    stats.displaced_participants += 1;
                }
                if !contacts_changed {
                    self.invalidate_near(geometry, &[from, to], 1, Family::Move.mask());
                }
            }
            if !map_changed && !contacts_changed {
                self.invalidate_near(geometry, &[from, to], 1, tactics);
            }
        }
        if contacts_changed {
            // Contact changes can alter distant pursuit scores, attack targets,
            // Alert admission and tactical options anywhere on the map.
            self.invalidate(
                Family::Hold.mask() | Family::Move.mask() | Family::Attack.mask() | tactics,
            );
        }
        if displaced {
            // Attack legality can depend on support and landing placement.
            self.invalidate(Family::Attack.mask());
        }
        if map_changed {
            // Tactical admission can read remote jump/raid/engineering facts.
            self.invalidate(
                Family::Hold.mask() | Family::Work.mask() | Family::Attack.mask() | tactics,
            );
        }
        if !contacts_changed && (displaced || map_changed) {
            // A hidden stop can become legal once its plot is observed, and
            // an ordinary destination's frontier includes adjacent plots.
            let radius = if changes.sight.charted { 2 } else { 1 };
            self.invalidate_near(geometry, &changes.sight.plots, radius, Family::Move.mask());
            for &index in &self.ready {
                let id = self.units[index];
                // Scout searches and tunnel exits can cross changed plots
                // farther away. Camp missions can assign a different goal.
                if !self.needs(Family::Move, index)
                    && (facts.mission(id).is_some() || view.npc_has_remote_moves(id))
                {
                    self.candidates[index].dirty |= Family::Move.mask();
                }
            }
        }
        if displaced && !map_changed && !contacts_changed {
            for &index in &self.ready {
                if self.candidates[index].dirty & tactics != tactics
                    && view.npc_special_tactical_range(self.units[index])
                {
                    self.candidates[index].dirty |= tactics;
                }
            }
        }
        true
    }

    fn invalidate_near(
        &mut self,
        geometry: Option<HexGeometry>,
        plots: &[PlotId],
        radius: u32,
        mask: u8,
    ) {
        if plots.is_empty() {
            return;
        }
        let Some(geometry) = geometry else {
            self.invalidate(mask);
            return;
        };
        for &index in &self.ready {
            let unit = &mut self.candidates[index];
            if unit.dirty & mask != mask
                && let Some(origin) = geometry.distance_point(self.plots[index])
                && plots.iter().any(|&plot| {
                    geometry.distance_point(plot).is_some_and(|point| {
                        geometry.distance_between_points(origin, point) <= radius
                    })
                })
            {
                unit.dirty |= mask;
            }
        }
    }

    pub(super) fn needs(&self, family: Family, unit: usize) -> bool {
        self.candidates[unit].dirty & family.mask() != 0
    }

    pub(super) fn invalidate(&mut self, mask: u8) {
        for &index in &self.ready {
            self.candidates[index].dirty |= mask;
        }
    }

    pub(super) fn invalidate_unit(&mut self, unit: usize, mask: u8) {
        self.candidates[unit].dirty |= mask;
    }

    pub(super) fn refresh(&mut self, family: Family, unit: usize, best: Best) {
        let unit = &mut self.candidates[unit];
        unit.families[family as usize] = best;
        unit.dirty &= !family.mask();
    }

    pub(super) fn replace(&mut self, group: usize, best: Best) {
        self.shared[group] = best;
    }

    pub(super) fn rank(&self) -> Rank {
        let mut rank = self
            .shared
            .iter()
            .map(Best::rank)
            .fold(Rank::default(), Rank::combine);
        for &index in &self.ready {
            let unit = &self.candidates[index];
            for family in Family::ALL {
                if unit.dirty & family.mask() == 0 {
                    rank = rank.combine(unit.families[family as usize].rank());
                }
            }
        }
        rank
    }

    pub(super) fn command(&self, mut index: usize) -> Command {
        let score = self.rank().score;
        let mut matching = |best: &Best| {
            let rank = best.rank();
            if rank.score != score {
                return None;
            }
            if index < rank.count {
                return Some(best.winners[index].command());
            }
            index -= rank.count;
            None
        };
        for group in Self::ADVERTISEMENT_ORDER {
            let command = match group {
                Group::Unit(family) => self.family_choices(family).find_map(&mut matching),
                Group::Shared(group) => matching(&self.shared[group]),
            };
            if let Some(command) = command {
                return command;
            }
        }
        unreachable!("winning index is within the tournament tie count")
    }

    fn family_choices(&self, family: Family) -> impl Iterator<Item = &Best> {
        self.ready.iter().filter_map(move |&index| {
            let unit = &self.candidates[index];
            (unit.dirty & family.mask() == 0).then_some(&unit.families[family as usize])
        })
    }

    pub(super) fn merge_families(&self, first: Family, through: Family, best: &mut Best) {
        for &family in &Family::ALL[first as usize..=through as usize] {
            for choices in self.family_choices(family) {
                best.merge_ref(choices);
            }
        }
    }

    pub(super) fn leaf(&self, index: usize) -> &Best {
        &self.shared[index]
    }
}

#[cfg(test)]
mod tests {
    use super::super::borrowed::Candidate;
    use super::*;
    use crate::ids::PlotId;

    fn movement(scores: &[(i64, u32)], unit: UnitId) -> Best {
        let mut best = Best::default();
        for &(score, plot) in scores {
            best.offer(score, Candidate::Move(unit, PlotId(plot)));
        }
        best
    }

    #[test]
    fn updates_preserve_order_and_count_of_ties() {
        let [first, second] = [UnitId(11), UnitId(27)];
        let mut tree = Tournament::new(vec![first, second]);
        tree.refresh(Family::Move, 0, movement(&[(500, 16), (500, 9)], first));
        tree.refresh(Family::Move, 1, movement(&[(500, 7)], second));
        tree.refresh(Family::Attack, 0, movement(&[(500, 4)], first));
        assert_eq!(
            tree.rank(),
            Rank {
                score: 500,
                count: 4
            }
        );
        assert_eq!(
            (0..4).map(|index| tree.command(index)).collect::<Vec<_>>(),
            [
                Command::MoveUnit {
                    unit: first,
                    to: PlotId(16)
                },
                Command::MoveUnit {
                    unit: first,
                    to: PlotId(9)
                },
                Command::MoveUnit {
                    unit: second,
                    to: PlotId(7)
                },
                Command::MoveUnit {
                    unit: first,
                    to: PlotId(4)
                },
            ]
        );
        tree.invalidate_unit(0, Family::Move.mask());
        assert_eq!(
            tree.rank(),
            Rank {
                score: 500,
                count: 2
            }
        );
        tree.refresh(Family::Move, 0, movement(&[(700, 8)], first));
        assert_eq!(
            tree.rank(),
            Rank {
                score: 700,
                count: 1
            }
        );
        assert_eq!(
            tree.command(0),
            Command::MoveUnit {
                unit: first,
                to: PlotId(8)
            }
        );
        tree.invalidate(Family::Move.mask());
        assert!(tree.needs(Family::Move, 0));
        assert!(tree.needs(Family::Move, 1));
        assert_eq!(
            tree.rank(),
            Rank {
                score: 500,
                count: 1
            }
        );
        assert_eq!(
            tree.command(0),
            Command::MoveUnit {
                unit: first,
                to: PlotId(4)
            }
        );
        tree.refresh(Family::Move, 1, movement(&[(500, 2)], second));
        assert_eq!(
            tree.rank(),
            Rank {
                score: 500,
                count: 2
            }
        );
        assert_eq!(
            tree.command(0),
            Command::MoveUnit {
                unit: second,
                to: PlotId(2)
            }
        );
    }
}
