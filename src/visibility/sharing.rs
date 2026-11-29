//! Relationships that contribute to an observer's sight and detection.
use super::*;

#[derive(Default)]
pub(super) struct Sharing {
    pub(super) observers: BTreeMap<PlayerId, ObserverSharing>,
    pub(super) suzerains: BTreeMap<PlayerId, PlayerId>,
    city_recipients: BTreeMap<CityId, (PlayerId, PlotId)>,
    detectors: Vec<SharingPair>,
    military: Vec<SharingPair>,
    envoys: BTreeMap<PlayerId, EnvoyInputs>,
    ranked_suzerains: BTreeMap<PlayerId, PlayerId>,
    pair_scratch: Vec<SharingPair>,
    group_scratch: Vec<PlayerId>,
    team_scratch: Vec<(u32, PlayerId)>,
    amani_scratch: Vec<AmaniInput>,
}

type SharingPair = (PlayerId, PlayerId);
type AmaniInput = (PlayerId, bool, bool);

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

#[derive(Default)]
struct EnvoyInputs {
    placed: BTreeMap<PlayerId, u32>,
    amani: Vec<AmaniInput>,
}

impl EnvoyInputs {
    fn update(
        &mut self,
        placed: &BTreeMap<PlayerId, u32>,
        amani: &[AmaniInput],
        changed: &mut BTreeSet<PlayerId>,
    ) {
        if self.placed != *placed {
            changed.extend(self.placed.iter().filter_map(|(&city_state, count)| {
                (placed.get(&city_state) != Some(count)).then_some(city_state)
            }));
            changed.extend(placed.iter().filter_map(|(&city_state, count)| {
                (self.placed.get(&city_state) != Some(count)).then_some(city_state)
            }));
            self.placed.clone_from(placed);
        }
        if self.amani != amani {
            changed.extend(self.amani.iter().map(|&(city_state, _, _)| city_state));
            changed.extend(amani.iter().map(|&(city_state, _, _)| city_state));
            self.amani.clear();
            self.amani.extend_from_slice(amani);
        }
    }
}

impl Sharing {
    /// Reconcile from authoritative relationships. Public edits, deadlines,
    /// and visibility's own first-contact effects use the same path as commands.
    pub(super) fn reconcile(
        &mut self,
        game: &Game,
        cities: Option<&WorldChanges>,
    ) -> SharingChanges {
        let mut changes = SharingChanges::default();
        changes.roster = !self.observers.keys().copied().eq(game.players.ids());
        if changes.roster {
            for actor in game.players.ids() {
                self.observers.entry(actor).or_default();
            }
        }

        self.update_player_sharing(game, &mut changes);
        let changed_suzerains = self.update_suzerains(game);
        if !changed_suzerains.is_empty() {
            for (city, state) in game.cities.iter() {
                if changed_suzerains.contains(&state.owner) {
                    self.update_city(city, Some(state), &mut changes.sight);
                }
            }
        }
        if let Some(cities) = cities.filter(|changes| changes.city_sites_changed) {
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

    fn update_player_sharing(&mut self, game: &Game, changes: &mut SharingChanges) {
        self.pair_scratch.clear();
        for group in crate::congress::emergency_vision_groups(game) {
            self.group_scratch.clear();
            self.group_scratch.extend(group);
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

        self.pair_scratch.clear();
        self.pair_scratch.extend(
            crate::diplomacy::alliances_sharing_visibility(game).map(|(a, b)| (a.min(b), a.max(b))),
        );
        update_pairs(
            &mut self.observers,
            &mut self.military,
            &mut self.pair_scratch,
            |row| &mut row.military,
            &mut changes.sight,
        );
    }

    fn update_suzerains(&mut self, game: &Game) -> BTreeSet<PlayerId> {
        use crate::diplomacy::{GovernorKind, Promotion};

        let qualifies = |player: &Player| player.alive && player.kind == PlayerKind::Major;
        let mut changed_envoys = BTreeSet::new();
        self.envoys.retain(|&actor, old| {
            let keep = game.players.get(actor).is_some_and(qualifies);
            if !keep {
                changed_envoys.extend(old.placed.keys().copied());
                changed_envoys.extend(old.amani.iter().map(|&(city_state, _, _)| city_state));
            }
            keep
        });
        for (actor, player) in game.players.iter().filter(|(_, player)| qualifies(player)) {
            self.amani_scratch.clear();
            self.amani_scratch
                .extend(player.governors.iter().filter_map(|governor| {
                    if governor.kind != GovernorKind::Amani {
                        return None;
                    }
                    let city_state = game.cities.get(governor.city?)?.owner;
                    Some((
                        city_state,
                        governor.is_established(game.turn),
                        governor.promotions.contains_id(Promotion::Puppeteer),
                    ))
                }));
            self.amani_scratch.sort_unstable();
            if let Some(old) = self.envoys.get_mut(&actor) {
                old.update(&player.envoys, &self.amani_scratch, &mut changed_envoys);
            } else if !player.envoys.is_empty() || !self.amani_scratch.is_empty() {
                let mut inputs = EnvoyInputs::default();
                inputs.update(&player.envoys, &self.amani_scratch, &mut changed_envoys);
                self.envoys.insert(actor, inputs);
            }
        }

        // Envoys determine rank independently of war. A declaration or peace
        // agreement only changes whether the current winner receives sight.
        for city_state in changed_envoys {
            if let Some(actor) = crate::diplomacy::suzerain(game, city_state) {
                self.ranked_suzerains.insert(city_state, actor);
            } else {
                self.ranked_suzerains.remove(&city_state);
            }
        }
        let mut changed = BTreeSet::new();
        self.suzerains.retain(|city_state, _| {
            let keep = self.ranked_suzerains.contains_key(city_state);
            if !keep {
                changed.insert(*city_state);
            }
            keep
        });
        for (&city_state, &actor) in &self.ranked_suzerains {
            let eligible = game
                .players
                .get(city_state)
                .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
                && !crate::systems::is_at_war(game, actor, city_state);
            if eligible {
                if self.suzerains.get(&city_state) != Some(&actor) {
                    self.suzerains.insert(city_state, actor);
                    changed.insert(city_state);
                }
            } else if self.suzerains.remove(&city_state).is_some() {
                changed.insert(city_state);
            }
        }
        changed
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
        if let Some((actor, plot)) = previous {
            let row = &mut self.observers.get_mut(&actor).unwrap().suzerain_cities;
            set_member(row, (city, plot), false);
            self.city_recipients.remove(&city);
            sight_changes.insert(actor);
        }
        if let Some((actor, plot)) = next {
            let row = &mut self.observers.get_mut(&actor).unwrap().suzerain_cities;
            set_member(row, (city, plot), true);
            self.city_recipients.insert(city, (actor, plot));
            sight_changes.insert(actor);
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

    pub(super) fn contributors(
        &self,
        game: &Game,
        bases: &base_sight::Bases,
        actor: PlayerId,
    ) -> Vec<(Contributor, Shared<BTreeSet<PlotId>>)> {
        let mut sources: Vec<_> = std::iter::once(actor)
            .chain(
                self.partners()
                    .filter(|&partner| game.players.contains(partner)),
            )
            .map(|owner| (Contributor::Player(owner), bases.plots(owner)))
            .chain(self.suzerain_cities.iter().filter_map(|&(city, _)| {
                Some((Contributor::SuzerainCity(city), bases.city_center(city)?))
            }))
            .collect();
        sources.sort_unstable_by_key(|(source, _)| *source);
        sources.dedup_by_key(|(source, _)| *source);
        sources
    }
}
