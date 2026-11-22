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
    /// Only owned units and their owned, operational home slots.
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
                let vacancies = museum_vacancies(game);
                homes
                    .into_iter()
                    .filter(|(_, city)| vacancies.get(city).is_some_and(|n| *n > 0))
                    .map(|(id, city)| {
                        (
                            id,
                            (0..3)
                                .map(|index| Slot {
                                    city,
                                    building: "archaeological_museum".into(),
                                    index,
                                })
                                .collect(),
                        )
                    })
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
                let plot = game
                    .board
                    .ids()
                    .find(|&id| {
                        game.board.get(id).is_some_and(|t| {
                            t.owner == Some(actor) && t.wonder.as_ref() == Some(&s.building)
                        })
                    })
                    .or_else(|| {
                        city.districts
                            .iter()
                            .filter_map(|id| game.districts.get(*id))
                            .find(|d| d.building_operational(&s.building))
                            .map(|d| d.plot)
                    })
                    .unwrap_or(city.plot);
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
fn family(commands: Vec<Command>, conditional: bool) -> Option<Family> {
    (!commands.is_empty()).then(|| Family {
        availability: if conditional {
            Availability::Conditional {
                reason: "Eligibility also depends on undisclosed foreign or global state".into(),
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
    o.units.iter().find(|(u, _)| *u == id)?.1.owned.as_ref()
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
fn target_city(o: &Observation, t: &Target) -> Option<CityId> {
    match t {
        Target::City(c) | Target::Slot(Slot { city: c, .. }) => Some(*c),
        Target::District(id) => o
            .owned_districts
            .iter()
            .find(|(d, _)| d == id)
            .map(|(_, d)| d.city)
            .or_else(|| {
                o.domains
                    .tactics
                    .as_ref()?
                    .visible_districts
                    .get(id)
                    .map(|d| d.city)
            }),
        Target::Plot(p) => o
            .known_tiles
            .get(p)
            .and_then(|t| {
                t.city.or_else(|| {
                    t.district.and_then(|id| {
                        o.domains
                            .tactics
                            .as_ref()?
                            .visible_districts
                            .get(&id)
                            .map(|d| d.city)
                    })
                })
            })
            .or_else(|| {
                o.cities
                    .iter()
                    .find(|(_, c)| c.owned.as_ref().is_some_and(|c| c.territory.contains(p)))
                    .map(|(id, _)| *id)
            }),
        _ => None,
    }
}
fn district<'a>(
    rules: &Ruleset,
    o: &'a Observation,
    t: &Target,
    kind: &str,
) -> Option<&'a District> {
    o.owned_districts
        .iter()
        .find(|(id, d)| {
            crate::production::district_operational(d)
                && match t {
                    Target::District(wanted) => id == wanted,
                    _ => target_city(o, t) == Some(d.city),
                }
                && (kind.is_empty()
                    || civilization::is_kind(rules, ContentKind::District, &d.kind, kind))
        })
        .map(|(_, d)| d)
}
fn target_plot(
    rules: &Ruleset,
    o: &Observation,
    facts: &CultureActionFacts,
    d: &PersonDef,
    t: &Target,
) -> Option<PlotId> {
    match t {
        Target::Slot(s) => facts
            .slot_plots
            .iter()
            .find(|(slot, _)| slot == s)
            .map(|(_, p)| *p),
        Target::City(c) => required_district(d)
            .and_then(|kind| district(rules, o, t, kind))
            .map(|d| d.plot)
            .or_else(|| o.cities.iter().find(|(id, _)| id == c).map(|(_, c)| c.plot)),
        Target::District(id) => o
            .owned_districts
            .iter()
            .find(|(d, _)| id == d)
            .map(|(_, d)| d.plot)
            .or_else(|| {
                o.domains
                    .tactics
                    .as_ref()?
                    .visible_districts
                    .get(id)
                    .map(|d| d.plot)
            }),
        Target::Unit(id) => unit(o, *id).map(|u| u.plot),
        Target::Plot(p) => Some(*p),
    }
}
/// Evaluate target restrictions using own snapshots and observed geography only.
fn activation(
    rules: &Ruleset,
    o: &Observation,
    view: &CultureObservation,
    facts: &CultureActionFacts,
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
                o.player_id,
                current,
                t,
                facts.activation_sites.get(&current),
            );
    }
    let Some(plot) = target_plot(rules, o, facts, d, t) else {
        return false;
    };
    if movement.is_empty()
        || p.charges == 0
        || distance(o, current, plot) > u32::from(matches!(t, Target::Unit(_)))
    {
        return false;
    }
    if let Ability::Works(works) = &d.ability {
        return matches!(t,Target::Slot(s) if works.get(p.activations as usize).is_some_and(|(_,kind)|view.slots.contains(s)&&accepts(s,*kind)&&free_slot(view,s)));
    }
    let Ability::Effects(effects) = &d.ability else {
        return false;
    };
    if let Some(kind) = required_district(d)
        && !district(rules, o, t, kind).is_some_and(|d| city(o, d.city).is_some())
    {
        return false;
    }
    let target_city = target_city(o, t);
    let mut pending_grants = Vec::new();
    effects.iter().all(|e|match e{
        PersonEffect::Promotion{..}|PersonEffect::Formation(_)=>matches!(t,Target::Unit(id) if unit(o,*id).and_then(|u|rules.units.get(&u.kind)).is_some_and(|u|u.melee>0&&u.domain==if d.class==Class::Admiral{Domain::Sea}else{Domain::Land}&&u.class!=UnitClass::GiantDeathRobot)&&match e{
            PersonEffect::Formation(n)=>o.domains.tactics.as_ref().and_then(|s|s.units.get(id)).map_or(1,|u|u.formation)<n.size(),
            _=>o.domains.tactics.as_ref().and_then(|s|s.promotion_choices.get(id)).is_some_and(|c|!c.is_empty()),
        }),
        PersonEffect::WonderProduction{..}|PersonEffect::TreasuryWonder=>target_city.and_then(|c|city(o,c)).is_some_and(|c|matches!(c.production,Some(Production::Wonder{..}))),
        PersonEffect::ProjectProduction(_)=>target_city.and_then(|c|city(o,c)).is_some_and(|c|matches!(&c.production,Some(Production::Project(k)) if super::people::space_project(k))),
        PersonEffect::CityStateEnvoys(_)|PersonEffect::CityStateSuzerain|PersonEffect::AbsorbCityState=>target_city.and_then(|id|o.cities.iter().find(|(c,_)|*c==id)).is_some_and(|(_,c)|o.known_players.get(&c.owner).is_some_and(|p|p.kind==PlayerKind::CityState)),
        PersonEffect::AnnexTile=>matches!(t,Target::Plot(id) if o.known_tiles.get(id).is_some_and(|t|t.owner.is_none()&&t.city.is_none()&&t.district.is_none())&&o.cities.iter().any(|(_,c)|c.owned.is_some()&&distance(o,c.plot,*id)<=3)),
        PersonEffect::TileLuxury=>o.known_tiles.get(&plot).and_then(|t|t.resource.as_ref()).and_then(|k|rules.resources.get(k)).is_some_and(|r|r.class==ResourceClass::Luxury),
        PersonEffect::Building(base) => {
            let key = civilization::replacement_for(rules, &o.player, ContentKind::Building, base);
            let Some(definition) = rules.buildings.get(key) else {
                return false;
            };
            let Some(district) = district(rules, o, t, &definition.district) else {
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
        PersonEffect::Spawn { unit, .. } => o.known_tiles.get(&plot).zip(rules.units.get(unit)).is_some_and(|(tile, definition)| {
            tile.feature != Some(Feature::Ice)
                && definition.domain == if query::is_water(tile) { Domain::Sea } else { Domain::Land }
        }),
        PersonEffect::NavalMelee=>o.known_tiles.get(&plot).is_some_and(query::is_navigable_water)&&rules.units.values().any(|u|u.class==UnitClass::NavalMelee),
        PersonEffect::Musketmen => target_city
            .is_some_and(|id| city(o, id).is_some() || o.visible.contains(&plot))
            && rules.units.contains_key("musketman"),
        PersonEffect::Relic=>matches!(t,Target::Slot(s) if view.slots.contains(s)&&accepts(s,WorkKind::Relic)&&free_slot(view,s)),
        PersonEffect::Housing(_)|PersonEffect::Amenities(_)|PersonEffect::ExtraDistrict|PersonEffect::CityBonus{..}=>target_city.and_then(|c|city(o,c)).is_some(),
        PersonEffect::DistrictBonus{..}=>district(rules,o,t,"").is_some(),
        _=>true,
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
            let Some(t) = o.known_tiles.get(&to).filter(|_| o.visible.contains(&to)) else {
                continue;
            };
            let edge = (current.min(to), current.max(to));
            let embarked = match p.location {
                PersonLocation::OnMap { embarked, .. } => embarked,
                _ => false,
            };
            let deck_edge = d.class != Class::Admiral
                && !embarked
                && crate::bridges::observed_land_edge(rules, o, current, to);
            if d.class != Class::Admiral
                && (crate::cliffs::observed_surface_blocked(
                    o,
                    current,
                    to,
                    embarked,
                    crate::query::is_water(t) && !deck_edge,
                ) || !embarked
                    && crate::bridges::observed_deck(rules, o, current)
                    && !crate::query::is_water(t)
                    && !deck_edge)
            {
                continue;
            }
            let transition =
                d.class != Class::Admiral && embarked != (crate::query::is_water(t) && !deck_edge);
            if let Some(from) = o.known_tiles.get(&current)
                && !(transition && !movement.is_empty()
                    || movement.can_step(
                        super::people::person_surface_cost(
                            from,
                            t,
                            o.known_river_edges.contains(&edge),
                            d.class == Class::Admiral,
                            embarked,
                            deck_edge,
                            o.embark_facilities.contains(&current)
                                || o.embark_facilities.contains(&to),
                            crate::civilization::traits::has(
                                rules,
                                &o.player,
                                crate::civilization::traits::Trait::Knarr,
                            ),
                        ),
                        people
                            .person_movement_start
                            .get(id)
                            .copied()
                            .unwrap_or(super::people::PERSON_BASE_MOVEMENT),
                    ))
            {
                continue;
            }
            if d.class == Class::Admiral && !crate::canals::observed_naval_edge(o, current, to) {
                continue;
            }
            let water = crate::query::is_water(t) && !deck_edge;
            if t.terrain == Terrain::Mountain
                || t.feature == Some(Feature::Ice)
                || water
                    && d.class != Class::Admiral
                    && !o.player.technologies.contains("shipbuilding")
                || t.terrain == Terrain::Ocean
                    && !o.player.technologies.contains("cartography")
                    && !(d.class == Class::Admiral && facts.naval_ocean_access)
                || d.class == Class::Admiral
                    && !water
                    && t.city.is_none()
                    && !crate::canals::observed_naval_passage(rules, o, to)
            {
                continue;
            }
            let surface = crate::bridges::observed_deck(rules, o, to)
                .then_some(d.class != Class::Admiral && deck_edge);
            if o.great_person_occupants
                .iter()
                .any(|p| p.plot == to && p.blocks(OccupancyLayer::Civilian, o.player_id, surface))
                || o.units.iter().any(|(_, unit)| {
                    unit.plot == to
                        && query::great_person_slot_blocks_unit(
                            rules,
                            &unit.kind,
                            unit.embarked,
                            unit.owner == o.player_id,
                            surface,
                        )
                })
            {
                continue;
            }
            if t.owner.is_none_or(|owner| owner == o.player_id)
                || matches!(d.id.as_str(), "matthew_perry" | "zhou_daguan")
                || t.owner.is_some_and(|owner| {
                    o.known_players.get(&owner).is_some_and(|p| p.open_borders)
                        || o.known_players.get(&owner).is_some_and(|p| p.at_war)
                })
            {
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
            if activation(rules, o, view, facts, p, d, &target) {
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
                    if view.slots.contains(to) && free_slot(view, to) {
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
            .get(&u.kind)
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
            availability: Availability::Conditional {
                reason: "Foreign venue buildings, parks and Music Censorship may be undisclosed"
                    .into(),
            },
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
    // A valid four-hex diamond containing this unit has its left middle no farther than one hex.
    for left in std::iter::once(current).chain(crate::action_space::neighbors(o, current)) {
        let row = left.0 / o.width;
        let h = crate::hex::Hex {
            q: (left.0 % o.width) as i32 - ((row as i32) - (row as i32 & 1)) / 2,
            r: row as i32,
        };
        let board = |h: crate::hex::Hex| -> Option<PlotId> {
            if h.r < 0 || h.r >= o.height as i32 {
                return None;
            }
            let mut col = h.q + (h.r - (h.r & 1)) / 2;
            if o.wrap_x {
                col = col.rem_euclid(o.width as i32)
            }
            (col >= 0 && col < o.width as i32)
                .then_some(PlotId(h.r as u32 * o.width + col.max(0) as u32))
        };
        let shape = [
            Some(left),
            board(h.neighbor(0)),
            board(h.neighbor(1)),
            board(h.neighbor(5)),
        ];
        let [Some(a), Some(b), Some(c), Some(d)] = shape else {
            continue;
        };
        let plots = [a, b, c, d];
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
