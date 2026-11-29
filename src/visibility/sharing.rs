//! Relationships that contribute to an observer's sight and detection.
use super::*;

pub(super) struct Sharing {
    pub(super) turn: u32,
    pub(super) observers: BTreeMap<PlayerId, ObserverSharing>,
    pub(super) suzerains: BTreeMap<PlayerId, PlayerId>,
    pub(super) city_recipients: BTreeMap<CityId, PlayerId>,
    recipients: BTreeMap<PlayerId, Vec<PlayerId>>,
    detector_recipients: BTreeMap<PlayerId, Vec<PlayerId>>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct ObserverSharing {
    pub(super) detectors: Vec<PlayerId>,
    military: Vec<PlayerId>,
    pub(super) suzerain_cities: Vec<(CityId, PlotId)>,
}

impl Sharing {
    pub(super) fn new(game: &Game, previous: Option<&Self>, city_sites_changed: bool) -> Self {
        let mut observers: BTreeMap<_, _> = game
            .players
            .ids()
            .map(|actor| {
                (
                    actor,
                    ObserverSharing {
                        detectors: detector_partners(game, actor),
                        ..ObserverSharing::default()
                    },
                )
            })
            .collect();
        for (a, b) in crate::diplomacy::alliances_sharing_visibility(game) {
            observers.get_mut(&a).unwrap().military.push(b);
            observers.get_mut(&b).unwrap().military.push(a);
        }
        let suzerains: BTreeMap<_, _> = game
            .players
            .ids()
            .filter_map(|actor| Some((actor, suzerain_for_sight(game, actor)?)))
            .collect();
        if let Some(old) = previous.filter(|old| old.suzerains == suzerains && !city_sites_changed)
        {
            for (&actor, observer) in &mut observers {
                if let Some(previous) = old.observers.get(&actor) {
                    observer
                        .suzerain_cities
                        .clone_from(&previous.suzerain_cities);
                }
            }
        } else if !suzerains.is_empty() {
            for (city, state) in game.cities.iter() {
                if let Some(observer) = suzerains.get(&state.owner) {
                    observers
                        .get_mut(observer)
                        .unwrap()
                        .suzerain_cities
                        .push((city, state.plot));
                }
            }
        }
        let mut recipients = BTreeMap::<_, Vec<_>>::new();
        let mut detector_recipients = BTreeMap::<_, Vec<_>>::new();
        let mut city_recipients = BTreeMap::new();
        for (&actor, observer) in &observers {
            for partner in observer.partners() {
                recipients.entry(partner).or_default().push(actor);
            }
            for &partner in &observer.detectors {
                detector_recipients.entry(partner).or_default().push(actor);
            }
            city_recipients.extend(
                observer
                    .suzerain_cities
                    .iter()
                    .map(|&(city, _)| (city, actor)),
            );
        }
        Self {
            turn: game.turn,
            observers,
            suzerains,
            city_recipients,
            recipients,
            detector_recipients,
        }
    }

    pub(super) fn recipients(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = PlayerId> + Clone + '_ {
        self.recipients.get(&owner).into_iter().flatten().copied()
    }

    pub(super) fn detector_recipients(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = PlayerId> + '_ {
        self.detector_recipients
            .get(&owner)
            .into_iter()
            .flatten()
            .copied()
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
