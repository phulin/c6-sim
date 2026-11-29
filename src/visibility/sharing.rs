//! Relationships that contribute to an observer's sight and detection.
use super::*;

#[derive(Debug, Default)]
pub(crate) struct RelationshipChanges {
    pub(super) new_free_cities: Option<PlayerId>,
    pub(crate) city_states: BTreeSet<PlayerId>,
    pub(super) military: bool,
    pub(super) detectors: bool,
}

impl RelationshipChanges {
    pub(super) fn is_empty(&self) -> bool {
        self.new_free_cities.is_none()
            && self.city_states.is_empty()
            && !self.military
            && !self.detectors
    }
}

#[derive(Default)]
pub(super) struct Sharing {
    pub(super) observers: BTreeMap<PlayerId, ObserverSharing>,
    pub(super) suzerains: BTreeMap<PlayerId, PlayerId>,
    city_recipients: BTreeMap<CityId, (PlayerId, PlotId)>,
    detectors: Vec<SharingPair>,
    military: Vec<SharingPair>,
    pub(super) military_expiration: Option<u32>,
    pub(super) emergency_expiration: Option<u32>,
    #[cfg(test)]
    pub(super) roster_checks: usize,
    #[cfg(test)]
    pub(super) alliance_reconciliations: usize,
    #[cfg(test)]
    pub(super) detector_reconciliations: usize,
    #[cfg(test)]
    pub(super) suzerainty_reconciliations: usize,
    pair_scratch: Vec<SharingPair>,
    group_scratch: Vec<PlayerId>,
    team_scratch: Vec<(u32, PlayerId)>,
}

type SharingPair = (PlayerId, PlayerId);

#[derive(Default)]
pub(super) struct ObserverSharing {
    pub(super) detectors: Vec<PlayerId>,
    military: Vec<PlayerId>,
    pub(super) suzerain_cities: Vec<(CityId, PlotId)>,
}

#[derive(Default)]
pub(super) struct SharingChanges {
    pub(super) roster: bool,
    pub(super) sight: BTreeSet<PlayerId>,
    pub(super) detectors: BTreeSet<PlayerId>,
}

impl Sharing {
    /// An exclusive decision session records relationship writes. Bootstrap and raw
    /// edits sample relationships from the game.
    pub(super) fn reconcile(
        &mut self,
        game: &Game,
        world: Option<&WorldChanges>,
    ) -> SharingChanges {
        let mut changes = SharingChanges::default();
        let relationships = world.and_then(|changes| changes.relationships.as_ref());
        if let Some(dirty) = relationships {
            if let Some(actor) = dirty.new_free_cities {
                self.observers.entry(actor).or_default();
            }
        } else {
            #[cfg(test)]
            {
                self.roster_checks += 1;
            }
            changes.roster = !self.observers.keys().copied().eq(game.players.ids());
            if changes.roster {
                for actor in game.players.ids() {
                    self.observers.entry(actor).or_default();
                }
            }
        }

        if changes.roster || relationships.is_none_or(|dirty| dirty.detectors) {
            self.update_detectors(game, &mut changes);
        }
        if changes.roster || relationships.is_none_or(|dirty| dirty.military) {
            self.update_military(game, &mut changes);
        }
        if let Some(dirty) = relationships {
            for owner in self.update_suzerains(game, dirty.city_states.iter().copied()) {
                if let Some(player) = game.players.get(owner) {
                    for &city in &player.cities {
                        self.update_city(city, game.cities.get(city), &mut changes.sight);
                    }
                }
            }
        } else {
            let changed_suzerains = self.reconcile_suzerains(game);
            if !changed_suzerains.is_empty() {
                for (city, state) in game.cities.iter() {
                    if changed_suzerains.contains(&state.owner) {
                        self.update_city(city, Some(state), &mut changes.sight);
                    }
                }
            }
        }
        if let Some(cities) = world.filter(|changes| changes.city_sites_changed) {
            for &city in &cities.cities {
                self.update_city(city, game.cities.get(city), &mut changes.sight);
            }
        }
        if changes.roster {
            self.observers
                .retain(|&actor, _| game.players.contains(actor));
        }
        changes
    }

    fn update_detectors(&mut self, game: &Game, changes: &mut SharingChanges) {
        #[cfg(test)]
        {
            self.detector_reconciliations += 1;
        }
        self.pair_scratch.clear();
        self.emergency_expiration = None;
        for (deadline, group) in crate::congress::emergency_vision_groups(game) {
            self.group_scratch.clear();
            self.group_scratch.extend(group);
            if self.group_scratch.len() < 2 {
                continue;
            }
            record_earliest(&mut self.emergency_expiration, deadline);
            for (index, &actor) in self.group_scratch.iter().enumerate() {
                self.pair_scratch.extend(
                    self.group_scratch[index + 1..]
                        .iter()
                        .map(|&partner| (actor, partner)),
                );
            }
        }
        if game.teams_share_visibility {
            self.team_scratch.clear();
            self.team_scratch
                .extend(game.players.iter().filter_map(|(actor, player)| {
                    let team = player.team?;
                    player.alive.then_some((team, actor))
                }));
            self.team_scratch.sort_unstable();
            for group in self.team_scratch.chunk_by(|a, b| a.0 == b.0) {
                for (index, &(_, actor)) in group.iter().enumerate() {
                    self.pair_scratch.extend(
                        group[index + 1..]
                            .iter()
                            .map(|&(_, partner)| (actor, partner)),
                    );
                }
            }
        }
        update_pairs(
            &mut self.observers,
            &mut self.detectors,
            &mut self.pair_scratch,
            |row| &mut row.detectors,
            &mut changes.detectors,
        );
        changes.sight.extend(&changes.detectors);
    }

    fn update_military(&mut self, game: &Game, changes: &mut SharingChanges) {
        #[cfg(test)]
        {
            self.alliance_reconciliations += 1;
        }
        self.pair_scratch.clear();
        self.military_expiration = None;
        for alliance in crate::diplomacy::alliances_sharing_visibility(game) {
            record_earliest(&mut self.military_expiration, alliance.until);
            let (a, b) = (alliance.a, alliance.b);
            self.pair_scratch.push((a.min(b), a.max(b)));
        }
        update_pairs(
            &mut self.observers,
            &mut self.military,
            &mut self.pair_scratch,
            |row| &mut row.military,
            &mut changes.sight,
        );
    }

    fn reconcile_suzerains(&mut self, game: &Game) -> BTreeSet<PlayerId> {
        #[cfg(test)]
        {
            self.suzerainty_reconciliations += 1;
        }
        let owners: BTreeSet<_> = game
            .players
            .iter()
            .filter(|(_, player)| player.alive && player.kind == PlayerKind::CityState)
            .map(|(owner, _)| owner)
            .chain(self.suzerains.keys().copied())
            .collect();
        self.update_suzerains(game, owners)
    }

    fn update_suzerains(
        &mut self,
        game: &Game,
        owners: impl IntoIterator<Item = PlayerId>,
    ) -> BTreeSet<PlayerId> {
        owners
            .into_iter()
            .filter(|&owner| {
                let next = peaceful_suzerain(game, owner);
                let previous = self.suzerains.get(&owner).copied();
                if next == previous {
                    return false;
                }
                if let Some(actor) = next {
                    self.suzerains.insert(owner, actor);
                } else {
                    self.suzerains.remove(&owner);
                }
                true
            })
            .collect()
    }

    fn update_city(
        &mut self,
        city: CityId,
        state: Option<&City>,
        sight_changes: &mut BTreeSet<PlayerId>,
    ) {
        let previous = self.city_recipients.get(&city).copied();
        let next = state.and_then(|city| Some((*self.suzerains.get(&city.owner)?, city.plot)));
        if previous == next {
            return;
        }
        let grant_changed = previous.map(|(actor, _)| actor) != next.map(|(actor, _)| actor);
        if let Some((actor, plot)) = previous {
            let row = &mut self.observers.get_mut(&actor).unwrap().suzerain_cities;
            set_member(row, (city, plot), false);
            self.city_recipients.remove(&city);
            if grant_changed {
                sight_changes.insert(actor);
            }
        }
        if let Some((actor, plot)) = next {
            let row = &mut self.observers.get_mut(&actor).unwrap().suzerain_cities;
            set_member(row, (city, plot), true);
            self.city_recipients.insert(city, (actor, plot));
            if grant_changed {
                sight_changes.insert(actor);
            }
        }
    }

    pub(super) fn recipients(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = PlayerId> + Clone + '_ {
        self.observers
            .get(&owner)
            .into_iter()
            .flat_map(ObserverSharing::partners)
    }

    pub(super) fn detector_recipients(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = PlayerId> + '_ {
        self.observers
            .get(&owner)
            .into_iter()
            .flat_map(|row| row.detectors.iter().copied())
    }

    pub(super) fn city_recipient(&self, city: CityId) -> Option<PlayerId> {
        self.city_recipients.get(&city).map(|&(actor, _)| actor)
    }
}

fn update_pairs(
    rows: &mut BTreeMap<PlayerId, ObserverSharing>,
    old: &mut Vec<SharingPair>,
    next: &mut Vec<SharingPair>,
    partners: impl Fn(&mut ObserverSharing) -> &mut Vec<PlayerId>,
    changed: &mut BTreeSet<PlayerId>,
) {
    next.sort_unstable();
    next.dedup();
    if old == next {
        return;
    }
    for (pairs, other, insert) in [(&*old, &*next, false), (&*next, &*old, true)] {
        for &(a, b) in pairs {
            if other.binary_search(&(a, b)).is_ok() {
                continue;
            }
            set_member(partners(rows.get_mut(&a).unwrap()), b, insert);
            set_member(partners(rows.get_mut(&b).unwrap()), a, insert);
            changed.extend([a, b]);
        }
    }
    std::mem::swap(old, next);
}

fn set_member<T: Ord>(row: &mut Vec<T>, member: T, insert: bool) {
    match (row.binary_search(&member), insert) {
        (Ok(index), false) => {
            row.remove(index);
        }
        (Err(index), true) => row.insert(index, member),
        _ => {}
    }
}

impl ObserverSharing {
    pub(super) fn partners(&self) -> impl Iterator<Item = PlayerId> + Clone + '_ {
        self.detectors.iter().chain(&self.military).copied()
    }
}

fn record_earliest(slot: &mut Option<u32>, deadline: u32) {
    *slot = Some(slot.map_or(deadline, |current| current.min(deadline)));
}

fn peaceful_suzerain(game: &Game, owner: PlayerId) -> Option<PlayerId> {
    if !game
        .players
        .get(owner)
        .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
    {
        return None;
    }
    crate::diplomacy::suzerain(game, owner)
        .filter(|&actor| !crate::systems::is_at_war(game, actor, owner))
}
