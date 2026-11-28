use super::*;
use crate::model::DistrictKind;
use crate::{
    action_space::{
        ActionFamily, Availability, BandNameConstraint, Family, RockBandNameOptions,
        RockBandPurchaseOptions,
    },
    civilization::{ContentKind, is_kind},
    production::ConstructionStatus,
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

pub(crate) fn owned_band(game: &Game, actor: PlayerId, id: UnitId) -> Option<(&Band, &Unit)> {
    let unit = game
        .units
        .get(id)
        .filter(|unit| unit.owner == actor && unit.kind == "rock_band")?;
    let band = state(game)
        .bands
        .get(&id)
        .filter(|band| band.owner == actor)?;
    Some((band, unit))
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
        state(game)
            .bands
            .keys()
            .copied()
            .filter(move |&id| owned_band(game, actor, id).is_some())
    }

    pub(crate) fn scopes(&self) -> Vec<DecisionScope> {
        let mut scopes = Vec::new();
        if self.purchase_enabled() {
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
                        && self.can_afford_purchase(id)
                })
                .collect();
            cities.sort_unstable();
            scopes.extend(cities.into_iter().map(DecisionScope::Purchase));
        }
        scopes.extend(self.ids().map(DecisionScope::Band));
        scopes
    }

    fn band(&self, id: UnitId) -> Option<(&Band, &Unit)> {
        owned_band(self.game, self.actor, id)
    }

    fn purchase_enabled(&self) -> bool {
        self.player.civics.contains("cold_war") && self.rules.units.contains_key("rock_band")
    }

    fn can_afford_purchase(&self, city: CityId) -> bool {
        purchase_cost_in_city(self.rules, self.game, self.actor, city)
            .is_some_and(|cost| self.player.faith.can_afford(cost))
    }

    fn can_purchase(&self, city: CityId) -> bool {
        self.purchase_enabled()
            && self.can_afford_purchase(city)
            && ConstructionView::new(self.rules, self.game, self.actor, None)
                .expect("known player")
                .with_published_sightings(self.published_sightings)
                .special_deployment(city, "rock_band")
                == Some(false)
    }

    fn possible_concert_site(&self, band: &Band, unit: &Unit) -> bool {
        let Some(tile) = self.player.known_plots.get(&unit.plot) else {
            return false;
        };
        let Some(owner) = tile.owner else {
            return false;
        };
        concert_readiness(self.rules, unit, band).is_ok()
            && owner != self.actor
            && self.player.met.contains(&owner)
            && self
                .game
                .players
                .get(owner)
                .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
            && (self.rules.id != crate::content::STOCK_RULESET_ID
                || !self.player.visible.contains(&unit.plot)
                || self.possible_stock_venue(unit.plot, tile, owner, band))
    }

    fn possible_stock_venue(
        &self,
        plot: PlotId,
        tile: &Plot,
        owner: PlayerId,
        band: &Band,
    ) -> bool {
        if !stock_concert_terrain(tile, || {
            crate::geography::known_natural_wonder_at(self.game, self.actor, plot)
                .is_none_or(|(_, kind)| crate::geography::definition(kind).passable)
        }) {
            return false;
        }
        let district = if let Some(id) = tile.district {
            let Some(district) = self
                .game
                .systems
                .entity_knowledge
                .for_player(self.actor)
                .and_then(|knowledge| knowledge.districts.current(id))
                .filter(|district| district.owner == owner && district.plot == plot)
            else {
                return true;
            };
            if district.kind == DistrictKind::CityCenter {
                return false;
            }
            Some(district)
        } else {
            None
        };
        // A Music Festival can use a National Park whose designation is undisclosed.
        tile.wonder.is_some()
            || seaside_resort_venue(tile, band)
            || band.promotions.contains(&Promotion::MusicFestival)
            || district.is_some_and(|district| {
                (district.construction == ConstructionStatus::Complete
                    && !district.pillaged
                    && stock_district_venue_bonus(district.kind, band).0 > 0)
                    || STOCK_VENUE_BUILDINGS.iter().any(|(key, _)| {
                        self.rules.buildings.get(*key).is_some_and(|building| {
                            is_kind(
                                self.rules,
                                ContentKind::District,
                                district.kind.as_str(),
                                building.district.as_str(),
                            )
                        })
                    })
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
                self.possible_concert_site(band, unit)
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
        }
        if self.possible_concert_site(band, unit_state) {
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
