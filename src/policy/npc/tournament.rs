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

#[derive(Clone, Copy, Default)]
struct Node {
    generation: u32,
    rank: Rank,
}

#[derive(Clone, Copy)]
enum Group {
    Unit(Family),
    Shared(usize),
}

// Each contiguous family has its own subtree. A generation change discards
// a whole family without walking its leaves. Ordered tie selection first
// visits the small set of groups, then descends the selected family.
pub(super) struct Tournament {
    pub(super) units: Vec<UnitId>,
    width: usize,
    generations: [u32; Family::ALL.len()],
    nodes: Vec<Node>,
    leaves: Vec<Best>,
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

    pub(super) fn new(units: Vec<UnitId>) -> Self {
        let unit_count = units.len();
        let width = unit_count.max(1).next_power_of_two();
        Self {
            units,
            width,
            generations: [1; Family::ALL.len()],
            nodes: vec![Node::default(); 2 * width * Family::ALL.len()],
            leaves: (0..unit_count * Family::ALL.len())
                .map(|_| Best::default())
                .collect(),
            shared: std::array::from_fn(|_| Best::default()),
            plots: Vec::new(),
        }
    }

    pub(super) fn observe_baseline(&mut self, view: &PlayerView<'_>) {
        if !self.plots.is_empty() {
            return;
        }
        self.plots = self
            .units
            .iter()
            .map(|&id| view.owned_unit(id).unwrap().plot)
            .collect();
    }

    pub(super) fn apply_writes(
        &mut self,
        view: &PlayerView<'_>,
        mut changes: NpcDecisionChanges,
        stats: Option<&mut SelectionWork>,
    ) {
        debug_assert_eq!(changes.sight.actor, view.player());
        changes.units.sort_unstable();
        changes.units.dedup();
        let facts = view.npc_policy_facts();
        let geometry = facts.geometry();
        let mut occupied_plots = Vec::new();
        let mut readiness_plots = Vec::new();
        for id in changes.units {
            let Ok(index) = self.units.binary_search(&id) else {
                continue;
            };
            self.invalidate_unit(index, u8::MAX);
            if let Some(group) = facts.escort_group(id) {
                for member in group.members() {
                    if let Ok(index) = self.units.binary_search(&member) {
                        self.invalidate_unit(index, u8::MAX);
                    }
                }
            }
            let from = self.plots[index];
            readiness_plots.push(from);
            match view.owned_unit(id) {
                Some(unit) if from != unit.plot => {
                    occupied_plots.extend([from, unit.plot]);
                    readiness_plots.push(unit.plot);
                    self.plots[index] = unit.plot;
                }
                None => occupied_plots.push(from),
                _ => {}
            }
        }
        let tactics = Family::Known.mask() | Family::Paradrop.mask() | Family::Conditional.mask();
        let contacts_changed = changes.sight.contacts;
        let map_changed = !changes.sight.plots.is_empty();
        if let Some(stats) = stats {
            stats.updates += 1;
            stats.knowledge_invalidations += usize::from(map_changed || contacts_changed);
            stats.displaced_participants += occupied_plots.len() / 2;
        }
        if contacts_changed {
            // Contact changes can alter distant pursuit scores, attack targets,
            // Alert admission and tactical options anywhere on the map.
            self.invalidate(
                Family::Hold.mask() | Family::Move.mask() | Family::Attack.mask() | tactics,
            );
        }
        if !occupied_plots.is_empty() {
            // Attack legality can depend on support and landing placement.
            self.invalidate(Family::Attack.mask());
        }
        if map_changed {
            // Tactical admission can read remote jump/raid/engineering facts.
            self.invalidate(
                Family::Hold.mask() | Family::Work.mask() | Family::Attack.mask() | tactics,
            );
        }
        if !contacts_changed && (!occupied_plots.is_empty() || map_changed) {
            // A hidden stop can become legal once its plot is observed, and
            // an ordinary destination's frontier includes adjacent plots.
            let radius = if changes.sight.charted { 2 } else { 1 };
            self.invalidate_near(
                view,
                geometry,
                &changes.sight.plots,
                radius,
                Family::Move.mask(),
            );
            self.invalidate_near(view, geometry, &occupied_plots, 1, Family::Move.mask());
            for index in 0..self.units.len() {
                let id = self.units[index];
                // Scout searches and tunnel exits can cross changed plots
                // farther away. Camp missions can assign a different goal.
                if !self.needs(Family::Move, index)
                    && (facts.mission(id).is_some() || view.npc_has_remote_moves(id))
                {
                    self.invalidate_unit(index, Family::Move.mask());
                }
            }
        }
        if !map_changed && !contacts_changed {
            self.invalidate_near(view, geometry, &readiness_plots, 1, tactics);
            if !occupied_plots.is_empty() {
                for index in 0..self.units.len() {
                    if view.npc_special_tactical_range(self.units[index]) {
                        self.invalidate_unit(index, tactics);
                    }
                }
            }
        }
    }

    fn invalidate_near(
        &mut self,
        view: &PlayerView<'_>,
        geometry: Option<HexGeometry>,
        plots: &[PlotId],
        radius: usize,
        mask: u8,
    ) {
        if plots.is_empty() {
            return;
        }
        let Some(geometry) = geometry else {
            self.invalidate(mask);
            return;
        };
        let mut origins = plots.to_vec();
        let mut start = 0;
        let mut adjacent = [PlotId(0); 6];
        for _ in 0..radius {
            let end = origins.len();
            for index in start..end {
                let plot = origins[index];
                origins.extend_from_slice(geometry.neighbors_into(plot, &mut adjacent));
            }
            start = end;
        }
        origins.sort_unstable();
        origins.dedup();
        for plot in origins {
            for id in view.npc_owned_units_at(plot) {
                if let Ok(index) = self.units.binary_search(&id) {
                    self.invalidate_unit(index, mask);
                }
            }
        }
    }

    fn node_index(&self, family: Family, node: usize) -> usize {
        2 * self.width * family as usize + node
    }

    fn leaf_index(&self, family: Family, unit: usize) -> usize {
        family as usize * self.units.len() + unit
    }

    fn node_rank(&self, family: Family, node: usize) -> Rank {
        let entry = self.nodes[self.node_index(family, node)];
        if entry.generation == self.generations[family as usize] {
            entry.rank
        } else {
            Rank::default()
        }
    }

    pub(super) fn needs(&self, family: Family, unit: usize) -> bool {
        self.nodes[self.node_index(family, self.width + unit)].generation
            != self.generations[family as usize]
    }

    pub(super) fn invalidate(&mut self, mask: u8) {
        for family in Family::ALL {
            if family.mask() & mask != 0 {
                self.generations[family as usize] += 1;
            }
        }
    }

    pub(super) fn invalidate_unit(&mut self, unit: usize, mask: u8) {
        for family in Family::ALL {
            if family.mask() & mask != 0 && !self.needs(family, unit) {
                let node = self.width + unit;
                let index = self.node_index(family, node);
                self.nodes[index].generation = 0;
                self.propagate(family, node / 2);
            }
        }
    }

    pub(super) fn refresh(&mut self, family: Family, unit: usize, best: Best) {
        let leaf = self.leaf_index(family, unit);
        let node = self.width + unit;
        let index = self.node_index(family, node);
        let rank = best.rank();
        let rank_changed = rank != self.node_rank(family, node);
        self.leaves[leaf] = best;
        self.nodes[index] = Node {
            generation: self.generations[family as usize],
            rank,
        };
        if rank_changed {
            self.propagate(family, node / 2);
        }
    }

    fn propagate(&mut self, family: Family, mut node: usize) {
        while node != 0 {
            let rank = self
                .node_rank(family, 2 * node)
                .combine(self.node_rank(family, 2 * node + 1));
            if self.node_rank(family, node) == rank {
                break;
            }
            let index = self.node_index(family, node);
            self.nodes[index] = Node {
                generation: self.generations[family as usize],
                rank,
            };
            node /= 2;
        }
    }

    pub(super) fn replace(&mut self, group: usize, best: Best) {
        self.shared[group] = best;
    }

    fn group_rank(&self, group: Group) -> Rank {
        match group {
            Group::Unit(family) => self.node_rank(family, 1),
            Group::Shared(group) => self.shared[group].rank(),
        }
    }

    pub(super) fn rank(&self) -> Rank {
        Self::ADVERTISEMENT_ORDER
            .into_iter()
            .map(|group| self.group_rank(group))
            .fold(Rank::default(), Rank::combine)
    }

    pub(super) fn command(&self, mut index: usize) -> Command {
        let score = self.rank().score;
        for group in Self::ADVERTISEMENT_ORDER {
            let rank = self.group_rank(group);
            if rank.score != score {
                continue;
            }
            if index < rank.count {
                return match group {
                    Group::Unit(family) => self.family_command(family, index, score),
                    Group::Shared(group) => self.shared[group].winners[index].command(),
                };
            }
            index -= rank.count;
        }
        unreachable!("winning index is within the tournament tie count")
    }

    fn family_command(&self, family: Family, mut index: usize, score: i64) -> Command {
        let mut node = 1;
        while node < self.width {
            node *= 2;
            let left = self.node_rank(family, node);
            if left.score == score && index < left.count {
                continue;
            }
            if left.score == score {
                index -= left.count;
            }
            node += 1;
        }
        self.leaves[self.leaf_index(family, node - self.width)].winners[index].command()
    }

    pub(super) fn merge_families(&self, first: Family, through: Family, best: &mut Best) {
        for &family in &Family::ALL[first as usize..=through as usize] {
            let rank = self.node_rank(family, 1);
            if rank.count == 0 || rank.score < best.rank().score {
                continue;
            }
            for index in 0..self.units.len() {
                if !self.needs(family, index) {
                    best.merge_ref(&self.leaves[self.leaf_index(family, index)]);
                }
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
