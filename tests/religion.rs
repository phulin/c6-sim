use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    religion::{self, BeliefId, Command},
    setup::{GameConfig, new_game},
    systems,
    yields::Yields,
};

fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId, CityId) {
    let mut r = stock_ruleset();
    religion::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let a = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(10),
        population: 4,
        ..Default::default()
    });
    let b = g.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(11),
        population: 4,
        ..Default::default()
    });
    for (p, c) in [(PlayerId(0), a), (PlayerId(1), b)] {
        g.players.get_mut(p).unwrap().cities.push(c);
        g.players.get_mut(p).unwrap().faith = 100000.into();
        g.players
            .get_mut(p)
            .unwrap()
            .visible
            .extend([PlotId(10), PlotId(11)]);
        let d = g.districts.insert(District {
            city: c,
            kind: DistrictKind::HolySite,
            plot: g.cities.get(c).unwrap().plot,
            buildings: [BuildingKind::Shrine, BuildingKind::Temple].into(),
            ..Default::default()
        });
        g.cities.get_mut(c).unwrap().districts.push(d);
    }
    (r, g, a, b)
}
fn add_unit(
    g: &mut Game,
    owner: PlayerId,
    plot: PlotId,
    kind: UnitKind,
    religion: Option<ReligionId>,
    charges: u32,
) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        plot,
        kind,
        religion,
        charges,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        religious_strength: 110,
        ..Default::default()
    });
    g.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn found(r: &c6_sim::rules::Ruleset, g: &mut Game, city: CityId) -> ReligionId {
    religion::apply(
        r,
        g,
        PlayerId(0),
        Command::SelectPantheon {
            belief: BeliefId::GodOfTheSea,
        },
    );
    let prophet = add_unit(
        g,
        PlayerId(0),
        g.cities.get(city).unwrap().plot,
        UnitKind::GreatProphet,
        None,
        0,
    );
    let cmd = Command::Found {
        prophet,
        city,
        name: "Chosen Faith".into(),
        additional_belief: BeliefId::Tithe,
        follower: BeliefId::ChoralMusic,
    };
    assert!(religion::validate(r, g, PlayerId(0), &cmd).is_ok());
    religion::apply(r, g, PlayerId(0), cmd);
    g.players.get(PlayerId(0)).unwrap().religion.unwrap()
}

#[test]
fn theology_at_peace_uses_only_gameplay_rng_and_replays() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let other = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Other".into(),
        ..Default::default()
    });
    let attacker = add_unit(
        &mut g,
        PlayerId(0),
        PlotId(10),
        UnitKind::Apostle,
        Some(faith),
        3,
    );
    let defender = add_unit(
        &mut g,
        PlayerId(1),
        PlotId(11),
        UnitKind::Missionary,
        Some(other),
        3,
    );
    g.units.get_mut(defender).unwrap().hp = 1;
    let cmd = Command::TheologicalCombat { attacker, defender };
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    let mut expected_rng = g.rng.clone();
    for _ in 0..2 {
        expected_rng.gameplay.below(12).unwrap();
    }
    let mut replay = g.clone();
    religion::apply(&r, &mut g, PlayerId(0), cmd.clone());
    religion::apply(&r, &mut replay, PlayerId(0), cmd);
    assert_eq!(g.rng, expected_rng);
    assert!(matches!(
        g.flow.pending_events.back(),
        Some(c6_sim::engine::GameEvent::TheologicalCombat {
            actor: PlayerId(0),
            attacker: event_attacker,
            defender: event_defender,
            defender_owner: PlayerId(1),
            defender_killed: true,
            plot: PlotId(11),
        }) if *event_attacker == attacker && *event_defender == defender
    ));
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert!(!g.units.contains(defender));
}

fn theological_combat_fixture() -> (c6_sim::rules::Ruleset, Game, UnitId, UnitId) {
    let (rules, mut game, home, _) = fixture();
    let faith = found(&rules, &mut game, home);
    let rival = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Rival".into(),
        ..Default::default()
    });
    let from = PlotId(10);
    let to = PlotId(11);
    for plot in [from, to] {
        *game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    assert!(game.board.set_river(from, to, false));
    assert!(game.board.set_cliff(from, to, false));
    let attacker = add_unit(
        &mut game,
        PlayerId(0),
        from,
        UnitKind::Apostle,
        Some(faith),
        3,
    );
    let defender = add_unit(
        &mut game,
        PlayerId(1),
        to,
        UnitKind::Missionary,
        Some(rival),
        3,
    );
    (rules, game, attacker, defender)
}

#[test]
fn pantheon_plot_yields_use_the_selected_owner_and_installed_rules() {
    use c6_sim::{
        modifier::{Operation::Add, RecipientCondition::OperatingImprovement, Value},
        query,
        rules::BeliefDef,
    };
    let (mut r, mut g, city, _) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let plot = PlotId(12);
    *g.board.get_mut(plot).unwrap() = Plot {
        owner: Some(owner),
        terrain: Terrain::Coast,
        resource: Some(ResourceKind::Fish),
        improvement: Some(Improvement {
            kind: ImprovementKind::FishingBoats,
            pillaged: false,
        }),
        ..Default::default()
    };
    let before = query::tile_yields(&r, &g, plot);
    for (player, key) in [
        (owner, BeliefId::GodOfTheSea),
        (rival, BeliefId::GodOfTheOpenSky),
    ] {
        religion::apply(&r, &mut g, player, Command::SelectPantheon { belief: key });
    }
    let yield_bonus = Yields {
        production: 100,
        ..Yields::ZERO
    };
    assert_eq!(query::tile_yields(&r, &g, plot), before + yield_bonus);
    assert_eq!(religion::plot_yields(&r, &g, rival, plot), Yields::ZERO);

    let mut legacy = r.clone();
    legacy.beliefs.insert(
        BeliefId::GodOfTheSea,
        serde_json::from_str::<BeliefDef>(r#"{"name":"God of the Sea","modifiers":[]}"#).unwrap(),
    );
    assert_eq!(religion::plot_yields(&legacy, &g, owner, plot), yield_bonus);

    r.beliefs
        .get_mut(BeliefId::GodOfTheSea)
        .unwrap()
        .modifier_rules[0]
        .operations = vec![Add(Value::Gold(175))];
    assert_eq!(
        query::tile_yields(&r, &g, plot),
        before
            + Yields {
                gold: 175,
                ..Yields::ZERO
            }
    );
    let rival_rule = &mut r
        .beliefs
        .get_mut(BeliefId::GodOfTheOpenSky)
        .unwrap()
        .modifier_rules[0];
    rival_rule.conditions = vec![OperatingImprovement(ImprovementKind::FishingBoats)];
    g.board.get_mut(plot).unwrap().owner = Some(rival);
    assert_eq!(religion::plot_yields(&r, &g, owner, plot), Yields::ZERO);
    assert_eq!(religion::plot_yields(&r, &g, rival, plot).culture, 100);

    g.board.get_mut(plot).unwrap().owner = Some(owner);
    let holy_site = g.cities.get(city).unwrap().districts[0];
    let holy_site_plot = g.districts.get(holy_site).unwrap().plot;
    g.board.get_mut(holy_site_plot).unwrap().river = true;
    let plot_rule = r.beliefs[BeliefId::GodOfTheSea].modifier_rules[0].clone();
    let mut housing_rule = r.beliefs[BeliefId::RiverGoddess].modifier_rules[0].clone();
    housing_rule.operations = vec![Add(Value::Housing(4))];
    for key in [BeliefId::RiverGoddess, BeliefId::DivineSpark] {
        r.beliefs.get_mut(key).unwrap().modifier_rules = vec![plot_rule.clone()];
        g.players.get_mut(owner).unwrap().pantheon = Some(key);
        assert_eq!(religion::plot_yields(&r, &g, owner, plot).gold, 175);
        if key == BeliefId::RiverGoddess {
            assert_eq!(religion::housing(&r, &g, city), 2);
            assert_eq!(religion::amenities(&r, &g, city), 2);
            r.beliefs
                .get_mut(key)
                .unwrap()
                .modifier_rules
                .push(housing_rule.clone());
            assert_eq!(religion::housing(&r, &g, city), 4);
            assert_eq!(religion::amenities(&r, &g, city), 2);
        } else {
            assert_eq!(religion::great_person_bonus(&r, &g, city, "prophet"), 100);
        }
    }
}
#[test]
fn pantheon_plot_rules_distinguish_resource_classes_and_live_appeal() {
    let (r, mut g, _, _) = fixture();
    let owner = PlayerId(0);
    let plot = PlotId(12);
    *g.board.get_mut(plot).unwrap() = Plot {
        owner: Some(owner),
        terrain: Terrain::Grassland,
        hills: true,
        improvement: Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        }),
        ..Default::default()
    };
    g.players.get_mut(owner).unwrap().pantheon = Some(BeliefId::ReligiousIdols);
    let yields = |game: &_| religion::plot_yields(&r, game, owner, plot);
    for (resource, faith) in [
        (Some(ResourceKind::Copper), 200),
        (Some(ResourceKind::Diamonds), 200),
        (Some(ResourceKind::Iron), 0),
        (None, 0),
    ] {
        g.board.get_mut(plot).unwrap().resource = resource;
        assert_eq!(yields(&g).faith, faith);
    }

    g.players.get_mut(owner).unwrap().pantheon = Some(BeliefId::EarthGoddess);
    let current = c6_sim::geography::appeal_value(&g, plot);
    g.board.get_mut(plot).unwrap().appeal = 3 - current;
    assert_eq!(yields(&g).faith, 0);
    g.board.get_mut(plot).unwrap().appeal += 1;
    assert_eq!(yields(&g).faith, 100);
}
#[test]
fn pantheon_plot_validation_rejects_unsupported_declarations() {
    use c6_sim::{
        modifier::{Operation, RecipientCondition, RecipientKind, Value},
        validation::validate_game,
    };
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    validate_game(&rules, &game).unwrap();
    for invalid in [
        Operation::AddPercent(Value::Production(50)),
        Operation::Add(Value::Housing(2)),
    ] {
        let mut rules = rules.clone();
        rules
            .beliefs
            .get_mut(BeliefId::GodOfTheSea)
            .unwrap()
            .modifier_rules[0]
            .operations = vec![invalid];
        assert!(
            validate_game(&rules, &game)
                .unwrap_err()
                .contains("owned plot and additive yields")
        );
    }
    let mut rules = rules;
    let definition = rules.beliefs.get_mut(BeliefId::GodOfTheSea).unwrap();
    definition.modifier_rules[0]
        .conditions
        .push(RecipientCondition::AnyOf(vec![vec![]]));
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("alternatives must contain")
    );
    let rule = &mut rules
        .beliefs
        .get_mut(BeliefId::GodOfTheSea)
        .unwrap()
        .modifier_rules[0];
    rule.conditions.pop();
    rule.recipient = RecipientKind::City;
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("unsupported city Pantheon condition")
    );
}
#[test]
fn warrior_monks_purchase_gates_are_explicit() {
    let (r, mut g, a, _) = fixture();
    assert!(
        religion::beliefs()
            .iter()
            .any(|b| b.id == BeliefId::WarriorMonks)
    );
    let faith = found(&r, &mut g, a);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert(BeliefId::WarriorMonks);
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, UnitKind::WarriorMonk).is_ok());
    let saved_faith = g.players.get(PlayerId(0)).unwrap().faith.hundredths();
    g.players.get_mut(PlayerId(0)).unwrap().faith = 0.into();
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, UnitKind::WarriorMonk).is_err());
    g.players.get_mut(PlayerId(0)).unwrap().faith = saved_faith.into();
    let site = g.cities.get(a).unwrap().districts[0];
    g.districts
        .get_mut(site)
        .unwrap()
        .buildings
        .remove(BuildingKind::Temple);
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, UnitKind::WarriorMonk).is_err());
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::SelectPantheon {
                belief: BeliefId::FertilityRites
            }
        )
        .is_err()
    );
}
#[test]
fn founder_benefits_and_worship_category_are_exclusive() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let apostle = add_unit(
        &mut g,
        PlayerId(0),
        PlotId(10),
        UnitKind::Apostle,
        Some(faith),
        3,
    );
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Evangelize {
            apostle,
            belief: BeliefId::Mosque,
        },
    );
    let second = add_unit(
        &mut g,
        PlayerId(0),
        PlotId(10),
        UnitKind::Apostle,
        Some(faith),
        3,
    );
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Evangelize {
                apostle: second,
                belief: BeliefId::Wat
            }
        )
        .is_err()
    );
    let before = g.players.get(PlayerId(0)).unwrap().gold.cents();
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(g.players.get(PlayerId(0)).unwrap().gold.cents() > before);
    assert!(!religion::worship_building_allowed(
        &r,
        &g,
        a,
        BuildingKind::Wat
    ));
    assert!(religion::worship_building_allowed(
        &r,
        &g,
        a,
        BuildingKind::Mosque
    ));
}
#[test]
fn gathering_storm_beliefs_use_adjacency_housing_and_city_income() {
    let (mut r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let plot = g.cities.get(a).unwrap().plot;
    let neighbor = g.board.neighbors(plot)[0];
    g.board.get_mut(neighbor).unwrap().terrain = Terrain::Mountain;
    let base = c6_sim::query::district_adjacency(&r, &g, plot, DistrictKind::HolySite).faith;
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert(BeliefId::WorkEthic);
    assert_eq!(religion::city_yields(&r, &g, a).production, base);
    g.cities.get_mut(a).unwrap().population = 40;
    g.cities
        .get_mut(a)
        .unwrap()
        .religion_followers
        .insert(faith, 40);
    assert_eq!(religion::city_yields(&r, &g, a).production, base);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert(BeliefId::FeedTheWorld);
    assert_eq!(religion::housing(&r, &g, a), 4);
    assert_eq!(religion::city_yields(&r, &g, a).food, 600);
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold.cents() - gold, 300);

    let campus = g.districts.insert(District {
        city: a,
        kind: DistrictKind::Campus,
        plot: g.board.neighbors(plot)[1],
        ..Default::default()
    });
    let city = g.cities.get_mut(a).unwrap();
    city.districts.push(campus);
    city.religion_followers = [(faith, city.population)].into();
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert(BeliefId::ZenMeditation);
    let building_rule = r.beliefs[BeliefId::FeedTheWorld].modifier_rules[0].clone();
    r.beliefs
        .get_mut(BeliefId::ZenMeditation)
        .unwrap()
        .modifier_rules = vec![building_rule];
    assert_eq!(religion::amenities(&r, &g, a), 1);
    assert_eq!(religion::housing(&r, &g, a), 6);
    assert_eq!(religion::city_yields(&r, &g, a).food, 900);
}
#[test]
fn work_ethic_uses_local_followers_after_capture_and_dharma_applies_once() {
    let (rules, mut game, city, _) = fixture();
    let owner = PlayerId(0);
    let captor = PlayerId(1);
    for actor in [owner, captor] {
        let player = game.players.get_mut(actor).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
    }
    let district = game.cities.get(city).unwrap().districts[0];
    let plot = game.districts.get(district).unwrap().plot;
    game.board.get_mut(plot).unwrap().owner = Some(owner);
    game.board.get_mut(plot).unwrap().district = Some(district);
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    let adjacent = game.board.neighbors(plot);
    for neighbor in adjacent.iter().copied() {
        let tile = game.board.get_mut(neighbor).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
    }
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    let add_faith = |game: &mut Game, name: &str| {
        game.world.religions.insert(Religion {
            founder: captor,
            name: name.into(),
            beliefs: [BeliefId::WorkEthic].into(),
            holy_city: None,
        })
    };
    let faith = add_faith(&mut game, "Work Ethic");
    let duplicate = add_faith(&mut game, "Also Work Ethic");
    let production = |game: &Game| religion::city_yields(&rules, game, city).production;
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure = [(faith, 600)].into();
    religion::recompute_followers(state);
    assert_eq!(production(&game), 100);

    c6_sim::engine::transfer_city(&rules, &mut game, city, captor).unwrap();
    assert_eq!(production(&game), 100);
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure = [(faith, 100), (duplicate, 100)].into();
    religion::recompute_followers(state);
    assert_eq!(production(&game), 0);

    let player = game.players.get_mut(captor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::India));
    player.leader = Some(LeaderKind::Gandhi);
    assert_eq!(production(&game), 100);
}

#[test]
fn religious_community_grants_no_housing() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert(BeliefId::ReligiousCommunity);
    assert_eq!(religion::housing(&r, &g, a), 0);
}
#[test]
fn pantheon_rewards_are_atomic_and_growth_hooks_are_bonuses() {
    let (r, mut g, a, _) = fixture();
    assert_eq!(religion::border_growth_percent(&g, PlayerId(0)), 0);
    let cmd = Command::SelectPantheon {
        belief: BeliefId::ReligiousSettlements,
    };
    let before = serde_json::to_string(&g).unwrap();
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_err());
    religion::apply(&r, &mut g, PlayerId(0), cmd.clone());
    assert_eq!(serde_json::to_string(&g).unwrap(), before);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(a);
    let plot = g.cities.get(a).unwrap().plot;
    for id in std::iter::once(plot).chain(g.board.neighbors(plot)) {
        g.board.get_mut(id).unwrap().terrain = Terrain::Grassland;
    }
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    let n = g
        .units
        .iter()
        .filter(|(_, u)| u.kind == UnitKind::Settler && u.owner == PlayerId(0))
        .count();
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(
        g.units
            .iter()
            .filter(|(_, u)| u.kind == UnitKind::Settler && u.owner == PlayerId(0))
            .count(),
        n + 1
    );
    assert_eq!(religion::border_growth_percent(&g, PlayerId(0)), 15);
}
#[test]
fn religious_strength_and_moksha_pressure_have_executable_consumers() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    let other = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Other".into(),
        ..Default::default()
    });
    let attacker = add_unit(
        &mut g,
        PlayerId(0),
        PlotId(10),
        UnitKind::Apostle,
        Some(faith),
        3,
    );
    let defender = add_unit(
        &mut g,
        PlayerId(1),
        PlotId(11),
        UnitKind::Apostle,
        Some(other),
        3,
    );
    let cmd = Command::TheologicalCombat { attacker, defender };
    let mut control = g.clone();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::ReligiousStrength(15),
        });
    religion::apply(&r, &mut control, PlayerId(0), cmd.clone());
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(
        control.units.get(defender).unwrap().hp > g.units.get(defender).unwrap().hp,
        "the same exponential combat roll must deal more damage with +15 strength"
    );
    assert_eq!(g.rng, control.rng);
    g.cities.get_mut(b).unwrap().religious_pressure.clear();
    g.cities.get_mut(b).unwrap().religion_followers.clear();
    let mut control = g.clone();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            city: Some(a),
            established_turn: 0,
            ..Governor::new(GovernorKind::Moksha)
        });
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    religion::on_player_turn(&r, &mut control, PlayerId(0));
    assert_eq!(
        g.cities.get(b).unwrap().religious_pressure[&faith],
        control.cities.get(b).unwrap().religious_pressure[&faith] * 2
    );
}

fn assert_theological_damage(
    rules: &c6_sim::rules::Ruleset,
    game: &Game,
    attacker: UnitId,
    defender: UnitId,
    delta: i32,
) {
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    let mut rng = game.rng.gameplay.clone();
    let attack_roll = 24 + rng.below(12).unwrap();
    let defense_roll = 24 + rng.below(12).unwrap();
    let command = c6_sim::Command::System(systems::SystemCommand::Religion(
        Command::TheologicalCombat { attacker, defender },
    ));
    sim.execute(game.units.get(attacker).unwrap().owner, command)
        .unwrap();
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        100 - c6_sim::tactics::combat_damage(delta, attack_roll),
    );
    assert_eq!(
        sim.game.units.get(attacker).unwrap().hp,
        100 - c6_sim::tactics::combat_damage(-delta, defense_roll),
    );
}

#[test]
fn inquisition_grants_theological_strength_in_owned_territory() {
    use c6_sim::research::membership::CivicId;
    let (mut rules, mut game, attacker, defender) = theological_combat_fixture();
    let government = rules
        .governments
        .get_mut(GovernmentKind::Democracy)
        .unwrap();
    government.military_slots = 0;
    government.economic_slots = 0;
    government.diplomatic_slots = 0;
    government.wildcard_slots = 1;
    let owner = PlayerId(0);
    game.world.era = Era::Classical;
    game.systems.environment.eras.entry(owner).or_default().age = c6_sim::environment::Age::Dark;
    let player = game.players.get_mut(owner).unwrap();
    player.government = Some(GovernmentKind::Democracy);
    player
        .civics
        .extend([CivicId::CodeOfLaws, CivicId::Democracy]);

    let science = c6_sim::query::recurring_science_percent(&rules, &game, owner);
    game.players
        .get_mut(owner)
        .unwrap()
        .policies
        .insert(PolicyKind::Inquisition);
    assert_eq!(
        c6_sim::query::recurring_science_percent(&rules, &game, owner),
        science - 25
    );
    assert_theological_damage(&rules, &game, attacker, defender, 0);

    let from = game.units.get(attacker).unwrap().plot;
    game.board.get_mut(from).unwrap().owner = Some(owner);
    assert_theological_damage(&rules, &game, attacker, defender, 15);
}

#[test]
fn theological_holy_ground_uses_the_defenders_territory_and_live_majority() {
    let (rules, mut game, attacker, defender) = theological_combat_fixture();
    let foreign = game.players.get(PlayerId(1)).unwrap().cities[0];
    let attack_faith = game.units.get(attacker).unwrap().religion.unwrap();
    let defend_faith = game.units.get(defender).unwrap().religion.unwrap();

    let check_damage = |game: &Game, delta| {
        assert_theological_damage(&rules, game, attacker, defender, delta);
    };

    // The attacker's Holy City does not add attacking strength.
    check_damage(&game, 0);
    religion::force_majority(&mut game, foreign, defend_faith);
    check_damage(&game, -5);
    game.world
        .religions
        .get_mut(defend_faith)
        .unwrap()
        .holy_city = Some(foreign);
    check_damage(&game, -15);
    religion::force_majority(&mut game, foreign, attack_faith);
    check_damage(&game, 0);
}

#[test]
fn theological_lavras_use_the_strongest_matching_faith_output() {
    let (mut rules, mut game, attacker, defender) = theological_combat_fixture();
    let home = game.players.get(PlayerId(0)).unwrap().cities[0];
    let foreign = game.players.get(PlayerId(1)).unwrap().cities[0];
    let attack_faith = game.units.get(attacker).unwrap().religion.unwrap();
    let defend_faith = game.units.get(defender).unwrap().religion.unwrap();
    game.board = c6_sim::hex::Board::new(
        12,
        8,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Plot::default()
        },
    );
    game.systems.geography.wonders.clear();
    let (from, to, weaker, mountain) = (PlotId(41), PlotId(42), PlotId(43), PlotId(30));
    let nearby = game.board.neighbors(to);
    assert!(nearby.contains(&from) && nearby.contains(&weaker) && nearby.contains(&mountain));
    assert!(!game.board.neighbors(weaker).contains(&mountain));
    game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    game.units.get_mut(attacker).unwrap().plot = from;
    game.units.get_mut(defender).unwrap().plot = to;
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .extend([from, to]);

    let city = game.cities.get_mut(foreign).unwrap();
    city.territory.insert(to);
    let strongest = city.districts[0];
    let district = game.districts.get_mut(strongest).unwrap();
    district.plot = to;
    game.board.get_mut(to).unwrap().district = Some(strongest);
    game.board.get_mut(to).unwrap().owner = Some(PlayerId(1));

    let hostile = game.cities.get(home).unwrap().districts[0];
    let district = game.districts.get_mut(hostile).unwrap();
    district.plot = from;
    district.buildings.install(BuildingKind::Synagogue);
    game.board.get_mut(from).unwrap().district = Some(hostile);
    game.board.get_mut(from).unwrap().owner = Some(PlayerId(0));
    let second = game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(55),
        population: 4,
        territory: [weaker].into(),
        ..City::default()
    });
    let second_site = game.districts.insert(District {
        city: second,
        plot: weaker,
        kind: DistrictKind::HolySite,
        buildings: [BuildingKind::Shrine].into(),
        ..District::default()
    });
    game.cities
        .get_mut(second)
        .unwrap()
        .districts
        .push(second_site);
    game.board.get_mut(weaker).unwrap().district = Some(second_site);
    game.board.get_mut(weaker).unwrap().owner = Some(PlayerId(0));
    for kind in [DistrictKind::HolySite, DistrictKind::Lavra] {
        rules
            .districts
            .get_mut(kind)
            .unwrap()
            .adjacency_rules
            .retain(|rule| rule.source == c6_sim::rules::DistrictAdjacencySource::Mountain);
    }

    religion::force_majority(&mut game, foreign, defend_faith);
    religion::force_majority(&mut game, second, defend_faith);
    game.world
        .religions
        .get_mut(defend_faith)
        .unwrap()
        .holy_city = Some(foreign);
    let check_damage = |game: &Game, delta| {
        assert_theological_damage(&rules, game, attacker, defender, delta);
    };

    // Ordinary Holy Sites leave the defender's territorial +15.
    check_damage(&game, -15);
    for id in [strongest, hostile, second_site] {
        game.districts.get_mut(id).unwrap().kind = DistrictKind::Lavra;
    }
    let mut reserved = game.clone();
    let district = reserved.districts.get_mut(strongest).unwrap();
    district.construction = c6_sim::production::ConstructionStatus::Placed;
    district.buildings = BuildingInventory::default();
    reserved.districts.get_mut(second_site).unwrap().buildings = BuildingInventory::default();
    assert_eq!(
        c6_sim::query::district_adjacency(&rules, &reserved, to, DistrictKind::Lavra).faith,
        0
    );
    assert_eq!(
        c6_sim::query::starting_district_adjacency(&rules, &reserved, to, DistrictKind::Lavra)
            .faith,
        0
    );
    check_damage(&reserved, -16);

    reserved.units.get_mut(defender).unwrap().hp = 50;
    religion::on_unit_turn(&rules, &mut reserved, defender);
    assert_eq!(reserved.units.get(defender).unwrap().hp, 50);

    // The on-tile Lavra adds 1 adjacency, 2 Shrine, and 4 Temple Faith to +15.
    check_damage(&game, -22);
    game.districts
        .get_mut(strongest)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Temple, true);
    check_damage(&game, -18);
    game.districts
        .get_mut(strongest)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Shrine, true);
    game.districts.get_mut(strongest).unwrap().pillaged = true;
    // When the stronger site's district and buildings are pillaged, the foreign site adds +2.
    check_damage(&game, -17);

    let mut flooded = game.clone();
    let district = flooded.districts.get_mut(strongest).unwrap();
    district.pillaged = false;
    district.buildings.install(BuildingKind::DarEMehr);
    flooded.world.era = Era::Classical;
    religion::building_completed(&mut flooded, foreign, BuildingKind::DarEMehr);
    flooded.world.era = Era::Renaissance;
    flooded.board.get_mut(to).unwrap().river = true;
    c6_sim::environment::resolve_disaster(
        &rules,
        &mut flooded,
        c6_sim::environment::DisasterKind::Flood,
        to,
        1,
    );
    let district = flooded.districts.get(strongest).unwrap();
    assert!(district.pillaged);
    assert!(district.buildings.is_unpillaged(BuildingKind::DarEMehr));
    assert!(
        flooded
            .systems
            .religion
            .surviving_dar_e_mehr
            .contains(&foreign)
    );
    // The site's adjacency and the Dar-e Mehr age bonus are absent from the raw +3.
    flooded.units.get_mut(defender).unwrap().hp = 100;
    check_damage(&flooded, -18);

    game.districts.get_mut(strongest).unwrap().pillaged = false;
    religion::force_majority(&mut game, foreign, attack_faith);
    check_damage(&game, -2);
    religion::force_majority(&mut game, second, attack_faith);
    check_damage(&game, 0);
}
