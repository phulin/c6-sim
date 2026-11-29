use super::*;
use crate::model::ImprovementKind;
use crate::{
    action_space::Availability,
    query::{construction::player::ConstructionView, movement::observed::Facts},
};
use std::cell::OnceCell;

/// A Great Person class or owned entity that may have a Culture decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionScope {
    Recruitment(Class),
    Person(u32),
    /// Swap candidates are listed under the lower Great Work ID.
    Work(u32),
    City(CityId),
    Unit(UnitId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionChoice {
    pub command: Command,
    pub availability: Availability,
}

pub(crate) struct Decisions<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    published_sightings: bool,
    city_ids: OnceCell<Vec<CityId>>,
    construction: OnceCell<ConstructionView<'a, 'a>>,
}

impl<'a> Decisions<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        published_sightings: bool,
    ) -> Option<Self> {
        let player = living_major(game, actor).ok()?;
        Some(Self {
            rules,
            game,
            actor,
            player,
            published_sightings,
            city_ids: OnceCell::new(),
            construction: OnceCell::new(),
        })
    }

    fn cities(&self) -> impl Iterator<Item = (CityId, &'a City)> + '_ {
        self.city_ids
            .get_or_init(|| {
                let mut cities = self.player.cities.clone();
                cities.sort_unstable();
                cities
            })
            .iter()
            .copied()
            .filter_map(|id| {
                let city = self.game.cities.get(id)?;
                (city.owner == self.actor).then_some((id, city))
            })
    }

    fn slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.cities().flat_map(|(id, _)| slots(self.game, id))
    }

    fn work(&self, id: u32) -> Option<&'a Work> {
        owned_work(self.game, self.actor, id)
    }

    fn unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.game
            .units
            .get(id)
            .filter(|unit| unit.owner == self.actor)
    }

    pub(crate) fn person_ids(&self) -> impl Iterator<Item = u32> + use<'a> {
        let actor = self.actor;
        self.game
            .systems
            .culture
            .people
            .iter()
            .enumerate()
            .filter(move |(_, person)| person.owner == actor)
            .map(|(id, _)| id as u32)
    }

    pub(crate) fn work_ids(&self) -> impl Iterator<Item = u32> + use<'a> {
        let game = self.game;
        let actor = self.actor;
        game.systems
            .culture
            .works
            .iter()
            .enumerate()
            .filter_map(move |(id, work)| {
                let id = id as u32;
                (work.location.owner(game) == Some(actor)
                    && !game.systems.culture.destroyed_works.contains(&id))
                .then_some(id)
            })
    }

    pub(crate) fn scopes(&self) -> Vec<DecisionScope> {
        let mut scopes: Vec<_> = Class::ALL
            .into_iter()
            .filter(|&class| self.recruitment_availabilities(class).next().is_some())
            .map(DecisionScope::Recruitment)
            .collect();
        scopes.extend(
            self.person_ids()
                .filter(|&id| {
                    let person = &self.game.systems.culture.people[id as usize];
                    self.ready_person_position(person).is_some()
                        || PersonWaitPlan::eligible(self.rules, person)
                })
                .map(DecisionScope::Person),
        );
        scopes.extend(self.work_ids().map(DecisionScope::Work));

        let naturalist_enabled = self.naturalist_enabled();
        let corporations = &self.game.systems.culture.corporations;
        if naturalist_enabled || corporations.enabled && !corporations.pending_products.is_empty() {
            scopes.extend(self.cities().filter_map(|(id, _)| {
                (naturalist_enabled && self.can_afford_naturalist(id)
                    || corporations.enabled
                        && corporations
                            .pending_products
                            .get(&id)
                            .is_some_and(|&count| count > 0))
                .then_some(DecisionScope::City(id))
            }));
        }

        let choosing = self.pending_artifact_choice().map(|choice| choice.unit);
        let mut units: Vec<_> = self
            .player
            .units
            .iter()
            .copied()
            .filter(|&id| {
                Some(id) == choosing
                    || self.unit(id).is_some_and(|unit| {
                        unit.charges > 0
                            && !unit.movement.is_empty()
                            && (unit.kind == UnitKind::Archaeologist
                                || self.park_unit(unit)
                                || corporations.enabled
                                    && unit.kind == UnitKind::Builder
                                    && self.player.technologies.contains(
                                        &crate::research::membership::TechnologyId::Currency,
                                    ))
                    })
            })
            .collect();
        units.sort_unstable();
        scopes.extend(units.into_iter().map(DecisionScope::Unit));
        scopes
    }

    fn known_tile(&self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    fn excavation_home(&self, unit: UnitId) -> Option<CityId> {
        let home = *self.game.systems.culture.archaeologist_museum.get(&unit)?;
        (owned(self.game, self.actor, home)
            && archaeology::museum_capacity(self.game, home, true).is_some())
        .then_some(home)
    }

    fn pending_artifact_choice(&self) -> Option<ArtifactChoice> {
        archaeology::pending_artifact_choice(self.game, self.actor)
    }

    fn ready_excavation(&self, id: UnitId, plot: PlotId) -> Option<&'a Site> {
        let unit = self.unit(id)?;
        let owner = self.known_tile(plot)?.owner;
        if unit.kind != UnitKind::Archaeologist
            || unit.plot != plot
            || unit.charges == 0
            || unit.movement.is_empty()
            || self
                .game
                .systems
                .culture
                .pending_artifact_choices
                .contains_key(&id)
            || !self.player.visible.contains(&plot)
        {
            return None;
        }
        // The export offers entry checks for met contacts. Territory whose
        // relationship has not been disclosed uses the observation default.
        if owner.is_some_and(|owner| owner != self.actor && self.player.met.contains(&owner))
            && !crate::query::movement::territorial_entry_allowed(self.rules, self.game, id, owner)
        {
            return None;
        }
        visible_site(self.game, self.player, plot)
    }

    fn park_unit(&self, unit: &Unit) -> bool {
        self.player
            .civics
            .contains(&crate::research::membership::CivicId::Conservation)
            && unit.charges > 0
            && !unit.movement.is_empty()
            && self
                .rules
                .units
                .get(unit.kind)
                .is_some_and(|def| def.can_create_national_park)
            && self
                .known_tile(unit.plot)
                .is_some_and(|tile| !crate::query::is_water(tile))
    }

    fn park_availability(&self, city: &City, plots: [PlotId; 4]) -> Option<Availability> {
        let mut undisclosed_appeal = false;
        let eligible = plots.iter().all(|plot| {
            city.territory.contains(plot)
                && self.player.visible.contains(plot)
                && !self.game.world.wonder_sites.contains_key(plot)
                && self.known_tile(*plot).is_some_and(|tile| {
                    tile.owner == Some(self.actor)
                        && tile.improvement.is_none()
                        && tile.wonder.is_none()
                        && tile.city.is_none()
                        && tile.district.is_none()
                        && national_parks::eligible_park_terrain(
                            tile,
                            self.known_natural_wonder_at(*plot),
                            || {
                                if self.park_appeal_disclosed(*plot) {
                                    crate::geography::appeal_value(self.game, *plot)
                                } else {
                                    undisclosed_appeal = true;
                                    // Keep the candidate if its disclosed requirements pass.
                                    i16::MAX
                                }
                            },
                        )
                })
                && !protected_plot(self.game, *plot)
        });
        eligible.then(|| eligibility_availability(undisclosed_appeal))
    }

    fn known_natural_wonder_at(&self, plot: PlotId) -> bool {
        crate::geography::known_natural_wonder_at(self.game, self.actor, plot).is_some()
    }

    fn park_appeal_disclosed(&self, plot: PlotId) -> bool {
        self.game
            .board
            .neighbors_into(plot, &mut [PlotId(0); 6])
            .iter()
            .all(|neighbor| {
                let Some(source) = self
                    .known_tile(*neighbor)
                    .filter(|_| self.player.visible.contains(neighbor))
                else {
                    return false;
                };
                // Foreign Forestry Management is private. Only the source
                // feature and visible volcanic details can be checked here.
                source.owner.is_none_or(|owner| owner == self.actor)
                    || source.improvement.is_some()
                    || !crate::diplomacy::forestry_management_source_feature(
                        source,
                        self.known_natural_wonder_at(*neighbor),
                        self.game.systems.environment.hazards.get(neighbor),
                    )
            })
    }

    fn can_build_industry(&self, id: UnitId, plot: PlotId) -> bool {
        let Some(unit) = self.unit(id) else {
            return false;
        };
        let Some(tile) = self.known_tile(plot) else {
            return false;
        };
        let Some(key) = tile.resource else {
            return false;
        };
        let Some((_, city)) = self
            .cities()
            .find(|(_, city)| city.territory.contains(&plot))
        else {
            return false;
        };
        let capabilities = crate::engine::workers::capabilities(self.rules, unit);
        let has_worker_site = capabilities.repair
            || !capabilities.clear_features.is_empty()
            || self
                .rules
                .units
                .get(unit.kind)
                .is_some_and(|def| def.can_improve);
        let is_industry = |tile: &Plot| {
            tile.improvement.as_ref().is_some_and(|improvement| {
                matches!(
                    improvement.kind,
                    ImprovementKind::Industry | ImprovementKind::Corporation
                )
            })
        };
        self.game.systems.culture.corporations.enabled
            && unit.kind == UnitKind::Builder
            && unit.plot == plot
            && unit.charges > 0
            && !unit.movement.is_empty()
            && self
                .player
                .technologies
                .contains(&crate::research::membership::TechnologyId::Currency)
            && self.player.visible.contains(&plot)
            && !crate::trade::is_active_trader(self.game, id)
            && has_worker_site
            && crate::engine::workers::unrestricted(self.game, plot)
            && tile.owner == Some(self.actor)
            && corporations::industry_site(self.rules, tile)
            && self
                .rules
                .resources
                .get(key)
                .is_some_and(|resource| resource.class == ResourceClass::Luxury)
            && corporations::control_count(self.rules, self.game, self.actor, key) >= 2
            && !self.player.known_plots.values().any(|tile| {
                tile.owner == Some(self.actor) && tile.resource == Some(key) && is_industry(tile)
            })
            && !city
                .territory
                .iter()
                .filter_map(|&plot| self.known_tile(plot))
                .any(is_industry)
    }

    fn product_ready(&self, city: CityId) -> bool {
        let corporations = &self.game.systems.culture.corporations;
        corporations.enabled
            && owned(self.game, self.actor, city)
            && corporations
                .pending_products
                .get(&city)
                .is_some_and(|&count| count > 0)
            && corporation_resource(self.game, city).is_some()
    }

    fn construction(&self) -> &ConstructionView<'a, 'a> {
        self.construction.get_or_init(|| {
            ConstructionView::new(self.rules, self.game, self.actor, None)
                .expect("known player")
                .with_published_sightings(self.published_sightings)
        })
    }

    fn person(&self, id: u32) -> Option<(&'a Person, &'static PersonDef)> {
        let person = self
            .game
            .systems
            .culture
            .people
            .get(id as usize)
            .filter(|person| person.owner == self.actor)?;
        let definition = person.definition();
        Some((person, definition))
    }

    fn ready_person_position(&self, person: &Person) -> Option<(PlotId, crate::MovementPoints)> {
        match person.location {
            PersonLocation::Unit(id) => {
                let unit = self.unit(id).filter(|unit| unit.charges > 0)?;
                Some((unit.plot, unit.movement))
            }
            _ => person.on_map().filter(|_| person.charges > 0),
        }
        .filter(|(_, movement)| !movement.is_empty())
    }

    fn unpassed_candidate(&self, class: Class) -> Option<PersonDefId> {
        let id = people::race_candidate_id(self.game, class)?;
        (!people::has_passed(self.game, self.actor, id)).then_some(id)
    }

    fn recruitment_availabilities(
        &self,
        class: Class,
    ) -> impl Iterator<Item = (Option<Payment>, Availability)> + '_ {
        let candidate = self.unpassed_candidate(class);
        let quote = OnceCell::new();
        [
            None,
            Some(Payment::Points),
            Some(Payment::Gold),
            Some(Payment::Faith),
        ]
        .into_iter()
        .filter_map(move |payment| {
            let availability =
                self.candidate_recruitment_availability(candidate?, payment.as_ref(), &quote)?;
            Some((payment, availability))
        })
    }

    fn naturalist_enabled(&self) -> bool {
        self.player
            .civics
            .contains(&crate::research::membership::CivicId::Conservation)
            && self.rules.units.contains_key(UnitKind::Naturalist)
    }

    fn can_afford_naturalist(&self, city: CityId) -> bool {
        naturalist_cost_in_city(self.rules, self.game, self.actor, city)
            .is_some_and(|cost| self.player.faith.can_afford(cost))
    }

    fn recruitment_availability(
        &self,
        class: Class,
        payment: Option<&Payment>,
    ) -> Option<Availability> {
        self.candidate_recruitment_availability(
            self.unpassed_candidate(class)?,
            payment,
            &OnceCell::new(),
        )
    }

    fn candidate_recruitment_availability(
        &self,
        id: PersonDefId,
        payment: Option<&Payment>,
        quote: &OnceCell<RecruitmentQuote>,
    ) -> Option<Availability> {
        let Some(payment) = payment else {
            return people::stock_can_pass(self.rules, self.game, self.actor, id)
                .then_some(Availability::Known);
        };
        let definition = id.definition();
        let class = definition.class;
        let quote =
            || quote.get_or_init(|| RecruitmentQuote::for_candidate(self.game, self.actor, id));
        if !crate::civilization::complete::can_earn_person(self.rules, self.player, class)
            || class == Class::Prophet
                && (self.player.religion.is_some()
                    || self.game.world.religions.len()
                        >= crate::religion::religion_limit(self.game)
                    || people::has_received_prophet(self.game, self.actor)
                    || self
                        .player
                        .units
                        .iter()
                        .filter_map(|id| self.unit(*id))
                        .any(|unit| unit.kind == UnitKind::GreatProphet)
                    || !self.rules.units.contains_key(UnitKind::GreatProphet))
            || match payment {
                Payment::Points => !people::stock_can_recruit_with_points(
                    self.game,
                    self.actor,
                    definition,
                    quote(),
                ),
                Payment::Gold | Payment::Faith => {
                    !people::can_patronize(self.game, id)
                        || !payment.can_afford(
                            self.player,
                            class,
                            quote().price(self.rules, self.game, self.actor, payment),
                        )
                }
            }
        {
            return None;
        }
        if class == Class::Prophet {
            return people::recruitment_destination(self.rules, self.game, self.actor, class)
                .map(|_| Availability::Known);
        }
        let construction = self.construction();
        let placement = self
            .player
            .cities
            .iter()
            .filter_map(|&city| {
                construction.great_person_deployment(city, class == Class::Admiral, None)
            })
            .min();
        if let Some(placement) = placement {
            return Some(eligibility_availability(placement));
        }
        let people = &self.game.systems.culture.people_effects;
        if class != Class::Admiral && people.starting_plots.contains_key(&self.actor) {
            return people::recruitment_destination(self.rules, self.game, self.actor, class)
                .map(|_| Availability::Known);
        }
        None
    }

    fn move_person(&self, id: u32, to: PlotId) -> bool {
        let Some((person, definition)) = self.person(id) else {
            return false;
        };
        let Some((plot, movement)) = person.on_map() else {
            return false;
        };
        person.charges > 0
            && !movement.is_empty()
            && self.game.board.geometry().neighbors(plot).contains(&to)
            && options::person_step_allowed(
                self.rules,
                Facts {
                    game: self.game,
                    actor: self.actor,
                    player: self.player,
                },
                person,
                definition,
                to,
                self.game
                    .systems
                    .culture
                    .people_effects
                    .person_movement_start
                    .get(&id),
                self.published_sightings,
            )
    }

    fn transfer_person(&self, id: u32, city: CityId) -> Option<Availability> {
        let (person, definition) = self.person(id)?;
        let (plot, _) = self.ready_person_position(person)?;
        if !self.cities().any(|(_, city)| city.plot == plot) {
            return None;
        }
        self.construction()
            .great_person_deployment(city, definition.class == Class::Admiral, Some(plot))
            .map(eligibility_availability)
    }

    fn allows_person_wait(&self, command: &Command) -> bool {
        PersonWaitPlan::prepare_with_placement(
            self.rules,
            self.game,
            self.actor,
            command,
            |entry| {
                let (plot, _) = entry.on_map().expect("checked standalone Great Person");
                let units = crate::unit_orders::policy::Orders::new(
                    self.rules,
                    self.game,
                    self.actor,
                    self.player,
                );
                crate::unit_orders::hold_placement::person_overstacked(
                    self.rules,
                    self.game,
                    entry,
                    units.observed_units_at(plot, self.published_sightings),
                    |owner, plot| owner == self.actor || self.player.visible.contains(&plot),
                )
            },
        )
        .is_ok()
    }

    fn activation_facts(&self) -> options::ActivationFacts<'a> {
        options::ActivationFacts {
            game: self.game,
            actor: self.actor,
            player: self.player,
        }
    }

    fn activation(&self, id: u32, target: &Target) -> Option<Availability> {
        let (person, definition) = self.person(id)?;
        let (current, _) = person.on_map()?;
        if definition.activation_site == ActivationSite::Ordinary {
            let contextual = match target {
                Target::Plot(plot) => *plot == current,
                Target::District(id) => self
                    .activation_facts()
                    .district_site(*id)
                    .is_some_and(|(_, plot)| plot == current),
                _ => true,
            };
            if !contextual {
                return None;
            }
        }
        options::activation(
            self.rules,
            self.activation_facts(),
            person,
            definition,
            target,
        )
        .then(|| {
            eligibility_availability(matches!(&definition.ability, Ability::Effects(effects)
                if effects.iter().any(|effect| matches!(effect, PersonEffect::Relic))))
        })
    }

    fn activation_targets(&self, current: PlotId, definition: &PersonDef) -> Vec<Target> {
        let facts = self.activation_facts();
        if definition.activation_site != ActivationSite::Ordinary {
            return facts
                .contextual_site(self.rules, current)
                .map_or_else(Vec::new, |site| {
                    vec![
                        Target::Plot(current),
                        Target::District(site.district),
                        Target::City(site.city),
                    ]
                });
        }
        let mut targets = vec![Target::Plot(current)];
        let tile = self
            .known_tile(current)
            .filter(|_| self.player.visible.contains(&current));
        let mut cities: Vec<_> = self.cities().map(|(city, _)| city).collect();
        if let Some(city) = tile.and_then(|tile| tile.city)
            && !owned(self.game, self.actor, city)
        {
            cities.push(city);
            cities.sort_unstable();
        }
        targets.extend(cities.into_iter().map(Target::City));
        let mut own_districts: Vec<_> = self
            .cities()
            .flat_map(|(_, city)| city.districts.iter().copied())
            .filter(|&id| {
                facts
                    .district_site(id)
                    .is_some_and(|(_, plot)| plot == current)
            })
            .collect();
        own_districts.sort_unstable();
        targets.extend(own_districts.into_iter().map(Target::District));
        if let Some(id) = tile.and_then(|tile| tile.district)
            && facts
                .district_site(id)
                .is_some_and(|(city, _)| !owned(self.game, self.actor, city))
        {
            targets.push(Target::District(id));
        }
        targets.extend(
            self.slots()
                .filter(|slot| facts.slot_plot(slot) == Some(current))
                .map(Target::Slot),
        );
        let mut units: Vec<_> = self
            .player
            .units
            .iter()
            .copied()
            .filter(|&id| {
                self.unit(id).is_some_and(|unit| {
                    self.game
                        .board
                        .distance(current, unit.plot)
                        .is_some_and(|distance| distance <= 1)
                })
            })
            .collect();
        units.sort_unstable();
        targets.extend(units.into_iter().map(Target::Unit));
        targets
    }

    fn can_create_corporation(&self, id: u32, plot: PlotId) -> bool {
        let Some((person, definition)) = self.person(id) else {
            return false;
        };
        let Some((current, movement)) = person.on_map() else {
            return false;
        };
        let Some(tile) = self.known_tile(plot) else {
            return false;
        };
        self.game.systems.culture.corporations.enabled
            && person.charges > 0
            && definition.class == Class::Merchant
            && person.activations == 0
            && current == plot
            && !movement.is_empty()
            && self
                .player
                .technologies
                .contains(&crate::research::membership::TechnologyId::Economics)
            && tile.owner == Some(self.actor)
            && tile.resource.is_some_and(|key| {
                corporations::control_count(self.rules, self.game, self.actor, key) >= 2
            })
            && tile
                .improvement
                .as_ref()
                .is_some_and(|i| i.kind == ImprovementKind::Industry && !i.pillaged)
            && self
                .cities()
                .find(|(_, city)| city.territory.contains(&plot))
                .is_some_and(|(_, city)| {
                    !city
                        .territory
                        .iter()
                        .filter_map(|&plot| self.known_tile(plot))
                        .any(|tile| {
                            tile.improvement
                                .as_ref()
                                .is_some_and(|i| i.kind == ImprovementKind::Corporation)
                        })
                })
    }

    pub(crate) fn availability(&self, command: &Command) -> Option<Availability> {
        let known = match command {
            Command::Pass { class } => return self.recruitment_availability(*class, None),
            Command::Recruit { class, payment } => {
                return self.recruitment_availability(*class, Some(payment));
            }
            Command::Activate { person, target } => return self.activation(*person, target),
            Command::MovePerson { person, to } => self.move_person(*person, *to),
            Command::SkipPerson { .. }
            | Command::SleepPerson { .. }
            | Command::WakePerson { .. } => self.allows_person_wait(command),
            Command::DisbandPerson { person } => {
                validate_person_disband(self.rules, self.game, self.actor, *person).is_ok()
            }
            Command::TransferPerson { person, city } => {
                return self.transfer_person(*person, *city);
            }
            Command::PurchaseNaturalist { city } => {
                self.naturalist_enabled()
                    && self.can_afford_naturalist(*city)
                    && self
                        .construction()
                        .special_deployment(*city, UnitKind::Naturalist)
                        == Some(false)
            }
            Command::CreateCorporation { person, plot } => {
                return self
                    .can_create_corporation(*person, *plot)
                    .then(|| eligibility_availability(true));
            }
            Command::MoveWork { work, .. } => {
                self.work(*work).is_some()
                    && WorkRelocation::prepare(self.game, self.actor, command).is_ok()
            }
            Command::SwapWorks { first, second } => {
                self.work(*first).is_some()
                    && self.work(*second).is_some()
                    && WorkRelocation::prepare(self.game, self.actor, command).is_ok()
            }
            Command::PlaceProduct { city, to } => {
                can_place_product(self.game, self.actor, *city, to)
            }
            Command::Excavate { .. } => false,
            Command::Dig { unit, site } => {
                self.ready_excavation(*unit, *site).is_some()
                    && self.excavation_home(*unit).is_some_and(|home| {
                        archaeology::first_vacant_museum_slot(self.game, home).is_some()
                    })
            }
            Command::ChooseArtifactOrigin { origin } => {
                ArtifactOriginSelection::prepare(self.rules, self.game, self.actor, *origin).is_ok()
            }
            Command::FoundPark { unit, city, plots } => {
                let unit = self.unit(*unit)?;
                let city = self
                    .game
                    .cities
                    .get(*city)
                    .filter(|city| city.owner == self.actor)?;
                let geometry = self.game.board.geometry();
                if !self.park_unit(unit)
                    || !plots.contains(&unit.plot)
                    || !plots.iter().any(|&left| {
                        national_parks::park_diamond(geometry, left)
                            .is_some_and(|diamond| same_park_plots(diamond, *plots))
                    })
                {
                    return None;
                }
                return self.park_availability(city, *plots);
            }
            Command::BuildIndustry { unit, plot } => self.can_build_industry(*unit, *plot),
        };
        known.then_some(Availability::Known)
    }

    pub(crate) fn options(&self, scope: DecisionScope) -> Vec<DecisionChoice> {
        let mut commands = Vec::new();
        match scope {
            DecisionScope::Recruitment(class) => {
                return self
                    .recruitment_availabilities(class)
                    .map(|(payment, availability)| DecisionChoice {
                        command: match payment {
                            Some(payment) => Command::Recruit { class, payment },
                            None => Command::Pass { class },
                        },
                        availability,
                    })
                    .collect();
            }
            DecisionScope::Person(id) => {
                let Some((person, definition)) = self.person(id) else {
                    return Vec::new();
                };
                if let Some((current, _)) = self.ready_person_position(person) {
                    if person.on_map().is_some() {
                        commands.extend(
                            self.game
                                .board
                                .geometry()
                                .neighbors(current)
                                .into_iter()
                                .map(|to| Command::MovePerson { person: id, to }),
                        );
                    }
                    if self.cities().any(|(_, city)| city.plot == current) {
                        commands.extend(
                            self.cities()
                                .map(|(city, _)| Command::TransferPerson { person: id, city }),
                        );
                    }
                    if person.on_map().is_some() {
                        commands.extend(
                            self.activation_targets(current, definition)
                                .into_iter()
                                .map(|target| Command::Activate { person: id, target }),
                        );
                        if self.game.systems.culture.corporations.enabled {
                            commands.push(Command::CreateCorporation {
                                person: id,
                                plot: current,
                            });
                        }
                    }
                }
                if PersonWaitPlan::eligible(self.rules, person) {
                    commands.extend([
                        Command::SkipPerson { person: id },
                        Command::SleepPerson { person: id },
                        Command::WakePerson { person: id },
                        Command::DisbandPerson { person: id },
                    ]);
                }
            }
            DecisionScope::Work(id)
                if self.work(id).is_some() && work_move_allowed(self.game, id) =>
            {
                commands.extend(self.slots().map(|to| Command::MoveWork { work: id, to }));
                commands.extend(
                    self.work_ids()
                        .filter(|&id2| id < id2)
                        .map(|second| Command::SwapWorks { first: id, second }),
                );
            }
            DecisionScope::City(city) => {
                commands.push(Command::PurchaseNaturalist { city });
                if self.product_ready(city) {
                    commands.extend(
                        self.slots()
                            .filter(|slot| accepts(slot, WorkKind::Product))
                            .map(|to| Command::PlaceProduct { city, to }),
                    );
                }
            }
            DecisionScope::Unit(unit) => {
                if let Some(choice) = self
                    .pending_artifact_choice()
                    .filter(|choice| choice.unit == unit)
                {
                    commands.extend(
                        choice
                            .origins()
                            .map(|origin| Command::ChooseArtifactOrigin { origin }),
                    );
                } else if let Some(state) = self
                    .unit(unit)
                    .filter(|state| state.charges > 0 && !state.movement.is_empty())
                {
                    let current = state.plot;
                    if let Some(_site) = self.ready_excavation(unit, current)
                        && let Some(_home) = self.excavation_home(unit)
                    {
                        {
                            commands.push(Command::Dig {
                                unit,
                                site: current,
                            });
                        }
                    }
                    if self.park_unit(state) {
                        let geometry = self.game.board.geometry();
                        for left in std::iter::once(current).chain(geometry.neighbors(current)) {
                            let Some(plots) = national_parks::park_diamond(geometry, left)
                                .filter(|plots| plots.contains(&current))
                            else {
                                continue;
                            };
                            commands.extend(
                                self.cities()
                                    .filter(|(_, city)| city.territory.contains(&current))
                                    .map(|(city, _)| Command::FoundPark { unit, city, plots }),
                            );
                        }
                    }
                    if state.kind == UnitKind::Builder
                        && self.game.systems.culture.corporations.enabled
                    {
                        commands.push(Command::BuildIndustry {
                            unit,
                            plot: current,
                        });
                    }
                }
            }
            _ => (),
        }
        commands
            .into_iter()
            .filter_map(|command| {
                let availability = self.availability(&command)?;
                Some(DecisionChoice {
                    command,
                    availability,
                })
            })
            .collect()
    }
}

fn eligibility_availability(conditional: bool) -> Availability {
    if conditional {
        Availability::Conditional {
            reason: options::CONDITIONAL_REASON.into(),
        }
    } else {
        Availability::Known
    }
}

fn same_park_plots(mut first: [PlotId; 4], mut second: [PlotId; 4]) -> bool {
    first.sort_unstable();
    second.sort_unstable();
    first == second && first.windows(2).all(|pair| pair[0] != pair[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Command as EngineCommand, Simulator},
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn recruitment_scope_and_payment_order_follow_the_candidate_reservation() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let actor = sim.game.active_player;
        let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
        let settler = sim
            .game
            .units
            .iter()
            .find_map(|(id, unit)| {
                (unit.owner == actor && unit.kind == UnitKind::Settler).then_some(id)
            })
            .unwrap();
        sim.execute(
            actor,
            EngineCommand::FoundCity {
                settler,
                name: "Recruitment City".into(),
            },
        )
        .unwrap();

        let class = Class::Scientist;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.great_people_points.insert_class(class, 100_000);
        player.gold.set_cents(100_000);
        player.faith = 100_000.into();
        let scope = DecisionScope::Recruitment(class);
        let recruit = |payment| Command::Recruit { class, payment };

        for (reservation, expected) in [
            (
                None,
                vec![
                    recruit(Payment::Points),
                    recruit(Payment::Gold),
                    recruit(Payment::Faith),
                ],
            ),
            (
                Some(actor),
                vec![Command::Pass { class }, recruit(Payment::Points)],
            ),
            (Some(rival), vec![]),
        ] {
            sim.game
                .systems
                .culture
                .people_effects
                .races
                .get_mut(&class)
                .unwrap()
                .reservation = reservation;
            let decisions = Decisions::new(&sim.rules, &sim.game, actor, true).unwrap();
            assert_eq!(decisions.scopes().contains(&scope), !expected.is_empty());
            assert_eq!(
                decisions
                    .options(scope)
                    .into_iter()
                    .map(|choice| {
                        assert_eq!(
                            decisions.availability(&choice.command),
                            Some(choice.availability)
                        );
                        choice.command
                    })
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}
