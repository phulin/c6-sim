//! Public-description coverage for this independent approximate simulator.
use c6_sim::tactics::PromotionId;
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    diplomacy::{Alliance, AllianceKind},
    engine::{Command, Simulator},
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    model::{
        Diplomacy, District, Improvement, Player, PlayerKind, Production, Terrain, Unit,
        UnitActivity,
    },
    modifier::{Operation, RecipientCondition, Value},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::heal_bonus,
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);

fn fixture() -> (Simulator, CityId, DistrictId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for owner in [OWNER, OTHER, PlayerId(2)] {
        sim.game.active_player = owner;
        let settler = sim
            .game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.execute(
            owner,
            Command::FoundCity {
                settler,
                name: format!("City {}", owner.0),
            },
        )
        .unwrap();
        let city = sim.game.players.get(owner).unwrap().cities[0];
        sim.execute(
            owner,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        player.units.clear();
        player.gold.set_cents(100_000);
        player.resources.insert(ResourceKind::Iron, 100);
        player.resources.insert(ResourceKind::Horses, 100);
    }
    sim.game.units = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.systems.geography = Default::default();
    sim.game.turn = 2;
    sim.game.active_player = OWNER;
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    for plot in &neighbors {
        let tile = sim.game.board.get_mut(*plot).unwrap();
        tile.owner = Some(OWNER);
        tile.terrain = Terrain::Grassland;
        vegetation_fixture::clear_feature(tile);
        tile.resource = None;
        tile.hills = false;
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(*plot);
    }
    let district = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Cothon,
        plot: neighbors[0],
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(neighbors[0]).unwrap().district = Some(district);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, city, district, neighbors[1])
}

fn unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId, hp: i32) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    let movement = query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement;
    sim.game.units.get_mut(id).unwrap().movement = movement;
    id
}

fn activate(sim: &mut Simulator, owner: PlayerId) {
    // Exercise recovery through the real end-turn / next-activation boundary.
    loop {
        let actor = sim.game.active_player;
        sim.execute(actor, Command::EndTurn).unwrap();
        if sim.game.active_player == owner {
            break;
        }
    }
}

#[test]
fn idle_skip_and_fortify_recover_and_fortify_accumulates_on_issue_and_deactivation() {
    for fortify in [false, true] {
        let (mut sim, _, _, plot) = fixture();
        let id = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let cmd = if fortify {
            Command::FortifyUnit { unit: id }
        } else {
            Command::SkipUnit { unit: id }
        };
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&cmd)
        );
        sim.execute(OWNER, cmd).unwrap();
        assert_eq!(
            sim.game.units.get(id).unwrap().activity,
            c6_sim::model::UnitActivity::Idle
        );
        assert_eq!(
            sim.game.units.get(id).unwrap().fortified_turns,
            u8::from(fortify)
        );
        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(id).unwrap().hp, 55);
        assert_eq!(
            sim.game.units.get(id).unwrap().fortified_turns,
            2 * u8::from(fortify)
        );
        let skip = Command::SkipUnit { unit: id };
        if fortify {
            assert!(sim.validate(OWNER, &skip).is_err());
        } else {
            sim.execute(OWNER, skip).unwrap();
        }
        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(id).unwrap().hp, 70);
        assert_eq!(
            sim.game.units.get(id).unwrap().fortified_turns,
            2 * u8::from(fortify)
        );
    }
}

#[test]
fn all_owners_heal_at_round_close_and_refresh_movement_on_their_activation() {
    let (mut sim, _, _, first_plot) = fixture();
    sim.game.turn = 1;
    let last = PlayerId(2);
    let other_plot = sim.game.board.neighbors(first_plot)[0];
    let last_plot = sim.game.board.neighbors(first_plot)[1];
    for (owner, plot) in [(OWNER, first_plot), (OTHER, other_plot), (last, last_plot)] {
        sim.game.board.get_mut(plot).unwrap().owner = Some(owner);
    }
    let first = unit(&mut sim, OWNER, UnitKind::Warrior, first_plot, 40);
    let other = unit(&mut sim, OTHER, UnitKind::Warrior, other_plot, 40);
    let last_unit = unit(&mut sim, last, UnitKind::Warrior, last_plot, 40);

    for (owner, id) in [(OWNER, first), (OTHER, other), (last, last_unit)] {
        assert_eq!(sim.game.active_player, owner);
        assert_eq!(sim.game.units.get(id).unwrap().hp, 40);
        sim.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::ZERO;
        sim.execute(owner, Command::EndTurn).unwrap();
    }
    let free_cities = sim
        .game
        .players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    assert_eq!(sim.game.turn, 1);
    for id in [first, other, last_unit] {
        assert_eq!(sim.game.units.get(id).unwrap().hp, 40);
    }
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, 2);
    assert_eq!(sim.game.active_player, OWNER);
    for id in [first, other, last_unit] {
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.hp, 55);
        assert_eq!(unit.movement.is_empty(), id != first);
    }

    sim.execute(OWNER, Command::EndTurn).unwrap();
    let unit = sim.game.units.get(other).unwrap();
    assert_eq!(unit.hp, 55);
    assert!(!unit.movement.is_empty());
    assert!(sim.game.units.get(last_unit).unwrap().movement.is_empty());
}

#[test]
fn barbarians_skip_round_recovery_even_with_stored_eligibility() {
    let (mut sim, _, _, plot) = fixture();
    let barbarian = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let barbarian_plot = sim.game.board.neighbors(plot)[0];
    sim.game.board.get_mut(barbarian_plot).unwrap().owner = None;
    let warrior = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    let barbarian_warrior = unit(&mut sim, barbarian, UnitKind::Warrior, barbarian_plot, 40);
    for id in [warrior, barbarian_warrior] {
        sim.game.units.get_mut(id).unwrap().recovery_eligible = Some(true);
    }
    sim.game.active_player = barbarian;

    sim.execute(barbarian, Command::EndTurn).unwrap();

    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(sim.game.units.get(warrior).unwrap().hp, 55);
    assert_eq!(sim.game.units.get(barbarian_warrior).unwrap().hp, 40);
}

#[test]
fn civilian_capture_requires_entry_and_spends_recovery_eligibility() {
    for advances in [true, false] {
        let (mut sim, _, _, from) = fixture();
        let target_plot = if advances {
            sim.game
                .board
                .neighbors(from)
                .into_iter()
                .find(|&plot| {
                    let tile = sim.game.board.get(plot).unwrap();
                    tile.owner == Some(OWNER) && tile.city.is_none() && tile.district.is_none()
                })
                .unwrap()
        } else {
            from
        };
        let captor = unit(&mut sim, OWNER, UnitKind::Warrior, from, 40);
        let target = unit(&mut sim, OTHER, UnitKind::Builder, target_plot, 100);
        sim.game.units.get_mut(captor).unwrap().recovery_eligible = Some(true);
        sim.game.diplomacy.relation_mut(OWNER, OTHER).at_war = true;
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let capture = Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::CaptureCivilian {
                unit: captor,
                target,
            },
        ));
        assert_eq!(
            sim.player_view().unwrap().allows(&capture).unwrap(),
            advances
        );
        assert_eq!(sim.execute(OWNER, capture).is_ok(), advances);

        let warrior = sim.game.units.get(captor).unwrap();
        assert_eq!(warrior.plot, target_plot);
        assert_eq!(warrior.recovery_eligible, Some(!advances));
        activate(&mut sim, OWNER);
        assert_eq!(
            sim.game.units.get(captor).unwrap().hp,
            if advances { 40 } else { 55 }
        );
    }
}

#[test]
fn stationary_pillage_and_promotion_preserve_recovery_eligibility() {
    let (mut sim, city, _, plot) = fixture();
    let moved = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&id| {
            let tile = sim.game.board.get(id).unwrap();
            tile.owner == Some(OWNER) && tile.city.is_none() && tile.district.is_none()
        })
        .unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let mut sites = sim.game.board.neighbors(center).into_iter().filter(|&id| {
        id != plot && id != moved && sim.game.board.get(id).unwrap().district.is_none()
    });
    let pillaged = sites.next().unwrap();
    let promoted = sites.next().unwrap();
    let raider = unit(&mut sim, OWNER, UnitKind::Horseman, pillaged, 60);
    let veteran = unit(&mut sim, OWNER, UnitKind::Warrior, promoted, 10);
    let walker = unit(&mut sim, OWNER, UnitKind::Warrior, moved, 60);
    for id in [raider, veteran, walker] {
        sim.game.units.get_mut(id).unwrap().recovery_eligible = Some(true);
    }
    sim.game.units.get_mut(veteran).unwrap().experience = 100;
    let home = sim.game.cities.get_mut(city).unwrap();
    home.territory.remove(&pillaged);
    let enemy_city = sim.game.players.get(OTHER).unwrap().cities[0];
    sim.game
        .cities
        .get_mut(enemy_city)
        .unwrap()
        .territory
        .insert(pillaged);
    let tile = sim.game.board.get_mut(pillaged).unwrap();
    tile.owner = Some(OTHER);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    for affected_city in [city, enemy_city] {
        c6_sim::city_economy::assign_citizens(&sim.rules, &mut sim.game, affected_city);
    }
    sim.game.diplomacy.relation_mut(OWNER, OTHER).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    use c6_sim::{systems::SystemCommand::Tactics, tactics};
    sim.execute(
        OWNER,
        Command::System(Tactics(tactics::Command::Pillage {
            unit: raider,
            target: tactics::PillageTarget::Improvement,
        })),
    )
    .unwrap();
    sim.execute(OWNER, Command::SkipUnit { unit: raider })
        .unwrap();
    sim.execute(
        OWNER,
        Command::System(Tactics(tactics::Command::Promote {
            unit: veteran,
            promotion: PromotionId::Battlecry,
        })),
    )
    .unwrap();
    sim.execute(
        OWNER,
        Command::MoveUnit {
            unit: walker,
            to: plot,
        },
    )
    .unwrap();
    sim.execute(OWNER, Command::SkipUnit { unit: walker })
        .unwrap();
    for id in [raider, veteran, walker] {
        let state = sim.game.units.get(id).unwrap();
        assert_eq!(state.movement.is_empty(), id == veteran);
        assert_eq!(
            state.activity,
            if id == veteran {
                UnitActivity::Idle
            } else {
                UnitActivity::Active
            }
        );
    }

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(raider).unwrap().hp, 65);
    assert_eq!(sim.game.units.get(veteran).unwrap().hp, 75);
    assert_eq!(sim.game.units.get(walker).unwrap().hp, 60);
}

#[test]
fn healing_support_uses_same_owner_radius_and_strongest_source() {
    let (mut sim, _, _, plot) = fixture();
    let adjacent = sim.game.board.neighbors(plot)[0];
    let two_away = (0..sim.game.board.plots.len() as u32)
        .map(PlotId)
        .find(|&candidate| sim.game.board.distance(plot, candidate) == Some(2))
        .unwrap();
    let recipient = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    let medic = unit(&mut sim, OWNER, UnitKind::Medic, two_away, 40);
    let allied = unit(&mut sim, OTHER, UnitKind::Medic, adjacent, 100);
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(OWNER, OTHER),
        Alliance {
            a: OWNER,
            b: OTHER,
            kind: AllianceKind::Military,
            experience: 0,
            until: sim.game.turn + 5,
            boost_elapsed: 0,
        },
    );
    assert!(c6_sim::diplomacy::alliance(&sim.game, OWNER, OTHER).is_some());
    assert_eq!(heal_bonus(&sim.rules, &sim.game, recipient), 0);
    assert_eq!(heal_bonus(&sim.rules, &sim.game, medic), 20);
    sim.game.systems.diplomacy.alliances.clear();
    assert_eq!(heal_bonus(&sim.rules, &sim.game, recipient), 0);
    let allied_city = sim.game.players.get(OTHER).unwrap().cities[0];
    sim.game.units.get_mut(allied).unwrap().plot = sim.game.cities.get(allied_city).unwrap().plot;
    sim.game.units.get_mut(medic).unwrap().plot = adjacent;
    for kind in [UnitKind::Galley, UnitKind::Fighter, UnitKind::Warrior] {
        sim.game.units.get_mut(recipient).unwrap().kind = kind.into();
        assert_eq!(heal_bonus(&sim.rules, &sim.game, recipient), 20);
    }
    unit(&mut sim, OWNER, UnitKind::SupplyConvoy, plot, 100);
    assert_eq!(heal_bonus(&sim.rules, &sim.game, recipient), 20);
    sim.game.units.get_mut(medic).unwrap().plot = two_away;
    assert_eq!(heal_bonus(&sim.rules, &sim.game, recipient), 20);

    let active = unit(&mut sim, OWNER, UnitKind::Warrior, adjacent, 40);
    sim.game.units.get_mut(active).unwrap().activity = UnitActivity::Active;
    assert_eq!(heal_bonus(&sim.rules, &sim.game, active), 20);
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.units.get(recipient).unwrap().hp, 40);
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(recipient).unwrap().hp, 75);
    assert_eq!(sim.game.units.get(active).unwrap().hp, 40);
}

#[test]
fn healing_support_uses_deserialized_custom_definitions_and_caps_recovery() {
    let (mut sim, _, _, plot) = fixture();
    let adjacent = sim.game.board.neighbors(plot)[0];
    let recipient = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    let medic = unit(&mut sim, OWNER, UnitKind::Medic, adjacent, 40);
    let rules = Arc::make_mut(&mut sim.rules);
    let mut custom = rules.units[UnitKind::Medic]
        .support_modifier
        .clone()
        .unwrap();
    rules
        .units
        .get_mut(UnitKind::Medic)
        .unwrap()
        .support_modifier = None;
    let old_definition = serde_json::to_value(&rules.units[UnitKind::Medic]).unwrap();
    assert!(old_definition.get("support_modifier").is_none());
    rules.units.insert(
        UnitKind::Medic,
        serde_json::from_value(old_definition).unwrap(),
    );
    assert_eq!(heal_bonus(rules, &sim.game, recipient), 0);

    custom.conditions.push(RecipientCondition::OtherUnit);
    custom.operations = vec![Operation::Add(Value::Healing(i32::MAX))];
    rules
        .units
        .get_mut(UnitKind::MilitaryEngineer)
        .unwrap()
        .support_modifier =
        Some(serde_json::from_value(serde_json::to_value(custom).unwrap()).unwrap());
    sim.game.units.get_mut(medic).unwrap().kind = UnitKind::MilitaryEngineer;
    let mut sim = Simulator::new(sim.rules, sim.game).unwrap();
    assert_eq!(heal_bonus(&sim.rules, &sim.game, recipient), i32::MAX);
    assert_eq!(heal_bonus(&sim.rules, &sim.game, medic), 0);
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(recipient).unwrap().hp, 100);
}

#[test]
fn round_recovery_stacks_medics_supply_convoys_and_chaplain() {
    let (mut sim, _, _, plot) = fixture();
    let adjacent = sim.game.board.neighbors(plot)[0];
    let recipient = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 10);
    unit(&mut sim, OWNER, UnitKind::Medic, adjacent, 100);
    unit(&mut sim, OWNER, UnitKind::SupplyConvoy, plot, 100);
    let chaplain = unit(&mut sim, OWNER, UnitKind::Apostle, adjacent, 100);
    let chaplain = sim.game.units.get_mut(chaplain).unwrap();
    chaplain.religious_strength = 110;
    chaplain.promotions.insert_id(PromotionId::Chaplain);
    unit(&mut sim, OTHER, UnitKind::Medic, adjacent, 100);

    activate(&mut sim, OWNER);

    assert_eq!(sim.game.units.get(recipient).unwrap().hp, 85);
}

#[test]
fn naval_round_recovery_stacks_both_promotions_and_neutral_knarr() {
    for (plot_owner, expected) in [(None, 70), (Some(OTHER), 50)] {
        let (mut sim, _, _, plot) = fixture();
        let player = sim.game.players.get_mut(OWNER).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Norway));
        player.leader = Some(LeaderKind::HaraldHardrada);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = plot_owner;
        tile.terrain = Terrain::Coast;
        let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 40);
        sim.game
            .units
            .get_mut(ship)
            .unwrap()
            .promotions
            .extend([PromotionId::AuxiliaryShips, PromotionId::SupplyFleet]);

        activate(&mut sim, OWNER);

        assert_eq!(sim.game.units.get(ship).unwrap().hp, expected);
    }
}

#[test]
fn religious_round_recovery_uses_intact_faith_after_site_pillage_and_requires_rest() {
    for (pillaged, expected) in [(false, 49), (true, 46)] {
        let (mut sim, city, site, _) = fixture();
        let rules = Arc::make_mut(&mut sim.rules);
        let holy_site = rules.districts.get_mut(DistrictKind::HolySite).unwrap();
        holy_site.base_yields.faith = 140;
        holy_site.adjacency = c6_sim::yields::Yields::ZERO;
        rules
            .buildings
            .get_mut(c6_sim::model::BuildingKind::Shrine)
            .unwrap()
            .yields
            .faith = 250;
        let district = sim.game.districts.get_mut(site).unwrap();
        district.kind = DistrictKind::HolySite;
        district.buildings = [c6_sim::model::BuildingKind::Shrine].into_iter().collect();
        district.pillaged = pillaged;
        let city = sim.game.cities.get(city).unwrap().plot;
        let apostle = unit(&mut sim, OWNER, UnitKind::Apostle, city, 40);
        let moved = unit(&mut sim, OWNER, UnitKind::Missionary, city, 40);
        for (id, strength) in [(apostle, 110), (moved, 100)] {
            sim.game.units.get_mut(id).unwrap().religious_strength = strength;
        }
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let site = sim.game.districts.get(site).unwrap().plot;
        let to = sim
            .game
            .board
            .neighbors(site)
            .into_iter()
            .find(|&to| {
                to != city
                    && sim
                        .validate(OWNER, &Command::MoveUnit { unit: moved, to })
                        .is_ok()
            })
            .unwrap();
        sim.execute(OWNER, Command::MoveUnit { unit: moved, to })
            .unwrap();

        activate(&mut sim, OWNER);

        assert_eq!(sim.game.units.get(apostle).unwrap().hp, expected);
        assert_eq!(sim.game.units.get(moved).unwrap().hp, 40);
    }
}

#[test]
fn foreign_holy_sites_supply_god_of_healing_and_stack_holy_waters_by_site() {
    let (mut sim, city, _, plot) = fixture();
    let faith = sim.game.world.religions.insert(c6_sim::model::Religion {
        name: "Holy Waters faith".into(),
        founder: OTHER,
        beliefs: [BeliefId::HolyWaters].into(),
        ..Default::default()
    });
    sim.game.players.get_mut(OTHER).unwrap().religion = Some(faith);
    sim.game.players.get_mut(OWNER).unwrap().pantheon = Some(BeliefId::GodOfHealing);
    let sites: Vec<_> = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&candidate| {
            let tile = sim.game.board.get(candidate).unwrap();
            tile.city.is_none() && tile.district.is_none()
        })
        .take(2)
        .collect();
    assert_eq!(sites.len(), 2);
    for (owner, site) in [OTHER, PlayerId(2)].into_iter().zip(sites) {
        let other_city = sim.game.players.get(owner).unwrap().cities[0];
        let district = sim.game.districts.insert(District {
            city: other_city,
            kind: DistrictKind::HolySite,
            plot: site,
            ..Default::default()
        });
        let home = sim.game.cities.get_mut(city).unwrap();
        home.territory.remove(&site);
        home.worked_plots.remove(&site);
        let foreign_city = sim.game.cities.get_mut(other_city).unwrap();
        foreign_city.territory.insert(site);
        foreign_city.districts.push(district);
        let tile = sim.game.board.get_mut(site).unwrap();
        tile.owner = Some(owner);
        tile.district = Some(district);
        c6_sim::religion::force_majority(&mut sim.game, other_city, faith);
    }
    let warrior = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    let apostle = unit(&mut sim, OWNER, UnitKind::Apostle, plot, 40);
    sim.game.units.get_mut(apostle).unwrap().religious_strength = 110;

    activate(&mut sim, OWNER);

    assert_eq!(sim.game.units.get(warrior).unwrap().hp, 85);
    assert_eq!(sim.game.units.get(apostle).unwrap().hp, 60);
}

#[test]
fn embarked_units_skip_the_ordinary_bonus_on_nonfriendly_water() {
    for (owner, expected) in [(None, 40), (Some(OTHER), 40), (Some(OWNER), 75)] {
        let (mut sim, _, _, plot) = fixture();
        let adjacent = sim.game.board.neighbors(plot)[0];
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = owner;
        tile.terrain = Terrain::Coast;
        let warrior = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
        sim.game.units.get_mut(warrior).unwrap().embarked = true;
        unit(&mut sim, OWNER, UnitKind::Medic, adjacent, 100);

        activate(&mut sim, OWNER);

        assert_eq!(sim.game.units.get(warrior).unwrap().hp, expected);
    }
}

#[test]
fn moksha_requires_round_recovery_and_applies_to_land_and_religious_units() {
    let (mut sim, city, dock, plot) = fixture();
    sim.game.districts.get_mut(dock).unwrap().kind = DistrictKind::Harbor;
    sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Moksha);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .governors
        .push(c6_sim::model::Governor {
            city: Some(city),
            promotions: [Promotion::CitadelOfGod, Promotion::LayingOnOfHands].into(),
            established_turn: sim.game.turn,
            ..c6_sim::model::Governor::new(GovernorKind::Moksha)
        });
    let sea = sim.game.districts.get(dock).unwrap().plot;
    sim.game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    let galley = unit(&mut sim, OWNER, UnitKind::Galley, sea, 40);
    let warrior = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    let missionary = unit(&mut sim, OWNER, UnitKind::Missionary, plot, 40);
    sim.game
        .units
        .get_mut(missionary)
        .unwrap()
        .religious_strength = 100;
    let active = unit(&mut sim, OWNER, UnitKind::Scout, plot, 40);
    sim.game.units.get_mut(active).unwrap().recovery_eligible = Some(false);

    activate(&mut sim, OWNER);

    assert_eq!(sim.game.units.get(galley).unwrap().hp, 60);
    assert_eq!(sim.game.units.get(warrior).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(missionary).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(active).unwrap().hp, 40);
}

#[test]
fn recovery_only_applies_positive_combined_healing() {
    for (hp, bonus, expected) in [(100, -30, 100), (40, -30, 40), (40, -15, 40), (40, -5, 50)] {
        let (mut sim, _, _, plot) = fixture();
        let id = unit(&mut sim, OWNER, UnitKind::Warrior, plot, hp);
        sim.game
            .systems
            .culture
            .people_effects
            .empire
            .entry(OWNER)
            .or_default()
            .insert(c6_sim::culture::EmpireBonusKind::LandHealing, bonus);

        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(id).unwrap().hp, expected);
    }
}

#[test]
fn move_then_fortify_cannot_restore_rest_and_snapshot_continues_identically() {
    let (mut sim, _, _, plot) = fixture();
    let id = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let to = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| {
            sim.game.board.get(*p).is_some_and(|t| {
                t.owner == Some(OWNER) && t.city.is_none() && t.district.is_none() && *p != plot
            }) && sim
                .validate(OWNER, &Command::MoveUnit { unit: id, to: *p })
                .is_ok()
        })
        .unwrap();
    sim.execute(OWNER, Command::MoveUnit { unit: id, to })
        .unwrap();
    assert_ne!(
        sim.game.units.get(id).unwrap().activity,
        c6_sim::model::UnitActivity::Idle
    );
    sim.execute(OWNER, Command::FortifyUnit { unit: id })
        .unwrap();
    let before = sim.snapshot_json().unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    activate(&mut sim, OWNER);
    activate(&mut restored, OWNER);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    let u = sim.game.units.get(id).unwrap();
    assert_eq!(
        (u.hp, u.fortified_turns, u.activity),
        (40, 0, c6_sim::model::UnitActivity::Idle)
    );
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(id).unwrap().hp, 55);
    assert_eq!(sim.game.units.get(id).unwrap().fortified_turns, 1);
}

#[test]
fn stock_fortify_command_uses_definition_permission_and_defense_uses_stored_turns() {
    for kind in [
        UnitKind::Galley,
        UnitKind::Horseman,
        UnitKind::Builder,
        UnitKind::Missionary,
        UnitKind::Tank,
    ] {
        let (mut sim, _, _, plot) = fixture();
        let id = unit(&mut sim, OWNER, kind, plot, 40);
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let cmd = Command::FortifyUnit { unit: id };
        let before = sim.snapshot_json().unwrap();
        assert!(sim.validate(OWNER, &cmd).is_err(), "{kind}");
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&cmd)
        );
        assert!(sim.execute(OWNER, cmd.clone()).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(kind)
            .unwrap()
            .can_fortify = true;
        assert!(sim.validate(OWNER, &cmd).is_ok());
        sim.execute(OWNER, cmd).unwrap();
        sim.game.units.get_mut(id).unwrap().fortified_turns = 2;
        assert_eq!(
            c6_sim::tactics::fortification_bonus(&sim.rules, &sim.game, id),
            6
        );
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(kind)
            .unwrap()
            .can_fortify = false;
        assert_eq!(
            c6_sim::tactics::fortification_bonus(&sim.rules, &sim.game, id),
            6
        );
    }
}

#[test]
fn repair_first_rests_but_repair_after_moving_does_not() {
    for move_first in [false, true] {
        let (mut sim, _, _, plot) = fixture();
        let id = unit(&mut sim, OWNER, UnitKind::Legion, plot, 40);
        sim.game.units.get_mut(id).unwrap().charges = 1;
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        if move_first {
            let to = sim
                .game
                .board
                .neighbors(plot)
                .into_iter()
                .find(|p| {
                    sim.game.board.get(*p).is_some_and(|t| {
                        t.owner == Some(OWNER) && t.city.is_none() && t.district.is_none()
                    }) && sim
                        .validate(OWNER, &Command::MoveUnit { unit: id, to: *p })
                        .is_ok()
                })
                .unwrap();
            sim.execute(OWNER, Command::MoveUnit { unit: id, to })
                .unwrap();
        }
        let target = sim.game.units.get(id).unwrap().plot;
        sim.game.board.get_mut(target).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: true,
        });
        sim.execute(OWNER, Command::RepairTile { builder: id })
            .unwrap();
        assert_eq!(
            sim.game.units.get(id).unwrap().activity,
            if move_first {
                c6_sim::model::UnitActivity::Active
            } else {
                c6_sim::model::UnitActivity::Idle
            }
        );
        activate(&mut sim, OWNER);
        assert_eq!(
            sim.game.units.get(id).unwrap().hp,
            if move_first { 40 } else { 55 }
        );
    }
}

#[test]
fn attacking_then_fortifying_remains_active_even_with_budget_remaining() {
    let (mut sim, _, _, plot) = fixture();
    let id = unit(&mut sim, OWNER, UnitKind::Archer, plot, 40);
    sim.game
        .units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Guerrilla);
    let target_plot = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| sim.game.board.get(*p).is_some_and(|t| t.city.is_none()))
        .unwrap();
    sim.game.board.get_mut(target_plot).unwrap().owner = Some(OTHER);
    let target = unit(&mut sim, OTHER, UnitKind::Warrior, target_plot, 100);
    sim.game.diplomacy.relation_mut(OWNER, OTHER).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        OWNER,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Ranged,
            attacker: id,
            target: c6_sim::engine::AttackTarget::Unit(target),
        },
    )
    .unwrap();
    assert_ne!(
        sim.game.units.get(id).unwrap().activity,
        c6_sim::model::UnitActivity::Idle
    );
    sim.execute(OWNER, Command::FortifyUnit { unit: id })
        .unwrap();
    let defender_hp = sim.game.units.get(target).unwrap().hp;
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(id).unwrap().hp, 40);
    assert_eq!(sim.game.units.get(id).unwrap().fortified_turns, 2);
    assert_eq!(
        sim.game.units.get(target).unwrap().hp,
        (defender_hp + 15).min(100)
    );
}

#[test]
fn stock_fortification_permissions_are_explicit_and_include_infantry_and_siege() {
    let rules = Ruleset::stock();
    for kind in [
        UnitKind::Warrior,
        UnitKind::Archer,
        UnitKind::Spearman,
        UnitKind::Scout,
        UnitKind::Catapult,
        UnitKind::MechanizedInfantry,
        UnitKind::Legion,
        UnitKind::Nihang,
        UnitKind::WarriorMonk,
    ] {
        assert!(rules.units[kind].can_fortify, "{kind}");
    }
    for kind in [
        UnitKind::Horseman,
        UnitKind::Tank,
        UnitKind::Galley,
        UnitKind::Biplane,
        UnitKind::Builder,
        UnitKind::MilitaryEngineer,
        UnitKind::Missionary,
        UnitKind::GiantDeathRobot,
    ] {
        assert!(!rules.units[kind].can_fortify, "{kind}");
    }
}

#[test]
fn units_without_fortify_can_skip_to_rest_and_gain_defense_from_entering_a_fort() {
    for kind in [UnitKind::Horseman, UnitKind::Builder] {
        let (mut sim, _, _, plot) = fixture();
        let id = unit(&mut sim, OWNER, kind, plot, 40);
        sim.execute(OWNER, Command::SkipUnit { unit: id }).unwrap();
        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(id).unwrap().hp, 55);
        assert_eq!(sim.game.units.get(id).unwrap().fortified_turns, 0);
    }
    let (mut sim, city, _, plot) = fixture();
    let id = unit(&mut sim, OWNER, UnitKind::Missionary, plot, 40);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Fort,
        pillaged: false,
    });
    assert_eq!(sim.game.units.get(id).unwrap().fortified_turns, 0);
    assert_eq!(
        c6_sim::tactics::fortification_bonus(&sim.rules, &sim.game, id),
        0
    );

    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(id).unwrap().plot = center;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.validate(OWNER, &Command::FortifyUnit { unit: id })
            .is_err()
    );
    sim.execute(OWNER, Command::MoveUnit { unit: id, to: plot })
        .unwrap();
    let missionary = sim.game.units.get(id).unwrap();
    assert_eq!(missionary.plot, plot);
    assert_eq!(missionary.fortified_turns, 2);
    assert_eq!(
        c6_sim::tactics::fortification_bonus(&sim.rules, &sim.game, id),
        6
    );
}
