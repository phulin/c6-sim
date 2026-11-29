//! Current visibility after combining a player's independent and shared sight.
use crate::{
    ids::{Id, PlayerId, PlotId},
    model::Shared,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Contributor {
    Player(PlayerId),
    SuzerainCityCenters,
    SuzerainCity(crate::ids::CityId),
}

type Plots = Shared<BTreeSet<PlotId>>;
type Sources = BTreeMap<Contributor, Plots>;

#[derive(Default)]
pub(super) struct PlotChanges {
    pub(super) gained: BTreeSet<PlotId>,
    pub(super) lost: BTreeSet<PlotId>,
}

#[derive(Debug, Default)]
pub(crate) struct SightCoverage(BTreeMap<PlayerId, ObserverCoverage>);

impl SightCoverage {
    pub(super) fn retain(&mut self, mut live: impl FnMut(PlayerId) -> bool) {
        self.0.retain(|&actor, _| live(actor));
    }

    pub(super) fn publish(
        &mut self,
        actor: PlayerId,
        plot_count: usize,
        previous: &Plots,
        sources: impl Iterator<Item = (Contributor, Plots)>,
    ) -> Plots {
        self.publish_changes(actor, plot_count, previous, sources, |_, _| None)
            .0
    }

    pub(super) fn membership(&self, actor: PlayerId, visible: &BTreeSet<PlotId>) -> Option<&[u32]> {
        let coverage = self.0.get(&actor)?;
        std::ptr::eq(&*coverage.visible, visible).then_some(&coverage.counts)
    }

    pub(super) fn uses_visible(&self, actor: PlayerId, visible: &Plots) -> bool {
        self.0
            .get(&actor)
            .is_some_and(|coverage| std::ptr::eq(&*coverage.visible, &**visible))
    }

    pub(super) fn matches(
        &self,
        actor: PlayerId,
        previous: &Plots,
        sources: &[(Contributor, Plots)],
    ) -> bool {
        self.0.get(&actor).is_some_and(|coverage| {
            std::ptr::eq(&*coverage.visible, &**previous)
                && coverage.sources.len() == sources.len()
                && sources.iter().all(|(source, plots)| {
                    coverage
                        .sources
                        .get(source)
                        .is_some_and(|old| std::ptr::eq(&**old, &**plots))
                })
        })
    }

    pub(super) fn publish_changes<'a>(
        &mut self,
        actor: PlayerId,
        plot_count: usize,
        previous: &Plots,
        sources: impl Iterator<Item = (Contributor, Plots)>,
        touched: impl FnMut(Contributor, &Plots) -> Option<&'a BTreeSet<PlotId>>,
    ) -> (Plots, PlotChanges) {
        let coverage = self
            .0
            .entry(actor)
            .or_insert_with(|| ObserverCoverage::new(plot_count));
        if coverage.counts.len() != plot_count {
            *coverage = ObserverCoverage::new(plot_count);
        }
        let prior_matches = std::ptr::eq(&*coverage.visible, &**previous);
        let mut changes = coverage.replace_sources(sources.collect(), touched);
        if !prior_matches {
            changes.gained = coverage.visible.difference(previous).copied().collect();
            changes.lost = previous.difference(&coverage.visible).copied().collect();
        }
        if changes.gained.is_empty() && changes.lost.is_empty() {
            coverage.visible = previous.clone();
        }
        (coverage.visible.clone(), changes)
    }
}

#[derive(Debug)]
struct ObserverCoverage {
    // A player supplies one frozen base, even if multiple agreements share it.
    sources: Sources,
    counts: Vec<u32>,
    outside_board: BTreeMap<PlotId, u32>,
    visible: Plots,
}

impl ObserverCoverage {
    fn new(plot_count: usize) -> Self {
        Self {
            sources: BTreeMap::new(),
            counts: vec![0; plot_count],
            outside_board: BTreeMap::new(),
            visible: Plots::default(),
        }
    }

    fn replace_sources<'a>(
        &mut self,
        next: Sources,
        mut base_touched: impl FnMut(Contributor, &Plots) -> Option<&'a BTreeSet<PlotId>>,
    ) -> PlotChanges {
        let mut touched = BTreeSet::new();
        let previous = std::mem::take(&mut self.sources);
        for (&source, before) in &previous {
            if let Some(after) = next.get(&source) {
                if std::ptr::eq(&**before, &**after) {
                    continue;
                }
                if let Some(changed) = base_touched(source, before) {
                    for &plot in changed {
                        self.change_count(plot, after.contains(&plot), &mut touched);
                    }
                } else {
                    for &plot in before.difference(after) {
                        self.change_count(plot, false, &mut touched);
                    }
                    for &plot in after.difference(before) {
                        self.change_count(plot, true, &mut touched);
                    }
                }
            } else {
                for &plot in before.iter() {
                    self.change_count(plot, false, &mut touched);
                }
            }
        }
        for (source, after) in &next {
            if !previous.contains_key(source) {
                for &plot in after.iter() {
                    self.change_count(plot, true, &mut touched);
                }
            }
        }
        self.sources = next;
        let mut changes = PlotChanges::default();
        for plot in touched {
            let has_sight = self
                .counts
                .get(plot.index())
                .or_else(|| self.outside_board.get(&plot))
                .is_some_and(|&n| n != 0);
            match (has_sight, self.visible.contains(&plot)) {
                (true, false) => {
                    self.visible.insert(plot);
                    changes.gained.insert(plot);
                }
                (false, true) => {
                    self.visible.remove(&plot);
                    changes.lost.insert(plot);
                }
                _ => {}
            }
        }
        changes
    }

    fn change_count(&mut self, plot: PlotId, add: bool, touched: &mut BTreeSet<PlotId>) {
        let count = self
            .counts
            .get_mut(plot.index())
            .unwrap_or_else(|| self.outside_board.entry(plot).or_default());
        if add {
            if *count == 0 {
                touched.insert(plot);
            }
            *count = count
                .checked_add(1)
                .expect("sight contributor count exhausted");
        } else {
            *count = count.checked_sub(1).expect("sight contributor is present");
            if *count == 0 {
                self.outside_board.remove(&plot);
                touched.insert(plot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_sight_clears_a_plot_after_its_last_contributor_withdraws() {
        let mut coverage = SightCoverage::default();
        let actor = PlayerId(0);
        let owner = Contributor::Player(actor);
        let teammate = Contributor::Player(PlayerId(1));
        let suzerain = Contributor::SuzerainCityCenters;
        let [own, shared, far] = [1, 2, 100].map(PlotId);
        let own_plots: Plots = [own, shared].into();
        let allied_plots: Plots = [shared, far].into();
        let city_plots: Plots = [far].into();

        let before = coverage.publish(
            actor,
            10,
            &Plots::default(),
            [
                (owner, own_plots.clone()),
                (teammate, allied_plots),
                (suzerain, city_plots.clone()),
            ]
            .into_iter(),
        );
        assert_eq!(before, [own, shared, far].into());
        let after = coverage.publish(
            actor,
            10,
            &before,
            [(owner, own_plots.clone()), (suzerain, city_plots)].into_iter(),
        );
        assert!(std::ptr::eq(&*before, &*after));
        let last = coverage.publish(actor, 10, &after, [(owner, own_plots)].into_iter());
        assert_eq!(last, [own, shared].into());
    }
}
