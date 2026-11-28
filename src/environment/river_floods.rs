//! Damage settlement for scheduled stock river floods.
use super::*;
use crate::model::CivilizationKind;
#[cfg(test)]
use crate::model::PlayerCivilization;

pub(super) fn apply_scheduled_river_flood(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
    affected: &[PlotId],
    protection: (bool, bool),
) {
    use disaster_damage::{Damage::*, Settlement, severe_land_damage};
    let (rows, minimum_hp): (&[_], i32) = match occurrence.severity {
        1 => (&[(PillageImprovement, 100), (PillageBuilding, 100)], 0),
        2 => (const { &severe_land_damage(50, 15) }, 30),
        3 => (const { &severe_land_damage(80, 25) }, 50),
        _ => unreachable!("scheduled flood without an effect table"),
    };
    let damage_order: Vec<_> = occurrence
        .river
        .and_then(|river| game.board.river_floodplains(river))
        .unwrap_or(affected)
        .iter()
        .copied()
        .filter(|plot| affected.binary_search(plot).is_ok())
        .collect();
    let is_protected = |game: &Game| {
        let (dam, bath) = occurrence
            .river
            .map_or(protection, |river| river_flood_protection_for(game, river));
        dam || bath
            && game
                .world
                .operational_wonder(WonderKind::GreatBath)
                .is_some()
    };
    let mut settlement = Settlement::new(DisasterKind::Flood);
    for &(effect, chance) in rows {
        if is_protected(game) {
            continue;
        }
        for &plot in &damage_order {
            let egypt = game
                .board
                .get(plot)
                .and_then(|tile| tile.owner)
                .and_then(|owner| game.players.get(owner))
                .is_some_and(|player| {
                    player.alive
                        && player.kind == PlayerKind::Major
                        && player.major_civilization() == Some(CivilizationKind::Egypt)
                });
            if !egypt {
                settlement.apply_damage(rules, game, plot, effect, chance, minimum_hp);
            }
        }
    }
    settlement.open_aid(game);
    settlement.finish(rules, game);
    let climate_phase = game.systems.environment.climate_phase;
    let protected = is_protected(game);
    for &plot in affected {
        let hazard = game.systems.environment.hazards.entry(plot).or_default();
        apply_river_flood_fertility(hazard, climate_phase, occurrence.severity, protected);
    }
}

pub(super) fn apply_river_flood_fertility(
    hazard: &mut HazardMetadata,
    climate_phase: u8,
    severity: u32,
    protected: bool,
) {
    hazard.river_floods = hazard.river_floods.saturating_add(1);
    if climate_phase < 4 {
        let food = if protected { 50 } else { 100 };
        let production = if severity >= 2 { food } else { 0 };
        credit_desertifiable_fertility(hazard, food, production);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        rng::Rng,
        setup::{GameConfig, new_game},
    };

    const RIVER: RiverId = RiverId(7);
    const FLOODPLAINS: [PlotId; 3] = [PlotId(2), PlotId(0), PlotId(1)];

    fn fixture(rules: &Ruleset, seed: u64) -> Game {
        let mut game = new_game(
            rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(4, 1, false, Plot::default());
        assert!(game.board.register_river(RIVER));
        assert!(game.board.set_river_floodplains(RIVER, FLOODPLAINS));
        for plot in FLOODPLAINS {
            game.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
        }
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
        }
        game.systems.environment.hazards.clear();
        game.rng.gameplay = Rng::stock_gameplay(seed);
        game
    }

    fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: UnitKind, hp: i32) -> UnitId {
        let id = game.units.insert(Unit {
            owner,
            kind,
            plot,
            hp,
            ..Unit::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    }

    fn schedule(rules: &Ruleset, game: &mut Game, severity: u32) {
        apply_scheduled_disaster(
            rules,
            game,
            DisasterOccurrence {
                kind: DisasterKind::Flood,
                epicenter: FLOODPLAINS[0],
                severity,
                river: Some(RIVER),
            },
        );
    }

    #[test]
    fn major_flood_resolves_civilians_then_live_land_units_in_river_order() {
        let rules = Ruleset::stock();
        for (has_lost_city, rng_state, last_scout_hp) in
            [(false, 3_485_954_550, 59), (true, 445_279_889, 67)]
        {
            let mut game = fixture(&rules, 4);
            let owner = game.active_player;
            let visitor = game.players.ids().find(|&id| id != owner).unwrap();
            if has_lost_city {
                game.players.get_mut(owner).unwrap().free_city_slots.push(0);
            }
            let [first, middle, last] = FLOODPLAINS;
            let settler = add_unit(&mut game, owner, middle, UnitKind::Settler, 100);
            let escort = add_unit(&mut game, owner, middle, UnitKind::Warrior, 100);
            let first_scout = add_unit(&mut game, visitor, first, UnitKind::Scout, 1);
            let last_scout = add_unit(&mut game, visitor, last, UnitKind::Scout, 100);
            let unrelated = add_unit(&mut game, visitor, PlotId(3), UnitKind::Warrior, 0);

            schedule(&rules, &mut game, 2);

            // Only a surviving escort consumes a land damage roll between the scouts.
            assert_eq!(game.rng.gameplay.state, rng_state);
            assert_eq!(game.players.get(owner).unwrap().alive, !has_lost_city);
            assert_eq!(game.units.get(last_scout).unwrap().hp, last_scout_hp);
            assert!(game.units.contains(unrelated));
            let is_held = |owner, id, hp| {
                game.units
                    .units_for_owner_in_slot_order_including_held(owner)
                    .any(|(held, unit, facts)| held == id && unit.hp == hp && facts.is_some())
            };
            assert!(!game.units.contains(settler));
            assert!(is_held(owner, settler, 100));
            assert!(!game.units.contains(first_scout));
            assert!(is_held(visitor, first_scout, 0));
            if has_lost_city {
                assert!(!game.units.contains(escort));
                assert!(is_held(owner, escort, 100));
            } else {
                assert_eq!(game.units.get(escort).unwrap().hp, 62);
            }
            assert_eq!(river_flood_count(&game, RIVER), 1);
            assert!(game.systems.congress.opportunities.is_empty());
        }
    }

    #[test]
    fn moderate_flood_rolls_only_unprotected_structure_rows_and_dam_preserves_fertility() {
        let rules = Ruleset::stock();
        let mut game = fixture(&rules, 1);
        let owner = game.active_player;
        let [egyptian_plot, dam_plot, unit_plot] = FLOODPLAINS;
        game.players.get_mut(owner).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::Egypt));
        game.board.get_mut(egyptian_plot).unwrap().owner = Some(owner);
        let builder = add_unit(&mut game, owner, unit_plot, UnitKind::Builder, 100);
        let guard = add_unit(&mut game, owner, unit_plot, UnitKind::Warrior, 100);
        let mut expected_rng = game.rng.clone();
        for _ in 0..4 {
            expected_rng.gameplay.native_below(100);
        }

        schedule(&rules, &mut game, 1);

        assert_eq!(game.rng, expected_rng);
        for unit in [builder, guard] {
            assert_eq!(game.units.get(unit).unwrap().hp, 100);
        }
        let dam = game.districts.insert(District {
            kind: DistrictKind::Dam,
            plot: dam_plot,
            ..Default::default()
        });
        game.board.get_mut(dam_plot).unwrap().district = Some(dam);

        schedule(&rules, &mut game, 3);

        assert_eq!(game.rng, expected_rng);
        assert_eq!(river_flood_count(&game, RIVER), 2);
        for unit in [builder, guard] {
            assert_eq!(game.units.get(unit).unwrap().hp, 100);
        }
        let fertility = game.systems.environment.hazards[&unit_plot].fertility;
        assert_eq!((fertility.food, fertility.production), (150, 50));
    }
}
