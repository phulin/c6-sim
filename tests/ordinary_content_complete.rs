use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    engine::{GameEvent, ProductionSource},
    geography::ContinentId,
    hex::Board,
    ids::*,
    model::*,
    ordinary_content as ordinary,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    store::Store,
    yields::Yields,
};
fn fixture() -> (Ruleset, Game, CityId) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(12, 10, false, Plot::default());
    game.cities = Store::new();
    game.districts = Store::new();
    game.units = Default::default();
    for (_, p) in game.players.iter_mut() {
        p.cities.clear();
        p.units.clear();
        p.capital = None;
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
    }
    let tiles = game.board.ids().collect();
    let city = game.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(65),
        population: 10,
        territory: tiles,
        loyalty: 100,
        ..City::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
    game.players.get_mut(PlayerId(0)).unwrap().capital = Some(city);
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut game.board.plots {
        plot.owner = Some(PlayerId(0));
    }
    game.board.get_mut(PlotId(65)).unwrap().city = Some(city);
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot: PlotId(65),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    (rules, game, city)
}
fn policies(rules: &mut Ruleset, game: &mut Game, keys: &[PolicyKind]) {
    let p = game.players.get_mut(PlayerId(0)).unwrap();
    p.policies = keys.iter().copied().collect();
    for key in keys {
        if let Some(civic) = &rules.policies[*key].requirements.civic {
            p.civics.insert(civic.clone());
            p.civic_research.investments.remove(&(*civic).into());
        }
        if let Some(tech) = &rules.policies[*key].requirements.technology {
            p.technologies.insert(tech.clone());
            p.research.investments.remove(&(*tech).into());
        }
    }
    configuration_fixture::neutral_government(
        rules,
        game,
        PlayerId(0),
        [0, 0, 0, keys.len() as u32],
    );
}
fn district(
    game: &mut Game,
    city: CityId,
    key: DistrictKind,
    plot: PlotId,
    buildings: &[BuildingKind],
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        kind: key,
        plot,
        buildings: buildings.iter().copied().collect(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn completion(game: &mut Game, rules: &Ruleset, city: CityId, key: WonderKind, plot: PlotId) {
    game.world.wonders.insert(key, city);
    game.board.get_mut(plot).unwrap().wonder = Some(key);
    ordinary::on_event(
        rules,
        game,
        &GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city,
            item: Production::Wonder {
                kind: key,
                plot,
                layout: Default::default(),
            },
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
}
#[test]
fn housing_and_production_apply_only_to_their_bounded_selectors() {
    let (mut r, mut g, c) = fixture();
    policies(
        &mut r,
        &mut g,
        &[
            PolicyKind::Insulae,
            PolicyKind::Liberalism,
            PolicyKind::Colonization,
            PolicyKind::Veterancy,
        ],
    );
    district(&mut g, c, DistrictKind::Campus, PlotId(64), &[]);
    assert_eq!(ordinary::housing(&r, &g, c), 0);
    district(&mut g, c, DistrictKind::HolySite, PlotId(66), &[]);
    assert_eq!(ordinary::housing(&r, &g, c), 1);
    assert_eq!(ordinary::amenities(&r, &g, c), 1);
    use c6_sim::production_rules::{ProductionRuleSource, adapter::unit_production_breakdown};
    let colonization = ProductionRuleSource::Policy(PolicyKind::Colonization);
    let colonization_percent = |unit| {
        unit_production_breakdown(&r, &g, c, unit, 100)
            .unwrap()
            .contributions
            .into_iter()
            .filter(|c| c.source == colonization)
            .map(|c| c.percent)
            .sum::<i32>()
    };
    assert_eq!(colonization_percent(UnitKind::Settler), 50);
    assert_eq!(colonization_percent(UnitKind::Warrior), 0);
    assert_eq!(
        ordinary::production_percent(&r, &g, c, &Production::Building(BuildingKind::Barracks)),
        30
    );
    assert_eq!(
        ordinary::production_percent(&r, &g, c, &Production::Building(BuildingKind::Library)),
        0
    );
}
#[test]
fn buildings_receive_independent_population_and_adjacency_thresholds() {
    let (mut r, mut g, c) = fixture();
    let center = g.cities.get(c).unwrap().districts[0];
    g.board.get_mut(PlotId(65)).unwrap().district = Some(center);
    for (card, family, building, bonus) in [
        (
            PolicyKind::FreeMarket,
            DistrictKind::CommercialHub,
            BuildingKind::Market,
            Yields {
                gold: 50,
                ..Yields::ZERO
            },
        ),
        (
            PolicyKind::GrandOpera,
            DistrictKind::TheaterSquare,
            BuildingKind::Amphitheater,
            Yields {
                culture: 50,
                ..Yields::ZERO
            },
        ),
        (
            PolicyKind::Rationalism,
            DistrictKind::Campus,
            BuildingKind::Library,
            Yields {
                science: 50,
                ..Yields::ZERO
            },
        ),
        (
            PolicyKind::Simultaneum,
            DistrictKind::HolySite,
            BuildingKind::Shrine,
            Yields {
                faith: 50,
                ..Yields::ZERO
            },
        ),
    ] {
        let plot = PlotId(64);
        let placed = district(&mut g, c, family, plot, &[building]);
        policies(&mut r, &mut g, &[card]);
        for (population, adjacency, expected) in [
            (14, 300, Yields::ZERO),
            (15, 300, bonus),
            (14, 400, bonus),
            (15, 400, bonus + bonus),
        ] {
            g.cities.get_mut(c).unwrap().population = population;
            r.districts
                .get_mut(DistrictKind::CityCenter)
                .unwrap()
                .adjacency_contribution_percent = adjacency;
            assert_eq!(
                ordinary::building_yield_percent(&r, &g, c, family),
                expected,
                "{card}"
            );
        }
        assert_eq!(
            ordinary::building_yield_percent(&r, &g, c, DistrictKind::CityCenter),
            Yields::ZERO
        );
        g.districts.get_mut(placed).unwrap().pillaged = true;
        assert_eq!(
            ordinary::building_yield_percent(&r, &g, c, family),
            bonus,
            "{card}"
        );
        g.cities
            .get_mut(c)
            .unwrap()
            .districts
            .retain(|&id| id != placed);
        g.districts.remove(placed);
        g.board.get_mut(plot).unwrap().district = None;
    }
}

#[test]
fn petra_and_etemenanki_preserve_city_and_feature_scopes() {
    let (r, mut g, c) = fixture();
    let plot = PlotId(1);
    g.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    completion(&mut g, &r, c, WonderKind::Petra, PlotId(2));
    let y = ordinary::plot_yields(&r, &g, c, plot);
    assert_eq!((y.food, y.production, y.gold), (200, 100, 200));
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
    assert_eq!(
        ordinary::plot_yields(&r, &g, c, plot),
        c6_sim::yields::Yields::ZERO
    );
    completion(&mut g, &r, c, WonderKind::Etemenanki, PlotId(3));
    let y = ordinary::plot_yields(&r, &g, c, plot);
    assert_eq!((y.science, y.production), (100, 100));
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    let y = ordinary::plot_yields(&r, &g, c, plot);
    assert_eq!((y.science, y.production), (200, 200)); // Petra remains active on desert marsh.
}

#[test]
fn hippodrome_district_and_building_grants_record_training_strength() {
    let (rules, mut opening, city) = fixture();
    let actor = PlayerId(0);
    let player = opening.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Byzantium));
    player.leader = Some(LeaderKind::BasilIi);
    player.technologies.insert(TechnologyId::Wheel);
    let plot = PlotId(66);
    district(
        &mut opening,
        city,
        DistrictKind::Hippodrome,
        plot,
        &[BuildingKind::Arena],
    );

    for item in [
        Production::District {
            kind: DistrictKind::Hippodrome,
            plot,
            layout: Default::default(),
        },
        Production::Building(BuildingKind::Arena),
    ] {
        let mut game = opening.clone();
        c6_sim::civilization::complete::on_event(
            &rules,
            &mut game,
            GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
        let (_, unit) = game.units.iter().next().unwrap();
        assert_eq!(unit.kind, UnitKind::HeavyChariot);
        assert_eq!(
            game.systems.tactics.strongest_melee[&actor],
            rules.units[UnitKind::HeavyChariot].melee,
        );
    }
}

#[test]
fn emancipation_district_and_building_grants_record_base_strength() {
    let (rules, mut opening, city) = fixture();
    let actor = PlayerId(0);
    let player = opening.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
    player.leader = Some(LeaderKind::AbrahamLincoln);
    player.technologies.insert(TechnologyId::Apprenticeship);
    let plot = PlotId(66);
    district(
        &mut opening,
        city,
        DistrictKind::IndustrialZone,
        plot,
        &[BuildingKind::Workshop],
    );

    for item in [
        Production::District {
            kind: DistrictKind::IndustrialZone,
            plot,
            layout: Default::default(),
        },
        Production::Building(BuildingKind::Workshop),
    ] {
        let mut game = opening.clone();
        c6_sim::civilization::complete::on_event(
            &rules,
            &mut game,
            GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
        let (id, unit) = game.units.iter().next().unwrap();
        assert_eq!(unit.kind, UnitKind::ManAtArms);
        assert!(game.systems.civilization.units[&id].emancipation);
        assert_eq!(
            game.systems.tactics.strongest_melee[&actor],
            rules.units[UnitKind::ManAtArms].melee,
        );
    }
}

#[test]
fn pax_britannica_foreign_continent_grant_records_base_strength() {
    let (rules, mut game, capital) = fixture();
    let actor = PlayerId(0);
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::England));
    player.leader = Some(LeaderKind::Victoria);
    player.technologies.insert(TechnologyId::Apprenticeship);

    let home = game.cities.get(capital).unwrap().plot;
    let plot = PlotId(30);
    game.systems
        .geography
        .continents
        .insert(home, ContinentId(0));
    game.systems
        .geography
        .continents
        .insert(plot, ContinentId(1));
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().cities.push(city);
    game.board.get_mut(plot).unwrap().city = Some(city);
    c6_sim::civilization::complete::on_event(
        &rules,
        &mut game,
        GameEvent::CityFounded { actor, city },
    );

    let (_, unit) = game.units.iter().next().unwrap();
    assert_eq!(unit.kind, UnitKind::ManAtArms);
    assert_eq!(unit.plot, plot);
    assert_eq!(
        game.systems.tactics.strongest_melee[&actor],
        rules.units[UnitKind::ManAtArms].melee,
    );
}

#[test]
fn ordinary_building_abilities_have_live_yield_housing_and_pillage_consumers() {
    let (r, mut g, c) = fixture();
    let cc = g.cities.get(c).unwrap().districts[0];
    g.districts
        .get_mut(cc)
        .unwrap()
        .buildings
        .extend([BuildingKind::Monument, BuildingKind::WaterMill]);
    assert_eq!(ordinary::city_yields(&r, &g, c).culture, 100);
    g.cities.get_mut(c).unwrap().loyalty = 99;
    assert_eq!(ordinary::city_yields(&r, &g, c).culture, 0);
    let farm = PlotId(2);
    g.board.get_mut(farm).unwrap().resource = Some(ResourceKind::Wheat);
    g.board.get_mut(farm).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert_eq!(ordinary::plot_yields(&r, &g, c, farm).food, 100);
    let coast = PlotId(64);
    g.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let harbor = district(
        &mut g,
        c,
        DistrictKind::Harbor,
        coast,
        &[
            BuildingKind::Lighthouse,
            BuildingKind::Shipyard,
            BuildingKind::Seaport,
        ],
    );
    let worked_coast = PlotId(63);
    g.board.get_mut(worked_coast).unwrap().terrain = Terrain::Coast;
    let y = ordinary::plot_yields(&r, &g, c, worked_coast);
    assert_eq!((y.food, y.production, y.gold), (100, 100, 200));
    assert_eq!(ordinary::housing(&r, &g, c), 2);
    assert!(g.districts.get_mut(harbor).unwrap().buildings.pillage_all());
    assert_eq!(
        ordinary::plot_yields(&r, &g, c, worked_coast),
        c6_sim::yields::Yields::ZERO
    );
    assert_eq!(ordinary::housing(&r, &g, c), 0);
}
#[test]
fn policy_projection_and_loadout_validation_share_slots_and_missing_effect_reasons() {
    let (r, mut g, c) = fixture();
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civics.extend([CivicId::CodeOfLaws, CivicId::ColdWar]);
    let rng = g.rng.clone();
    let view = ordinary::policy_loadout(&r, &g, PlayerId(0)).unwrap();
    assert_eq!(
        view.cards
            .iter()
            .find(|p| p.key == PolicyKind::Cryptography)
            .unwrap()
            .unavailable_reason,
        None
    );
    assert_eq!(
        ordinary::policy_loadout_allowed(&r, &g, PlayerId(0), &[PolicyKind::Cryptography]),
        Err("government has no matching policy slot".into())
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &[PolicyKind::Discipline, PolicyKind::UrbanPlanning]
        )
        .is_ok()
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &[PolicyKind::UrbanPlanning, PolicyKind::Discipline]
        )
        .is_ok()
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &[
                PolicyKind::Discipline,
                PolicyKind::UrbanPlanning,
                PolicyKind::GodKing
            ]
        )
        .is_err()
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &[PolicyKind::Discipline, PolicyKind::Discipline]
        )
        .is_err()
    );
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
    p.leader = Some(LeaderKind::TeddyRoosevelt);
    p.government = Some(GovernmentKind::Democracy);
    p.government_history = c6_sim::government::initial_history(p.government);
    p.last_adopted_government_by_tier = c6_sim::government::initial_tier_history(&r, p.government);
    for key in [
        WonderKind::Alhambra,
        WonderKind::BigBen,
        WonderKind::PotalaPalace,
        WonderKind::ForbiddenCity,
    ] {
        g.world.wonders.insert(key, c);
    }
    let gov = &r.governments[GovernmentKind::Democracy];
    assert_eq!(
        ordinary::policy_slots(&r, &g, PlayerId(0)).unwrap(),
        [
            gov.military_slots + 1,
            gov.economic_slots + 1,
            0,
            gov.wildcard_slots + gov.diplomatic_slots + 2
        ]
    );
    assert_eq!(rng, g.rng);
}
#[test]
fn projected_policy_status_does_not_reveal_hidden_opponent_state() {
    let (r, g, _) = fixture();
    let mut other = g.clone();
    let opponent = other.players.get_mut(PlayerId(1)).unwrap();
    opponent.gold.set_cents(123456);
    opponent.faith = 98765.into();
    opponent.policies.insert(PolicyKind::Cryptography);
    opponent
        .civics
        .extend(r.civics.keys().filter_map(|key| key.civic()));
    assert_eq!(
        ordinary::policy_loadout(&r, &g, PlayerId(0)).unwrap(),
        ordinary::policy_loadout(&r, &other, PlayerId(0)).unwrap()
    );
}
#[test]
fn dark_cards_use_world_era_and_capital_effects_use_current_capital_identity() {
    let (mut r, mut g, c) = fixture();
    g.world.era = Era::Classical;
    g.players.get_mut(PlayerId(0)).unwrap().era = Era::Future;
    g.systems
        .environment
        .eras
        .entry(PlayerId(0))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), PolicyKind::Monasticism).is_ok());
    g.world.era = Era::Industrial;
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), PolicyKind::Monasticism).is_err());
    let former = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(1),
        plot: PlotId(3),
        ..City::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(former);
    g.players.get_mut(PlayerId(1)).unwrap().capital_identity =
        Some(c6_sim::capital::CapitalIdentity {
            first_founded_plot: PlotId(3),
            domination_city: former,
        });
    policies(&mut r, &mut g, &[PolicyKind::GodKing]);
    assert_eq!(ordinary::city_yields(&r, &g, c).gold, 100);
    assert_eq!(ordinary::city_yields(&r, &g, former).gold, 0);
}
#[test]
fn wonder_history_survives_raze_and_still_triggers_apadana() {
    let (mut r, mut g, c) = fixture();
    r.wonders.insert(
        WonderKind::Oracle,
        c6_sim::rules::WonderDef {
            name: "Fixture".into(),
            cost: 100,
            ..Default::default()
        },
    );
    g.world.wonders.insert(WonderKind::Apadana, c);
    completion(&mut g, &r, c, WonderKind::Oracle, PlotId(4));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().unassigned_envoys, 2);
    g.world.wonders.remove(&WonderKind::Oracle);
    assert!(ordinary::wonder_previously_built(&g, WonderKind::Oracle));
    ordinary::on_event(
        &r,
        &mut g,
        &GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city: c,
            item: Production::Wonder {
                kind: WonderKind::Oracle,
                plot: PlotId(4),
                layout: Default::default(),
            },
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
    assert_eq!(g.players.get(PlayerId(0)).unwrap().unassigned_envoys, 2);
}

#[test]
fn snapshot_identity_includes_wonder_placement_effects_and_grants() {
    use c6_sim::engine::Simulator;
    use c6_sim::ordinary_content::{WonderEffect, WonderGrant, WonderPlacement};
    use std::sync::Arc;

    let rules = Arc::new(stock_ruleset());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let snapshot = Simulator::new(rules.clone(), game)
        .unwrap()
        .snapshot_json()
        .unwrap();
    let identical = serde_json::from_str(&serde_json::to_string(rules.as_ref()).unwrap()).unwrap();
    assert!(Simulator::from_snapshot_json(Arc::new(identical), &snapshot).is_ok());

    let mut changed = rules.as_ref().clone();
    changed
        .wonders
        .get_mut(WonderKind::Pyramids)
        .unwrap()
        .placement
        .push(WonderPlacement::Hills);
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
    let mut changed = rules.as_ref().clone();
    changed
        .wonders
        .get_mut(WonderKind::Pyramids)
        .unwrap()
        .effects = vec![WonderEffect::BuilderCharges(3)];
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
    let mut changed = rules.as_ref().clone();
    changed
        .wonders
        .get_mut(WonderKind::Pyramids)
        .unwrap()
        .grants
        .push(WonderGrant::Envoys(1));
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
}
