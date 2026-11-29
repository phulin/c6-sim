//! Route changed plots to the observers that can currently see them.
use super::*;

#[derive(Default)]
pub(super) struct VisibleObservers {
    plots: Vec<u64>,
    // Outside-board plots and player IDs past the first machine word are valid
    // for authored states with arbitrary stable IDs.
    sparse: BTreeMap<PlotId, BTreeSet<PlayerId>>,
}

impl VisibleObservers {
    pub(super) fn rebuild(&mut self, game: &Game) {
        self.plots.resize(game.board.plots.len(), 0);
        self.plots.fill(0);
        self.sparse.clear();
        for (actor, player) in game.players.iter() {
            let bit = 1u64.checked_shl(actor.0);
            for plot in player.visible.iter() {
                self.add(actor, plot, bit);
            }
        }
    }

    pub(super) fn observers_at(&self, plot: PlotId) -> impl Iterator<Item = PlayerId> + '_ {
        let mut observers = self.plots.get(plot.index()).copied().unwrap_or(0);
        std::iter::from_fn(move || {
            let index = observers.trailing_zeros();
            if index == u64::BITS {
                return None;
            }
            observers &= observers - 1;
            Some(PlayerId(index))
        })
        .chain(self.sparse.get(&plot).into_iter().flatten().copied())
    }

    pub(super) fn contains(&self, actor: PlayerId, plot: PlotId) -> bool {
        match self.plots.get(plot.index()).zip(1u64.checked_shl(actor.0)) {
            Some((&observers, bit)) => observers & bit != 0,
            None => self
                .sparse
                .get(&plot)
                .is_some_and(|ids| ids.contains(&actor)),
        }
    }

    pub(super) fn update(&mut self, actor: PlayerId, gained: &[PlotId], lost: &[PlotId]) {
        let bit = 1u64.checked_shl(actor.0);
        for &plot in lost {
            if let Some((observers, bit)) = self.plots.get_mut(plot.index()).zip(bit) {
                *observers &= !bit;
            } else if let std::collections::btree_map::Entry::Occupied(mut row) =
                self.sparse.entry(plot)
            {
                row.get_mut().remove(&actor);
                if row.get().is_empty() {
                    row.remove();
                }
            }
        }
        for &plot in gained {
            self.add(actor, plot, bit);
        }
    }

    fn add(&mut self, actor: PlayerId, plot: PlotId, bit: Option<u64>) {
        if let Some((observers, bit)) = self.plots.get_mut(plot.index()).zip(bit) {
            *observers |= bit;
        } else {
            self.sparse.entry(plot).or_default().insert(actor);
        }
    }
}

#[derive(Default)]
pub(super) struct ObserverWork {
    pub(super) plots: BTreeSet<PlotId>,
    pub(super) detector_sharing_changed: bool,
    pub(super) resources_changed: bool,
    pub(super) recalculation: Option<SightRecalculation>,
}

pub(super) enum SightRecalculation {
    Full,
    Local(coverage::DirtyWords),
}

pub(super) fn route_plots(
    work: &mut BTreeMap<PlayerId, ObserverWork>,
    observation: &VisibleObservers,
    plots: impl IntoIterator<Item = PlotId>,
    after: Option<PlayerId>,
) {
    for plot in plots {
        for actor in observation.observers_at(plot) {
            if after.is_none_or(|previous| actor > previous) {
                work.entry(actor).or_default().plots.insert(plot);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ObserverHistory {
    resources: Vec<Option<ResourceMask>>,
    pub(super) visible: Option<VisibleObservers>,
    pub(super) untracked_coverage: Option<coverage::UntrackedCoverage>,
    #[cfg(test)]
    pub(super) untracked_rows_checked: usize,
    #[cfg(test)]
    pub(super) processed: Vec<PlayerId>,
}

impl ObserverHistory {
    pub(super) fn hidden_resources(&self, actor: PlayerId) -> Option<ResourceMask> {
        self.resources.get(actor.index()).copied().flatten()
    }

    fn reconcile_resources(
        &mut self,
        game: &Game,
        requirements: &ResourceRevealRequirements,
        changes: Option<&WorldChanges>,
        work: &mut BTreeMap<PlayerId, ObserverWork>,
    ) {
        if let Some(changes) = changes
            && let Some(relationships) = &changes.relationships
        {
            if let Some(actor) = relationships.new_free_cities {
                let player = game.players.get(actor).unwrap();
                if self.resources.len() <= actor.index() {
                    self.resources.resize(actor.index() + 1, None);
                }
                self.resources[actor.index()] =
                    Some(hidden_resources(requirements, game, actor, player));
            }
            for &(actor, ref change) in &changes.sight_support.resource_disclosures {
                let Some(Some(hidden)) = self.resources.get_mut(actor.index()) else {
                    continue;
                };
                let revealed = match *change {
                    ResourceDisclosure::Technology(technology) => {
                        requirements.unlocked_by(technology)
                    }
                    ResourceDisclosure::Resource(resource) => std::iter::once(resource).collect(),
                };
                if hidden.release(revealed) {
                    work.entry(actor).or_default().resources_changed = true;
                }
            }
            return;
        }

        // The first publication of a session, a roster rebuild and raw Game
        // edits may replace either membership, including removing old unlocks.
        let players = game.players.slots();
        self.resources.resize(players.len(), None);
        for (index, (player, recorded)) in players.zip(&mut self.resources).enumerate() {
            let actor = PlayerId::from_index(index);
            let current = player.map(|player| hidden_resources(requirements, game, actor, player));
            if recorded.is_some_and(|old| current.is_some_and(|mask| mask != old)) {
                work.entry(actor).or_default().resources_changed = true;
            }
            *recorded = current;
        }
    }
}

pub(super) struct ObserverInputs<'a> {
    pub(super) sharing: &'a Sharing,
    pub(super) sharing_changes: SharingChanges,
    pub(super) managed_bases: Option<&'a base_sight::Bases>,
    pub(super) requirements: &'a ResourceRevealRequirements,
    pub(super) targeted: bool,
    pub(super) changed_owners: Option<&'a BTreeSet<PlayerId>>,
    pub(super) changed_entities: Option<&'a [PlotId]>,
    pub(super) world_changes: Option<&'a WorldChanges>,
    pub(super) moved_owners: &'a BTreeSet<PlayerId>,
    pub(super) passage: Option<&'a PassageSight>,
}

pub(super) struct ObserverPlan {
    pub(super) work: BTreeMap<PlayerId, ObserverWork>,
    pub(super) visible_observers: Option<VisibleObservers>,
}

impl ObserverPlan {
    pub(super) fn prepare(
        game: &Game,
        history: &mut ObserverHistory,
        inputs: ObserverInputs<'_>,
    ) -> Self {
        let ObserverInputs {
            sharing,
            sharing_changes,
            managed_bases,
            requirements,
            targeted,
            changed_owners,
            changed_entities,
            world_changes,
            moved_owners,
            passage,
        } = inputs;
        let mut visible_observers = history.visible.take();
        #[cfg(test)]
        {
            history.processed.clear();
            history.untracked_rows_checked = 0;
        }
        let mut work = BTreeMap::<PlayerId, ObserverWork>::new();
        if let Some(bases) = managed_bases {
            let plot_count = game.board.plots.len();
            for actor in sharing_changes.sight {
                if game.players.contains(actor) {
                    work.entry(actor).or_default().recalculation = Some(SightRecalculation::Full);
                }
            }
            for actor in sharing_changes.detectors {
                if game.players.contains(actor) {
                    work.entry(actor).or_default().detector_sharing_changed = true;
                }
            }
            let mut touch = |actor, plots: &[PlotId]| {
                if let Some(player) = game.players.get(actor) {
                    let recalculation = &mut work.entry(actor).or_default().recalculation;
                    let local = || SightRecalculation::Local(Default::default());
                    if let SightRecalculation::Local(dirty) =
                        recalculation.get_or_insert_with(local)
                    {
                        if plots.is_empty() || player.visible.covers(plot_count) {
                            dirty.extend(plots, plot_count);
                        } else {
                            *recalculation = Some(SightRecalculation::Full);
                        }
                    }
                }
            };
            for (owner, plots) in bases.owner_crossings() {
                for actor in std::iter::once(owner).chain(sharing.recipients(owner)) {
                    touch(actor, plots);
                }
            }
            for (city, plots) in bases.city_center_crossings() {
                if let Some(actor) = sharing.city_recipient(city) {
                    touch(actor, plots);
                }
            }
            for &owner in moved_owners {
                touch(owner, &[]);
            }
            history.reconcile_resources(game, requirements, world_changes, &mut work);
            let mut rebuild_observers = sharing_changes.roster;
            if changed_entities.is_none() {
                // Bootstrap every row, including observers who lost all sight sources.
                for id in game.players.ids() {
                    work.entry(id).or_default().recalculation = Some(SightRecalculation::Full);
                }
            } else if let Some(relationships) =
                world_changes.and_then(|changes| changes.relationships.as_ref())
            {
                // Within the exclusive session, this publisher owns visible sight
                // and entity knowledge. Lifecycle adds an empty Free Cities row.
                if let Some(id) = relationships.new_free_cities {
                    work.entry(id).or_default().recalculation = Some(SightRecalculation::Full);
                }
                if !targeted {
                    for id in game.players.ids() {
                        work.entry(id).or_default();
                    }
                }
            } else {
                // The standalone incremental helper also accepts raw Game edits.
                // Compare the published rows to find replaced sight or knowledge.
                for (id, player) in game.players.iter() {
                    #[cfg(test)]
                    {
                        history.untracked_rows_checked += 1;
                    }
                    let invalid = sharing_changes.roster
                        || !history
                            .untracked_coverage
                            .as_ref()
                            .is_some_and(|coverage| coverage.uses_visible(id, &player.visible));
                    if invalid {
                        work.entry(id).or_default().recalculation = Some(SightRecalculation::Full);
                        rebuild_observers = true;
                    }
                    if !targeted || game.systems.entity_knowledge.for_player(id).is_none() {
                        work.entry(id).or_default();
                    }
                }
            }
            if targeted {
                if rebuild_observers || visible_observers.is_none() {
                    visible_observers
                        .get_or_insert_with(Default::default)
                        .rebuild(game);
                }
                let observation = visible_observers.as_ref().unwrap();
                let changes = world_changes.unwrap();
                route_plots(
                    &mut work,
                    observation,
                    changed_entities.unwrap().iter().copied(),
                    None,
                );
                for &(first, second) in &changes.cliff_edges {
                    for actor in observation.observers_at(first) {
                        if observation.contains(actor, second) {
                            work.entry(actor).or_default();
                        }
                    }
                }
                for (owner, plots) in bases.detector_changes() {
                    for recipient in
                        std::iter::once(owner).chain(sharing.detector_recipients(owner))
                    {
                        for &plot in plots {
                            if observation.contains(recipient, plot) {
                                work.entry(recipient).or_default().plots.insert(plot);
                            }
                        }
                    }
                }
                for &actor in changes.new_owners.keys() {
                    work.entry(actor).or_default();
                }
            }
        } else {
            for id in game.players.ids() {
                let observer = &sharing.observers[&id];
                let owner_changed = changed_owners.is_none_or(|owners| {
                    owners.contains(&id)
                        || observer.partners().any(|partner| owners.contains(&partner))
                        || owners
                            .iter()
                            .any(|owner| sharing.suzerains.get(owner) == Some(&id))
                });
                work.entry(id).or_default().recalculation =
                    owner_changed.then_some(SightRecalculation::Full);
            }
        }
        if let Some(passage) = passage {
            for id in std::iter::once(passage.actor).chain(sharing.recipients(passage.actor)) {
                work.entry(id).or_default();
            }
        }
        Self {
            work,
            visible_observers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_visibility_routes_sparse_ids_and_only_later_contact_observers() {
        let mut visible = VisibleObservers {
            plots: vec![0; 3],
            sparse: BTreeMap::new(),
        };
        let on_board = PlotId(2);
        let outside = PlotId(9);
        let early = PlayerId(3);
        let late = PlayerId(71);
        visible.update(early, &[on_board], &[]);
        visible.update(late, &[on_board, outside], &[]);
        assert!(visible.contains(early, on_board));
        assert!(visible.contains(late, outside));

        let mut queue = BTreeMap::from([(early, ObserverWork::default())]);
        let (published, _) = queue.pop_first().unwrap();
        assert!(queue.is_empty());
        route_plots(&mut queue, &visible, [on_board, outside], Some(published));
        let (next, work) = queue.pop_first().unwrap();
        assert_eq!(next, late);
        assert_eq!(work.plots, BTreeSet::from([on_board, outside]));
        assert!(work.recalculation.is_none());
        assert!(queue.is_empty());

        visible.update(late, &[], &[on_board, outside]);
        assert_eq!(
            visible.observers_at(on_board).collect::<Vec<_>>(),
            vec![early]
        );
        assert_eq!(visible.observers_at(outside).next(), None);
        assert!(!visible.contains(late, on_board));
    }
}
