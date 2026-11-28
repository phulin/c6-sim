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
}

type Plots = Shared<BTreeSet<PlotId>>;
type Sources = BTreeMap<Contributor, Plots>;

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
        let coverage = self
            .0
            .entry(actor)
            .or_insert_with(|| ObserverCoverage::new(plot_count));
        if coverage.counts.len() != plot_count {
            *coverage = ObserverCoverage::new(plot_count);
        }
        coverage.replace_sources(sources.collect());
        if std::ptr::eq(&*coverage.visible, &**previous) || coverage.visible == *previous {
            coverage.visible = previous.clone();
        }
        coverage.visible.clone()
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

    fn replace_sources(&mut self, next: Sources) {
        let previous = std::mem::take(&mut self.sources);
        for (source, before) in &previous {
            if let Some(after) = next.get(source) {
                if std::ptr::eq(&**before, &**after) {
                    continue;
                }
                for &plot in before.difference(after) {
                    self.remove(plot);
                }
                for &plot in after.difference(before) {
                    self.add(plot);
                }
            } else {
                for &plot in before.iter() {
                    self.remove(plot);
                }
            }
        }
        for (source, after) in &next {
            if !previous.contains_key(source) {
                for &plot in after.iter() {
                    self.add(plot);
                }
            }
        }
        self.sources = next;
    }

    fn add(&mut self, plot: PlotId) {
        let count = self
            .counts
            .get_mut(plot.index())
            .unwrap_or_else(|| self.outside_board.entry(plot).or_default());
        if *count == 0 {
            self.visible.insert(plot);
        }
        *count = count
            .checked_add(1)
            .expect("sight contributor count exhausted");
    }

    fn remove(&mut self, plot: PlotId) {
        let count = self
            .counts
            .get_mut(plot.index())
            .unwrap_or_else(|| self.outside_board.get_mut(&plot).expect("known sight plot"));
        *count = count.checked_sub(1).expect("sight contributor is present");
        if *count == 0 {
            self.visible.remove(&plot);
            self.outside_board.remove(&plot);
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
