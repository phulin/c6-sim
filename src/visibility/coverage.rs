//! Current visibility after combining a player's independent and shared sight.
use crate::{
    ids::{Id, PlayerId, PlotId},
    model::{Shared, SightMembership},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Contributor {
    Player(PlayerId),
    SuzerainCityCenters,
    SuzerainCity(crate::ids::CityId),
}

type Plots = Shared<SightMembership>;
type Sources = BTreeMap<Contributor, Plots>;

#[derive(Default)]
pub(super) struct PlotChanges {
    // The membership differences and retained count crossings both emit
    // unique plot IDs in ascending order.
    pub(super) gained: Vec<PlotId>,
    pub(super) lost: Vec<PlotId>,
}

impl PlotChanges {
    fn between(previous: &Plots, next: &Plots) -> Self {
        Self {
            gained: next.difference(previous).collect(),
            lost: previous.difference(next).collect(),
        }
    }
}

/// Keep plots whose contribution counts crossed zero an odd number of times.
pub(super) fn retain_sight_crossings(plots: &mut Vec<PlotId>) {
    plots.sort_unstable();
    let mut start = 0;
    let mut kept = 0;
    while let Some(&plot) = plots.get(start) {
        let mut end = start + 1;
        while plots.get(end) == Some(&plot) {
            end += 1;
        }
        if (end - start) % 2 != 0 {
            plots[kept] = plot;
            kept += 1;
        }
        start = end;
    }
    plots.truncate(kept);
}

#[derive(Debug, Default)]
pub(crate) struct SightCoverage(BTreeMap<PlayerId, Coverage>);

#[derive(Debug)]
enum Coverage {
    Own(Plots),
    Shared(Box<ObserverCoverage>),
}

impl Coverage {
    fn visible(&self) -> &Plots {
        match self {
            Self::Own(plots) => plots,
            Self::Shared(coverage) => &coverage.visible,
        }
    }
}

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
        self.publish_shared(actor, plot_count, previous, sources.collect(), |_, _| None)
            .0
    }

    pub(super) fn uses_visible(&self, actor: PlayerId, visible: &Plots) -> bool {
        self.0
            .get(&actor)
            .is_some_and(|coverage| std::ptr::eq(&**coverage.visible(), &**visible))
    }

    pub(super) fn matches(
        &self,
        actor: PlayerId,
        previous: &Plots,
        sources: &[(Contributor, Plots)],
    ) -> bool {
        self.0.get(&actor).is_some_and(|coverage| {
            if !std::ptr::eq(&**coverage.visible(), &**previous) {
                return false;
            }
            match coverage {
                Coverage::Own(own) => matches!(sources, [(Contributor::Player(owner), plots)] if *owner == actor && std::ptr::eq(&**own, &**plots)),
                Coverage::Shared(coverage) => {
                    coverage.sources.len() == sources.len()
                        && sources.iter().all(|(source, plots)| {
                            coverage.sources.get(source).is_some_and(|old| std::ptr::eq(&**old, &**plots))
                        })
                }
            }
        })
    }

    /// Touched plots must be the ordered, unique crossings for the given base.
    pub(super) fn publish_changes<'a>(
        &mut self,
        actor: PlayerId,
        plot_count: usize,
        previous: &Plots,
        sources: impl Iterator<Item = (Contributor, Plots)>,
        mut touched: impl FnMut(Contributor, &Plots) -> Option<&'a [PlotId]>,
    ) -> (Plots, PlotChanges) {
        let mut sources = sources.peekable();
        let first = sources.next();
        if let Some((Contributor::Player(owner), own)) = &first
            && *owner == actor
            && sources.peek().is_none()
        {
            let mut changes = PlotChanges::default();
            if !std::ptr::eq(&**own, &**previous) {
                if let Some(changed) = touched(Contributor::Player(actor), previous) {
                    for &plot in changed {
                        if own.contains(&plot) {
                            changes.gained.push(plot);
                        } else {
                            changes.lost.push(plot);
                        }
                    }
                } else {
                    changes = PlotChanges::between(previous, own);
                }
            }
            // Publish the owner's existing set so only its base coverage copies
            // on the next movement. Shared coverage needs its own membership.
            self.0.insert(actor, Coverage::Own(own.clone()));
            return (own.clone(), changes);
        }
        self.publish_shared(
            actor,
            plot_count,
            previous,
            first.into_iter().chain(sources).collect(),
            touched,
        )
    }

    fn publish_shared<'a>(
        &mut self,
        actor: PlayerId,
        plot_count: usize,
        previous: &Plots,
        next: Sources,
        touched: impl FnMut(Contributor, &Plots) -> Option<&'a [PlotId]>,
    ) -> (Plots, PlotChanges) {
        let shared = || Coverage::Shared(Box::new(ObserverCoverage::new(plot_count)));
        let entry = self.0.entry(actor).or_insert_with(shared);
        if !matches!(entry, Coverage::Shared(coverage) if coverage.counts.len() == plot_count) {
            *entry = shared();
        }
        let Coverage::Shared(coverage) = entry else {
            unreachable!("shared sight has its own coverage");
        };
        let prior_matches = std::ptr::eq(&*coverage.visible, &**previous);
        let mut changes = coverage.replace_sources(next, touched);
        if !prior_matches {
            changes = PlotChanges::between(previous, &coverage.visible);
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
    touched: Vec<PlotId>,
}

impl ObserverCoverage {
    fn new(plot_count: usize) -> Self {
        Self {
            sources: BTreeMap::new(),
            counts: vec![0; plot_count],
            outside_board: BTreeMap::new(),
            visible: SightMembership::with_plot_count(plot_count).into(),
            touched: Vec::new(),
        }
    }

    fn replace_sources<'a>(
        &mut self,
        next: Sources,
        mut base_touched: impl FnMut(Contributor, &Plots) -> Option<&'a [PlotId]>,
    ) -> PlotChanges {
        self.touched.clear();
        let previous = std::mem::take(&mut self.sources);
        for (&source, before) in &previous {
            if let Some(after) = next.get(&source) {
                if std::ptr::eq(&**before, &**after) {
                    continue;
                }
                if let Some(changed) = base_touched(source, before) {
                    for &plot in changed {
                        self.change_count(plot, after.contains(&plot));
                    }
                } else {
                    for plot in before.difference(after) {
                        self.change_count(plot, false);
                    }
                    for plot in after.difference(before) {
                        self.change_count(plot, true);
                    }
                }
            } else {
                for plot in before.iter() {
                    self.change_count(plot, false);
                }
            }
        }
        for (source, after) in &next {
            if !previous.contains_key(source) {
                for plot in after.iter() {
                    self.change_count(plot, true);
                }
            }
        }
        self.sources = next;
        retain_sight_crossings(&mut self.touched);
        let mut changes = PlotChanges::default();
        if self.touched.is_empty() {
            return changes;
        }
        let visible: &mut SightMembership = &mut self.visible;
        if visible.is_empty() {
            visible.bind(self.counts.len());
        }
        for &plot in &self.touched {
            let has_sight = self
                .counts
                .get(plot.index())
                .or_else(|| self.outside_board.get(&plot))
                .is_some_and(|&n| n != 0);
            if has_sight {
                visible.insert(plot);
                changes.gained.push(plot);
            } else {
                visible.remove(&plot);
                changes.lost.push(plot);
            }
        }
        changes
    }

    fn change_count(&mut self, plot: PlotId, add: bool) {
        let (count, on_board) = match self.counts.get_mut(plot.index()) {
            Some(count) => (count, true),
            None => (self.outside_board.entry(plot).or_default(), false),
        };
        if add {
            if *count == 0 {
                self.touched.push(plot);
            }
            *count = count
                .checked_add(1)
                .expect("sight contributor count exhausted");
        } else {
            *count = count.checked_sub(1).expect("sight contributor is present");
            if *count == 0 {
                if !on_board {
                    self.outside_board.remove(&plot);
                }
                self.touched.push(plot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lone_owner_reuses_base_sight_and_its_delta_through_sharing_transitions() {
        let mut coverage = SightCoverage::default();
        let actor = PlayerId(0);
        let owner = Contributor::Player(actor);
        let partner = Contributor::Player(PlayerId(1));
        let [lost, kept, gained, foreign] = [1, 2, 100, 101].map(PlotId);
        let first: Plots = [lost, kept].into();
        let second: Plots = [kept, gained].into();
        let base_delta = [lost, gained];
        let other: Plots = [kept, foreign].into();
        let (initial, _) = coverage.publish_changes(
            actor,
            10,
            &Plots::default(),
            [(owner, first.clone())].into_iter(),
            |_, _| None,
        );
        assert!(std::ptr::eq(&*first, &*initial));

        let (moved, changes) = coverage.publish_changes(
            actor,
            10,
            &initial,
            [(owner, second.clone())].into_iter(),
            |source, prior| {
                assert_eq!(source, owner);
                assert!(std::ptr::eq(&**prior, &*first));
                Some(&base_delta)
            },
        );
        assert!(std::ptr::eq(&*second, &*moved));
        assert_eq!(changes.gained, [gained]);
        assert_eq!(changes.lost, [lost]);

        let (shared, changes) = coverage.publish_changes(
            actor,
            10,
            &moved,
            [(owner, second.clone()), (partner, other)].into_iter(),
            |_, _| None,
        );
        assert_eq!(*shared, SightMembership::from([kept, gained, foreign]));
        let Coverage::Shared(observer) = &coverage.0[&actor] else {
            panic!("expected shared observer coverage");
        };
        assert_eq!(observer.counts[kept.index()], 2);
        assert_eq!(changes.gained, [foreign]);
        assert!(changes.lost.is_empty());

        let (alone, changes) = coverage.publish_changes(
            actor,
            10,
            &shared,
            [(owner, second.clone())].into_iter(),
            |_, _| None,
        );
        assert!(std::ptr::eq(&*second, &*alone));
        assert!(changes.gained.is_empty());
        assert_eq!(changes.lost, [foreign]);
    }

    #[test]
    fn base_crossings_match_ordered_membership_differences_across_board_domains() {
        let [lost, gained, unchanged, lost_outside, gained_outside] =
            [1, 3, 5, 100, u32::MAX].map(PlotId);
        let mut previous = SightMembership::with_plot_count(8);
        previous.extend([lost_outside, unchanged, lost]);
        let previous = previous.into();
        let mut next = SightMembership::with_plot_count(128);
        next.extend([gained_outside, unchanged, gained]);
        let next: Plots = next.into();
        let expected = PlotChanges::between(&previous, &next);

        let mut crossings = vec![
            gained_outside,
            unchanged,
            lost_outside,
            gained,
            unchanged,
            lost,
        ];
        retain_sight_crossings(&mut crossings);
        let mut coverage = SightCoverage::default();
        let actor = PlayerId(0);
        let (_, changes) = coverage.publish_changes(
            actor,
            128,
            &previous,
            [(Contributor::Player(actor), next)].into_iter(),
            |_, _| Some(&crossings),
        );

        assert_eq!(changes.gained, [gained, gained_outside]);
        assert_eq!(changes.lost, [lost, lost_outside]);
        assert_eq!(changes.gained, expected.gained);
        assert_eq!(changes.lost, expected.lost);
    }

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

    #[test]
    fn contributor_replacement_preserves_the_view_when_final_membership_matches() {
        let actor = PlayerId(0);
        let owner = Contributor::Player(actor);
        let teammate = Contributor::Player(PlayerId(1));
        let replacement = Contributor::Player(PlayerId(2));
        let local = PlotId(4);
        let remote = PlotId(u32::MAX);
        let personal: Plots = [local].into();
        let shared: Plots = [remote].into();
        let mut coverage = SightCoverage::default();
        let initial = coverage.publish(
            actor,
            8,
            &Plots::default(),
            [(owner, personal.clone()), (teammate, shared.clone())].into_iter(),
        );
        let (unchanged, changes) = coverage.publish_changes(
            actor,
            8,
            &initial,
            [(owner, personal.clone()), (replacement, shared)].into_iter(),
            |_, _| None,
        );
        assert!(std::ptr::eq(&*initial, &*unchanged));
        assert!(changes.gained.is_empty());
        assert!(changes.lost.is_empty());

        let (final_view, changes) = coverage.publish_changes(
            actor,
            8,
            &unchanged,
            [(owner, personal)].into_iter(),
            |_, _| None,
        );
        assert_eq!(*initial, SightMembership::from([local, remote]));
        assert_eq!(*final_view, SightMembership::from([local]));
        assert_eq!(changes.lost, [remote]);
    }
}
