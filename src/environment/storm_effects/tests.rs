use super::*;
use crate::diplomacy::{GovernorKind, Promotion};
use crate::model::BuildingKind;
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::LeaderKind;
use crate::model::PlayerCivilization;
use crate::{
    hex::Board,
    model::{City, Feature, Governor, Improvement, Plot, StandingOrder, Terrain},
    setup::{GameConfig, new_game},
    yields::Yields,
};

const CENTER: PlotId = PlotId(0);
const OUTLYING: PlotId = PlotId(1);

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
    game.board = Board::new(2, 1, false, Plot::default());
    game.systems.environment.hazards.clear();
    game.units = Default::default();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
        p.leader = Some(LeaderKind::TeddyRoosevelt);
    }
    game.rng.gameplay = Rng::stock_gameplay(seed);
    game
}

fn add_city(game: &mut Game, owner: PlayerId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        plot: CENTER,
        territory: [CENTER, OUTLYING].into(),
        population: 3,
        food: crate::city_economy::FoodBank::from_hundredths(200),
        hp: 200,
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    for plot in [CENTER, OUTLYING] {
        game.board.get_mut(plot).unwrap().owner = Some(owner);
    }
    game.board.get_mut(CENTER).unwrap().city = Some(city);
    city
}

fn set_improvement(game: &mut Game, kind: ImprovementKind) {
    game.board.get_mut(OUTLYING).unwrap().improvement = Some(Improvement {
        kind,
        pillaged: false,
    });
}

fn set_district(
    game: &mut Game,
    city: CityId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        kind,
        plot: OUTLYING,
        buildings: buildings.iter().copied().collect(),
        ..District::default()
    });
    game.board.get_mut(OUTLYING).unwrap().district = Some(id);
    game.cities.get_mut(city).unwrap().districts.push(id);
    id
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: UnitKind, embarked: bool) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot: OUTLYING,
        hp: 100,
        embarked,
        standing_order: StandingOrder::MoveTo {
            destination: CENTER,
            allow_attack: false,
        },
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn apply_at(
    rules: &Ruleset,
    game: &mut Game,
    kind: DisasterKind,
    severity: u32,
    strength: StormStrength,
    footprint: &[PlotId],
) {
    apply(
        rules,
        game,
        DisasterOccurrence::new(kind, footprint[0], severity),
        footprint,
        strength,
    );
}

#[test]
fn empty_and_impassable_plots_still_consume_every_damage_row() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 0);
    game.board.get_mut(CENTER).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(OUTLYING).unwrap().terrain = Terrain::Ocean;
    apply_at(
        &rules,
        &mut game,
        DisasterKind::Blizzard,
        3,
        StormStrength::Full,
        &[CENTER, OUTLYING],
    );
    let mut expected = Rng::stock_gameplay(0);
    for _ in 0..16 {
        expected.native_below(100);
    }
    assert_eq!(game.rng.gameplay, expected);
    assert!(game.systems.environment.hazards.is_empty());
}

#[test]
fn embarked_land_and_immune_units_roll_before_the_naval_row_and_wake() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 0);
    let russian = game.active_player;
    game.players.get_mut(russian).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Russia));
    let visitor = game.players.ids().find(|&id| id != russian).unwrap();
    game.board.get_mut(OUTLYING).unwrap().terrain = Terrain::Coast;
    let immune = add_unit(&mut game, russian, UnitKind::Warrior, true);
    let land = add_unit(&mut game, visitor, UnitKind::Warrior, true);
    let sea = add_unit(&mut game, visitor, UnitKind::Galley, false);
    let air = add_unit(&mut game, visitor, UnitKind::Fighter, false);

    apply_at(
        &rules,
        &mut game,
        DisasterKind::Blizzard,
        3,
        StormStrength::Full,
        &[OUTLYING],
    );

    // Seven damage rows, two land magnitudes, the naval row, one naval magnitude.
    assert_eq!(game.rng.gameplay.state, 2_951_033_815);
    for (id, hp) in [(immune, 100), (land, 47), (sea, 47)] {
        let unit = game.units.get(id).unwrap();
        assert_eq!(unit.hp, hp);
        assert_eq!(unit.standing_order, StandingOrder::None);
    }
    assert_eq!(game.units.get(immune).unwrap().recovery_eligible, None);
    assert_eq!(game.units.get(land).unwrap().recovery_eligible, Some(false));
    assert!(matches!(
        game.units.get(air).unwrap().standing_order,
        StandingOrder::MoveTo { .. }
    ));
}

#[test]
fn land_damage_rolls_follow_plot_reentry_order_after_reload() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 0);
    let owner = game.active_player;
    let returning = add_unit(&mut game, owner, UnitKind::Warrior, false);
    let resident = add_unit(&mut game, owner, UnitKind::BatteringRam, false);
    assert!(returning < resident);
    for plot in [CENTER, OUTLYING] {
        crate::tactics::place_moving_unit(
            &mut game,
            returning,
            plot,
            crate::MovementPoints::ZERO,
            false,
        );
    }
    let mut game: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();

    apply_at(
        &rules,
        &mut game,
        DisasterKind::Blizzard,
        3,
        StormStrength::Full,
        &[OUTLYING],
    );

    // Seed 0 rolls 56 damage for the resident and 53 for the returning unit.
    assert_eq!(game.units.get(resident).unwrap().hp, 44);
    assert_eq!(game.units.get(returning).unwrap().hp, 47);
    assert_eq!(game.rng.gameplay.state, 2_951_033_815);
}

#[test]
fn hurricane_uses_hojo_wartime_territory_and_the_larger_naval_magnitude() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 3);
    let hojo = game.active_player;
    game.players.get_mut(hojo).unwrap().leader = Some(LeaderKind::HojoTokimune);
    let visitor = game.players.ids().find(|&id| id != hojo).unwrap();
    game.diplomacy.relation_mut(hojo, visitor).at_war = true;
    game.board.get_mut(OUTLYING).unwrap().owner = Some(hojo);
    let land = add_unit(&mut game, visitor, UnitKind::Warrior, false);
    let sea = add_unit(&mut game, visitor, UnitKind::AircraftCarrier, false);
    let fighter = add_unit(&mut game, visitor, UnitKind::Fighter, false);
    crate::tactics::place_moving_unit(
        &mut game,
        fighter,
        CENTER,
        crate::MovementPoints::ZERO,
        false,
    );
    game.systems.air.aircraft.insert(
        fighter,
        crate::air::Aircraft {
            base: crate::air::Base::Carrier(sea),
            patrol: Some(CENTER),
        },
    );
    let civilian = add_unit(&mut game, hojo, UnitKind::Builder, false);

    // Seed 3 misses the civilian row, deals 44 Land and 78 Naval,
    // and then misses both fertility rows.
    apply_at(
        &rules,
        &mut game,
        DisasterKind::Hurricane,
        3,
        StormStrength::Full,
        &[OUTLYING],
    );
    assert_eq!(game.rng.gameplay.state, 3_259_389_271);
    assert_eq!(game.units.get(land).unwrap().hp, 12);
    assert!(!game.units.contains(sea));
    assert!(!game.units.contains(fighter));
    assert!(!game.systems.air.aircraft.contains_key(&fighter));
    let held: Vec<_> = game
        .units
        .units_for_owner_in_slot_order_including_held(visitor)
        .filter_map(|(id, unit, facts)| facts.is_some().then_some((id, unit.hp)))
        .collect();
    assert_eq!(held, [(sea, 0), (fighter, 100)]);
    assert!(game.units.contains(civilian));
    assert!(game.systems.congress.opportunities.is_empty());
}

#[test]
fn outlying_population_and_civilian_losses_happen_without_a_city_center_hit() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 50);
    let owner = game.active_player;
    let city = add_city(&mut game, owner);
    let victim = add_unit(&mut game, owner, UnitKind::Settler, false);
    let russian = game.players.ids().find(|&id| id != owner).unwrap();
    game.players.get_mut(russian).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Russia));
    let immune = add_unit(&mut game, russian, UnitKind::Settler, false);
    let protected: Vec<_> = [
        UnitKind::Archaeologist,
        UnitKind::Naturalist,
        UnitKind::RockBand,
        UnitKind::GreatProphet,
        UnitKind::Trader,
        UnitKind::Spy,
        UnitKind::Missionary,
    ]
    .into_iter()
    .map(|key| add_unit(&mut game, owner, key, false))
    .collect();

    apply_at(
        &rules,
        &mut game,
        DisasterKind::Blizzard,
        3,
        StormStrength::Full,
        &[OUTLYING],
    );

    assert_eq!(game.rng.gameplay.state, 3_459_358_203);
    let city = game.cities.get(city).unwrap();
    assert_eq!(
        (city.population, city.food.raw_q8(), city.hp),
        (2, 512, 200)
    );
    assert!(!game.players.get(owner).unwrap().units.contains(&victim));
    assert!(!game.units.contains(victim));
    assert!(
        game.units
            .units_for_owner_in_slot_order_including_held(owner)
            .any(|(id, unit, facts)| id == victim && unit.hp == 100 && facts.is_some())
    );
    assert!(game.units.contains(immune));
    assert!(protected.into_iter().all(|id| game.units.contains(id)));
}

#[test]
fn civilian_deaths_preserve_the_collected_count_after_owner_defeat() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 0);
    let owner = game.active_player;
    let visitor = game.players.ids().find(|&id| id != owner).unwrap();
    // Losing its last city already put this owner on the city-based defeat check.
    game.players.get_mut(owner).unwrap().free_city_slots.push(0);
    let settler = add_unit(&mut game, owner, UnitKind::Settler, false);
    let visitor_builder = add_unit(&mut game, visitor, UnitKind::Builder, false);
    let builder = add_unit(&mut game, owner, UnitKind::Builder, false);
    let warrior = add_unit(&mut game, owner, UnitKind::Warrior, false);
    let survivor = add_unit(&mut game, visitor, UnitKind::Scout, false);
    let site = DisasterPlot::new(&game, OUTLYING);
    let mut civilian_deaths = Vec::new();

    site.kill_civilians(&rules, &mut game, DisasterKind::Volcano, |owner| {
        civilian_deaths.push(owner);
    });

    assert!(!game.players.get(owner).unwrap().alive);
    assert_eq!(civilian_deaths, [owner, visitor, owner]);
    assert!(!game.units.contains(visitor_builder));
    assert_eq!(game.units.ids_at_plot_in_entry_order(OUTLYING), [survivor]);
    let held: Vec<_> = game
        .units
        .units_for_owner_in_slot_order_including_held(owner)
        .filter_map(|(id, _, facts)| facts.is_some().then_some(id))
        .collect();
    assert_eq!(held, [settler, builder, warrior]);
}

#[test]
fn storm_aid_requires_four_direct_civilian_deaths_without_property_damage() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 50);
    let owner = game.active_player;
    let reserve = add_unit(&mut game, owner, UnitKind::Warrior, false);
    game.units.get_mut(reserve).unwrap().plot = CENTER;
    for _ in 0..3 {
        add_unit(&mut game, owner, UnitKind::Builder, false);
    }
    let mut four_casualties = game.clone();
    add_unit(&mut four_casualties, owner, UnitKind::Builder, false);

    for state in [&mut game, &mut four_casualties] {
        apply_at(
            &rules,
            state,
            DisasterKind::Blizzard,
            3,
            StormStrength::Full,
            &[OUTLYING],
        );
        assert!(state.players.get(owner).unwrap().alive);
        assert_eq!(state.players.get(owner).unwrap().units, [reserve]);
        assert_eq!(state.units.get(reserve).unwrap().hp, 100);
        assert!(state.units.ids_at_plot_in_entry_order(OUTLYING).is_empty());
    }

    assert!(game.systems.congress.opportunities.is_empty());
    assert_eq!(four_casualties.systems.congress.opportunities.len(), 1);
    assert_eq!(
        four_casualties.systems.congress.opportunities[0].kind,
        crate::congress::EmergencyKind::Aid { victim: owner }
    );
}

#[test]
fn hurricane_lowland_overrides_are_unscaled_on_half_strength_passes() {
    let rules = Ruleset::stock();
    for lowland in [None, Some(1), Some(2), Some(3)] {
        let mut game = fixture(&rules, 1);
        let owner = game.active_player;
        let city = add_city(&mut game, owner);
        set_improvement(&mut game, ImprovementKind::Farm);
        let district = set_district(
            &mut game,
            city,
            DistrictKind::Campus,
            &[BuildingKind::Library, BuildingKind::University],
        );
        game.systems
            .environment
            .hazards
            .entry(OUTLYING)
            .or_default()
            .lowland = lowland;

        apply_at(
            &rules,
            &mut game,
            DisasterKind::Hurricane,
            1,
            StormStrength::Half,
            &[OUTLYING],
        );

        let tile = game.board.get(OUTLYING).unwrap();
        assert_eq!(
            tile.improvement.as_ref().unwrap().pillaged,
            lowland.is_some()
        );
        let district = game.districts.get(district).unwrap();
        assert_eq!(district.pillaged, lowland.is_some());
        for key in [BuildingKind::Library, BuildingKind::University] {
            assert_eq!(district.buildings.is_unpillaged(key), lowland.is_none());
        }
        assert_eq!(game.rng.gameplay.state, 2_516_284_547);
    }
}

#[test]
fn building_row_selects_one_by_cost_and_preserves_protected_worship() {
    let mut rules = Ruleset::stock();
    rules
        .buildings
        .get_mut(BuildingKind::DarEMehr)
        .unwrap()
        .cost = 1_000_000;
    let mut game = fixture(&rules, 8);
    let owner = game.active_player;
    let city = add_city(&mut game, owner);
    let campus = set_district(
        &mut game,
        city,
        DistrictKind::Campus,
        &[BuildingKind::Library, BuildingKind::University],
    );
    let mut protected = game.clone();
    let district = protected.districts.get_mut(campus).unwrap();
    district.kind = DistrictKind::HolySite;
    district.buildings = [BuildingKind::Shrine, BuildingKind::DarEMehr]
        .into_iter()
        .collect();

    for copy in [&mut game, &mut protected] {
        apply_at(
            &rules,
            copy,
            DisasterKind::Blizzard,
            1,
            StormStrength::Full,
            &[OUTLYING],
        );
        assert_eq!(copy.rng.gameplay.state, 1_790_236_893);
        assert!(!copy.districts.get(campus).unwrap().pillaged);
    }
    let district = game.districts.get(campus).unwrap();
    assert!(district.buildings.is_unpillaged(BuildingKind::Library));
    assert!(!district.buildings.is_unpillaged(BuildingKind::University));
    let district = protected.districts.get(campus).unwrap();
    assert!(district.buildings.is_unpillaged(BuildingKind::DarEMehr));
    assert!(district.buildings.is_unpillaged(BuildingKind::Shrine));
}

#[test]
fn defensible_district_skips_single_building_damage_but_allows_district_damage() {
    let rules = Ruleset::stock();
    let mut game = fixture(&rules, 8);
    let owner = game.active_player;
    let city = add_city(&mut game, owner);
    let encampment = set_district(
        &mut game,
        city,
        DistrictKind::Encampment,
        &[BuildingKind::Barracks, BuildingKind::Armory],
    );
    let mut lowland = game.clone();
    lowland
        .systems
        .environment
        .hazards
        .entry(OUTLYING)
        .or_default()
        .lowland = Some(1);
    for (copy, district_hit) in [(&mut game, false), (&mut lowland, true)] {
        apply_at(
            &rules,
            copy,
            DisasterKind::Hurricane,
            1,
            StormStrength::Full,
            &[OUTLYING],
        );
        let district = copy.districts.get(encampment).unwrap();
        assert!(district.fortification.is_none());
        assert_eq!(district.pillaged, district_hit);
        for building in [BuildingKind::Barracks, BuildingKind::Armory] {
            assert_eq!(district.buildings.is_unpillaged(building), !district_hit);
        }
    }
}

#[test]
fn improvement_destruction_respects_ownership_liang_and_impassable_resistance() {
    let rules = Ruleset::stock();
    for (key, owned, protected, terrain, expected) in [
        (
            ImprovementKind::Farm,
            false,
            false,
            Terrain::Grassland,
            Some(false),
        ),
        (
            ImprovementKind::Farm,
            true,
            true,
            Terrain::Grassland,
            Some(false),
        ),
        (ImprovementKind::Farm, true, false, Terrain::Grassland, None),
        (
            ImprovementKind::GreatWall,
            true,
            false,
            Terrain::Grassland,
            Some(true),
        ),
        (
            ImprovementKind::SkiResort,
            true,
            false,
            Terrain::Mountain,
            Some(false),
        ),
        (
            ImprovementKind::MountainTunnel,
            true,
            false,
            Terrain::Mountain,
            Some(false),
        ),
        (
            ImprovementKind::QhapaqNan,
            true,
            false,
            Terrain::Mountain,
            Some(false),
        ),
    ] {
        let mut game = fixture(&rules, 8);
        let owner = game.active_player;
        if owned {
            let city = add_city(&mut game, owner);
            if protected {
                game.players
                    .get_mut(owner)
                    .unwrap()
                    .governors
                    .push(Governor {
                        city: Some(city),
                        promotions: [Promotion::ReinforcedMaterials].into(),
                        ..Governor::new(GovernorKind::Liang)
                    });
            }
        }
        let tile = game.board.get_mut(OUTLYING).unwrap();
        tile.terrain = terrain;
        tile.road = crate::RouteTier::Classical;
        set_improvement(&mut game, key);
        apply_at(
            &rules,
            &mut game,
            DisasterKind::Blizzard,
            1,
            StormStrength::Full,
            &[OUTLYING],
        );
        let tile = game.board.get(OUTLYING).unwrap();
        assert_eq!(
            tile.improvement.as_ref().map(|i| i.pillaged),
            expected,
            "{key}"
        );
        assert_eq!(tile.operational_route(), crate::RouteTier::Classical);
    }
}

#[test]
fn fertility_is_uncapped_per_yield_and_phase_four_spends_no_fertility_rolls() {
    let rules = Ruleset::stock();
    for (phase, strength, food) in [
        (0, StormStrength::Full, 600),
        (0, StormStrength::Half, 500),
        (4, StormStrength::Full, 500),
    ] {
        let mut game = fixture(&rules, 7);
        game.systems.environment.climate_phase = phase;
        let h = game
            .systems
            .environment
            .hazards
            .entry(OUTLYING)
            .or_default();
        h.fertility.food = 500;
        h.desertifiable_fertility.food = 500;
        apply_at(
            &rules,
            &mut game,
            DisasterKind::Sandstorm,
            3,
            strength,
            &[OUTLYING],
        );
        assert_eq!(
            game.rng.gameplay.state,
            if phase == 4 {
                2_083_449_087
            } else {
                2_862_681_365
            }
        );
        let h = &game.systems.environment.hazards[&OUTLYING];
        assert_eq!(h.fertility.food, food);
        assert_eq!(h.desertifiable_fertility.food, food);
    }
}

#[test]
fn desertification_rolls_each_positive_whole_extra_in_yield_order() {
    let rules = Ruleset::stock();
    for phase in [5, 6, 7] {
        for strength in [StormStrength::Full, StormStrength::Half] {
            let mut game = fixture(&rules, 4);
            game.board.get_mut(CENTER).unwrap().terrain = Terrain::Ocean;
            game.board.get_mut(CENTER).unwrap().feature = Some(Feature::Ice);
            game.systems.environment.climate_phase = phase;
            let original = Yields {
                food: 2_000,
                production: 800,
                gold: 400,
                science: 99,
                culture: 900,
                faith: 700,
            };
            for plot in [CENTER, OUTLYING] {
                let h = game.systems.environment.hazards.entry(plot).or_default();
                h.fertility = original;
                h.desertifiable_fertility.food = 500;
            }
            apply_at(
                &rules,
                &mut game,
                DisasterKind::Tornado,
                1,
                strength,
                &[CENTER, OUTLYING],
            );
            let expected = match phase {
                5 => [1700, 700, 300, 800, 600],
                6 => [1400, 600, 200, 600, 500],
                7 => [1100, 500, 200, 500, 400],
                _ => unreachable!(),
            };
            let h = &game.systems.environment.hazards[&OUTLYING];
            let f = h.fertility;
            assert_eq!([f.food, f.production, f.gold, f.culture, f.faith], expected);
            assert_eq!(f.science, 99);
            assert_eq!(
                h.desertifiable_fertility.food,
                (500 - (2000 - f.food)).max(0)
            );
            assert_eq!(
                game.systems.environment.hazards[&CENTER].fertility,
                original
            );
            assert_eq!(game.rng.gameplay.state, 3_416_095_521);
        }
    }
}
