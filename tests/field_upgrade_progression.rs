//! Field upgrade selection, admission, and replacement.
use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::model::UnitKind;
use super::city_state_opening::found_city_state_capital;
use c6_sim::model::GovernmentKind;
use c6_sim::model::ResourceKind;
use c6_sim::{
    Command, GameConfig, MovementPoints, Simulator,
    civilization::{CivilizationSelection, ContentKind, UniqueContent},
    diplomacy::Quest,
    engine::Error,
    ids::{PlayerId, PlotId, UnitId},
    model::{
        Era, OriginalVegetation, PermanentUnitAbility, PlayerKind, StandingOrder, Terrain, Unit,
        UnitActivity, VictoryConditions, VictoryKind, WaitingActivity, WaitingOperation,
    },
    rules::Ruleset,
    setup::new_game_with_roster,
    systems::SystemCommand,
    tactics::{self, Command as Tactical},
    unit_economy::{self, UpgradeQuote},
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn opening_fixture(civilizations: &[CivilizationKind], city_states: u32) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let roster: Vec<_> = civilizations
        .iter()
        .map(|&civilization| CivilizationSelection {
            civilization: civilization,
            leader: rules.civilizations[civilization].default_leader.unwrap(),
        })
        .collect();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: roster.len() as u32,
            city_states,
            barbarians: false,
            tribal_villages: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
        &roster,
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn fixture() -> (Simulator, PlayerId, UnitId) {
    let mut sim = opening_fixture(&[CivilizationKind::America], 2);
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(1_000_000);
    player.resources.extend([
        (ResourceKind::Iron, 100),
        (ResourceKind::Niter, 100),
        (ResourceKind::Oil, 100),
    ]);
    let city = player.cities[0];
    let unit = player
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    sim.game.units.get_mut(unit).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
    refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, unit)
}

fn unfounded_maori_upgrade_fixture() -> (Simulator, PlayerId, UnitId, UnitId) {
    let mut sim = opening_fixture(&[CivilizationKind::Maori, CivilizationKind::America], 1);
    let actor = sim.game.active_player;
    let city_state = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
        .unwrap();
    let capital = found_city_state_capital(&mut sim, city_state);
    sim.game
        .players
        .get_mut(city_state)
        .unwrap()
        .civics
        .insert(CivicId::EarlyEmpire);
    let city = sim.game.cities.get(capital).unwrap();
    let plot = city
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != city.plot
                && c6_sim::query::is_passable_land(sim.game.board.get(plot).unwrap())
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    assert_eq!(player.major_civilization(), Some(CivilizationKind::Maori));
    assert!(player.capital_identity.is_none());
    player.met.insert(city_state);
    player.envoys.insert(city_state, 3);
    player.gold.set_cents(100_000);
    player.resources.insert(ResourceKind::Iron, 40);
    let starting_unit = |kind| {
        player
            .units
            .iter()
            .copied()
            .find(|&id| sim.game.units.get(id).unwrap().kind == kind)
            .unwrap()
    };
    let warrior = starting_unit(UnitKind::Warrior);
    let settler = starting_unit(UnitKind::Settler);
    let unit = sim.game.units.get_mut(warrior).unwrap();
    unit.plot = plot;
    unit.embarked = false;
    unit.hp = 67;
    unit.experience = 7;
    unlock(&mut sim, actor, &[UnitKind::Toa, UnitKind::ManAtArms]);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        c6_sim::diplomacy::suzerain(&sim.game, city_state),
        Some(actor)
    );
    (sim, actor, warrior, settler)
}

fn unfounded_maori_naval_upgrade_fixture(
    source: UnitKind,
    target: UnitKind,
) -> (Simulator, PlayerId, UnitId, UnitId, PlotId) {
    let (mut sim, actor, ship, settler) = unfounded_maori_upgrade_fixture();
    let origin = sim.game.units.get(ship).unwrap().plot;
    let landing = sim
        .game
        .board
        .neighbors(origin)
        .into_iter()
        .find(|&plot| {
            sim.game.board.get(plot).unwrap().owner.is_none()
                && c6_sim::geography::passable(&sim.game, plot)
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    for plot in [origin, landing] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.hills = false;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
    }
    sim.game.units.get_mut(ship).unwrap().kind = source.into();
    unlock(&mut sim, actor, &[target]);
    refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, ship, settler, landing)
}

fn prevent_upgrade_landing(sim: &mut Simulator, actor: PlayerId, warrior: UnitId) -> PlotId {
    let current = sim.game.units.get(warrior).unwrap().plot;
    let city_state = sim.game.board.get(current).unwrap().owner.unwrap();
    let capital = sim.game.players.get(city_state).unwrap().capital.unwrap();
    let origin = sim.game.cities.get(capital).unwrap().plot;
    sim.game
        .systems
        .tactics
        .strongest_melee
        .insert(city_state, 20);
    sim.game.units.get_mut(warrior).unwrap().plot = origin;
    refresh_visibility(&sim.rules, &mut sim.game);
    // The defended City Center rejects placement. Leave no revealed fallback.
    sim.game.players.get_mut(actor).unwrap().discovered = [origin].into_iter().collect();
    origin
}

fn unlock(sim: &mut Simulator, actor: PlayerId, kinds: &[UnitKind]) {
    for kind in kinds {
        let def = &sim.rules.units[*kind];
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(def.requirements.technology.clone());
        player.civics.extend(def.requirements.civic.clone());
    }
    configuration_fixture::repair(sim, actor);
}
fn plan(
    sim: &Simulator,
    actor: PlayerId,
    unit: UnitId,
) -> Result<(UnitKind, UpgradeQuote), String> {
    let policies =
        c6_sim::ordinary_content::active_policy_keys(&sim.rules, &sim.game, actor).collect();
    // This reference quote assumes a governing city for the unit's plot.
    let mut facts = unit_economy::adapter::upgrade_facts(&sim.game, unit);
    facts.resource_exempt = false;
    unit_economy::plan_upgrade_at_speed(
        &sim.rules,
        sim.game.units.get(unit).unwrap(),
        sim.game.players.get(actor).unwrap(),
        true,
        &policies,
        facts,
        c6_sim::environment::speed_percent(&sim.game),
    )
    .map(|p| (p.target, p.quote))
}
fn admitted(sim: &Simulator, actor: PlayerId, unit: UnitId, expected: bool) {
    let command = Command::UpgradeUnit { unit };
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.upgrade_option(unit).map(|p| (p.target, p.quote)),
        plan(sim, actor, unit).ok()
    );
    assert_eq!(view.allows(&command).unwrap(), expected);
    assert_eq!(sim.validate(actor, &command).is_ok(), expected);
    assert_eq!(plan(sim, actor, unit).is_ok(), expected);
}
fn rejects_atomically(sim: &mut Simulator, actor: PlayerId, unit: UnitId, message: &str) {
    admitted(sim, actor, unit, false);
    let before = sim.snapshot_json().unwrap();
    let error = sim
        .execute(actor, Command::UpgradeUnit { unit })
        .unwrap_err();
    assert!(error.to_string().contains(message), "{error}");
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

fn place_unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

fn reported_replacement(events: &[String], predecessor: UnitId) -> UnitId {
    let prefix = format!("Unit {} upgraded to unit ", predecessor.0);
    UnitId(
        events
            .iter()
            .find_map(|event| event.strip_prefix(&prefix))
            .unwrap()
            .parse()
            .unwrap(),
    )
}

#[test]
fn field_upgrade_applies_the_stock_baseline_experience_modifier_after_reload() {
    let encounter = tactics::Experience::Unit {
        own_strength: 20,
        enemy_strength: 20,
        ranged: false,
        initiated: true,
        defeated_enemy: false,
        opponent: PlayerKind::Major,
    };
    let (mut stock, actor, old) = fixture();
    unlock(&mut stock, actor, &[UnitKind::Swordsman]);
    assert_eq!(
        tactics::experience_gain(&stock.rules, &stock.game, old, encounter),
        4
    );
    let replacement = upgrade_replacement::upgrade(&mut stock, actor, old);
    let snapshot = stock.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(stock.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        restored
            .game
            .units
            .get(replacement)
            .unwrap()
            .upgrade_experience_modifier_q8,
        2
    );
    assert_eq!(
        tactics::experience_gain(&restored.rules, &restored.game, replacement, encounter),
        5
    );

    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    legacy["game"]["units"]["slots"][replacement.0 as usize]
        .as_object_mut()
        .unwrap()
        .remove("upgrade_experience_modifier_q8")
        .unwrap();
    let restored = Simulator::from_snapshot_json(stock.rules.clone(), &legacy.to_string()).unwrap();
    assert_eq!(
        restored
            .game
            .units
            .get(replacement)
            .unwrap()
            .upgrade_experience_modifier_q8,
        0
    );
}

#[test]
fn stock_field_upgrade_dispatches_defeat_before_registering_the_replacement() {
    for (last_unit, closed_borders) in [(false, true), (true, false), (true, true)] {
        let (mut sim, actor, warrior, settler) = unfounded_maori_upgrade_fixture();
        let source = sim.game.units.get_mut(warrior).unwrap();
        source.promotions.insert_id(PromotionId::Battlecry);
        source.training_experience_percent = 30;
        source.permanent_abilities.extend([
            (PermanentUnitAbility::BarracksExperience, 25),
            (PermanentUnitAbility::TimurExperience, 25),
        ]);
        Arc::make_mut(&mut sim.rules)
            .governments
            .get_mut(GovernmentKind::Chiefdom)
            .unwrap()
            .abilities
            .experience_percent = 20;
        sim.game.systems.tactics.promotion_levels.insert(warrior, 2);
        tactics::grant_formation(
            &sim.rules,
            &mut sim.game,
            warrior,
            tactics::Formation::CorpsOrFleet,
        )
        .unwrap();
        let origin = sim.game.units.get(warrior).unwrap().plot;
        let city_state = sim.game.board.get(origin).unwrap().owner.unwrap();
        let destination = (!(last_unit && closed_borders)).then_some(origin);
        if !closed_borders {
            sim.game
                .players
                .get_mut(city_state)
                .unwrap()
                .civics
                .remove(&CivicId::EarlyEmpire);
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .civics
                .insert(CivicId::EarlyEmpire);
            configuration_fixture::repair(&mut sim, actor);
        }
        if last_unit {
            sim.execute(actor, Command::DisbandUnit { unit: settler })
                .unwrap();
            assert!(sim.game.players.get(actor).unwrap().alive);
        } else {
            // A fresh successor does not test the requested plot's unit layer.
            place_unit(&mut sim, city_state, UnitKind::Warrior, origin);
        }
        if destination.is_none() {
            let adjacent = sim
                .game
                .board
                .neighbors(origin)
                .into_iter()
                .find(|&plot| {
                    sim.game.board.get(plot).unwrap().owner.is_none()
                        && c6_sim::geography::passable(&sim.game, plot)
                        && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
                })
                .unwrap();
            let tile = sim.game.board.get_mut(adjacent).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.hills = false;
            tile.feature = None;
            tile.original_vegetation = OriginalVegetation::Absent;
            sim.game.players.get_mut(actor).unwrap().discovered = [origin, adjacent].into();
        }
        let command = Command::UpgradeUnit { unit: warrior };
        sim.validate(actor, &command).unwrap_or_else(|error| {
            panic!(
                "upgrade rejected with last unit {last_unit}, closed borders {closed_borders}: {error}"
            )
        });
        let option = sim.player_view().unwrap().upgrade_option(warrior).unwrap();
        assert_eq!(option.target, UnitKind::ManAtArms);
        let quote = option.quote;
        let materials = quote.resource.unwrap();
        assert_eq!(materials.resource, ResourceKind::Iron);
        assert!(quote.gold > 0 && materials.amount > 0);
        let player = sim.game.players.get(actor).unwrap();
        let funds = player.gold.cents();
        let iron = player.resources[ResourceKind::Iron];
        let report = sim.execute(actor, command).unwrap();

        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(player.alive, !last_unit);
        assert_eq!(player.gold.cents(), funds - quote.gold);
        assert_eq!(
            player.resources[ResourceKind::Iron],
            if destination == Some(origin) {
                iron - materials.amount
            } else {
                iron
            },
        );
        assert!(!sim.game.units.contains(warrior));
        let replacement = reported_replacement(&report.events, warrior);
        assert_ne!(replacement, warrior);
        let next = if last_unit { PlayerId(1) } else { actor };
        assert_eq!(report.next_player, Some(next));
        assert_eq!(sim.game.active_player, next);
        if let Some(plot) = destination {
            let successor = sim.game.units.get(replacement).unwrap();
            assert_eq!(successor.owner, actor);
            assert_eq!(successor.kind, UnitKind::ManAtArms);
            assert_eq!(
                (successor.plot, successor.hp, successor.experience),
                (plot, 67, 7)
            );
            assert!(successor.promotions.contains_id(PromotionId::Battlecry));
            assert_eq!(successor.training_experience_bonus(), 25);
            assert_eq!(successor.upgrade_experience_modifier_q8, 2);
            assert_eq!(tactics::promotion_level(&sim.game, replacement), 2);
            assert_eq!(tactics::formation(&sim.game, replacement), 2);
            assert_eq!(
                c6_sim::culture::unit_retirement_bonuses(&sim.rules, &sim.game, replacement).2,
                25
            );
        } else {
            assert!(!sim.game.units.contains(replacement));
            assert!(!player.units.contains(&replacement));
            let state = serde_json::to_value(&sim.game).unwrap();
            let successor = &state["units"]["unplaced"][replacement.0.to_string()];
            assert_eq!(successor["owner"], actor.0);
            assert_eq!(successor["kind"], "man_at_arms");
            assert_eq!(successor["formation"], "CorpsOrFleet");
            assert_eq!(successor["upgrade"]["hp"], 67);
            assert_eq!(successor["upgrade"]["experience"], 7);
            assert_eq!(successor["upgrade"]["upgrade_experience_modifier_q8"], 2);
            assert_eq!(
                successor["upgrade"]["promotions"],
                serde_json::json!(["battlecry"])
            );
            assert_eq!(successor["upgrade"]["promotion_level"], 2);
            assert_eq!(
                successor["upgrade"]["permanent_abilities"]["BarracksExperience"],
                25
            );
            assert_eq!(successor["upgrade"]["upgrade_finished_moves"], true);
            assert!(successor.get("plot").is_none());
            assert!(
                state["units"]["owner_rosters"][actor.0.to_string()]["slots"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(replacement.0))
            );
        }
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        if destination.is_none() {
            let mut saved: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
            let id = replacement.0.to_string();
            let slot = &mut saved["game"]["units"]["unplaced"][&id];
            let restored = serde_json::to_value(&restored.game).unwrap();
            assert_eq!(*slot, restored["units"]["unplaced"][&id]);
            for (field, value, reason) in [
                ("hp", 0, "invalid unplaced upgrade progress"),
                ("promotion_level", 99, "invalid unplaced promotion progress"),
            ] {
                let mut invalid = saved.clone();
                invalid["game"]["units"]["unplaced"][&id]["upgrade"][field] =
                    serde_json::json!(value);
                assert_eq!(
                    Simulator::from_snapshot_json(sim.rules.clone(), &invalid.to_string())
                        .err()
                        .unwrap(),
                    Error::Snapshot(reason.into()),
                );
            }

            // Saves predating upgrade inheritance still retain the plotless registration.
            saved["game"]["units"]["unplaced"][&id]
                .as_object_mut()
                .unwrap()
                .remove("upgrade")
                .unwrap();
            let legacy =
                Simulator::from_snapshot_json(sim.rules.clone(), &saved.to_string()).unwrap();
            let legacy_state = serde_json::to_value(&legacy.game).unwrap();
            assert_eq!(
                saved["game"]["units"]["unplaced"][&id],
                legacy_state["units"]["unplaced"][&id],
            );
        }
    }
}

#[test]
fn stock_naval_upgrade_remains_unplaced_with_adjacent_revealed_coast_after_owner_defeat() {
    let (mut sim, actor, galley, settler, adjacent) =
        unfounded_maori_naval_upgrade_fixture(UnitKind::Galley, UnitKind::Caravel);
    let origin = sim.game.units.get(galley).unwrap().plot;
    sim.execute(actor, Command::DisbandUnit { unit: settler })
        .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    assert_eq!(player.units, vec![galley]);
    player.discovered = [origin, adjacent].into();
    let funds = player.gold.cents();
    let resources = player.resources.clone();

    let command = Command::UpgradeUnit { unit: galley };
    sim.validate(actor, &command).unwrap();
    let option = sim.player_view().unwrap().upgrade_option(galley).unwrap();
    assert_eq!(option.target, UnitKind::Caravel);
    assert_eq!(option.quote.gold, 36_000);
    assert!(option.quote.resource.is_none());
    let report = sim.execute(actor, command).unwrap();

    let player = sim.game.players.get(actor).unwrap();
    assert!(!player.alive);
    assert!(!sim.game.units.contains(galley));
    assert_eq!(player.gold.cents(), funds - 36_000);
    assert_eq!(player.resources, resources);
    assert_eq!(report.next_player, Some(PlayerId(1)));
    let replacement = reported_replacement(&report.events, galley);
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(!restored.game.units.contains(replacement));
    let state = serde_json::to_value(&restored.game).unwrap();
    let successor = &state["units"]["unplaced"][replacement.0.to_string()];
    assert_eq!(successor["owner"], actor.0);
    assert_eq!(successor["kind"], "caravel");
    assert_eq!(successor["upgrade"]["hp"], 67);
    assert_eq!(successor["upgrade"]["experience"], 7);
    assert_eq!(successor["upgrade"]["upgrade_experience_modifier_q8"], 2);
}

#[test]
fn stock_naval_upgrade_keeps_the_requested_owned_coast() {
    let (mut sim, actor, warrior) = fixture();
    let capital = sim.game.players.get(actor).unwrap().capital.unwrap();
    let origin = sim
        .game
        .board
        .neighbors(sim.game.units.get(warrior).unwrap().plot)[0];
    assert!(
        sim.game
            .cities
            .get(capital)
            .unwrap()
            .territory
            .contains(&origin)
    );
    let tile = sim.game.board.get_mut(origin).unwrap();
    assert_eq!(tile.owner, Some(actor));
    tile.terrain = Terrain::Coast;
    tile.hills = false;
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    let galley = place_unit(&mut sim, actor, UnitKind::Galley, origin);
    unlock(&mut sim, actor, &[UnitKind::Caravel]);
    refresh_visibility(&sim.rules, &mut sim.game);

    let funds = sim.game.players.get(actor).unwrap().gold.cents();
    let caravel = upgrade_replacement::upgrade(&mut sim, actor, galley);
    let successor = sim.game.units.get(caravel).unwrap();
    assert_eq!(successor.kind, UnitKind::Caravel);
    assert_eq!(successor.plot, origin);
    assert_eq!(successor.movement, MovementPoints::ZERO);
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        funds - 36_000
    );
}

#[test]
fn stock_naval_upgrade_collects_materials_only_on_city_governed_landing() {
    for defeat_owner in [false, true] {
        let (mut sim, actor, quadrireme, settler, landing) =
            unfounded_maori_naval_upgrade_fixture(UnitKind::Quadrireme, UnitKind::Frigate);
        let origin = sim.game.units.get(quadrireme).unwrap().plot;
        if defeat_owner {
            sim.execute(actor, Command::DisbandUnit { unit: settler })
                .unwrap();
        }
        let player = sim.game.players.get_mut(actor).unwrap();
        player.discovered = [origin, landing].into();
        player.resources.insert(ResourceKind::Niter, 19);
        let funds = player.gold.cents();

        let command = Command::UpgradeUnit { unit: quadrireme };
        let error = sim.validate(actor, &command).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("insufficient gold or strategic stock")
        );
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Niter, 20);
        let option = sim
            .player_view()
            .unwrap()
            .upgrade_option(quadrireme)
            .unwrap();
        assert_eq!(option.target, UnitKind::Frigate);
        assert_eq!(option.quote.gold, 33_000);
        let material = option.quote.resource.unwrap();
        assert_eq!(
            (material.resource, material.amount),
            (ResourceKind::Niter, 20)
        );

        let report = sim.execute(actor, command).unwrap();
        let frigate = reported_replacement(&report.events, quadrireme);
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(player.alive, !defeat_owner);
        assert_eq!(player.gold.cents(), funds - 33_000);
        assert_eq!(
            player
                .resources
                .get(ResourceKind::Niter)
                .copied()
                .unwrap_or_default(),
            if defeat_owner { 20 } else { 0 }
        );
        assert_eq!(
            sim.game.units.get(frigate).map(|unit| unit.plot),
            (!defeat_owner).then_some(origin)
        );
    }
}

#[test]
fn stock_unplaced_upgrade_refreshes_on_its_owners_next_activation() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};

    let (mut sim, actor, warrior, _) = unfounded_maori_upgrade_fixture();
    let source = sim.game.units.get_mut(warrior).unwrap();
    for promotion in [
        PromotionId::Battlecry,
        PromotionId::Commando,
        PromotionId::Zweihander,
        PromotionId::EliteGuard,
    ] {
        source.promotions.insert_id(promotion);
    }
    sim.game.systems.tactics.promotion_levels.insert(warrior, 4);
    let origin = prevent_upgrade_landing(&mut sim, actor, warrior);
    let terrain = sim.game.board.get(origin).unwrap().terrain;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.modifiers.extend([
        Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::Movement(2),
        },
        Modifier {
            target: Target::Unit,
            condition: Condition::Terrain(terrain),
            effect: Effect::Movement(5),
        },
    ]);
    let report = sim
        .execute(actor, Command::UpgradeUnit { unit: warrior })
        .unwrap();
    let prefix = format!("Unit {} upgraded to unit ", warrior.0);
    let replacement = report
        .events
        .iter()
        .find_map(|event| event.strip_prefix(&prefix))
        .unwrap();
    let before = serde_json::to_value(&sim.game).unwrap();
    let unit = &before["units"]["unplaced"][replacement];
    assert_eq!(unit["kind"], "man_at_arms");
    assert_eq!(unit["upgrade"]["upgrade_finished_moves"], true);
    assert!(unit.get("readiness").is_none());
    let id = UnitId(replacement.parse().unwrap());
    let disband = Command::DisbandUnit { unit: id };
    assert!(
        sim.validate(actor, &disband)
            .unwrap_err()
            .to_string()
            .contains("disband requires full health")
    );
    assert!(!sim.player_view().unwrap().allows(&disband).unwrap());

    owner_activation::next_activation(&mut sim, actor);
    let after = serde_json::to_value(&sim.game).unwrap();
    let unit = &after["units"]["unplaced"][replacement];
    assert!(unit.get("plot").is_none());
    assert_eq!(unit["upgrade"]["upgrade_finished_moves"], false);
    assert_eq!(unit["upgrade"]["hp"], 67);
    assert_eq!(
        unit["readiness"]["movement"],
        sim.rules.units[UnitKind::ManAtArms].movement + 3
    );
    assert_eq!(unit["readiness"]["attacks_remaining"], 2);
    assert!(!sim.game.units.contains(id));
    let view = sim.player_view().unwrap();
    let visible = view.owned_unplaced_unit(id).unwrap();
    assert_eq!(
        visible.movement,
        Some(MovementPoints::from_whole(
            sim.rules.units[UnitKind::ManAtArms].movement + 3
        ))
    );
    assert_eq!(visible.attacks_remaining, Some(2));

    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        serde_json::to_value(&restored.game).unwrap()["units"]["unplaced"][replacement],
        *unit
    );
}

#[test]
fn stock_field_upgrade_does_not_collect_materials_when_its_requested_plot_is_impassable() {
    let (mut sim, actor, warrior, _) = unfounded_maori_upgrade_fixture();
    let origin = sim.game.units.get(warrior).unwrap().plot;
    let tile = sim.game.board.get_mut(origin).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.hills = false;
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;

    let quote = sim
        .player_view()
        .unwrap()
        .upgrade_option(warrior)
        .unwrap()
        .quote;
    let materials = quote.resource.unwrap();
    assert_eq!(materials.resource, ResourceKind::Iron);
    assert!(materials.amount > 0);
    let player = sim.game.players.get(actor).unwrap();
    let funds = player.gold.cents();
    let iron = player.resources[ResourceKind::Iron];
    let report = sim
        .execute(actor, Command::UpgradeUnit { unit: warrior })
        .unwrap();
    let successor = reported_replacement(&report.events, warrior);

    let player = sim.game.players.get(actor).unwrap();
    assert!(player.alive);
    assert_eq!(player.gold.cents(), funds - quote.gold);
    assert_eq!(player.resources[ResourceKind::Iron], iron);
    assert!(!sim.game.units.contains(successor));
    let state = serde_json::to_value(&sim.game).unwrap();
    assert_eq!(
        state["units"]["unplaced"][successor.0.to_string()]["kind"],
        "man_at_arms"
    );
}

#[test]
fn city_state_actor_waives_strategic_cost_but_its_suzerain_pays() {
    let (mut sim, major, visitor) = fixture();
    let state = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
        .unwrap();
    let city = found_city_state_capital(&mut sim, state);
    let plot = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(visitor).unwrap().plot = plot;
    let major_player = sim.game.players.get_mut(major).unwrap();
    major_player.met.insert(state);
    major_player.envoys.insert(state, 3);
    major_player.resources.remove(ResourceKind::Iron);
    unlock(&mut sim, major, &[UnitKind::Swordsman]);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(c6_sim::diplomacy::suzerain(&sim.game, state), Some(major));
    rejects_atomically(&mut sim, major, visitor, "strategic stock");

    let resident = sim.game.players.get(state).unwrap().units[0];
    assert_eq!(
        sim.game.units.get(resident).unwrap().kind,
        UnitKind::Warrior
    );
    sim.game.active_player = state;
    let funds = 100_000;
    sim.game
        .players
        .get_mut(state)
        .unwrap()
        .gold
        .set_cents(funds);
    unlock(&mut sim, state, &[UnitKind::Swordsman]);
    admitted(&sim, state, resident, true);
    let (_, quote) = plan(&sim, state, resident).unwrap();
    assert!(quote.resource.is_none());
    let replacement = upgrade_replacement::upgrade(&mut sim, state, resident);
    assert_eq!(
        sim.game.units.get(replacement).unwrap().kind,
        UnitKind::Swordsman
    );
    assert_eq!(
        sim.game.players.get(state).unwrap().gold.cents(),
        funds - quote.gold
    );
}

#[test]
fn stock_strategic_payment_uses_governing_city_territory() {
    let (mut sim, actor, unit) = fixture();
    unlock(&mut sim, actor, &[UnitKind::Swordsman]);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .resource_cost
        .as_mut()
        .unwrap()
        .resource = ResourceKind::Oil;
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let governing_city = sim.game.cities.get(city).unwrap();
    let plot = governing_city
        .territory
        .iter()
        .copied()
        .find(|id| {
            *id != governing_city.plot
                && !governing_city.worked_plots.contains(id)
                && c6_sim::query::is_passable_land(sim.game.board.get(*id).unwrap())
        })
        .unwrap();
    sim.game.units.get_mut(unit).unwrap().plot = plot;
    refresh_visibility(&sim.rules, &mut sim.game);
    let (_, quote) = plan(&sim, actor, unit).unwrap();
    let amount = quote.resource.unwrap().amount;
    let stock = amount - 1;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Oil, stock);
    rejects_atomically(&mut sim, actor, unit, "strategic stock");

    // Keep the friendly border while removing its governing city assignment.
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&plot);
    let view = sim.player_view().unwrap();
    let option = view.upgrade_option(unit).unwrap();
    assert_eq!(option.target, UnitKind::Swordsman);
    assert_eq!(option.quote.gold, quote.gold);
    assert!(option.quote.resource.is_none());
    let command = Command::UpgradeUnit { unit };
    assert!(view.allows(&command).unwrap());
    sim.validate(actor, &command).unwrap();

    let footprint = c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor);
    upgrade_replacement::upgrade(&mut sim, actor, unit);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Oil],
        stock
    );
    assert_eq!(
        c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor),
        footprint
    );
}

#[test]
fn embarked_field_upgrade_records_melee_and_ranged_history_independently() {
    let (mut sim, actor, unit) = fixture();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let shore = sim.game.cities.get(city).unwrap().plot;
    let coast = sim
        .game
        .board
        .neighbors(shore)
        .into_iter()
        .find(|&plot| {
            sim.game.board.get(plot).unwrap().owner == Some(actor)
                && !sim.game.board.has_cliff(shore, plot)
        })
        .unwrap();
    let tile = sim.game.board.get_mut(coast).unwrap();
    tile.terrain = Terrain::Coast;
    tile.hills = false;
    tile.feature = None;
    tile.resource = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.era = Era::Medieval;
    player.technologies.insert(TechnologyId::Shipbuilding);
    unlock(&mut sim, actor, &[UnitKind::Crossbowman]);

    sim.game.units.get_mut(unit).unwrap().kind = UnitKind::Archer;
    tactics::on_unit_created(&sim.rules, &mut sim.game, unit);
    tactics::grant_formation(
        &sim.rules,
        &mut sim.game,
        unit,
        tactics::Formation::CorpsOrFleet,
    )
    .unwrap();
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(actor, Command::MoveUnit { unit, to: coast })
        .unwrap();
    assert!(sim.game.units.get(unit).unwrap().embarked);
    assert!(sim.player_view().unwrap().is_visible(coast));
    owner_activation::next_activation(&mut sim, actor);
    sim.game.units.get_mut(unit).unwrap().hp = 40;

    let initial_defense = tactics::city_defense_strength(&sim.rules, &sim.game, city);
    admitted(&sim, actor, unit, true);
    let unit = upgrade_replacement::upgrade(&mut sim, actor, unit);
    let crossbowman = sim.game.units.get(unit).unwrap();
    assert_eq!(crossbowman.kind, UnitKind::Crossbowman);
    assert_eq!(crossbowman.plot, coast);
    assert!(crossbowman.embarked);
    assert_eq!(crossbowman.hp, 40);
    assert_eq!(tactics::formation(&sim.game, unit), 2);

    let expected_melee = 15 + 10;
    let expected_ranged = sim.rules.units[UnitKind::Crossbowman].ranged + 10;
    let assert_history = |sim: &Simulator| {
        assert_eq!(
            sim.game.systems.tactics.strongest_melee[&actor],
            expected_melee
        );
        assert_eq!(
            sim.game.systems.tactics.strongest_ranged[&actor],
            expected_ranged
        );
        assert_eq!(
            tactics::city_ranged_strength(&sim.rules, &sim.game, city),
            expected_ranged
        );
    };
    assert_history(&sim);
    let coastal_defense = tactics::city_defense_strength(&sim.rules, &sim.game, city);
    assert!(coastal_defense > initial_defense);

    owner_activation::next_activation(&mut sim, actor);
    sim.execute(actor, Command::MoveUnit { unit, to: shore })
        .unwrap();
    assert!(!sim.game.units.get(unit).unwrap().embarked);
    assert_history(&sim);
    sim.game.units.get_mut(unit).unwrap().hp = 100;
    sim.execute(actor, Command::DisbandUnit { unit }).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_history(&restored);
    assert_eq!(
        tactics::city_defense_strength(&restored.rules, &restored.game, city),
        coastal_defense
    );
}

#[test]
fn stock_replacement_inherits_waiting_activity_with_an_empty_queue() {
    use StandingOrder::*;
    use WaitingActivity::{Hold as Holding, Operation, Sentry};

    let detached = Waiting {
        activity: Operation,
        operation: Option::None,
    };
    let sentry = Waiting {
        activity: Sentry,
        operation: Option::None,
    };
    let queued = |activity, operation| Waiting {
        activity,
        operation: Some(operation),
    };

    for (order, fortified_turns, inherited) in [
        (Sleep, 0, Sleep),
        (Hold, 0, Hold),
        (Fortify, 1, detached),
        (Fortify, 2, sentry),
        (Alert, 2, sentry),
        (queued(Operation, WaitingOperation::Alert), 2, detached),
        (queued(Sentry, WaitingOperation::Alert), 2, sentry),
        (sentry, 2, sentry),
        (
            queued(Holding, WaitingOperation::FortifyUntilHealed),
            0,
            Hold,
        ),
        (HealUntilFull, 2, detached),
        (
            queued(Operation, WaitingOperation::RestAndRepair),
            0,
            detached,
        ),
    ] {
        let (mut sim, actor, old) = fixture();
        unlock(&mut sim, actor, &[UnitKind::Swordsman]);
        let source = sim.game.units.get_mut(old).unwrap();
        source.standing_order = order;
        source.fortified = fortified_turns > 0;
        source.fortified_turns = fortified_turns;
        source.activity = UnitActivity::Active;
        admitted(&sim, actor, old, true);

        let replacement = upgrade_replacement::upgrade(&mut sim, actor, old);
        let unit = sim.game.units.get(replacement).unwrap();
        assert_eq!(unit.standing_order, inherited);
        assert_eq!(unit.needs_orders(), inherited == None);
        assert!(!unit.fortified);
        assert_eq!(unit.fortified_turns, 0);
        assert_eq!(unit.activity, UnitActivity::Idle);
        assert_eq!(unit.movement, MovementPoints::ZERO);
        assert_eq!(unit.attacks_remaining, 1);
        let wake = Command::WakeUnit { unit: replacement };
        assert_eq!(sim.validate(actor, &wake).is_ok(), inherited != detached);
        assert_eq!(
            sim.player_view().unwrap().allows(&wake).unwrap(),
            inherited != detached
        );
    }
}

#[test]
fn stock_upgrade_can_replace_a_unit_mid_fortify_and_move_the_replacement_later() {
    let (mut sim, actor, old) = fixture();
    unlock(&mut sim, actor, &[UnitKind::Swordsman]);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: c6_sim::model::Production::Unit(UnitKind::Scout.into()),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    sim.execute(actor, Command::FortifyUnit { unit: old })
        .unwrap();
    let source = sim.game.units.get(old).unwrap();
    assert!(!source.movement.is_empty());
    assert_eq!(source.fortified_turns, 1);
    let from = source.plot;
    let to = sim.game.board.neighbors(from)[0];
    let tile = sim.game.board.get_mut(to).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.hills = false;
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    let replacement = upgrade_replacement::upgrade(&mut sim, actor, old);
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let state = sim.game.units.get_mut(replacement).unwrap();
    assert_eq!(
        state.standing_order,
        StandingOrder::Waiting {
            activity: WaitingActivity::Operation,
            operation: None,
        }
    );
    assert_eq!(state.fortified_turns, 0);
    assert!(state.movement.is_empty());
    state.movement = MovementPoints::from_whole(2);
    let wake = Command::WakeUnit { unit: replacement };
    assert!(!sim.player_view().unwrap().allows(&wake).unwrap());
    assert!(sim.validate(actor, &wake).is_err());

    let report = sim
        .execute(
            actor,
            Command::MoveTo {
                unit: replacement,
                destination: to,
            },
        )
        .unwrap();
    let state = sim.game.units.get(replacement).unwrap();
    assert_eq!(state.plot, to, "{:?}", report.events);
    assert!(state.needs_orders());
}

#[test]
fn unavailable_upgrade_replacement_leaves_the_source_and_treasury_intact() {
    let (mut sim, actor, unit) = fixture();
    let old = Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Warrior)
        .unwrap();
    old.upgrades_to = Some(UnitKind::Archaeologist);
    unlock(&mut sim, actor, &[UnitKind::Archaeologist]);
    rejects_atomically(&mut sim, actor, unit, "source museum");
}

#[test]
fn chain_quotes_original_to_final_once_and_preserves_progression_and_rng() {
    for target in [UnitKind::ManAtArms, UnitKind::Musketman] {
        let (mut sim, actor, unit) = fixture();
        unlock(&mut sim, actor, &[UnitKind::Swordsman, UnitKind::ManAtArms]);
        if target == UnitKind::Musketman {
            unlock(&mut sim, actor, &[target]);
        }
        let u = sim.game.units.get_mut(unit).unwrap();
        u.hp = 63;
        u.experience = 41;
        u.charges = 2;
        u.training_experience_percent = 25;
        u.training_movement_bonus = 1;
        u.standing_order = c6_sim::model::StandingOrder::Fortify;
        u.promotions.insert_id(PromotionId::Battlecry);
        u.fortified = true;
        let original = u.clone();
        let city_state = *sim
            .game
            .systems
            .diplomacy
            .city_states
            .keys()
            .next()
            .unwrap();
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .met
            .insert(city_state);
        sim.game
            .players
            .get_mut(city_state)
            .unwrap()
            .met
            .insert(actor);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, 3);
        sim.game
            .systems
            .diplomacy
            .levies
            .push(c6_sim::diplomacy::ArmyLevy {
                city_state,
                controller: actor,
                units: vec![unit],
                expires: sim.game.turn + 30,
                paid: 10,
                returned: false,
                stock_turns_remaining: None,
            });
        let ids = sim.game.players.get(actor).unwrap().units.clone();
        let rng = sim.game.rng.clone();
        admitted(&sim, actor, unit, true);
        let (selected, quote) = plan(&sim, actor, unit).unwrap();
        assert_eq!(selected, target);
        assert_eq!(
            quote,
            unit_economy::upgrade_quote(
                &sim.rules.units[UnitKind::Warrior],
                &sim.rules.units[target],
                Default::default(),
                Default::default()
            )
        );
        let player = sim.game.players.get(actor).unwrap().clone();
        let report = sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| e.contains("upgraded"))
                .count(),
            1
        );
        assert!(!sim.game.units.contains(unit));
        let mut added = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .filter(|id| !ids.contains(id));
        let upgraded_id = added.next().unwrap();
        assert!(added.next().is_none());
        let upgraded = sim.game.units.get(upgraded_id).unwrap();
        assert_eq!(
            (
                upgraded.kind.as_str(),
                upgraded.owner,
                upgraded.plot,
                upgraded.hp,
                upgraded.experience,
                &upgraded.promotions
            ),
            (
                selected.as_str(),
                original.owner,
                original.plot,
                original.hp,
                original.experience,
                &original.promotions
            )
        );
        assert_eq!(
            (
                upgraded.charges,
                upgraded.embarked,
                upgraded.training_experience_percent,
                upgraded.training_movement_bonus
            ),
            (sim.rules.units[selected].charges, original.embarked, 0, 0)
        );
        assert_eq!(upgraded.upgrade_experience_modifier_q8, 2);
        assert_eq!(
            upgraded.standing_order,
            StandingOrder::Waiting {
                activity: WaitingActivity::Operation,
                operation: None,
            }
        );
        assert!(upgraded.movement.is_empty());
        assert_eq!(upgraded.attacks_remaining, 1);
        assert_eq!(upgraded.activity, UnitActivity::Idle);
        assert!(!upgraded.fortified);
        let mut expected_roster = ids;
        expected_roster.retain(|id| *id != unit);
        expected_roster.push(upgraded_id);
        assert_eq!(sim.game.players.get(actor).unwrap().units, expected_roster);
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            player.gold.cents() - quote.gold
        );
        let payment = quote.resource.unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().resources[payment.resource],
            player.resources[payment.resource] - payment.amount
        );
        assert_eq!(sim.game.rng, rng);
        let levy = &sim.game.systems.diplomacy.levies[0];
        assert_eq!(levy.city_state, city_state);
        assert_eq!(levy.controller, actor);
        assert_eq!(levy.units, vec![upgraded_id]);
        assert_eq!(levy.expires, sim.game.turn + 30);
    }
}

#[test]
fn final_funding_failure_does_not_fall_back_or_mutate_pending_quests() {
    let (mut sim, actor, unit) = fixture();
    unlock(
        &mut sim,
        actor,
        &[
            UnitKind::Swordsman,
            UnitKind::ManAtArms,
            UnitKind::Musketman,
        ],
    );
    for state in sim.game.systems.diplomacy.city_states.values_mut() {
        state
            .quests
            .insert(actor, Quest::TrainUnit(UnitKind::Swordsman));
    }
    let quote = plan(&sim, actor, unit).unwrap().1;
    let payment = quote.resource.as_ref().unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(payment.resource.clone(), payment.amount - 1);
    rejects_atomically(&mut sim, actor, unit, "insufficient");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(payment.resource.clone(), payment.amount);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(quote.gold - 1);
    rejects_atomically(&mut sim, actor, unit, "insufficient");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(quote.gold);
    admitted(&sim, actor, unit, true);
    let unit = upgrade_replacement::upgrade(&mut sim, actor, unit);
    assert_eq!(sim.game.units.get(unit).unwrap().kind, UnitKind::Musketman);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[payment.resource],
        0
    );
}

#[test]
fn first_research_gap_rejects_and_later_gap_stops_at_last_unlocked_edge() {
    let (mut sim, actor, unit) = fixture();
    unlock(&mut sim, actor, &[UnitKind::ManAtArms, UnitKind::Musketman]);
    rejects_atomically(&mut sim, actor, unit, "research");
    unlock(&mut sim, actor, &[UnitKind::Swordsman]);
    let gap = sim.rules.units[UnitKind::ManAtArms]
        .requirements
        .technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&gap);
    assert_eq!(plan(&sim, actor, unit).unwrap().0, UnitKind::Swordsman);
    admitted(&sim, actor, unit, true);
    let unit = upgrade_replacement::upgrade(&mut sim, actor, unit);
    assert_eq!(sim.game.units.get(unit).unwrap().kind, UnitKind::Swordsman);
}

fn unique_rules(sim: &mut Simulator) {
    let rules = Arc::make_mut(&mut sim.rules);
    let mut actual = rules.units[UnitKind::Swordsman].clone();
    actual.requirements.technology = Some(TechnologyId::Pottery);
    actual.requirements.civic = Some(CivicId::Craftsmanship);
    actual.upgrades_to = Some(UnitKind::Musketman);
    actual.cost += 1234;
    rules.units.insert(UnitKind::Legion, actual);
    rules.unique_content.items.insert(
        UnitKind::Legion,
        UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: Some(CivilizationKind::America),
            leader: None,
            replaces: Some(UnitKind::Swordsman),
        },
    );
}
#[test]
fn actual_owner_replacement_uses_own_research_cost_and_successor() {
    let (mut sim, actor, unit) = fixture();
    unique_rules(&mut sim);
    unlock(
        &mut sim,
        actor,
        &[
            UnitKind::Swordsman,
            UnitKind::ManAtArms,
            UnitKind::Musketman,
        ],
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&TechnologyId::Pottery);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .remove(&CivicId::Craftsmanship);
    rejects_atomically(&mut sim, actor, unit, "research");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Pottery);
    rejects_atomically(&mut sim, actor, unit, "research");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Craftsmanship);
    configuration_fixture::repair(&mut sim, actor);
    let gunpowder = sim.rules.units[UnitKind::Musketman]
        .requirements
        .technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&gunpowder);
    let (target, quote) = plan(&sim, actor, unit).unwrap();
    assert_eq!(target, UnitKind::Legion);
    assert_eq!(
        quote,
        unit_economy::upgrade_quote(
            &sim.rules.units[UnitKind::Warrior],
            &sim.rules.units[UnitKind::Legion],
            Default::default(),
            Default::default()
        )
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(gunpowder);
    let apprenticeship = sim.rules.units[UnitKind::ManAtArms]
        .requirements
        .technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&apprenticeship);
    admitted(&sim, actor, unit, true);
    let unit = upgrade_replacement::upgrade(&mut sim, actor, unit);
    assert_eq!(sim.game.units.get(unit).unwrap().kind, UnitKind::Musketman);
}

#[test]
fn invalid_reachable_graph_rejects_instead_of_partially_upgrading() {
    for edge in [
        UnitKind::Warrior,
        UnitKind::Swordsman,
        UnitKind::GreatScientist,
    ] {
        let (mut sim, actor, unit) = fixture();
        unlock(&mut sim, actor, &[UnitKind::Swordsman, UnitKind::ManAtArms]);
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::ManAtArms)
            .unwrap()
            .upgrades_to = Some(edge.into());
        rejects_atomically(
            &mut sim,
            actor,
            unit,
            if edge == UnitKind::GreatScientist {
                "unknown upgrade"
            } else {
                "cycle"
            },
        );
    }
    let (mut sim, actor, unit) = fixture();
    unique_rules(&mut sim);
    unlock(&mut sim, actor, &[UnitKind::Legion]);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Legion)
        .unwrap()
        .upgrades_to = Some(UnitKind::Swordsman);
    rejects_atomically(&mut sim, actor, unit, "cycle");
}

#[test]
fn training_hard_stops_do_not_block_field_chain_and_only_final_quest_completes() {
    let (mut sim, actor, unit) = fixture();
    unlock(
        &mut sim,
        actor,
        &[
            UnitKind::Swordsman,
            UnitKind::ManAtArms,
            UnitKind::Musketman,
        ],
    );
    let rules = Arc::make_mut(&mut sim.rules);
    for kind in [
        UnitKind::Warrior,
        UnitKind::Swordsman,
        UnitKind::ManAtArms,
        UnitKind::Musketman,
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_technology = Some(TechnologyId::IronWorking);
    }
    let states: Vec<_> = sim
        .game
        .systems
        .diplomacy
        .city_states
        .keys()
        .copied()
        .collect();
    for &city_state in &states {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .met
            .insert(city_state);
        sim.game
            .players
            .get_mut(city_state)
            .unwrap()
            .met
            .insert(actor);
    }
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&states[0])
        .unwrap()
        .quests
        .insert(actor, Quest::TrainUnit(UnitKind::ManAtArms));
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&states[1])
        .unwrap()
        .quests
        .insert(actor, Quest::TrainUnit(UnitKind::Musketman));
    let envoys = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .envoys
        .get(&states[1])
        .copied()
        .unwrap_or(0);
    admitted(&sim, actor, unit, true);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&states[0]]
            .quests
            .get(&actor),
        Some(&Quest::TrainUnit(UnitKind::ManAtArms))
    );
    assert!(
        !sim.game.systems.diplomacy.city_states[&states[1]]
            .quests
            .contains_key(&actor)
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().envoys[&states[1]],
        envoys + 1
    );
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, Command::UpgradeUnit { unit }).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn minimum_gold_precedes_levy_discount_and_final_rounding() {
    use c6_sim::setup::GameSpeed;
    for (levied, expected) in [(false, 500), (true, 0)] {
        let (mut sim, actor, unit) = fixture();
        sim.game.systems.environment.speed_percent = GameSpeed::Online.percent();
        unlock(&mut sim, actor, &[UnitKind::Swordsman]);
        let rules = Arc::make_mut(&mut sim.rules);
        rules.units.get_mut(UnitKind::Swordsman).unwrap().cost =
            rules.units[UnitKind::Warrior].cost;
        if levied {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Hungary));
            player.leader = Some(LeaderKind::MatthiasCorvinus);
            let city_state = sim.game.players.ids().find(|id| *id != actor).unwrap();
            sim.game
                .systems
                .diplomacy
                .levies
                .push(c6_sim::diplomacy::ArmyLevy {
                    city_state,
                    controller: actor,
                    units: vec![unit],
                    expires: sim.game.turn + 30,
                    paid: 10,
                    returned: false,
                    stock_turns_remaining: None,
                });
        }
        if expected != 0 {
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .gold
                .set_cents(expected - 1);
            rejects_atomically(&mut sim, actor, unit, "insufficient gold");
        }
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .gold
            .set_cents(expected);
        admitted(&sim, actor, unit, true);
        assert_eq!(plan(&sim, actor, unit).unwrap().1.gold, expected);
        sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
        assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
    }
}

#[test]
fn stock_unplaced_upgrade_uses_earned_xp_and_the_owners_promotion_movement_rule() {
    use c6_sim::civilization::{Ability, traits::Trait};

    for (xp, earns_promotion) in [(44, false), (45, true)] {
        let (mut sim, actor, warrior, _) = unfounded_maori_upgrade_fixture();
        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .civilizations
            .get_mut(CivilizationKind::Maori)
            .unwrap()
            .abilities
            .push(Ability::Rule(Trait::EjercitoPatriota));
        let source = sim.game.units.get_mut(warrior).unwrap();
        source.hp = 42;
        source.experience = xp;
        source.promotions.insert_id(PromotionId::Battlecry);
        sim.game.systems.tactics.promotion_levels.insert(warrior, 1);
        tactics::grant_free_promotion(&sim.rules, &mut sim.game, warrior, 1).unwrap();
        prevent_upgrade_landing(&mut sim, actor, warrior);
        sim.execute(actor, Command::UpgradeUnit { unit: warrior })
            .unwrap();
        owner_activation::next_activation(&mut sim, actor);
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let view = sim.player_view().unwrap();
        let (unit, before) = view.owned_unplaced_units().next().unwrap();
        let before_movement = before.movement;
        let before_attacks = before.attacks_remaining;
        assert!(!before_movement.unwrap().is_empty());
        let promote = Command::System(SystemCommand::Tactics(Tactical::Promote {
            unit,
            promotion: PromotionId::Tortoise,
        }));
        assert_eq!(view.allows(&promote).unwrap(), earns_promotion);
        assert_eq!(sim.validate(actor, &promote).is_ok(), earns_promotion);
        if !earns_promotion {
            continue;
        }
        sim.execute(actor, promote).unwrap();
        let view = sim.player_view().unwrap();
        let after = view.owned_unplaced_unit(unit).unwrap();
        assert_eq!(after.hp, 92);
        assert_eq!(after.movement, before_movement);
        assert_eq!(after.attacks_remaining, before_attacks);
        assert!(view.promotion_options(unit).next().is_none());
        let saved = serde_json::to_value(&sim.game).unwrap();
        let progress = &saved["units"]["unplaced"][unit.0.to_string()]["upgrade"];
        assert_eq!(progress["experience"], 45);
        assert_eq!(progress["promotion_level"], 2);
    }
}
