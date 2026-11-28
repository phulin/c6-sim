use crate::model::DistrictKind;
use crate::{
    MovementPoints,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{DistrictSlotSite, Game},
    query,
    rules::{Domain, Ruleset, StockUnitLocationLayer},
};
use std::collections::BTreeSet;

pub(crate) fn eligible_kind(rules: &Ruleset, kind: &str) -> bool {
    rules.stock_unit_can_retreat_when_captured(kind)
}

/// Successful capture retreat moves the existing unit and finishes its movement.
/// The caller handles a failed placement according to the initiating action.
pub(crate) fn try_retreat_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    excluded_city: Option<CityId>,
) -> bool {
    let Some(unit) = game
        .units
        .get(id)
        .filter(|unit| unit.hp > 0 && eligible_kind(rules, &unit.kind))
    else {
        return false;
    };
    let domain = rules.units[unit.kind.as_str()].domain;
    let Some(to) = destination(rules, game, unit.owner, unit.plot, domain, excluded_city) else {
        return false;
    };
    super::detach_unit(rules, game, id);
    super::update_recovery_after_action(game, id);
    super::place_moving_unit(game, id, to, MovementPoints::ZERO, false);
    true
}

pub(crate) fn destination(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    from: PlotId,
    domain: Domain,
    excluded_city: Option<CityId>,
) -> Option<PlotId> {
    game.players.get(owner).filter(|player| player.alive)?;
    let candidates =
        game.stock_districts_in_order(owner)
            .into_iter()
            .filter_map(|site| match site {
                DistrictSlotSite::District(id) => {
                    let district = game.districts.get(id)?;
                    Some((
                        district.city,
                        district.plot,
                        district.kind == DistrictKind::CityCenter,
                    ))
                }
                DistrictSlotSite::Wonder(plot) if domain == Domain::Sea => {
                    let site = game.world.wonder_sites.get(&plot)?;
                    Some((site.city, plot, false))
                }
                DistrictSlotSite::Wonder(_) => None,
            });
    // Capture retreat applies to main-layer occupants. Every active foreign main-layer
    // resident can block placement, including at peace and outside current sight.
    let blocked: BTreeSet<_> = game
        .units
        .iter()
        .filter_map(|(_, unit)| {
            (unit.hp > 0
                && unit.owner != owner
                && rules.stock_unit_location_layer(&unit.kind)
                    == Some(StockUnitLocationLayer::Main))
            .then_some(unit.plot)
        })
        .chain(
            query::great_person_occupants(game, |_| true)
                .filter_map(|person| (person.owner != owner).then_some(person.plot)),
        )
        .collect();
    let mut best = None;
    for (city, plot, center) in candidates {
        let Some(tile) = game
            .board
            .get(plot)
            .filter(|tile| tile.owner == Some(owner))
        else {
            continue;
        };
        if Some(city) == excluded_city
            || !game
                .cities
                .get(city)
                .is_some_and(|city| city.owner == owner)
        {
            continue;
        }
        let Some(distance) = game.board.distance(from, plot) else {
            continue;
        };
        if distance == 0 || best.is_some_and(|(closest, _)| closest <= distance) {
            continue;
        }
        let suitable = match domain {
            Domain::Land => center && query::is_passable_land(tile),
            Domain::Sea => {
                query::is_navigable_water(tile)
                    || crate::canals::naval_passage(rules, game, plot)
                    || center
                        && query::is_passable_land(tile)
                        && game.board.neighbors(plot).into_iter().any(|neighbor| {
                            game.board
                                .get(neighbor)
                                .is_some_and(query::is_navigable_water)
                                && crate::geography::passable(game, neighbor)
                                || crate::canals::naval_passage(rules, game, neighbor)
                                    && crate::canals::naval_edge(rules, game, plot, neighbor)
                        })
            }
            Domain::Air => false,
        };
        if suitable && !blocked.contains(&plot) && crate::geography::passable(game, plot) {
            best = Some((distance, plot));
        }
    }
    best.map(|(_, plot)| plot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        culture::{Person, PersonLocation},
        engine::{Command, Simulator},
        hex::Board,
        model::{City, District, Plot, Unit},
        rules::UnitClass,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn capture_retreat_permission_uses_installed_stock_definitions() {
        let mut rules = Ruleset::stock();
        let eligible: Vec<_> = rules
            .units
            .keys()
            .filter(|kind| eligible_kind(&rules, kind))
            .map(String::as_str)
            .collect();
        assert_eq!(
            eligible,
            ["archaeologist", "great_prophet", "naturalist", "rock_band"]
        );
        rules.units.remove("naturalist");
        assert!(!eligible_kind(&rules, "naturalist"));
        rules.id = "authored".into();
        assert!(!eligible_kind(&rules, "archaeologist"));
    }

    #[test]
    fn retreat_placement_checks_active_foreign_main_layer_without_sight() {
        let mut rules = Ruleset::stock();
        rules.units.get_mut("great_prophet").unwrap().class = UnitClass::Religious;
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(12, 12, false, Plot::default());
        game.units = Default::default();
        let (owner, rival) = (PlayerId(0), PlayerId(1));
        let (plot, from) = (PlotId(65), PlotId(66));
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            ..City::default()
        });
        let center = game.insert_district(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(center);
        let owner_state = game.players.get_mut(owner).unwrap();
        owner_state.cities.push(city);
        owner_state.visible.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(city);
        tile.district = Some(center);

        let resident = |game: &mut Game, owner, kind: &str, hp| {
            game.units.insert(Unit {
                owner,
                kind: kind.into(),
                plot,
                hp,
                ..Unit::default()
            })
        };
        let retreat = |game: &Game| destination(&rules, game, owner, from, Domain::Land, None);
        let friendly = resident(&mut game, owner, "builder", 100);
        for kind in ["spy", "trader", "apostle"] {
            resident(&mut game, rival, kind, 100);
        }
        let inactive = resident(&mut game, rival, "warrior", 0);
        assert_eq!(retreat(&game), Some(plot));
        game.units.remove(friendly).unwrap();

        let concealed = game.units.get_mut(inactive).unwrap();
        concealed.hp = 100;
        concealed.promotions.insert("camouflage".into());
        assert!(!crate::systems::is_at_war(&game, owner, rival));
        assert!(!crate::visibility::unit_visible(
            &rules, &game, owner, inactive
        ));
        assert_eq!(retreat(&game), None);
        game.units.remove(inactive).unwrap();

        let prophet = resident(&mut game, rival, "great_prophet", 100);
        assert_eq!(retreat(&game), None);
        game.units.remove(prophet).unwrap();
        let person = Person {
            definition: "confucius".into(),
            owner: rival,
            location: PersonLocation::OnMap {
                plot,
                movement: MovementPoints::ZERO,
                embarked: false,
            },
            charges: 1,
            activations: 0,
            charge_grants: Default::default(),
        };
        game.systems.culture.people.push(person);
        assert_eq!(retreat(&game), None);
        game.systems.culture.people[0].charges = 0;
        assert_eq!(retreat(&game), Some(plot));
    }

    #[test]
    fn equal_distance_retreat_uses_recycled_district_slots_after_reload() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(12, 12, false, Plot::default());
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.known_cliff_edges.clear();
        }
        let actor = PlayerId(0);
        let owner = PlayerId(1);
        let center = |game: &mut Game, plot| {
            let city = game.cities.insert(City {
                owner,
                founder: owner,
                plot,
                territory: [plot].into(),
                ..City::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(city);
            let id = game.insert_district(District {
                city,
                kind: DistrictKind::CityCenter,
                plot,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(id);
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(owner);
            tile.city = Some(city);
            tile.district = Some(id);
            city
        };
        let capital = center(&mut game, PlotId(12));
        game.players.get_mut(owner).unwrap().capital = Some(capital);
        let removed = game.insert_district(District {
            city: capital,
            kind: DistrictKind::Campus,
            plot: PlotId(13),
            ..District::default()
        });
        let first = center(&mut game, PlotId(65));
        game.remove_district(removed).unwrap();
        let recycled = center(&mut game, PlotId(67));
        assert!(first < recycled);
        let target = PlotId(66);
        let unit = |game: &mut Game, owner, kind: &str, plot| {
            crate::lifecycle::insert_unit(
                game,
                Unit {
                    owner,
                    kind: kind.into(),
                    plot,
                    hp: 100,
                    charges: 1,
                    attacks_remaining: 1,
                    movement: MovementPoints::from_whole(4),
                    ..Unit::default()
                },
            )
        };
        let victim = unit(&mut game, owner, "naturalist", target);
        let attacker = unit(&mut game, actor, "warrior", PlotId(54));
        game.diplomacy.relation_mut(actor, owner).at_war = true;
        crate::visibility::refresh_visibility(&rules, &mut game);
        let reloaded = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        let rules = std::sync::Arc::new(rules);
        for game in [game, reloaded] {
            let mut simulator = Simulator {
                rules: rules.clone(),
                game,
            };
            simulator
                .execute(
                    actor,
                    Command::MoveUnit {
                        unit: attacker,
                        to: target,
                    },
                )
                .unwrap();
            assert_eq!(simulator.game.units.get(victim).unwrap().plot, PlotId(67));
        }
    }
}
