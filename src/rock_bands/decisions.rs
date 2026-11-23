use super::*;
use crate::{
    action_space::{
        ActionFamily, Availability, BandNameConstraint, Family, RockBandNameOptions,
        RockBandPurchaseOptions,
    },
    query::construction::player::ConstructionView,
};

pub(crate) const VENUE_UNCONFIRMED: &str =
    "Foreign venue buildings, parks and Music Censorship may be undisclosed";

/// One owned city or Rock Band that may have a Rock Band decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionScope {
    Purchase(CityId),
    Band(UnitId),
}

pub(crate) struct Decisions<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a crate::model::Player,
    published_sightings: bool,
}

impl<'a> Decisions<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        published_sightings: bool,
    ) -> Option<Self> {
        let player = game.players.get(actor)?;
        (player.alive && player.kind == PlayerKind::Major).then_some(Self {
            rules,
            game,
            actor,
            player,
            published_sightings,
        })
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = UnitId> + use<'a> {
        let game = self.game;
        let actor = self.actor;
        state(game).bands.iter().filter_map(move |(&id, band)| {
            (band.owner == actor && game.units.get(id).is_some_and(|unit| unit.owner == actor))
                .then_some(id)
        })
    }

    pub(crate) fn scopes(&self) -> Vec<DecisionScope> {
        let mut scopes = Vec::new();
        if self.can_afford_purchase() {
            let mut cities: Vec<_> = self
                .player
                .cities
                .iter()
                .copied()
                .filter(|&id| {
                    self.game
                        .cities
                        .get(id)
                        .is_some_and(|city| city.owner == self.actor)
                })
                .collect();
            cities.sort_unstable();
            scopes.extend(cities.into_iter().map(DecisionScope::Purchase));
        }
        scopes.extend(self.ids().map(DecisionScope::Band));
        scopes
    }

    fn band(&self, id: UnitId) -> Option<(&Band, &Unit)> {
        let band = state(self.game)
            .bands
            .get(&id)
            .filter(|band| band.owner == self.actor)?;
        let unit = self
            .game
            .units
            .get(id)
            .filter(|unit| unit.owner == self.actor)?;
        Some((band, unit))
    }

    fn can_afford_purchase(&self) -> bool {
        self.player.civics.contains("cold_war")
            && self.rules.units.contains_key("rock_band")
            && self.player.faith >= purchase_cost(self.rules, self.game, self.actor)
    }

    fn can_purchase(&self, city: CityId) -> bool {
        self.can_afford_purchase()
            && ConstructionView::new(self.rules, self.game, self.actor, None)
                .expect("known player")
                .with_published_sightings(self.published_sightings)
                .special_deployment(city, "rock_band")
                == Some(false)
    }

    fn known_concert_site(&self, band: &Band, unit: &Unit) -> bool {
        valid_name(&band.name)
            && !band.performed.contains(&unit.plot)
            && self
                .player
                .known_plots
                .get(&unit.plot)
                .and_then(|tile| tile.owner)
                .is_some_and(|owner| {
                    owner != self.actor
                        && self.player.met.contains(&owner)
                        && self
                            .game
                            .players
                            .get(owner)
                            .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
                })
    }

    pub(crate) fn availability(&self, command: &Command) -> Option<Availability> {
        match command {
            Command::Purchase { city, name } => {
                (valid_name(name) && self.can_purchase(*city)).then_some(Availability::Known)
            }
            Command::Name { unit, name } => {
                (valid_name(name) && self.band(*unit).is_some()).then_some(Availability::Known)
            }
            Command::Promote { unit, promotion } => {
                let (band, unit) = self.band(*unit)?;
                (!unit.movement.is_empty()
                    && promotion_choices(self.rules, self.game, band)
                        .any(|choice| choice == *promotion))
                .then_some(Availability::Known)
            }
            Command::Concert { unit } => {
                let (band, unit) = self.band(*unit)?;
                (!unit.movement.is_empty()
                    && self.known_concert_site(band, unit)
                    && promotion_choices(self.rules, self.game, band)
                        .next()
                        .is_none())
                .then(concert_availability)
            }
        }
    }

    pub(crate) fn purchase_options(&self, city: CityId) -> Option<Family> {
        self.can_purchase(city).then(|| {
            family(
                ActionFamily::RockBandPurchase(RockBandPurchaseOptions {
                    city,
                    name: BandNameConstraint { max_characters: 80 },
                    suggested_name: "New Band".into(),
                }),
                Availability::Known,
            )
        })
    }

    pub(crate) fn options(&self, unit: UnitId) -> Vec<Family> {
        let Some((band, unit_state)) = self.band(unit) else {
            return Vec::new();
        };
        let mut choices = vec![family(
            ActionFamily::RockBandName(RockBandNameOptions {
                unit,
                name: BandNameConstraint { max_characters: 80 },
                suggested_name: if band.name.trim().is_empty() {
                    "New Band".into()
                } else {
                    band.name.clone()
                },
            }),
            Availability::Known,
        )];
        if unit_state.movement.is_empty() {
            return choices;
        }
        let promotions: Vec<_> = promotion_choices(self.rules, self.game, band)
            .map(|promotion| Command::Promote { unit, promotion })
            .collect();
        if !promotions.is_empty() {
            choices.push(family(
                ActionFamily::RockBand(promotions),
                Availability::Known,
            ));
        } else if self.known_concert_site(band, unit_state) {
            choices.push(family(
                ActionFamily::RockBand(vec![Command::Concert { unit }]),
                concert_availability(),
            ));
        }
        choices
    }
}

pub(crate) fn concert_availability() -> Availability {
    Availability::Conditional {
        reason: VENUE_UNCONFIRMED.into(),
    }
}

fn family(choices: ActionFamily, availability: Availability) -> Family {
    Family {
        choices,
        availability,
        resolves: Vec::new(),
    }
}
