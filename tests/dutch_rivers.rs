//! Public-rule simulator regressions; these do not establish native game parity.
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::ResearchKey;
use c6_sim::research::membership::TechnologyId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    civilization::{Ability, UniqueDistrict, traits::Trait},
    engine::{self, Currency},
    hex::Board,
    ids::*,
    model::*,
    production::{self, ConstructionStatus, ProductionInvestment},
    query,
    rules::Ruleset,
    setup::{self, GameConfig},
};
use std::sync::Arc;

const DUTCH: PlayerId = PlayerId(0);
const FOREIGN: PlayerId = PlayerId(1);
const ORIGIN: PlotId = PlotId(60); // Row four, column four.
const TRIGGER: PlotId = PlotId(62);
const STOLEN: PlotId = PlotId(63);

fn city(rules: &Ruleset, g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 6,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    district(
        g,
        id,
        plot,
        DistrictKind::CityCenter,
        ConstructionStatus::Complete,
    );
    g.board.get_mut(plot).unwrap().city = Some(id);
    let naval_access = c6_sim::canals::naval_access(rules, g, plot);
    g.cities.get_mut(id).unwrap().naval_access = Some(naval_access);
    let p = g.players.get_mut(owner).unwrap();
    p.cities.push(id);
    p.capital = Some(id);
    id
}
fn claim(g: &mut Game, city: CityId, plot: PlotId) {
    let owner = g.cities.get(city).unwrap().owner;
    for (_, c) in g.cities.iter_mut() {
        c.territory.remove(&plot);
        if c.worked_plots.remove(&plot)
            && let Some(workforce) = &mut c.workforce
        {
            workforce.unassigned += 1;
        }
    }
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
}
fn district(
    g: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    construction: ConstructionStatus,
) -> DistrictId {
    claim(g, city, plot);
    let id = g.districts.insert(District {
        city,
        plot,
        kind,
        construction,
        construction_cost: 100,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    g.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn fixture() -> (Simulator, CityId, CityId, UnitId) {
    let rules = Arc::new(Ruleset::stock());
    let mut g = setup::new_game(
        &rules,
        GameConfig {
            width: 14,
            height: 10,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.board = Board::new(14, 10, false, Plot::default());
    g.units = Default::default();
    g.systems.npc.villages.clear();
    g.systems.npc.units.clear();
    g.systems.geography.river_names.clear();
    g.systems.geography.unit_gifts.clear();
    g.systems.geography.fjord_visits.clear();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible.extend((0..140).map(PlotId));
    }
    let p = g.players.get_mut(DUTCH).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Netherlands));
    p.leader = Some(LeaderKind::Wilhelmina);
    p.technologies
        .extend([TechnologyId::CelestialNavigation, TechnologyId::Computers]);
    g.systems.environment.hazards.clear();
    g.players
        .get_mut(FOREIGN)
        .unwrap()
        .technologies
        .insert(TechnologyId::CelestialNavigation);
    let own = city(&rules, &mut g, DUTCH, ORIGIN);
    let foreign = city(&rules, &mut g, FOREIGN, PlotId(65));
    claim(&mut g, own, TRIGGER);
    g.board.get_mut(TRIGGER).unwrap().terrain = Terrain::Coast;
    claim(&mut g, foreign, STOLEN);
    g.cities
        .get_mut(foreign)
        .unwrap()
        .worked_plots
        .insert(STOLEN);
    let engineer = g.units.insert(Unit {
        owner: DUTCH,
        kind: UnitKind::Warrior,
        plot: ORIGIN,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        charges: 2,
        ..Default::default()
    });
    g.players.get_mut(DUTCH).unwrap().units.push(engineer);
    let known: std::collections::BTreeMap<_, _> = g
        .board
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| (PlotId(i as u32), p.clone()))
        .collect();
    for (_, p) in g.players.iter_mut() {
        p.discovered.extend((0..140).map(PlotId));
        p.known_plots = known.clone().into();
    }
    (Simulator { rules, game: g }, own, foreign, engineer)
}
fn harbor(kind: DistrictKind) -> Production {
    Production::District {
        kind,
        plot: TRIGGER,
        layout: Default::default(),
    }
}
fn select(sim: &mut Simulator, city: CityId, item: Production) {
    // Setup mutations occur in a fully discovered fixture. Refresh the observations
    // used by the public command constructor after those explicit mutations.
    let known: std::collections::BTreeMap<_, _> = sim
        .game
        .board
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| (PlotId(i as u32), p.clone()))
        .collect();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_plots = known.clone().into();
    }
    sim.execute(
        DUTCH,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap_or_else(|e| panic!("select {item:?}: {e:?}"));
}
fn finish(sim: &mut Simulator, city: CityId) {
    let item = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .production
        .clone()
        .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    let needed = cost - production::progress(&sim.game, city);
    production::add(&sim.rules, &mut sim.game, city, needed).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    // A normal public command publishes the queued semantic completion event.
    let technology = if sim.game.players.get(DUTCH).unwrap().research.selected
        == Some(ResearchKey::Technology(TechnologyId::Pottery))
    {
        TechnologyId::Mining
    } else {
        TechnologyId::Pottery
    };
    sim.execute(DUTCH, Command::ChooseResearch { technology })
        .unwrap();
}
fn neutral(sim: &Simulator) -> PlotId {
    sim.game
        .board
        .neighbors(TRIGGER)
        .into_iter()
        .find(|p| {
            sim.game.board.get(*p).unwrap().owner.is_none()
                && sim.game.board.distance(ORIGIN, *p).unwrap() <= 3
        })
        .unwrap()
}
#[test]
fn completion_claims_foreign_and_neutral_once_and_replays_without_rng() {
    let (mut sim, own, foreign, _) = fixture();
    assert!(
        !sim.rules.civilizations[CivilizationKind::Netherlands]
            .unsupported
            .iter()
            .any(|gap| gap.starts_with("Grote Rivieren:"))
    );
    let empty = neutral(&sim);
    let item = harbor(DistrictKind::Harbor);
    select(&mut sim, own, item.clone());
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    assert_eq!(sim.game.board.get(empty).unwrap().owner, None);
    // Both pausing and resuming leave the bomb pending until construction finishes.
    select(&mut sim, own, Production::Unit(UnitKind::Scout.into()));
    select(&mut sim, own, item);
    production::add(&sim.rules, &mut sim.game, own, 1).unwrap();
    assert!(!engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        own,
        &mut vec![]
    ));
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    let before = sim.snapshot_json().unwrap();
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let rules: Ruleset =
        serde_json::from_str(&serde_json::to_string(&*sim.rules).unwrap()).unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::new(rules), &before).unwrap();
    finish(&mut sim, own);
    finish(&mut replay, own);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    for plot in [STOLEN, empty] {
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(DUTCH));
        assert!(sim.game.cities.get(own).unwrap().territory.contains(&plot));
    }
    let loser = sim.game.cities.get(foreign).unwrap();
    assert!(!loser.territory.contains(&STOLEN));
    assert!(!loser.worked_plots.contains(&STOLEN));
    assert!(
        sim.game.systems.diplomacy.conversions.is_empty(),
        "Dutch identity does not grant Jadwiga's religion conversion"
    );
    claim(&mut sim.game, foreign, STOLEN);
    assert!(!engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        own,
        &mut vec![]
    ));
    let id = sim.game.board.get(TRIGGER).unwrap().district.unwrap();
    sim.game.districts.get_mut(id).unwrap().pillaged = true;
    select(
        &mut sim,
        own,
        Production::Repair(c6_sim::tactics::RepairTarget::District(id)),
    );
    finish(&mut sim, own);
    assert!(!sim.game.districts.get(id).unwrap().pillaged);
    assert_eq!(
        sim.game.board.get(STOLEN).unwrap().owner,
        Some(FOREIGN),
        "repair must not bomb again"
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn harbor_completion_destroys_only_affected_unfinished_commitments() {
    let (mut sim, own, foreign, _) = fixture();
    let placed = district(
        &mut sim.game,
        foreign,
        STOLEN,
        DistrictKind::Campus,
        ConstructionStatus::Placed,
    );
    let incomplete = Production::District {
        kind: DistrictKind::Campus,
        plot: STOLEN,
        layout: Default::default(),
    };
    let plot = neutral(&sim);
    claim(&mut sim.game, foreign, plot);
    let wonder = Production::Wonder {
        kind: WonderKind::Pyramids,
        plot,
        layout: Default::default(),
    };
    let unrelated = Production::Unit(UnitKind::Warrior.into());
    let c = sim.game.cities.get_mut(foreign).unwrap();
    c.production = Some(incomplete.clone());
    for item in [&incomplete, &wonder, &unrelated] {
        c.production_bank.investments.push(ProductionInvestment {
            item: item.clone(),
            invested: 70.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: 0,
        });
    }
    select(&mut sim, own, harbor(DistrictKind::Harbor));
    finish(&mut sim, own);
    assert!(!sim.game.districts.contains(placed));
    assert_eq!(sim.game.board.get(STOLEN).unwrap().district, None);
    let c = sim.game.cities.get(foreign).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.investment(&incomplete).is_none());
    assert!(c.production_bank.investment(&wonder).is_none());
    assert_eq!(c.production_bank.invested(&unrelated), 70);
    assert_eq!(c.production_bank.overflow, 0);
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(DUTCH));
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn completed_sites_cities_cultural_allies_and_outer_radius_are_protected() {
    for protection in ["district", "wonder", "city", "alliance"] {
        let (mut sim, own, foreign, _) = fixture();
        match protection {
            "district" => {
                district(
                    &mut sim.game,
                    foreign,
                    STOLEN,
                    DistrictKind::Campus,
                    ConstructionStatus::Complete,
                );
            }
            "wonder" => {
                sim.game.board.get_mut(STOLEN).unwrap().wonder = Some(WonderKind::Pyramids);
                sim.game.world.wonders.insert(WonderKind::Pyramids, foreign);
            }
            "city" => {
                city(&sim.rules, &mut sim.game, FOREIGN, STOLEN);
            }
            "alliance" => {
                sim.game.systems.diplomacy.alliances.insert(
                    Diplomacy::key(DUTCH, FOREIGN),
                    c6_sim::diplomacy::Alliance {
                        a: DUTCH,
                        b: FOREIGN,
                        kind: c6_sim::diplomacy::AllianceKind::Cultural,
                        experience: 0,
                        until: 100,
                        boost_elapsed: 0,
                    },
                );
            }
            _ => unreachable!(),
        }
        select(&mut sim, own, harbor(DistrictKind::Harbor));
        finish(&mut sim, own);
        assert_eq!(
            sim.game.board.get(STOLEN).unwrap().owner,
            Some(FOREIGN),
            "{protection}"
        );
    }
    // A Harbor in the third ring cannot annex the fourth ring.
    let (mut sim, own, foreign, _) = fixture();
    claim(&mut sim.game, own, STOLEN);
    claim(&mut sim.game, foreign, PlotId(64));
    sim.game.board.get_mut(STOLEN).unwrap().terrain = Terrain::Coast;
    select(
        &mut sim,
        own,
        Production::District {
            kind: DistrictKind::Harbor,
            plot: STOLEN,
            layout: Default::default(),
        },
    );
    finish(&mut sim, own);
    assert_eq!(sim.game.board.get(PlotId(64)).unwrap().owner, Some(FOREIGN));
}

#[test]
fn installed_trait_and_harbor_replacement_authority_not_leader_name() {
    for enabled in [false, true] {
        let (mut sim, own, _, _) = fixture();
        let r = Arc::make_mut(&mut sim.rules);
        r.civilizations
            .get_mut(CivilizationKind::Netherlands)
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::GroteRivieren)));
        if enabled {
            sim.game.players.get_mut(DUTCH).unwrap().civilization =
                Some(PlayerCivilization::Major(CivilizationKind::Rome));
            sim.game.players.get_mut(DUTCH).unwrap().leader = Some(LeaderKind::Trajan);
            r.civilizations
                .get_mut(CivilizationKind::Rome)
                .unwrap()
                .abilities
                .push(Ability::Rule(Trait::GroteRivieren));
        }
        r.districts.insert(
            DistrictKind::Ikanda,
            r.districts[DistrictKind::Harbor].clone(),
        );
        r.unique_districts.insert(
            DistrictKind::Ikanda,
            UniqueDistrict {
                civilization: Some(if enabled {
                    CivilizationKind::Rome
                } else {
                    CivilizationKind::Netherlands
                }),
                leader: None,
                replaces: Some(DistrictKind::Harbor),
                constructible: true,
            },
        );
        // The fixture extends the district catalog after setup. Rebuild the
        // stock owner quotes so the new district has a price for each owner.
        sim.game.systems.district_pricing = Default::default();
        c6_sim::district_pricing::initialize(r, &mut sim.game);
        select(&mut sim, own, harbor(DistrictKind::Ikanda));
        finish(&mut sim, own);
        assert_eq!(
            sim.game.board.get(STOLEN).unwrap().owner,
            Some(if enabled { DUTCH } else { FOREIGN })
        );
    }
}

#[test]
fn legal_gold_purchase_of_new_or_paused_harbor_triggers_completion() {
    for paused in [false, true] {
        let (mut sim, own, _, _) = fixture();
        let item = harbor(DistrictKind::Harbor);
        if paused {
            select(&mut sim, own, item.clone());
            select(&mut sim, own, Production::Unit(UnitKind::Scout.into()));
        }
        let p = sim.game.players.get_mut(DUTCH).unwrap();
        p.gold.set_cents(1_000_000);
        p.governors.push(Governor {
            city: Some(own),
            promotions: [
                Promotion::Harbormaster,
                Promotion::TaxCollector,
                Promotion::Contractor,
            ]
            .into(),
            established_turn: sim.game.turn,
            stock_establishment: Some(StockGovernorEstablishment {
                tenure: [(own, GovernorKind::Reyna.establishment())].into(),
                ..Default::default()
            }),
            ..Governor::new(GovernorKind::Reyna)
        });
        sim.game.cities.get_mut(own).unwrap().governor = Some(GovernorKind::Reyna);
        let cmd = Command::Purchase {
            city: own,
            item,
            currency: Currency::Gold,
        };
        sim.validate(DUTCH, &cmd).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        sim.execute(DUTCH, cmd.clone()).unwrap();
        replay.execute(DUTCH, cmd.clone()).unwrap();
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
        assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
        assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(DUTCH));
        let after = sim.snapshot_json().unwrap();
        assert!(sim.execute(DUTCH, cmd).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), after);
    }
}

#[test]
fn flood_defense_bonus_is_scoped_installed_and_follows_current_city_owner() {
    let (mut sim, own, _, _) = fixture();
    let dam = Production::District {
        kind: DistrictKind::Dam,
        plot: TRIGGER,
        layout: Default::default(),
    };
    for item in [
        dam.clone(),
        Production::Building(BuildingKind::FloodBarrier),
    ] {
        sim.game.cities.get_mut(own).unwrap().production = Some(item.clone());
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, own, 100),
            150
        );
        Arc::make_mut(&mut sim.rules)
            .civilizations
            .get_mut(CivilizationKind::Netherlands)
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::GroteRivieren)));
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, own, 100),
            100
        );
        Arc::make_mut(&mut sim.rules)
            .civilizations
            .get_mut(CivilizationKind::Netherlands)
            .unwrap()
            .abilities
            .push(Ability::Rule(Trait::GroteRivieren));
    }
    // Similar buildings and other infrastructure do not receive the flood-defense modifier.
    for item in [
        Production::Building(BuildingKind::Monument),
        harbor(DistrictKind::Harbor),
        Production::Unit(UnitKind::Warrior.into()),
    ] {
        sim.game.cities.get_mut(own).unwrap().production = Some(item);
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, own, 100),
            100
        );
    }
    let r = Arc::make_mut(&mut sim.rules);
    r.buildings.insert(
        BuildingKind::Granary,
        r.buildings[BuildingKind::FloodBarrier].clone(),
    );
    r.unique_content.buildings.insert(
        BuildingKind::Granary,
        c6_sim::civilization::UniqueBuilding {
            civilization: Some(CivilizationKind::Netherlands),
            leader: None,
            replaces: Some(BuildingKind::FloodBarrier),
            constructible: true,
        },
    );
    sim.game.cities.get_mut(own).unwrap().production =
        Some(Production::Building(BuildingKind::Granary));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, own, 100),
        150
    );
    engine::transfer_city(&sim.rules, &mut sim.game, own, FOREIGN).unwrap();
    sim.game.cities.get_mut(own).unwrap().production =
        Some(Production::Building(BuildingKind::Granary));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, own, 100),
        100
    );
    Arc::make_mut(&mut sim.rules)
        .civilizations
        .get_mut(
            sim.game
                .players
                .get(FOREIGN)
                .unwrap()
                .major_civilization()
                .unwrap(),
        )
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::GroteRivieren));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, own, 100),
        150
    );
}

#[test]
fn captured_unfinished_harbor_uses_new_owner_at_completion() {
    let (mut sim, own, _, _) = fixture();
    let empty = neutral(&sim);
    select(&mut sim, own, harbor(DistrictKind::Harbor));
    engine::transfer_city(&sim.rules, &mut sim.game, own, FOREIGN).unwrap();
    production::select(&sim.rules, &mut sim.game, own, harbor(DistrictKind::Harbor)).unwrap();
    finish(&mut sim, own);
    assert_eq!(sim.game.board.get(empty).unwrap().owner, None);
}

#[test]
fn whole_city_capture_retains_the_park_for_its_new_owner() {
    use c6_sim::culture;
    let (mut sim, _, foreign, _) = fixture();
    let plots = [STOLEN, PlotId(64), PlotId(49), PlotId(77)];
    for plot in plots {
        claim(&mut sim.game, foreign, plot);
        sim.game.board.get_mut(plot).unwrap().appeal = 3;
    }
    sim.game.systems.culture.parks.push(culture::Park {
        city: foreign,
        plots,
    });
    engine::transfer_city(&sim.rules, &mut sim.game, foreign, DUTCH).unwrap();
    assert_eq!(sim.game.systems.culture.parks.len(), 1);
    assert!(culture::tourism_sources_in_city(&sim.rules, &sim.game, DUTCH, foreign).secular > 0);
    assert_eq!(culture::tourism(&sim.rules, &sim.game, FOREIGN), 0);
    assert!(
        plots
            .iter()
            .all(|p| sim.game.board.get(*p).unwrap().owner == Some(DUTCH))
    );
}

#[test]
fn annexing_the_south_tip_changes_the_park_host_and_keeps_its_designator() {
    use c6_sim::{
        culture,
        environment::{Age, Dedication},
    };
    let (mut sim, own, foreign, _) = fixture();
    sim.game
        .players
        .get_mut(DUTCH)
        .unwrap()
        .technologies
        .remove(&TechnologyId::Computers);
    let south = PlotId(77);
    let plots = [STOLEN, PlotId(64), PlotId(49), south];
    for plot in plots {
        claim(&mut sim.game, foreign, plot);
        sim.game.board.get_mut(plot).unwrap().appeal = 3;
    }
    sim.game.systems.culture.parks.push(culture::Park {
        city: foreign,
        plots,
    });
    sim.game
        .systems
        .culture
        .park_designators
        .insert(south, FOREIGN);
    let era = sim
        .game
        .systems
        .environment
        .eras
        .entry(FOREIGN)
        .or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::WishYouWereHere);
    claim(&mut sim.game, own, south);
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let signed_appeal: i64 = plots
        .into_iter()
        .map(|plot| i64::from(c6_sim::geography::appeal_value(&replay.game, plot)))
        .sum();
    assert!(signed_appeal > 0);
    assert_eq!(
        culture::tourism_sources_in_city(&replay.rules, &replay.game, DUTCH, own).secular,
        signed_appeal * 200
    );
    assert_eq!(culture::tourism(&replay.rules, &replay.game, FOREIGN), 0);
    culture::on_city_removed(&mut replay.game, foreign);
    assert_eq!(replay.game.systems.culture.parks.len(), 1);
    culture::on_city_removed(&mut replay.game, own);
    assert!(replay.game.systems.culture.parks.is_empty());
    assert!(replay.game.systems.culture.park_designators.is_empty());
    assert!(
        plots
            .into_iter()
            .all(|plot| !culture::protected_plot(&replay.game, plot))
    );
}
