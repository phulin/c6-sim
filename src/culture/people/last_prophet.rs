use super::*;
use crate::civilization::traits::{self, Trait};
#[cfg(test)]
use crate::model::CivilizationKind;
#[cfg(test)]
use crate::model::LeaderKind;

#[cfg(test)]
use crate::culture::roster::stock_timeline_definitions;
use crate::culture::roster::stock_timeline_ids;
use crate::model::DistrictKind;

pub(crate) fn check_last_prophet(rules: &Ruleset, game: &mut Game) {
    if !game
        .systems
        .culture
        .people_effects
        .stock_timeline_initialized
    {
        return;
    }
    let pending = game
        .systems
        .culture
        .people_effects
        .last_prophet_pending
        .take()
        .unwrap_or_else(|| {
            game.players
                .iter()
                .filter_map(|(id, player)| {
                    (player.kind == PlayerKind::Major
                        && traits::has(rules, player, Trait::LastProphet))
                    .then_some(id)
                })
                .collect()
        });
    // A grant can check again. During the pass it sees only entries already requeued.
    game.systems.culture.people_effects.last_prophet_pending = Some(BTreeSet::new());
    for actor in pending {
        if try_last_prophet(rules, game, actor) {
            game.systems
                .culture
                .people_effects
                .last_prophet_pending
                .as_mut()
                .unwrap()
                .insert(actor);
        }
    }
}

/// Returns true if the guarantee remains pending.
fn try_last_prophet(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> bool {
    if has_received_prophet(game, actor) {
        return false;
    }
    let count = stock_prophet_timeline_count(game);
    if let Some(id) = active_race_candidate_id(game, Class::Prophet) {
        if count != stock_prophet_limit(rules, game) {
            return true;
        }
        let race = game
            .systems
            .culture
            .people_effects
            .races
            .get_mut(&Class::Prophet)
            .unwrap();
        race.reservation = Some(actor);
        race.grant_turn = Some(game.turn);
        return !grant_last_prophet(rules, game, actor, id, true);
    }
    if game.world.start_era.era() >= Era::Industrial {
        return false;
    }
    if count >= prophet_belief_capacity(rules) {
        return true;
    }
    let mut available = stock_timeline_ids(Class::Prophet).filter(|&id| unclaimed_person(game, id));
    let Some(first) = available.next() else {
        return true;
    };
    let mut pool = vec![first];
    let era = first.definition().era;
    pool.extend(available.take_while(|id| id.definition().era == era));
    let index = game.rng.gameplay.below(pool.len() as u32).unwrap() as usize;
    !grant_last_prophet(rules, game, actor, pool[index], false)
}

fn grant_last_prophet(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    definition: PersonDefId,
    shared: bool,
) -> bool {
    let Some(destination) = stock_prophet_destination(game, actor) else {
        return false;
    };
    if !rules.units.contains_key("great_prophet") {
        return false;
    }
    let placement = stock_prophet_placement(rules, game, actor, destination);
    award_stock_person(rules, game, actor, definition, placement, 0, shared);
    true
}

/// A failed placement leaves the award in history once the unit can be allocated.
pub(super) fn stock_prophet_placement(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    destination: PlotId,
) -> Option<PlotId> {
    let tile = game.board.get(destination)?;
    let player = game.players.get(actor)?;
    let shipbuilding = player.technologies.contains("shipbuilding");
    let mana = traits::has(rules, player, Trait::Mana);
    let caps = query::MovementCapabilities {
        domain: Domain::Land,
        can_embark: shipbuilding || mana,
        can_enter_ocean: true,
        archaeologist_borders: false,
    };
    let water_city = tile.city.is_some() && query::is_navigable_water(tile);
    if !(water_city || query::terrain_entry_allowed(&caps, tile))
        || !crate::geography::passable(game, destination)
    {
        return None;
    }
    if let Some(owner) = tile.owner.filter(|&owner| owner != actor)
        && !crate::systems::is_at_war(game, actor, owner)
    {
        let defensible = tile.city.is_some()
            || tile
                .district
                .and_then(|id| game.districts.get(id))
                .is_some_and(|district| {
                    rules
                        .districts
                        .get(district.kind)
                        .is_some_and(|def| def.defensible)
                });
        if defensible || !crate::diplomacy::has_open_borders(rules, game, owner, actor) {
            return None;
        }
    }
    // The newly allocated Prophet has no map layer for the defender lookup.
    Some(destination)
}

/// Select from owned locations before considering whether the unit can occupy the plot.
pub(super) fn stock_prophet_destination(game: &Game, actor: PlayerId) -> Option<PlotId> {
    let player = game.players.get(actor)?;
    let city = |id| game.cities.get(id).filter(|city| city.owner == actor);
    player
        .cities
        .iter()
        // The last maximum of reversed city order is the first maximum in city order.
        .rev()
        .copied()
        .filter_map(city)
        .filter(|city| {
            city.districts.iter().any(|&id| {
                game.districts.get(id).is_some_and(|district| {
                    district.kind == DistrictKind::HolySite
                        && crate::production::district_completed(district)
                })
            })
        })
        .max_by_key(|city| city.population)
        .or_else(|| player.capital.and_then(city))
        .map(|city| city.plot)
        .or_else(|| {
            game.systems
                .culture
                .people_effects
                .starting_plots
                .get(&actor)
                .copied()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Simulator,
        rng::Rng,
        setup::{GameConfig, StartEra, new_game_with_roster},
    };
    use std::sync::Arc;

    const ARABIA: PlayerId = PlayerId(1);
    const RIVAL: PlayerId = PlayerId(0);

    fn game(rules: &Ruleset, start_era: StartEra) -> Game {
        new_game_with_roster(
            rules,
            GameConfig {
                start_era,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                max_religions: Some(2),
                ..GameConfig::default()
            },
            &[
                crate::civilization::CivilizationSelection {
                    civilization: CivilizationKind::America,
                    leader: LeaderKind::TeddyRoosevelt,
                },
                crate::civilization::CivilizationSelection {
                    civilization: CivilizationKind::Arabia,
                    leader: LeaderKind::Saladin,
                },
            ],
        )
        .unwrap()
    }

    fn pending(game: &Game) -> &BTreeSet<PlayerId> {
        game.systems
            .culture
            .people_effects
            .last_prophet_pending
            .as_ref()
            .unwrap()
    }

    fn prophet_definitions() -> impl Iterator<Item = &'static PersonDef> {
        crate::culture::roster::stock_timeline_definitions(Class::Prophet)
    }

    #[test]
    fn shared_guarantee_follows_ordinary_paid_recruitment_at_the_cap() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, StartEra::Ancient);
        let class = Class::Prophet;
        let first_id = active_race_candidate_id(&game, class).unwrap();
        let first = first_id.definition();
        assert_eq!(pending(&game), &BTreeSet::from([ARABIA]));
        assert!(!has_received_prophet(&game, ARABIA));
        let mut rng = game.rng.gameplay.clone();
        let expected = prophet_definitions()
            .filter(|d| d.era == first.era && d.id != first.id)
            .nth(rng.below(5).unwrap() as usize)
            .unwrap();
        game.systems
            .culture
            .passed
            .entry(ARABIA)
            .or_default()
            .insert(expected.id.clone());
        let player = game.players.get_mut(ARABIA).unwrap();
        player.great_people_points.insert(class.key().into(), 2500);
        player.gold.set_cents(3000);
        player.faith = 4000.into();
        add_empire(&mut game, ARABIA, EmpireBonusKind::FreePeoplePoints, 100);
        let cost = stock_shared_cost(&game, first_id);
        crate::culture::earn_person_points(&rules, &mut game, RIVAL, class, cost);

        prepare_recruitment(&rules, &game, RIVAL, class, &Payment::Points)
            .unwrap()
            .apply(&rules, &mut game);

        let granted: Vec<_> = game
            .systems
            .culture
            .people
            .iter()
            .map(|p| (p.owner, p.definition.as_str()))
            .collect();
        assert_eq!(
            granted,
            [(RIVAL, first.id.as_str()), (ARABIA, expected.id.as_str())]
        );
        assert_eq!(game.rng.gameplay, rng);
        assert!(active_race_candidate(&game, class).is_none());
        assert!(pending(&game).is_empty());
        let rival = game.players.get(RIVAL).unwrap();
        assert_eq!(rival.great_people_points[class.key()], 0);
        let player = game.players.get(ARABIA).unwrap();
        assert_eq!(
            (
                player.great_people_points[class.key()],
                player.gold.cents(),
                player.faith.hundredths()
            ),
            (2500, 3000, 4000)
        );
        assert_eq!(
            empire_bonus(&game, ARABIA, EmpireBonusKind::FreePeoplePoints),
            100
        );
        assert!(game.flow.pending_events.iter().any(|event| matches!(
            event,
            crate::engine::GameEvent::GreatPersonRecruited {
                actor: ARABIA,
                class: Class::Prophet,
                points_cost: 0,
                ..
            }
        )));
        assert_eq!(
            person_position(&game, 1).unwrap().0,
            game.systems.culture.people_effects.starting_plots[&ARABIA]
        );
    }

    #[test]
    fn failed_shared_guarantee_overrides_claim_and_retries_from_the_round_hook() {
        let rules = Arc::new(Ruleset::stock());
        let mut game = game(&rules, StartEra::Ancient);
        let class = Class::Prophet;
        let current = active_race_candidate(&game, class).unwrap();
        let past = prophet_definitions().find(|d| d.id != current.id).unwrap();
        game.systems.culture.skipped.insert(past.id.clone());
        let start = game
            .systems
            .culture
            .people_effects
            .starting_plots
            .remove(&ARABIA)
            .unwrap();
        reserve_stock_candidate(&mut game, class, Some(RIVAL));
        let rng = game.rng.gameplay.clone();

        check_last_prophet(&rules, &mut game);

        assert_eq!(stock_claimant(&game, current), Some(ARABIA));
        assert_eq!(
            game.systems.culture.people_effects.races[&class].grant_turn,
            Some(game.turn)
        );
        assert_eq!(pending(&game), &BTreeSet::from([ARABIA]));
        assert_eq!(game.rng.gameplay, rng);
        assert!(!has_received_prophet(&game, ARABIA));
        let snapshot = Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap();
        let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);
        sim.game
            .systems
            .culture
            .people_effects
            .starting_plots
            .insert(ARABIA, start);
        let shared = active_race_candidate(&sim.game, class).unwrap().id.as_str();

        crate::systems::on_round(&rules, &mut sim.game);

        assert!(pending(&sim.game).is_empty());
        assert_eq!(
            sim.game.systems.culture.people[0].definition.as_str(),
            shared
        );
        assert!(active_race_candidate(&sim.game, class).is_none());
    }

    #[test]
    fn personal_guarantee_retries_with_a_draw_and_ignores_the_map_cap_and_world_era() {
        let rules = Arc::new(Ruleset::stock());
        let mut game = game(&rules, StartEra::Renaissance);
        let class = Class::Prophet;
        game.systems.culture.people_effects.races.remove(&class);
        game.systems.culture.people_effects.last_prophet_pending = None;
        game.world.era = Era::Information;
        game.players.get_mut(ARABIA).unwrap().capital = None;
        let start = game
            .systems
            .culture
            .people_effects
            .starting_plots
            .remove(&ARABIA)
            .unwrap();
        game.players.get_mut(ARABIA).unwrap().religion = Some(ReligionId(0));
        for _ in 0..2 {
            game.world.religions.insert(Religion::default());
        }
        let first = prophet_definitions().next().unwrap();
        game.systems.culture.skipped.extend(
            prophet_definitions()
                .filter(|d| d.era == Era::Classical && d.id != first.id)
                .map(|d| d.id.clone()),
        );
        assert_eq!(stock_prophet_timeline_count(&game), 5);
        let rng = Rng::stock_gameplay(47);
        game.rng.gameplay = rng.clone();
        let snapshot = Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap();
        let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert!(
            sim.game
                .systems
                .culture
                .people_effects
                .last_prophet_pending
                .is_none()
        );
        assert_eq!(sim.game.rng.gameplay, rng);
        let mut expected = rng;
        expected.below(1).unwrap();

        check_last_prophet(&rules, &mut sim.game);

        assert_eq!(pending(&sim.game), &BTreeSet::from([ARABIA]));
        assert_eq!(sim.game.rng.gameplay, expected);
        assert!(!sim.game.systems.culture.claimed.contains(&first.id));
        sim.game
            .systems
            .culture
            .people_effects
            .starting_plots
            .insert(ARABIA, start);
        let scientist_pool = stock_timeline_definitions(Class::Scientist)
            .filter(|d| d.era == Era::Information)
            .count();
        expected.below(scientist_pool as u32).unwrap();
        expected.below(1).unwrap();
        grant_person(&rules, &mut sim.game, RIVAL, Class::Scientist).unwrap();

        assert_eq!(sim.game.rng.gameplay, expected);
        assert!(pending(&sim.game).is_empty());
        assert_eq!(
            sim.game.systems.culture.people[1].definition.as_str(),
            first.id
        );
        assert!(active_race_candidate(&sim.game, class).is_none());
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        check_last_prophet(&rules, &mut sim.game);
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    }

    #[test]
    fn over_cap_shared_slot_and_full_personal_capacity_never_draw() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, StartEra::Ancient);
        let class = Class::Prophet;
        let current = active_race_candidate(&game, class).unwrap();
        let capacity = prophet_belief_capacity(&rules);
        assert_eq!(capacity, 9);
        game.systems.culture.skipped.extend(
            prophet_definitions()
                .filter(|d| d.id != current.id)
                .take(capacity)
                .map(|d| d.id.clone()),
        );
        let rng = game.rng.gameplay.clone();

        check_last_prophet(&rules, &mut game);

        assert_eq!(active_race_candidate(&game, class).unwrap().id, current.id);
        assert_eq!(stock_claimant(&game, current), None);
        assert_eq!(game.rng.gameplay, rng);
        assert_eq!(pending(&game), &BTreeSet::from([ARABIA]));
        game.systems.culture.people_effects.races.remove(&class);

        check_last_prophet(&rules, &mut game);

        assert_eq!(game.rng.gameplay, rng);
        assert!(!has_received_prophet(&game, ARABIA));
        assert_eq!(pending(&game), &BTreeSet::from([ARABIA]));
    }

    #[test]
    fn obsolete_start_discards_the_guarantee_during_opening() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, StartEra::Industrial);
        assert!(pending(&game).is_empty());
        assert!(active_race_candidate(&game, Class::Prophet).is_none());
        assert!(!has_received_prophet(&game, ARABIA));
        let rng = game.rng.gameplay.clone();
        game.world.start_era = StartEra::Ancient;

        check_last_prophet(&rules, &mut game);

        assert_eq!(game.rng.gameplay, rng);
        assert!(pending(&game).is_empty());
    }

    #[test]
    fn completed_exact_holy_sites_determine_spawn_before_capital_and_start() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, StartEra::Ancient);
        let player = game.players.get(ARABIA).unwrap();
        let sites: Vec<_> = game
            .board
            .ids()
            .filter(|&plot| {
                !player.visible.contains(&plot)
                    && game.board.get(plot).is_some_and(query::is_passable_land)
            })
            .take(5)
            .collect();
        let mut cities = Vec::new();
        for (plot, population, kind, construction, pillaged) in [
            (
                sites[0],
                15,
                DistrictKind::CityCenter,
                crate::production::ConstructionStatus::Complete,
                false,
            ),
            (
                sites[1],
                12,
                DistrictKind::Lavra,
                crate::production::ConstructionStatus::Complete,
                false,
            ),
            (
                sites[2],
                10,
                DistrictKind::HolySite,
                crate::production::ConstructionStatus::Placed,
                false,
            ),
            (
                sites[3],
                8,
                DistrictKind::HolySite,
                crate::production::ConstructionStatus::Complete,
                true,
            ),
            (
                sites[4],
                8,
                DistrictKind::HolySite,
                crate::production::ConstructionStatus::Complete,
                false,
            ),
        ] {
            let city = game.cities.insert(City {
                owner: ARABIA,
                plot,
                population,
                ..City::default()
            });
            let district = game.districts.insert(District {
                kind: kind.into(),
                city,
                construction,
                pillaged,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            cities.push(city);
        }
        let player = game.players.get_mut(ARABIA).unwrap();
        player.capital = Some(cities[0]);
        player.cities = cities.clone();
        assert_eq!(stock_prophet_destination(&game, ARABIA), Some(sites[3]));
        game.cities.get_mut(cities[4]).unwrap().population = 9;
        assert_eq!(stock_prophet_destination(&game, ARABIA), Some(sites[4]));
        let mut no_holy_sites = game.clone();
        for city in cities.into_iter().skip(3) {
            no_holy_sites
                .cities
                .get_mut(city)
                .unwrap()
                .districts
                .clear();
        }
        assert_eq!(
            stock_prophet_destination(&no_holy_sites, ARABIA),
            Some(sites[0])
        );

        let class = Class::Prophet;
        let candidate = active_race_candidate_id(&game, class).unwrap();
        let cost = stock_shared_cost(&game, candidate);
        crate::culture::earn_person_points(&rules, &mut game, ARABIA, class, cost);
        let command = Command::Recruit {
            class,
            payment: Payment::Points,
        };
        let origin = sites[4];
        crate::lifecycle::insert_unit(
            &mut game,
            Unit {
                owner: ARABIA,
                kind: "builder".into(),
                plot: origin,
                hp: 100,
                ..Unit::default()
            },
        );
        let mut occupied = game.clone();
        crate::lifecycle::insert_unit(
            &mut occupied,
            Unit {
                owner: RIVAL,
                kind: "builder".into(),
                plot: origin,
                hp: 100,
                ..Unit::default()
            },
        );

        let mut impassable = occupied.clone();
        impassable.board.get_mut(origin).unwrap().terrain = Terrain::Mountain;
        for (game, expected) in [
            (&mut game, Some(origin)),
            (&mut occupied, Some(origin)),
            (&mut impassable, None),
        ] {
            assert_eq!(
                Decisions::new(&rules, game, ARABIA, true)
                    .unwrap()
                    .availability(&command),
                Some(crate::action_space::Availability::Known),
            );
            prepare_recruitment(&rules, game, ARABIA, class, &Payment::Points)
                .unwrap()
                .apply(&rules, game);
            assert_eq!(person_position(game, 0).map(|(plot, _)| plot), expected);
            assert_eq!(
                game.players.get(ARABIA).unwrap().great_people_points[class.key()],
                0
            );
            assert!(pending(game).is_empty());
        }
    }

    #[test]
    fn failed_placement_still_archives_a_successfully_allocated_prophet() {
        let rules = Arc::new(Ruleset::stock());
        let mut game = game(&rules, StartEra::Ancient);
        let class = Class::Prophet;
        let current = active_race_candidate(&game, class).unwrap();
        let past = prophet_definitions().find(|d| d.id != current.id).unwrap();
        game.systems.culture.skipped.insert(past.id.clone());
        let start = game.systems.culture.people_effects.starting_plots[&ARABIA];
        game.board.get_mut(start).unwrap().owner = Some(RIVAL);
        game.players
            .get_mut(RIVAL)
            .unwrap()
            .civics
            .insert("early_empire".into());
        let rng = game.rng.gameplay.clone();

        check_last_prophet(&rules, &mut game);

        assert!(pending(&game).is_empty());
        assert!(game.systems.culture.claimed.contains(&current.id));
        assert_eq!(
            game.systems.culture.people[0].location,
            PersonLocation::Unplaced
        );
        assert!(person_position(&game, 0).is_none());
        assert!(active_race_candidate(&game, class).is_none());
        assert_eq!(game.rng.gameplay, rng);
    }

    #[test]
    fn an_ocean_start_embarks_an_awarded_prophet_with_shipbuilding() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, StartEra::Ancient);
        let start = game.systems.culture.people_effects.starting_plots[&ARABIA];
        let player = game.players.get_mut(ARABIA).unwrap();
        player.technologies.insert("shipbuilding".into());
        assert!(!player.technologies.contains("cartography"));
        game.board.get_mut(start).unwrap().terrain = Terrain::Ocean;
        game.systems
            .culture
            .people_effects
            .races
            .remove(&Class::Prophet);

        check_last_prophet(&rules, &mut game);

        assert!(pending(&game).is_empty());
        let prophet = &game.systems.culture.people[0];
        assert_eq!(prophet.position(&game).unwrap().0, start);
        assert!(prophet.embarked(&game));
    }
}
