use crate::{
    MovementPoints,
    content::STOCK_RULESET_ID,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{DistrictSlotSite, Game},
    query,
    rules::{Domain, Ruleset, UnitClass},
};
use std::collections::BTreeSet;

pub(crate) fn eligible_kind(rules: &Ruleset, kind: &str) -> bool {
    rules.id == STOCK_RULESET_ID
        && matches!(
            kind,
            "great_prophet" | "naturalist" | "archaeologist" | "rock_band"
        )
        && rules.units.contains_key(kind)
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
                    Some((district.city, district.plot, district.kind == "city_center"))
                }
                DistrictSlotSite::Wonder(plot) if domain == Domain::Sea => {
                    let site = game.world.wonder_sites.get(&plot)?;
                    Some((site.city, plot, false))
                }
                DistrictSlotSite::Wonder(_) => None,
            });
    let blocked: BTreeSet<_> = game
        .units
        .iter()
        .filter_map(|(_, unit)| {
            (unit.hp > 0
                && unit.owner != owner
                && unit.kind != "spy"
                && !crate::trade::is_trader(&unit.kind)
                && rules
                    .units
                    .get_kind(&unit.kind)
                    .is_some_and(|def| def.class != UnitClass::Religious))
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
        engine::{Command, Simulator},
        hex::Board,
        model::{City, District, Plot, Unit},
        setup::{GameConfig, new_game},
    };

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
                kind: "city_center".into(),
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
            kind: "campus".into(),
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
