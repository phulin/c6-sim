//! Owner-safe culture facts and finite, local choices. Never reconstruct a Game.
use super::*;
use crate::{
    action_space::{ActionFamily, Availability, Family},
    civilization::{self, ContentKind},
    query::{self, OccupancyLayer, construction::GreatPersonPlacement},
    visibility::Observation,
};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecruitmentTerms {
    pub class: Class,
    pub points: i32,
    pub gold: i32,
    pub faith: i32,
    pub passed: bool,
    pub patronage_contested: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CultureActionFacts {
    /// Only owned units and their owned home slots, including pillaged museums.
    pub archaeologist_homes: BTreeMap<UnitId, Vec<Slot>>,
    pub recruitment: Vec<RecruitmentTerms>,
    pub naturalist_price: i32,
    pub rock_band_price: i32,
    pub remaining_prophets: usize,
    pub religions_founded: usize,
    pub religion_limit: usize,
    pub work_placed_turn: BTreeMap<u32, u32>,
    pub slot_plots: Vec<(Slot, PlotId)>,
    /// Only currently visible sites underneath the observer's contextual people.
    #[serde(default)]
    pub activation_sites: BTreeMap<PlotId, ActivationSiteContext>,
    pub parks: Vec<Park>,
    pub sites: BTreeMap<PlotId, Site>,
    pub naval_ocean_access: bool,
    pub corporations_enabled: bool,
    pub controlled_luxury_sources: BTreeMap<String, usize>,
    /// Owned cities with a completed Product ready for placement.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub product_placement_cities: BTreeSet<CityId>,
}
pub(super) fn action_facts(rules: &Ruleset, game: &Game, actor: PlayerId) -> CultureActionFacts {
    let player = game.players.get(actor);
    CultureActionFacts {
        activation_sites: game
            .systems
            .culture
            .people
            .iter()
            .filter(|p| {
                p.owner == actor
                    && roster().iter().any(|d| {
                        d.id == p.definition && d.activation_site != ActivationSite::Ordinary
                    })
            })
            .filter_map(|p| p.on_map().map(|(plot, _)| plot))
            .filter(|plot| player.is_some_and(|p| p.visible.contains(plot)))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|plot| {
                people::activation_site_context(rules, game, actor, plot).map(|s| (plot, s))
            })
            .collect(),
        archaeologist_homes: {
            let homes: Vec<_> = game
                .systems
                .culture
                .archaeologist_museum
                .iter()
                .filter(|(id, city)| {
                    game.units.get(**id).is_some_and(|u| u.owner == actor)
                        && owned(game, actor, **city)
                })
                .map(|(id, city)| (*id, *city))
                .collect();
            if homes.is_empty() {
                BTreeMap::new()
            } else {
                let vacancies = count_museum_vacancies(game, true);
                homes
                    .into_iter()
                    .filter(|(_, city)| vacancies.get(city).is_some_and(|n| *n > 0))
                    .map(|(id, city)| (id, museum_slots(city).collect()))
                    .collect()
            }
        },
        recruitment: Class::ALL
            .into_iter()
            .filter_map(|class| {
                let d = candidate(game, class)?;
                let quote = RecruitmentQuote::new(game, actor, d);
                Some(RecruitmentTerms {
                    class,
                    points: quote.points,
                    gold: quote.gold(game, actor),
                    faith: quote.faith(rules, game, actor),
                    passed: game
                        .systems
                        .culture
                        .passed
                        .get(&actor)
                        .is_some_and(|p| p.contains(&d.id)),
                    patronage_contested: !patronage_available(game, actor, d),
                })
            })
            .collect(),
        naturalist_price: naturalist_cost(rules, game, actor),
        rock_band_price: crate::rock_bands::purchase_cost(rules, game, actor),
        remaining_prophets: remaining_prophets(game),
        religions_founded: game.world.religions.len(),
        religion_limit: crate::religion::religion_limit(game),
        work_placed_turn: game
            .systems
            .culture
            .work_created_turn
            .iter()
            .filter(|(id, _)| {
                game.systems
                    .culture
                    .works
                    .get(**id as usize)
                    .is_some_and(|w| w.location.owner(game) == Some(actor))
            })
            .map(|(&id, &turn)| (id, turn))
            .collect(),
        slot_plots: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .flat_map(|(city, _)| slots(game, city))
            .filter_map(|s| {
                let city = game.cities.get(s.city)?;
                let plot = slot_plot(game, actor, city, &s);
                Some((s, plot))
            })
            .collect(),
        parks: game
            .systems
            .culture
            .parks
            .iter()
            .filter(|p| owned(game, actor, p.city))
            .cloned()
            .collect(),
        sites: game
            .systems
            .culture
            .sites
            .iter()
            .filter(|(p, s)| {
                player.is_some_and(|a| a.visible.contains(p) && site_kind_revealed(a, s.kind))
            })
            .map(|(&p, s)| (p, s.clone()))
            .collect(),
        naval_ocean_access: empire_bonus(game, actor, EmpireBonusKind::NavalOcean) > 0,
        corporations_enabled: game.systems.culture.corporations.enabled,
        controlled_luxury_sources: super::corporations::controlled_luxury_sources(
            rules, game, actor,
        ),
        product_placement_cities: game
            .systems
            .culture
            .corporations
            .pending_products
            .iter()
            .filter(|(city, count)| {
                game.systems.culture.corporations.enabled
                    && **count > 0
                    && owned(game, actor, **city)
                    && corporation_resource(game, **city).is_some()
            })
            .map(|(&city, _)| city)
            .collect(),
    }
}
pub(super) const CONDITIONAL_REASON: &str =
    "Eligibility also depends on undisclosed foreign or global state";

fn family(commands: Vec<Command>, conditional: bool) -> Option<Family> {
    (!commands.is_empty()).then(|| Family {
        availability: if conditional {
            Availability::Conditional {
                reason: CONDITIONAL_REASON.into(),
            }
        } else {
            Availability::Known
        },
        resolves: vec![],
        choices: ActionFamily::Culture(commands),
    })
}
fn city(o: &Observation, id: CityId) -> Option<&City> {
    o.cities.iter().find(|(c, _)| *c == id)?.1.owned.as_ref()
}
fn unit(o: &Observation, id: UnitId) -> Option<&Unit> {
    o.units.iter().find(|(u, _)| *u == id)?.1.owned.as_deref()
}
fn distance(o: &Observation, a: PlotId, b: PlotId) -> u32 {
    crate::action_space::distance(o, a, b).unwrap_or(u32::MAX)
}
fn free_slot(view: &CultureObservation, s: &Slot) -> bool {
    !view.works.iter().any(|(_, w)| w.location == *s)
}
fn has_unit_deployment(rules: &Ruleset, o: &Observation, city_id: CityId, kind: &str) -> bool {
    city(o, city_id).is_some_and(|c| {
        query::construction::observed_deployment(rules, o, city_id, c, kind) == Some(false)
    })
}
fn movable(
    o: &Observation,
    view: &CultureObservation,
    facts: &CultureActionFacts,
    id: u32,
    w: &Work,
) -> bool {
    super::work_moves::passes_placement_lock(id, w, o.turn, &facts.work_placed_turn, |source| {
        view.works
            .iter()
            .filter(|(_, other)| {
                other.location.slot().is_some_and(|slot| {
                    slot.city == source.city && slot.building == source.building
                })
            })
            .count()
            == view
                .slots
                .iter()
                .filter(|slot| slot.city == source.city && slot.building == source.building)
                .count()
    })
}
#[derive(Clone, Copy)]
pub(super) enum ActivationFacts<'a> {
    Snapshot {
        observation: &'a Observation,
        culture: &'a CultureObservation,
        actions: &'a CultureActionFacts,
    },
    Borrowed {
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
    },
}

impl<'a> ActivationFacts<'a> {
    fn actor(self) -> PlayerId {
        match self {
            Self::Snapshot { observation, .. } => observation.player_id,
            Self::Borrowed { actor, .. } => actor,
        }
    }

    fn player(self) -> &'a Player {
        match self {
            Self::Snapshot { observation, .. } => &observation.player,
            Self::Borrowed { player, .. } => player,
        }
    }

    fn tile(self, plot: PlotId) -> Option<&'a Plot> {
        match self {
            Self::Snapshot { observation, .. } => observation.known_tiles.get(&plot),
            Self::Borrowed { player, .. } => player.known_plots.get(&plot),
        }
    }

    fn visible(self, plot: PlotId) -> bool {
        match self {
            Self::Snapshot { observation, .. } => observation.visible.contains(&plot),
            Self::Borrowed { player, .. } => player.visible.contains(&plot),
        }
    }

    fn distance(self, from: PlotId, to: PlotId) -> u32 {
        match self {
            Self::Snapshot { observation, .. } => distance(observation, from, to),
            Self::Borrowed { game, .. } => game.board.distance(from, to).unwrap_or(u32::MAX),
        }
    }

    fn city(self, id: CityId) -> Option<&'a City> {
        match self {
            Self::Snapshot { observation, .. } => city(observation, id),
            Self::Borrowed { game, actor, .. } => {
                game.cities.get(id).filter(|city| city.owner == actor)
            }
        }
    }

    fn city_site(self, id: CityId) -> Option<(PlayerId, PlotId)> {
        match self {
            Self::Snapshot { observation, .. } => observation
                .cities
                .iter()
                .find(|(city, _)| *city == id)
                .map(|(_, city)| (city.owner, city.plot)),
            Self::Borrowed { game, actor, .. } => {
                let city = game.cities.get(id)?;
                if city.owner == actor {
                    return Some((city.owner, city.plot));
                }
                self.visible(city.plot).then_some((city.owner, city.plot))
            }
        }
    }

    fn city_state(self, id: CityId) -> bool {
        let Some((owner, _)) = self.city_site(id) else {
            return false;
        };
        match self {
            Self::Snapshot { observation, .. } => observation
                .known_players
                .get(&owner)
                .is_some_and(|player| player.kind == PlayerKind::CityState),
            Self::Borrowed { game, player, .. } => {
                player.met.contains(&owner)
                    && game
                        .players
                        .get(owner)
                        .is_some_and(|player| player.kind == PlayerKind::CityState)
            }
        }
    }

    fn any_city(self, predicate: impl Fn(&City) -> bool) -> bool {
        match self {
            Self::Snapshot { observation, .. } => observation
                .cities
                .iter()
                .filter_map(|(_, city)| city.owned.as_ref())
                .any(predicate),
            Self::Borrowed { game, .. } => self
                .player()
                .cities
                .iter()
                .filter_map(|&id| {
                    game.cities
                        .get(id)
                        .filter(|city| city.owner == self.actor())
                })
                .any(predicate),
        }
    }

    fn unit(self, id: UnitId) -> Option<&'a Unit> {
        match self {
            Self::Snapshot { observation, .. } => unit(observation, id),
            Self::Borrowed { game, actor, .. } => {
                game.units.get(id).filter(|unit| unit.owner == actor)
            }
        }
    }

    fn unit_formation(self, id: UnitId) -> u8 {
        match self {
            Self::Snapshot { observation, .. } => observation
                .domains
                .tactics
                .as_ref()
                .and_then(|s| s.units.get(&id))
                .map_or(1, |unit| unit.formation),
            Self::Borrowed { game, .. } => crate::tactics::formation(game, id),
        }
    }

    fn unit_can_promote(self, rules: &Ruleset, id: UnitId) -> bool {
        match self {
            Self::Snapshot { observation, .. } => observation
                .domains
                .tactics
                .as_ref()
                .and_then(|s| s.promotion_choices.get(&id))
                .is_some_and(|choices| !choices.is_empty()),
            Self::Borrowed { .. } => self
                .unit(id)
                .is_some_and(|unit| !crate::tactics::promotion_choices(rules, unit).is_empty()),
        }
    }

    fn slot_accepts(self, slot: &Slot, kind: WorkKind) -> bool {
        match self {
            Self::Snapshot { culture, .. } => {
                culture.slots.contains(slot) && accepts(slot, kind) && free_slot(culture, slot)
            }
            Self::Borrowed { game, actor, .. } => {
                slot_valid(game, actor, slot, kind) && free(game, slot)
            }
        }
    }

    pub(super) fn district_site(self, id: DistrictId) -> Option<(CityId, PlotId)> {
        match self {
            Self::Snapshot { observation, .. } => observation
                .owned_districts
                .iter()
                .find(|(d, _)| *d == id)
                .map(|(_, d)| (d.city, d.plot))
                .or_else(|| {
                    observation
                        .domains
                        .tactics
                        .as_ref()?
                        .visible_districts
                        .get(&id)
                        .map(|d| (d.city, d.plot))
                }),
            Self::Borrowed { game, .. } => {
                let district = game.districts.get(id)?;
                (self.city(district.city).is_some() || self.visible(district.plot))
                    .then_some((district.city, district.plot))
            }
        }
    }

    fn target_city(self, target: &Target) -> Option<CityId> {
        match target {
            Target::City(c) | Target::Slot(Slot { city: c, .. }) => Some(*c),
            Target::District(id) => self.district_site(*id).map(|(city, _)| city),
            Target::Plot(plot) => self
                .tile(*plot)
                .and_then(|tile| {
                    tile.city.or_else(|| {
                        if let Self::Snapshot { observation, .. } = self {
                            Some(
                                observation
                                    .domains
                                    .tactics
                                    .as_ref()?
                                    .visible_districts
                                    .get(&tile.district?)?
                                    .city,
                            )
                        } else if self.visible(*plot) {
                            self.district_site(tile.district?).map(|(city, _)| city)
                        } else {
                            None
                        }
                    })
                })
                .or_else(|| {
                    self.player()
                        .cities
                        .iter()
                        .copied()
                        .filter(|&id| {
                            self.city(id)
                                .is_some_and(|city| city.territory.contains(plot))
                        })
                        .min()
                }),
            Target::Unit(_) => None,
        }
    }

    fn district(self, rules: &Ruleset, target: &Target, kind: &str) -> Option<&'a District> {
        let allowed = |district: &District| {
            crate::production::district_operational(district)
                && (kind.is_empty()
                    || civilization::is_kind(rules, ContentKind::District, &district.kind, kind))
        };
        match self {
            Self::Snapshot { observation, .. } => observation
                .owned_districts
                .iter()
                .find(|(id, district)| {
                    allowed(district)
                        && match target {
                            Target::District(wanted) => id == wanted,
                            _ => self.target_city(target) == Some(district.city),
                        }
                })
                .map(|(_, district)| district),
            Self::Borrowed { game, .. } => {
                let city_id = self.target_city(target)?;
                let city = self.city(city_id)?;
                city.districts
                    .iter()
                    .copied()
                    .filter(|id| !matches!(target, Target::District(wanted) if id != wanted))
                    .filter(|id| game.districts.get(*id).is_some_and(allowed))
                    .min()
                    .and_then(|id| game.districts.get(id))
            }
        }
    }

    pub(super) fn slot_plot(self, slot: &Slot) -> Option<PlotId> {
        match self {
            Self::Snapshot { actions, .. } => actions
                .slot_plots
                .iter()
                .find(|(s, _)| s == slot)
                .map(|(_, plot)| *plot),
            Self::Borrowed { game, actor, .. } => {
                let city = self.city(slot.city)?;
                slots(game, slot.city)
                    .contains(slot)
                    .then(|| slot_plot(game, actor, city, slot))
            }
        }
    }

    fn target_plot(
        self,
        rules: &Ruleset,
        definition: &PersonDef,
        target: &Target,
    ) -> Option<PlotId> {
        match target {
            Target::Slot(slot) => self.slot_plot(slot),
            Target::City(id) => required_district(definition)
                .and_then(|kind| self.district(rules, target, kind))
                .map(|district| district.plot)
                .or_else(|| self.city_site(*id).map(|(_, plot)| plot)),
            Target::District(id) => self.district_site(*id).map(|(_, plot)| plot),
            Target::Unit(id) => self.unit(*id).map(|unit| unit.plot),
            Target::Plot(plot) => Some(*plot),
        }
    }

    pub(super) fn contextual_site(
        self,
        rules: &Ruleset,
        current: PlotId,
    ) -> Option<ActivationSiteContext> {
        match self {
            Self::Snapshot { actions, .. } => actions.activation_sites.get(&current).cloned(),
            Self::Borrowed { game, actor, .. } => self
                .visible(current)
                .then(|| people::activation_site_context(rules, game, actor, current))
                .flatten(),
        }
    }
}

fn slot_plot(game: &Game, actor: PlayerId, city: &City, slot: &Slot) -> PlotId {
    game.world
        .wonders
        .get(&slot.building)
        .and_then(|_| {
            game.board.ids().find(|&id| {
                game.board.get(id).is_some_and(|tile| {
                    tile.owner == Some(actor) && tile.wonder.as_ref() == Some(&slot.building)
                })
            })
        })
        .or_else(|| {
            city.districts
                .iter()
                .filter_map(|id| game.districts.get(*id))
                .find(|district| district.building_operational(&slot.building))
                .map(|district| district.plot)
        })
        .unwrap_or(city.plot)
}

/// Evaluate target restrictions using own snapshots and observed geography only.
pub(super) fn activation(
    rules: &Ruleset,
    facts: ActivationFacts<'_>,
    p: &Person,
    d: &PersonDef,
    t: &Target,
) -> bool {
    let Some((current, movement)) = p.on_map() else {
        return false;
    };
    if d.activation_site != ActivationSite::Ordinary {
        return !movement.is_empty()
            && p.charges > 0
            && people::contextual_site_allows(
                d.activation_site,
                facts.actor(),
                current,
                t,
                facts.contextual_site(rules, current).as_ref(),
            );
    }
    let Some(plot) = facts.target_plot(rules, d, t) else {
        return false;
    };
    if movement.is_empty()
        || p.charges == 0
        || facts.distance(current, plot) > u32::from(matches!(t, Target::Unit(_)))
    {
        return false;
    }
    if let Ability::Works(works) = &d.ability {
        return matches!(t,Target::Slot(s) if works.get(p.activations as usize).is_some_and(|(_,kind)|facts.slot_accepts(s,*kind)));
    }
    let Ability::Effects(effects) = &d.ability else {
        return false;
    };
    if let Some(kind) = required_district(d)
        && !facts
            .district(rules, t, kind)
            .is_some_and(|d| facts.city(d.city).is_some())
    {
        return false;
    }
    let target_city = facts.target_city(t);
    let mut pending_grants = Vec::new();
    effects.iter().all(|e|match e{
        PersonEffect::Promotion{..}|PersonEffect::Formation(_)=>matches!(t,Target::Unit(id) if facts.unit(*id).and_then(|u|rules.units.get(u.kind.as_str())).is_some_and(|u|u.melee>0&&u.domain==if d.class==Class::Admiral{Domain::Sea}else{Domain::Land}&&u.class!=UnitClass::GiantDeathRobot)&&match e{
            PersonEffect::Formation(n)=>facts.unit_formation(*id)<n.size(),
            _=>facts.unit_can_promote(rules,*id),
        }),
        PersonEffect::WonderProduction{..}|PersonEffect::TreasuryWonder=>target_city.and_then(|c|facts.city(c)).is_some_and(|c|matches!(c.production,Some(Production::Wonder{..}))),
        PersonEffect::ProjectProduction(_)=>target_city.and_then(|c|facts.city(c)).is_some_and(|c|matches!(&c.production,Some(Production::Project(k)) if super::people::space_project(k))),
        PersonEffect::CityStateEnvoys(_)|PersonEffect::CityStateSuzerain|PersonEffect::AbsorbCityState=>target_city.is_some_and(|id|facts.city_state(id)),
        PersonEffect::AnnexTile=>matches!(t,Target::Plot(id) if facts.tile(*id).is_some_and(|t|t.owner.is_none()&&t.city.is_none()&&t.district.is_none())&&facts.any_city(|c|facts.distance(c.plot,*id)<=3)),
        PersonEffect::TileLuxury=>facts.tile(plot).and_then(|t|t.resource.as_ref()).and_then(|k|rules.resources.get(k)).is_some_and(|r|r.class==ResourceClass::Luxury),
        PersonEffect::Building(base) => {
            let key = civilization::replacement_for(rules, facts.player(), ContentKind::Building, base);
            let Some(definition) = rules.buildings.get(key) else {
                return false;
            };
            let Some(district) = facts.district(rules, t, &definition.district) else {
                return false;
            };
            let pending = pending_grants
                .iter()
                .filter_map(|(plot, key)| (*plot == district.plot).then_some(*key));
            let installed = district.buildings.installed().map(String::as_str).chain(pending);
            match civilization::infrastructure::check_building_grant(rules, key, definition, installed) {
                Ok(true) => pending_grants.push((district.plot, key)),
                Ok(false) => (),
                Err(_) => return false,
            }
            true
        }
        PersonEffect::Spawn { unit, .. } => facts.tile(plot).zip(rules.units.get(unit)).is_some_and(|(tile, definition)| {
            tile.feature != Some(Feature::Ice)
                && definition.domain == if query::is_water(tile) { Domain::Sea } else { Domain::Land }
        }),
        PersonEffect::NavalMelee=>facts.tile(plot).is_some_and(query::is_navigable_water)&&rules.units.values().any(|u|u.class==UnitClass::NavalMelee),
        PersonEffect::Musketmen => target_city
            .is_some_and(|id| facts.city(id).is_some() || facts.visible(plot))
            && rules.units.contains_key("musketman"),
        PersonEffect::Relic=>matches!(t,Target::Slot(s) if facts.slot_accepts(s,WorkKind::Relic)),
        PersonEffect::Housing(_)|PersonEffect::Amenities(_)|PersonEffect::ExtraDistrict|PersonEffect::CityBonus{..}=>target_city.and_then(|c|facts.city(c)).is_some(),
        PersonEffect::DistrictBonus{..}=>facts.district(rules,t,"").is_some(),
        _=>true,
    })
}
/// The step consumes the actor's movement allowance and two disclosed plots.
pub(super) fn person_step_allowed(
    rules: &Ruleset,
    facts: crate::query::movement::observed::Facts<'_>,
    person: &Person,
    definition: &PersonDef,
    to: PlotId,
    allowance: Option<&crate::MovementPoints>,
    published_sightings: bool,
) -> bool {
    use crate::query::movement::observed::Facts;
    let Some((current, movement)) = person.on_map() else {
        return false;
    };
    let (player, naval_ocean_access) = match facts {
        Facts::Snapshot(observation) => (
            &observation.player,
            observation
                .domains
                .culture
                .as_ref()
                .and_then(|culture| culture.actions.as_ref())
                .is_some_and(|actions| actions.naval_ocean_access),
        ),
        Facts::Borrowed {
            player,
            game,
            actor,
        } => (
            player,
            definition.class == Class::Admiral
                && empire_bonus(game, actor, EmpireBonusKind::NavalOcean) > 0,
        ),
    };
    let Some(tile) = facts.tile(to).filter(|_| facts.visible(to)) else {
        return false;
    };
    let embarked = matches!(
        person.location,
        PersonLocation::OnMap { embarked: true, .. }
    );
    let admiral = definition.class == Class::Admiral;
    let deck_edge = !admiral && !embarked && facts.land_edge(rules, current, to);
    let water = query::is_water(tile) && !deck_edge;
    if !admiral {
        let cliff = match facts {
            Facts::Snapshot(observation) => {
                crate::cliffs::observed_surface_blocked(observation, current, to, embarked, water)
            }
            Facts::Borrowed { game, actor, .. } => {
                crate::cliffs::known_surface_blocked(game, actor, current, to, embarked, water)
            }
        };
        if cliff || !embarked && facts.deck(rules, current) && !query::is_water(tile) && !deck_edge
        {
            return false;
        }
    }
    if let Some(from) = facts.tile(current) {
        let step = PersonStepSurface {
            admiral,
            embarked,
            deck_edge,
        };
        let cost = step.cost(
            from,
            tile,
            facts.river(current, to),
            facts.embark_facility(current) || facts.embark_facility(to),
            crate::civilization::traits::has(
                rules,
                player,
                crate::civilization::traits::Trait::Knarr,
            ),
        );
        if step
            .remaining_movement(tile, movement, allowance, cost)
            .is_none()
        {
            return false;
        }
    }
    if tile.terrain == Terrain::Mountain
        || tile.feature == Some(Feature::Ice)
        || water && !admiral && !player.technologies.contains("shipbuilding")
        || tile.terrain == Terrain::Ocean
            && !player.technologies.contains("cartography")
            && !(admiral && naval_ocean_access)
        || admiral
            && (!facts.naval_edge(current, to)
                || !water && tile.city.is_none() && !facts.naval_passage(rules, to))
    {
        return false;
    }
    let actor = facts.actor();
    let surface = facts.deck(rules, to).then_some(!admiral && deck_edge);
    if facts.people_at(to, |person| {
        person.blocks(OccupancyLayer::Civilian, actor, surface)
    }) || facts.units_at_with_publication(rules, to, published_sightings, |unit| {
        query::great_person_slot_blocks_unit(
            rules,
            unit.kind,
            unit.embarked,
            unit.owner == actor,
            surface,
        )
    }) {
        return false;
    }
    tile.owner.is_none_or(|owner| {
        owner == actor
            || matches!(definition.id.as_str(), "matthew_perry" | "zhou_daguan")
            || player.met.contains(&owner)
                && match facts {
                    Facts::Snapshot(observation) => observation
                        .known_players
                        .get(&owner)
                        .is_some_and(|contact| contact.open_borders || contact.at_war),
                    Facts::Borrowed { game, .. } => {
                        crate::visibility::known_player(rules, game, actor, owner)
                            .is_some_and(|contact| contact.open_borders || contact.at_war)
                    }
                }
    })
}

/// Complete finite culture choices, derived exclusively from owner-safe observations.
pub fn action_options(rules: &Ruleset, o: &Observation) -> Vec<Family> {
    let (Some(view), Some(people)) = (&o.domains.culture, &o.domains.people) else {
        return vec![];
    };
    let Some(facts) = &view.actions else {
        return vec![];
    };
    if !o.player.alive || o.player.kind != PlayerKind::Major {
        return vec![];
    }
    let mut known = vec![];
    let mut conditional = vec![];
    let placement = GreatPersonPlacement::observed(rules, o);
    let cities = people::recruitment_cities(&o.player);
    let recruitment = [false, true].map(|admiral| {
        let placement = placement.as_ref()?;
        cities
            .iter()
            .filter_map(|&id| city(o, id))
            .filter_map(|city| placement.availability(rules, city, admiral, None))
            .min()
    });
    for t in &facts.recruitment {
        let points = Payment::Points.balance(&o.player, t.class);
        if !t.passed && points >= t.points {
            known.push(Command::Pass { class: t.class });
        }
        if t.passed
            || o.player.cities.is_empty()
            || !crate::civilization::complete::can_earn_person(rules, &o.player, t.class)
        {
            continue;
        }
        if t.class == Class::Prophet
            && (o.player.religion.is_some()
                || facts.remaining_prophets == 0
                || facts.religions_founded >= facts.religion_limit
                || people.people.iter().any(|(_, p)| {
                    roster()
                        .iter()
                        .any(|d| d.id == p.definition && d.class == Class::Prophet)
                })
                || o.units
                    .iter()
                    .any(|(_, u)| u.owner == o.player_id && u.kind == "great_prophet"))
        {
            continue;
        }
        if t.class == Class::Prophet && !rules.units.contains_key("great_prophet") {
            continue;
        }
        let Some(site_unconfirmed) = recruitment[usize::from(t.class == Class::Admiral)] else {
            continue;
        };
        let into = if site_unconfirmed {
            &mut conditional
        } else {
            &mut known
        };
        for (payment, cost) in [
            (Payment::Points, t.points),
            (Payment::Gold, t.gold),
            (Payment::Faith, t.faith),
        ] {
            if (payment == Payment::Points || !t.patronage_contested)
                && payment.balance(&o.player, t.class) >= cost
            {
                into.push(Command::Recruit {
                    class: t.class,
                    payment,
                });
            }
        }
    }
    for (id, c) in &o.cities {
        if c.owned.is_some()
            && o.player.civics.contains("conservation")
            && o.player.faith >= facts.naturalist_price
            && has_unit_deployment(rules, o, *id, "naturalist")
        {
            known.push(Command::PurchaseNaturalist { city: *id });
        }
    }
    if facts.corporations_enabled {
        for &city in &facts.product_placement_cities {
            for to in &view.slots {
                if accepts(to, WorkKind::Product) && free_slot(view, to) {
                    known.push(Command::PlaceProduct {
                        city,
                        to: to.clone(),
                    });
                }
            }
        }
    }
    for (id, p) in &people.people {
        let linked = matches!(p.location, PersonLocation::Unit(_));
        let Some((current, movement)) = p.on_map().filter(|_| p.charges > 0).or_else(|| {
            if let PersonLocation::Unit(id) = p.location {
                unit(o, id)
                    .filter(|u| u.charges > 0)
                    .map(|u| (u.plot, u.movement))
            } else {
                None
            }
        }) else {
            continue;
        };
        let Some(d) = roster().iter().find(|d| d.id == p.definition) else {
            continue;
        };
        if movement.is_empty() {
            continue;
        }
        for to in crate::action_space::neighbors(o, current)
            .into_iter()
            .filter(|_| !linked)
        {
            if person_step_allowed(
                rules,
                crate::query::movement::observed::Facts::Snapshot(o),
                p,
                d,
                to,
                people.person_movement_start.get(id),
                true,
            ) {
                known.push(Command::MovePerson { person: *id, to });
            }
        }
        if let Some(placement) = &placement
            && o.cities
                .iter()
                .any(|(_, c)| c.owned.is_some() && c.plot == current)
        {
            for (city, c) in o
                .cities
                .iter()
                .filter_map(|(id, c)| c.owned.as_ref().map(|c| (id, c)))
            {
                let Some(site_unconfirmed) =
                    placement.availability(rules, c, d.class == Class::Admiral, Some(current))
                else {
                    continue;
                };
                let into = if site_unconfirmed {
                    &mut conditional
                } else {
                    &mut known
                };
                into.push(Command::TransferPerson {
                    person: *id,
                    city: *city,
                });
            }
        }
        if linked {
            continue;
        }
        let targets = if d.activation_site != ActivationSite::Ordinary {
            facts
                .activation_sites
                .get(&current)
                .map_or_else(Vec::new, |site| {
                    vec![
                        Target::Plot(current),
                        Target::District(site.district),
                        Target::City(site.city),
                    ]
                })
        } else {
            let mut targets = vec![Target::Plot(current)];
            targets.extend(
                o.cities
                    .iter()
                    .filter(|(_, c)| c.owned.is_some() || o.visible.contains(&c.plot))
                    .map(|(id, _)| Target::City(*id)),
            );
            targets.extend(
                o.owned_districts
                    .iter()
                    .filter(|(_, d)| d.plot == current)
                    .map(|(id, _)| Target::District(*id)),
            );
            if let Some(tactics) = &o.domains.tactics {
                targets.extend(
                    tactics
                        .visible_districts
                        .iter()
                        .filter(|(id, d)| {
                            d.plot == current
                                && !o.owned_districts.iter().any(|(owned, _)| owned == *id)
                        })
                        .map(|(id, _)| Target::District(*id)),
                );
            }
            targets.extend(
                facts
                    .slot_plots
                    .iter()
                    .filter(|(_, p)| *p == current)
                    .map(|(s, _)| Target::Slot(s.clone())),
            );
            targets.extend(
                o.units
                    .iter()
                    .filter(|(_, u)| u.owned.is_some() && distance(o, current, u.plot) <= 1)
                    .map(|(id, _)| Target::Unit(*id)),
            );
            targets
        };
        for target in targets {
            if activation(
                rules,
                ActivationFacts::Snapshot {
                    observation: o,
                    culture: view,
                    actions: facts,
                },
                p,
                d,
                &target,
            ) {
                let cmd = Command::Activate {
                    person: *id,
                    target,
                };
                if matches!(&d.ability,Ability::Effects(e) if e.iter().any(|e|matches!(e,PersonEffect::Relic)))
                {
                    conditional.push(cmd)
                } else {
                    known.push(cmd)
                }
            }
        }
        if facts.corporations_enabled
            && d.class == Class::Merchant
            && p.activations == 0
            && o.player.technologies.contains("economics")
            && o.known_tiles.get(&current).is_some_and(|t| {
                t.owner == Some(o.player_id)
                    && t.resource.as_ref().is_some_and(|key| {
                        facts
                            .controlled_luxury_sources
                            .get(key)
                            .copied()
                            .unwrap_or(0)
                            >= 2
                    })
                    && t.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == "industry" && !i.pillaged)
            })
            && o.cities
                .iter()
                .filter_map(|(_, c)| c.owned.as_ref())
                .find(|c| c.territory.contains(&current))
                .is_some_and(|c| {
                    !c.territory.iter().any(|p| {
                        o.known_tiles
                            .get(p)
                            .and_then(|t| t.improvement.as_ref())
                            .is_some_and(|i| i.kind == "corporation")
                    })
                })
        {
            conditional.push(Command::CreateCorporation {
                person: *id,
                plot: current,
            });
        }
    }
    let mut operational_slots = None;
    let movable_works: Vec<_> = view
        .works
        .iter()
        .filter(|(id, work)| movable(o, view, facts, *id, work))
        .map(|(id, work)| {
            let source = work.location.slot().filter(|slot| {
                operational_slots
                    .get_or_insert_with(|| view.slots.iter().collect::<BTreeSet<_>>())
                    .contains(slot)
            });
            (*id, work.kind, source)
        })
        .collect();
    for &(id, kind, source) in &movable_works {
        for to in &view.slots {
            if accepts(to, kind) && free_slot(view, to) {
                known.push(Command::MoveWork {
                    work: id,
                    to: to.clone(),
                });
            }
        }
        let Some(source) = source else {
            continue;
        };
        for &(other, other_kind, other_source) in &movable_works {
            if other > id
                && accepts(source, other_kind)
                && other_source.is_some_and(|slot| accepts(slot, kind))
            {
                known.push(Command::SwapWorks {
                    first: id,
                    second: other,
                });
            }
        }
    }
    for (id, u) in o
        .units
        .iter()
        .filter_map(|(id, u)| u.owned.as_ref().map(|u| (*id, u)))
    {
        if u.movement.is_empty() || u.charges == 0 {
            continue;
        }
        if u.kind == "archaeologist"
            && o.known_tiles.get(&u.plot).is_some_and(|t| {
                crate::query::movement::observed_territorial_entry_allowed(rules, o, id, u, t.owner)
            })
            && o.visible.contains(&u.plot)
            && let Some(site) = facts.sites.get(&u.plot)
            && site_kind_revealed(&o.player, site.kind)
        {
            for &origin in &site.civilizations {
                for to in facts.archaeologist_homes.get(&id).into_iter().flatten() {
                    if free_slot(view, to) {
                        known.push(Command::Excavate {
                            unit: id,
                            site: u.plot,
                            origin,
                            to: to.clone(),
                        });
                    }
                }
            }
        }
        if rules
            .units
            .get(u.kind.as_str())
            .is_some_and(|d| d.can_create_national_park)
            && o.player.civics.contains("conservation")
        {
            parks(o, facts, id, u.plot, &mut known);
        }
        if facts.corporations_enabled
            && u.kind == "builder"
            && o.player.technologies.contains("currency")
            && o.worker.as_ref().is_some_and(|f| {
                f.ready_units.contains(&id) && f.unrestricted_sites.contains(&u.plot)
            })
            && let Some(t) = o.known_tiles.get(&u.plot)
            && t.owner == Some(o.player_id)
            && super::corporations::industry_site(rules, t)
            && let Some(key) = &t.resource
            && rules
                .resources
                .get(key)
                .is_some_and(|r| r.class == ResourceClass::Luxury)
            && facts
                .controlled_luxury_sources
                .get(key)
                .copied()
                .unwrap_or(0)
                >= 2
        {
            let existing = o.known_tiles.values().any(|t| {
                t.owner == Some(o.player_id)
                    && t.resource.as_ref() == Some(key)
                    && t.improvement
                        .as_ref()
                        .is_some_and(|i| matches!(i.kind.as_str(), "industry" | "corporation"))
            });
            let city = o
                .cities
                .iter()
                .find_map(|(_, c)| c.owned.as_ref().filter(|c| c.territory.contains(&u.plot)));
            if !existing
                && city.is_some_and(|c| {
                    !c.territory.iter().any(|p| {
                        o.known_tiles
                            .get(p)
                            .and_then(|t| t.improvement.as_ref())
                            .is_some_and(|i| matches!(i.kind.as_str(), "industry" | "corporation"))
                    })
                })
            {
                known.push(Command::BuildIndustry {
                    unit: id,
                    plot: u.plot,
                });
            }
        }
    }
    let mut result: Vec<_> = [family(known, false), family(conditional, true)]
        .into_iter()
        .flatten()
        .collect();
    rock_band_options(rules, o, facts, &mut result);
    result
}
fn rock_band_options(
    rules: &Ruleset,
    o: &Observation,
    facts: &CultureActionFacts,
    out: &mut Vec<Family>,
) {
    use crate::{
        action_space::{BandNameConstraint, RockBandNameOptions, RockBandPurchaseOptions},
        rock_bands::Command as C,
    };
    let name = BandNameConstraint { max_characters: 80 };
    if o.player.civics.contains("cold_war") && o.player.faith >= facts.rock_band_price {
        for (city, c) in &o.cities {
            if c.owned.is_some() && has_unit_deployment(rules, o, *city, "rock_band") {
                out.push(Family {
                    availability: Availability::Known,
                    resolves: vec![],
                    choices: ActionFamily::RockBandPurchase(RockBandPurchaseOptions {
                        city: *city,
                        name: name.clone(),
                        suggested_name: "New Band".into(),
                    }),
                });
            }
        }
    }
    let Some(bands) = &o.domains.rock_bands else {
        return;
    };
    let mut promotions = vec![];
    let mut concerts = vec![];
    for (&id, b) in &bands.bands {
        let Some(u) = unit(o, id) else { continue };
        out.push(Family {
            availability: Availability::Known,
            resolves: vec![],
            choices: ActionFamily::RockBandName(RockBandNameOptions {
                unit: id,
                name: name.clone(),
                suggested_name: if b.name.trim().is_empty() {
                    "New Band".into()
                } else {
                    b.name.clone()
                },
            }),
        });
        if u.movement.is_empty() {
            continue;
        }
        if b.promotions.len() < 3 {
            promotions.extend(b.offered.iter().filter(|p| !b.promotions.contains(p)).map(
                |&promotion| C::Promote {
                    unit: id,
                    promotion,
                },
            ));
        }
        if b.offered.is_empty()
            && !b.name.trim().is_empty()
            && b.name.chars().count() <= 80
            && !b.name.chars().any(char::is_control)
            && !b.performed.contains(&u.plot)
            && o.known_tiles
                .get(&u.plot)
                .and_then(|t| t.owner)
                .is_some_and(|owner| {
                    owner != o.player_id
                        && o.known_players
                            .get(&owner)
                            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                })
        {
            concerts.push(C::Concert { unit: id });
        }
    }
    if !promotions.is_empty() {
        out.push(Family {
            availability: Availability::Known,
            resolves: vec![],
            choices: ActionFamily::RockBand(promotions),
        });
    }
    if !concerts.is_empty() {
        out.push(Family {
            availability: crate::rock_bands::concert_availability(),
            resolves: vec![],
            choices: ActionFamily::RockBand(concerts),
        });
    }
}
fn parks(
    o: &Observation,
    facts: &CultureActionFacts,
    unit: UnitId,
    current: PlotId,
    out: &mut Vec<Command>,
) {
    let Some(appeal) = o.domains.derived_appeal.as_ref() else {
        return;
    };
    if o.known_tiles.get(&current).is_none_or(query::is_water) {
        return;
    }
    let Some(geometry) = crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x) else {
        return;
    };
    // A diamond containing this unit has its left middle at most one hex away.
    for left in std::iter::once(current).chain(geometry.neighbors(current)) {
        let Some(plots) = super::national_parks::park_diamond(geometry, left) else {
            continue;
        };
        if !plots.contains(&current) || plots.iter().copied().collect::<BTreeSet<_>>().len() != 4 {
            continue;
        }
        for (city, c) in &o.cities {
            if c.owned.as_ref().is_some_and(|c| {
                plots.iter().all(|p| {
                    c.territory.contains(p)
                        && !o
                            .construction
                            .as_ref()
                            .is_some_and(|facts| facts.wonder_sites.contains_key(p))
                        && o.known_tiles.get(p).is_some_and(|t| {
                            t.owner == Some(o.player_id)
                                && t.improvement.is_none()
                                && t.wonder.is_none()
                                && t.city.is_none()
                                && t.district.is_none()
                                && appeal.get(p).is_some_and(|&value| {
                                    super::national_parks::eligible_park_terrain(
                                        t,
                                        o.geography.wonders.values().any(|w| w.tiles.contains(p)),
                                        || value,
                                    )
                                })
                        })
                        && !facts.parks.iter().any(|park| park.plots.contains(p))
                })
            }) {
                out.push(Command::FoundPark {
                    unit,
                    city: *city,
                    plots,
                });
            }
        }
    }
}
