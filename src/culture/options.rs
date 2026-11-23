//! Owner-safe culture facts and finite, local choices. Never reconstruct a Game.
use super::*;
use crate::{
    civilization::{self, ContentKind},
    query::{self, OccupancyLayer},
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

#[derive(Clone, Copy)]
pub(super) struct ActivationFacts<'a> {
    pub(super) game: &'a Game,
    pub(super) actor: PlayerId,
    pub(super) player: &'a Player,
}

impl<'a> ActivationFacts<'a> {
    fn actor(self) -> PlayerId {
        self.actor
    }

    fn player(self) -> &'a Player {
        self.player
    }

    fn tile(self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    fn visible(self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
    }

    fn distance(self, from: PlotId, to: PlotId) -> u32 {
        self.game.board.distance(from, to).unwrap_or(u32::MAX)
    }

    fn city(self, id: CityId) -> Option<&'a City> {
        let Self { game, actor, .. } = self;

        game.cities.get(id).filter(|city| city.owner == actor)
    }

    fn city_site(self, id: CityId) -> Option<(PlayerId, PlotId)> {
        let Self { game, actor, .. } = self;

        let city = game.cities.get(id)?;
        if city.owner == actor {
            return Some((city.owner, city.plot));
        }
        self.visible(city.plot).then_some((city.owner, city.plot))
    }

    fn city_state(self, id: CityId) -> bool {
        let Some((owner, _)) = self.city_site(id) else {
            return false;
        };
        let Self { game, player, .. } = self;

        player.met.contains(&owner)
            && game
                .players
                .get(owner)
                .is_some_and(|player| player.kind == PlayerKind::CityState)
    }

    fn any_city(self, predicate: impl Fn(&City) -> bool) -> bool {
        self.player()
            .cities
            .iter()
            .filter_map(|&id| {
                self.game
                    .cities
                    .get(id)
                    .filter(|city| city.owner == self.actor())
            })
            .any(predicate)
    }

    fn unit(self, id: UnitId) -> Option<&'a Unit> {
        let Self { game, actor, .. } = self;

        game.units.get(id).filter(|unit| unit.owner == actor)
    }

    fn unit_formation(self, id: UnitId) -> u8 {
        crate::tactics::formation(self.game, id)
    }

    fn unit_can_promote(self, rules: &Ruleset, id: UnitId) -> bool {
        self.unit(id)
            .is_some_and(|unit| !crate::tactics::promotion_choices(rules, unit).is_empty())
    }

    fn slot_accepts(self, slot: &Slot, kind: WorkKind) -> bool {
        let Self { game, actor, .. } = self;

        slot_valid(game, actor, slot, kind) && free(game, slot)
    }

    pub(super) fn district_site(self, id: DistrictId) -> Option<(CityId, PlotId)> {
        let Self { game, .. } = self;

        let district = game.districts.get(id)?;
        (self.city(district.city).is_some() || self.visible(district.plot))
            .then_some((district.city, district.plot))
    }

    fn target_city(self, target: &Target) -> Option<CityId> {
        match target {
            Target::City(c) | Target::Slot(Slot { city: c, .. }) => Some(*c),
            Target::District(id) => self.district_site(*id).map(|(city, _)| city),
            Target::Plot(plot) => self
                .tile(*plot)
                .and_then(|tile| {
                    tile.city.or_else(|| {
                        if self.visible(*plot) {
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
        let Self { game, .. } = self;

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

    pub(super) fn slot_plot(self, slot: &Slot) -> Option<PlotId> {
        let Self { game, actor, .. } = self;

        let city = self.city(slot.city)?;
        slots(game, slot.city)
            .contains(slot)
            .then(|| slot_plot(game, actor, city, slot))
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
        let Self { game, actor, .. } = self;
        self.visible(current)
            .then(|| people::activation_site_context(rules, game, actor, current))
            .flatten()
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
    let Facts {
        player,
        game,
        actor,
    } = facts;
    let admiral = definition.class == Class::Admiral;
    let naval_ocean_access = admiral && empire_bonus(game, actor, EmpireBonusKind::NavalOcean) > 0;
    let Some(tile) = facts.tile(to).filter(|_| facts.visible(to)) else {
        return false;
    };
    let embarked = matches!(
        person.location,
        PersonLocation::OnMap { embarked: true, .. }
    );
    let deck_edge = !admiral && !embarked && facts.land_edge(rules, current, to);
    let water = query::is_water(tile) && !deck_edge;
    if !admiral {
        let cliff = crate::cliffs::known_surface_blocked(game, actor, current, to, embarked, water);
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
                && crate::visibility::known_player(rules, game, actor, owner)
                    .is_some_and(|contact| contact.open_borders || contact.at_war)
    })
}
