//! Public-reference approximate Gathering Storm governments; no native parity claim.
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator, culture,
    diplomacy::{Terms, Treaty},
    environment,
    ids::*,
    model::*,
    ordinary_content, production, query,
    rules::{GovernmentAbilities, ProjectProcess, Ruleset},
    setup::{GameConfig, new_game},
    space_race::{SpaceProject, SpaceRacePhase},
    unit_economy,
    yields::Yields,
};
use std::sync::Arc;

fn fixture(mut rules: Ruleset) -> (Simulator, CityId, Vec<PlotId>) {
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    // A control with no inherent yield, happiness, military or slot bonus.
    rules.governments.insert(
        "neutral".into(),
        c6_sim::rules::GovernmentDef {
            economic_slots: 1,
            ..Default::default()
        },
    );
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = s.game.active_player;
    let found = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(actor, found).unwrap();
    let c = s.game.players.get(actor).unwrap().cities[0];
    let center = s.game.cities.get(c).unwrap().plot;
    let plots = s.game.board.neighbors(center);
    s.game.cities.get_mut(c).unwrap().amenities_bonus = -2;
    for &id in &plots {
        s.game.cities.get_mut(c).unwrap().territory.insert(id);
        let tile = s.game.board.get_mut(id).unwrap();
        tile.owner = Some(actor);
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        vegetation_fixture::clear_feature(tile);
        tile.resource = None;
        tile.improvement = None;
    }
    // Stabilize ordinary production and food while testing actual turn settlement.
    s.game.board.get_mut(center).unwrap().terrain = Terrain::Plains;
    s.game.board.get_mut(center).unwrap().resource = None;
    vegetation_fixture::clear_feature(s.game.board.get_mut(center).unwrap());
    for (_, p) in s.game.players.iter_mut() {
        p.met.extend([PlayerId(0), PlayerId(1)]);
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
        p.gold.set_cents(100_000);
        p.civilization = "rome".into();
        p.leader = "trajan".into();
    }
    (s, c, plots)
}
fn adopt(s: &mut Simulator, key: &str) {
    let actor = s.game.active_player;
    if s.rules.civics.contains_key(key) {
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(key.into());
    }
    // Fixture adoptions build the comparison state without settling a world turn.
    let player = s.game.players.get_mut(actor).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    s.execute(
        actor,
        Command::SetGovernment {
            government: key.into(),
        },
    )
    .unwrap();
}
fn district(s: &mut Simulator, city: CityId, plot: PlotId, key: DistrictKind) -> DistrictId {
    let id = s.game.districts.insert(District {
        city,
        plot,
        kind: key,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(id);
    c6_sim::fortifications::initialize_district(&s.rules, &mut s.game, id);
    s.game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn order(s: &mut Simulator, city: CityId, item: Production) {
    configuration_fixture::repair(s, s.game.active_player);
    s.execute(
        s.game.active_player,
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap();
}
fn end(s: &mut Simulator) {
    let actor = s.game.active_player;
    let cities = s.game.players.get(actor).unwrap().cities.clone();
    for city in cities {
        if s.game.cities.get(city).unwrap().production.is_none() {
            order(s, city, Production::Unit("scout".into()));
        }
    }
    s.execute(s.game.active_player, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}
fn neutral(s: &mut Simulator) {
    // Benefit comparisons install a fresh control fixture, not a historical return.
    let p = s.game.players.get_mut(s.game.active_player).unwrap();
    p.government = "neutral".into();
    p.government_history = c6_sim::government::initial_history("neutral");
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&s.rules, "neutral");
    p.government_phase = c6_sim::government::GovernmentPhase::Stable;
    p.policies.clear();
}
fn paired(s: &Simulator) -> Simulator {
    Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    }
}

fn production_hundredths(raw_q8: i64) -> i32 {
    production::ProductionWork::from_raw_q8(raw_q8).hundredths()
}

fn quoted_project_work(base: i32, bonuses: &[i64]) -> i32 {
    let base_q8 = (i64::from(base) * 256 + 50) / 100;
    let factor = 256
        + bonuses
            .iter()
            .map(|percent| percent * 256 / 100)
            .sum::<i64>();
    production_hundredths(base_q8 * factor / 256)
}

fn scaled_city_production(base: i32, percent: i64) -> i32 {
    assert_eq!(base % 100, 0);
    let base_q8 = i64::from(base) * 256 / 100;
    production_hundredths(base_q8 * percent / 100)
}

#[test]
fn correct_unlocks_slots_policy_reset_and_no_invented_yield_multipliers() {
    let (mut s, c, _) = fixture(Ruleset::stock());
    let actor = s.game.active_player;
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("near_future_governance".into());
    for (key, slots) in [
        ("digital_democracy", [1, 1, 3, 5]),
        ("synthetic_technocracy", [1, 3, 1, 5]),
        ("corporate_libertarianism", [3, 1, 1, 5]),
    ] {
        let command = Command::SetGovernment {
            government: key.into(),
        };
        assert!(s.validate(actor, &command).is_err());
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .policies
            .insert("god_king".into());
        adopt(&mut s, key);
        assert!(s.game.players.get(actor).unwrap().policies.is_empty());
        assert_eq!(
            ordinary_content::policy_slots(&s.rules, &s.game, actor).unwrap(),
            slots
        );
        assert_eq!(
            s.rules.governments[key].requirements.civic.as_deref(),
            Some(key)
        );
        neutral(&mut s);
    }
    let base = query::city_yields(&s.rules, &s.game, c);
    adopt(&mut s, "synthetic_technocracy");
    assert_eq!(
        query::city_yields(&s.rules, &s.game, c).science,
        base.science
    );
    // Match the happiness contribution to isolate flat Culture from the removed 20%.
    let mut r = (*s.rules).clone();
    r.governments.get_mut("neutral").unwrap().modifiers =
        s.rules.governments["digital_democracy"].modifiers.clone();
    s.rules = Arc::new(r);
    neutral(&mut s);
    let base = query::city_yields(&s.rules, &s.game, c);
    adopt(&mut s, "digital_democracy");
    assert_eq!(
        query::city_yields(&s.rules, &s.game, c).culture,
        base.culture
    );
}

#[test]
fn projects_add_with_existing_bonuses_and_never_boost_other_orders() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    s.game.cities.get_mut(c).unwrap().amenities_bonus = -1;
    district(&mut s, c, p[0], DistrictKind::Campus);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("writing".into());
    neutral(&mut s);
    order(
        &mut s,
        c,
        Production::Project("campus_research_grants".into()),
    );
    production::add(&s.rules, &mut s.game, c, 77).unwrap();
    let mut control = paired(&s);
    let before = query::city_yields(&s.rules, &s.game, c);
    adopt(&mut s, "synthetic_technocracy");
    let after = query::city_yields(&s.rules, &s.game, c);
    assert_eq!(after, before);
    let mut enhanced = paired(&s);
    let project = s.game.cities.get(c).unwrap().production.clone().unwrap();
    let settled_conversion = |sim: &mut Simulator| {
        let investment = |sim: &Simulator| {
            sim.game
                .cities
                .get(c)
                .unwrap()
                .production_bank
                .exact_investment(&project)
                .raw_q8()
        };
        let prior_work = investment(sim);
        let prior_science = query::city_yields(&sim.rules, &sim.game, c).science;
        end(sim);
        end(sim);
        let work = investment(sim) - prior_work;
        let science = query::city_yields(&sim.rules, &sim.game, c).science - prior_science;
        (work, science)
    };
    let (control_work, control_science) = settled_conversion(&mut control);
    let (enhanced_work, enhanced_science) = settled_conversion(&mut enhanced);
    assert_eq!(enhanced_work, control_work * (256 + 30 * 256 / 100) / 256);
    // Conversion uses the raw work before the selected-project rate.
    assert!(control_science > 0);
    assert_eq!(
        control_science,
        production_hundredths(control_work * (15 * 256 / 100) / 256)
    );
    assert_eq!(enhanced_science, control_science);
    assert_eq!(production::progress(&s.game, c), 77);
    assert_eq!(
        query::production_yield(&s.rules, &s.game, c, 103),
        quoted_project_work(103, &[30])
    );
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .policies
        .insert("project_bonus".into());
    let mut rules = (*s.rules).clone();
    rules.policies.insert(
        "project_bonus".into(),
        c6_sim::rules::PolicyDef {
            effects: vec![ordinary_content::PolicyEffect::Production(
                ordinary_content::ProductionSelector::Projects,
                25,
            )],
            ..Default::default()
        },
    );
    s.rules = Arc::new(rules);
    assert_eq!(
        query::production_yield(&s.rules, &s.game, c, 103),
        quoted_project_work(103, &[30, 25])
    );
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .policies
        .clear();
    for item in [
        Production::Unit("scout".into()),
        Production::Building("monument".into()),
    ] {
        let mut control = paired(&s);
        neutral(&mut control);
        assert_eq!(
            query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false),
            query::purchase_cost(&control.rules, &control.game, PlayerId(0), c, &item, false)
        );
        order(&mut s, c, item);
        assert_eq!(query::production_yield(&s.rules, &s.game, c, 103), 103);
    }
    s.game.cities.get_mut(c).unwrap().production = None;
    assert_eq!(query::production_yield(&s.rules, &s.game, c, 103), 103);
    order(
        &mut s,
        c,
        Production::Project("campus_research_grants".into()),
    );
    neutral(&mut s);
    assert_eq!(production::progress(&s.game, c), 77);
    assert_eq!(query::production_yield(&s.rules, &s.game, c, 103), 103);
}

#[test]
fn accelerated_repeatable_project_completes_and_rewards_at_settlement() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    district(&mut s, c, p[0], DistrictKind::Campus);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("writing".into());
    adopt(&mut s, "synthetic_technocracy");
    order(
        &mut s,
        c,
        Production::Project("campus_research_grants".into()),
    );
    let base = query::city_yields(&s.rules, &s.game, c).production;
    let rate = query::production_yield(&s.rules, &s.game, c, base);
    assert!(rate > base);
    let item = s.game.cities.get(c).unwrap().production.clone().unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, c, &item).unwrap();
    production::add(&s.rules, &mut s.game, c, cost - rate).unwrap();
    let mut control = paired(&s);
    neutral(&mut control);
    assert_eq!(
        s.game
            .cities
            .get(c)
            .unwrap()
            .completed_projects
            .get("campus_research_grants"),
        None
    );
    let science_difference = query::player_recurring_science(&s.rules, &s.game, PlayerId(0))
        - query::player_recurring_science(&control.rules, &control.game, PlayerId(0));
    for sim in [&mut s, &mut control] {
        end(sim);
        end(sim);
    }
    assert_eq!(
        s.game.cities.get(c).unwrap().completed_projects["campus_research_grants"],
        1
    );
    assert!(
        !control
            .game
            .cities
            .get(c)
            .unwrap()
            .completed_projects
            .contains_key("campus_research_grants")
    );
    let points = |s: &Simulator| {
        s.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .great_people_points
            .get("scientist")
            .copied()
            .unwrap_or(0)
    };
    assert_eq!(points(&s) - points(&control), 1_000);
    let progress = |s: &Simulator| {
        s.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .research
            .invested("pottery")
    };
    assert_eq!(progress(&s) - progress(&control), science_difference);
}

#[test]
fn space_project_and_continuous_process_use_same_project_rate() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    district(&mut s, c, p[0], DistrictKind::Spaceport);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("rocketry".into());
    adopt(&mut s, "synthetic_technocracy");
    let key = SpaceProject::EarthSatellite.key();
    order(&mut s, c, Production::Project(key.into()));
    let base = query::city_yields(&s.rules, &s.game, c).production;
    let rate = query::production_yield(&s.rules, &s.game, c, base);
    let item = s.game.cities.get(c).unwrap().production.clone().unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, c, &item).unwrap();
    production::add(&s.rules, &mut s.game, c, cost - rate).unwrap();
    let mut control = paired(&s);
    neutral(&mut control);
    for sim in [&mut s, &mut control] {
        end(sim);
        end(sim);
    }
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().space_race,
        SpaceRacePhase::EarthSatellite
    );
    assert_eq!(
        control.game.players.get(PlayerId(0)).unwrap().space_race,
        SpaceRacePhase::BeforeLaunch
    );
    let (mut s, c, _) = fixture(Ruleset::stock());
    let mut rules = (*s.rules).clone();
    rules.projects.insert(
        "test_process".into(),
        c6_sim::rules::ProjectDef {
            process: Some(ProjectProcess::Gold),
            ..Default::default()
        },
    );
    s.rules = Arc::new(rules);
    order(&mut s, c, Production::Project("test_process".into()));
    neutral(&mut s);
    let normal = query::city_yields(&s.rules, &s.game, c);
    adopt(&mut s, "synthetic_technocracy");
    let enhanced = query::city_yields(&s.rules, &s.game, c);
    assert_eq!(enhanced.production, 0);
    assert!(enhanced.gold > normal.gold);
    let gold = s.game.players.get(PlayerId(0)).unwrap().gold.cents();
    end(&mut s);
    end(&mut s);
    assert!(s.game.players.get(PlayerId(0)).unwrap().gold.cents() > gold);
    assert!(s.game.cities.get(c).unwrap().completed_projects.is_empty());
}

#[test]
fn digital_amenities_and_culture_share_operational_specialty_count() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    let normal_amenities = query::amenities(&s.rules, &s.game, c);
    adopt(&mut s, "digital_democracy");
    assert_eq!(query::amenities(&s.rules, &s.game, c), normal_amenities + 2);
    let mut rules = (*s.rules).clone();
    rules.governments.get_mut("neutral").unwrap().modifiers =
        rules.governments["digital_democracy"].modifiers.clone();
    s.rules = Arc::new(rules);
    for (n, key) in [
        DistrictKind::Campus,
        DistrictKind::CommercialHub,
        DistrictKind::Suguba,
        DistrictKind::Aqueduct,
    ]
    .iter()
    .enumerate()
    {
        district(&mut s, c, p[n], *key);
    }
    let a = s.game.cities.get(c).unwrap().districts.clone();
    s.game.districts.get_mut(a[1]).unwrap().pillaged = true;
    s.game.districts.get_mut(a[2]).unwrap().construction = production::ConstructionStatus::Placed;
    // Only the completed unique Suguba remains specialty; Aqueduct and center are not.
    assert_eq!(
        ordinary_content::specialty_district_count(&s.rules, &s.game, c),
        1
    );
    let culture = query::city_yields(&s.rules, &s.game, c).culture;
    neutral(&mut s);
    let base = query::city_yields(&s.rules, &s.game, c).culture;
    assert_eq!(culture - base, 200);
    for id in &a[1..3] {
        let d = s.game.districts.get_mut(*id).unwrap();
        d.pillaged = false;
        d.construction = production::ConstructionStatus::Complete;
    }
    let base = query::city_yields(&s.rules, &s.game, c).culture;
    adopt(&mut s, "digital_democracy");
    assert_eq!(
        ordinary_content::specialty_district_count(&s.rules, &s.game, c),
        3
    );
    assert_eq!(query::city_yields(&s.rules, &s.game, c).culture - base, 600);
    let before = s
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .civic_research
        .invested("code_of_laws");
    let expected = query::city_yields(&s.rules, &s.game, c).culture;
    end(&mut s);
    end(&mut s);
    assert_eq!(
        s.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .civic_research
            .invested("code_of_laws")
            - before,
        expected
    );
}

fn add_unit(s: &mut Simulator, owner: PlayerId, plot: PlotId, key: &str) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner,
        plot,
        kind: key.into(),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
#[test]
fn digital_unit_penalty_changes_real_attack() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    // Use unoccupied flat neighbors and clear existing units to make a combat arena.
    s.game.units = Default::default();
    for (_, player) in s.game.players.iter_mut() {
        player.units.clear();
    }
    let from = p[0];
    let to = s
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|id| *id != s.game.cities.get(c).unwrap().plot)
        .unwrap();
    s.game.board.get_mut(to).unwrap().terrain = Terrain::Grassland;
    s.game.board.get_mut(to).unwrap().hills = false;
    s.game.board.get_mut(to).unwrap().feature = None;
    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    let attacker = add_unit(&mut s, PlayerId(0), from, "warrior");
    let defender = add_unit(&mut s, PlayerId(1), to, "warrior");
    neutral(&mut s);
    let strength = query::unit_stats(&s.rules, &s.game, attacker)
        .unwrap()
        .melee;
    let mut control = paired(&s);
    let city_strength = c6_sim::tactics::city_defense_strength(&s.rules, &s.game, c);
    adopt(&mut s, "digital_democracy");
    assert_eq!(
        c6_sim::tactics::city_defense_strength(&s.rules, &s.game, c),
        city_strength
    );
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, attacker)
            .unwrap()
            .melee,
        strength - 3
    );
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, defender)
            .unwrap()
            .melee,
        query::unit_stats(&control.rules, &control.game, defender)
            .unwrap()
            .melee
    );
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    c6_sim::visibility::refresh_visibility(&control.rules, &mut control.game);
    let command = Command::Attack {
        mode: c6_sim::rules::AttackMode::Melee,
        attacker,
        target: c6_sim::engine::AttackTarget::Unit(defender),
    };
    s.execute(PlayerId(0), command.clone()).unwrap();
    control.execute(PlayerId(0), command).unwrap();
    assert!(s.game.units.get(defender).unwrap().hp > control.game.units.get(defender).unwrap().hp);
}

#[test]
fn digital_combat_eligibility_excludes_documented_special_classes() {
    let (mut s, _, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    let keys = [
        "warrior",
        "archer",
        "fighter",
        "bomber",
        "giant_death_robot",
        "aircraft_carrier",
        "warrior_monk",
        "builder",
        "battering_ram",
        "apostle",
    ];
    let units: Vec<_> = keys
        .iter()
        .map(|key| add_unit(&mut s, PlayerId(0), p[0], key))
        .collect();
    let before: Vec<_> = units
        .iter()
        .map(|id| query::unit_stats(&s.rules, &s.game, *id).unwrap())
        .collect();
    adopt(&mut s, "digital_democracy");
    for (i, id) in units.iter().enumerate() {
        let stats = query::unit_stats(&s.rules, &s.game, *id).unwrap();
        let penalty = if i < 4 { 3 } else { 0 };
        assert_eq!(
            stats.melee,
            (before[i].melee - penalty).max(0),
            "{} melee",
            keys[i]
        );
        assert_eq!(
            stats.ranged,
            (before[i].ranged - penalty).max(0),
            "{} ranged",
            keys[i]
        );
    }
    neutral(&mut s);
    for (i, id) in units.iter().enumerate() {
        assert_eq!(
            query::unit_stats(&s.rules, &s.game, *id).unwrap().melee,
            before[i].melee
        );
    }
}

#[test]
fn corporate_citywide_production_science_and_unique_operational_districts() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    s.game.cities.get_mut(c).unwrap().amenities_bonus = -1;
    neutral(&mut s);
    let baseline = query::city_yields(&s.rules, &s.game, c);
    let baseline_science = query::player_recurring_science(&s.rules, &s.game, PlayerId(0));
    adopt(&mut s, "corporate_libertarianism");
    let zero = query::city_yields(&s.rules, &s.game, c);
    assert_eq!(zero.production, baseline.production);
    // The government penalty applies to recurring empire Science after city output.
    assert_eq!(zero.science, baseline.science);
    assert_eq!(
        query::player_recurring_science(&s.rules, &s.game, PlayerId(0)),
        baseline_science * 90 / 100
    );
    let hub = district(&mut s, c, p[0], DistrictKind::Suguba);
    let encampment = district(&mut s, c, p[1], DistrictKind::Encampment);
    let campus = district(&mut s, c, p[2], DistrictKind::Campus);
    neutral(&mut s);
    let baseline = query::city_yields(&s.rules, &s.game, c);
    adopt(&mut s, "corporate_libertarianism");
    assert_eq!(
        query::city_yields(&s.rules, &s.game, c).production,
        scaled_city_production(baseline.production, 120)
    );
    s.game.districts.get_mut(hub).unwrap().pillaged = true;
    assert_eq!(
        query::city_yields(&s.rules, &s.game, c).production,
        scaled_city_production(baseline.production, 110)
    );
    s.game.districts.get_mut(encampment).unwrap().construction =
        production::ConstructionStatus::Placed;
    assert_eq!(
        query::city_yields(&s.rules, &s.game, c).production,
        baseline.production
    );
    s.game.districts.get_mut(campus).unwrap().pillaged = true;
    // The city yield feeds unit and building production, not only selected projects.
    s.game.districts.get_mut(hub).unwrap().pillaged = false;
    for item in [
        Production::Unit("scout".into()),
        Production::Building("monument".into()),
    ] {
        order(&mut s, c, item);
        assert_eq!(
            query::production_yield(
                &s.rules,
                &s.game,
                c,
                query::city_yields(&s.rules, &s.game, c).production
            ),
            scaled_city_production(baseline.production, 110)
        );
    }
}

#[test]
fn corporate_income_is_per_deposit_with_live_reveal_improvement_and_upkeep() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .extend(["bronze_working".into(), "industrialization".into()]);
    // Two same-type deposits, one unconnected, one luxury, one hidden, one fuel.
    for (i, key) in ["iron", "iron", "iron", "silk", "uranium", "coal"]
        .iter()
        .enumerate()
    {
        let t = s.game.board.get_mut(p[i]).unwrap();
        t.resource = Some((*key).into());
        t.improvement = Some(Improvement {
            kind: if *key == "silk" { "plantation" } else { "mine" }.into(),
            pillaged: i == 2,
        });
    }
    adopt(&mut s, "corporate_libertarianism");
    let income = unit_economy::resource_income(&s.rules, &s.game, PlayerId(0));
    assert_eq!(income["iron"], 6);
    assert_eq!(income["coal"], 4);
    assert!(!income.contains_key("silk"));
    assert!(!income.contains_key("uranium"));
    // A covered deposit remains connected but does not have an extracting improvement.
    s.game.board.get_mut(p[1]).unwrap().improvement = None;
    district(&mut s, c, p[1], DistrictKind::Campus);
    assert_eq!(
        unit_economy::resource_income(&s.rules, &s.game, PlayerId(0))["iron"],
        5
    );
    // Government income arrives before resource upkeep, enough to fund four consumers.
    let mut rules = (*s.rules).clone();
    rules.units.get_mut("warrior").unwrap().resource_cost = Some(unit_economy::UnitResourceCost {
        resource: "coal".into(),
        acquisition: 0,
        upkeep: 1,
    });
    s.rules = Arc::new(rules);
    let existing = s
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .units
        .iter()
        .filter(|id| s.game.units.get(**id).is_some_and(|u| u.kind == "warrior"))
        .count();
    for _ in existing..4 {
        add_unit(&mut s, PlayerId(0), p[0], "warrior");
    }
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .resources
        .clear();
    let mut control = paired(&s);
    neutral(&mut control);
    for sim in [&mut s, &mut control] {
        end(sim);
        end(sim);
    }
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().resources["iron"],
        5
    );
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().resources["coal"],
        0
    );
    let fact = &s.game.systems.unit_economy.upkeep[&PlayerId(0)]["coal"];
    assert_eq!((fact.demand, fact.paid), (4, 4));
    let fact = &control.game.systems.unit_economy.upkeep[&PlayerId(0)]["coal"];
    assert_eq!((fact.demand, fact.paid), (4, 3));
}

#[test]
fn synthetic_tourism_applies_to_normal_and_adjacency_with_rival_modifiers() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    // A definition-authored adjacency gives a precise nonzero Kenzo source.
    let mut rules = (*s.rules).clone();
    rules
        .districts
        .get_mut(DistrictKind::Campus)
        .unwrap()
        .base_yields = Yields {
        science: 200,
        ..Yields::ZERO
    };
    s.rules = Arc::new(rules);
    district(&mut s, c, p[0], DistrictKind::Campus);
    s.game.board.get_mut(p[1]).unwrap().terrain = Terrain::Mountain;
    s.game
        .systems
        .culture
        .people_effects
        .cities
        .entry(c)
        .or_default()
        .insert(culture::CityBonusKind::AdjacencyTourism, 1);
    // Wonder tourism is an ordinary source independent of district adjacency.
    s.game.world.wonders.insert(WonderKind::Pyramids, c);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("computers".into());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert("environmentalism".into());
    adopt(&mut s, "synthetic_technocracy");
    s.game.players.get_mut(PlayerId(1)).unwrap().government = "synthetic_technocracy".into();
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .government_history = c6_sim::government::initial_history(
        &s.game.players.get_mut(PlayerId(1)).unwrap().government,
    );
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
        &s.rules,
        &s.game.players.get_mut(PlayerId(1)).unwrap().government,
    );
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .insert("early_empire".into());
    let ordinary = culture::tourism(&s.rules, &s.game, PlayerId(0));
    let total = culture::tourism_with_rules(&s.rules, &s.game, PlayerId(0));
    let bilateral = |percent| (i64::from(total) / 100 * 256) * percent / 100 * 100 / 256;
    assert!(ordinary > 0);
    assert!(total > ordinary);
    assert_eq!(
        culture::tourism_to_with_rules(&s.rules, &s.game, PlayerId(0), PlayerId(1)),
        bilateral(100)
    );
    // Compare identical government identities under installed definitions with perk removed.
    let mut rules = (*s.rules).clone();
    rules
        .governments
        .get_mut("synthetic_technocracy")
        .unwrap()
        .abilities
        .tourism_percent = 0;
    let full = culture::tourism_with_rules(&rules, &s.game, PlayerId(0));
    assert_eq!(i64::from(total) * 150, i64::from(full) * 140);
    for different in [false, true] {
        for borders in [false, true] {
            s.game.players.get_mut(PlayerId(1)).unwrap().government = if different {
                "democracy"
            } else {
                "synthetic_technocracy"
            }
            .into();
            s.game
                .players
                .get_mut(PlayerId(1))
                .unwrap()
                .government_history = c6_sim::government::initial_history(
                &s.game.players.get_mut(PlayerId(1)).unwrap().government,
            );
            s.game
                .players
                .get_mut(PlayerId(1))
                .unwrap()
                .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
                &s.rules,
                &s.game.players.get_mut(PlayerId(1)).unwrap().government,
            );
            s.game.systems.diplomacy.treaties.clear();
            if borders {
                grant_tourism_open_borders(&mut s.game);
            }
            let percent = 100 - if different { 40 } else { 0 } + if borders { 25 } else { 0 };
            assert_eq!(
                culture::tourism_to_with_rules(&s.rules, &s.game, PlayerId(0), PlayerId(1)),
                bilateral(percent)
            );
        }
    }
    s.game.systems.diplomacy.treaties[0].until += 1;
    let expected = culture::tourism_to_with_rules(&s.rules, &s.game, PlayerId(0), PlayerId(1));
    end(&mut s);
    configuration_fixture::repair(&mut s, PlayerId(1));
    end(&mut s);
    assert_eq!(
        s.game.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        expected
    );
}

fn grant_tourism_open_borders(game: &mut Game) {
    game.systems.diplomacy.treaties.push(Treaty {
        agreement: 0,
        from: PlayerId(1),
        to: PlayerId(0),
        terms: Terms {
            open_borders: true,
            ..Terms::default()
        },
        until: game.turn + 1,
    });
}

#[test]
fn installed_capabilities_custom_removed_scaled_and_snapshot_rng_purity() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    let mut rules = (*s.rules).clone();
    let mut custom = rules.governments["synthetic_technocracy"].clone();
    custom.requirements = Default::default();
    custom.abilities.power_per_city = 7;
    custom.abilities.project_production_percent = 41;
    custom.abilities.tourism_percent = -17;
    rules.governments.insert("custom_government".into(), custom);
    s.rules = Arc::new(rules);
    adopt(&mut s, "custom_government");
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c).government,
        7
    );
    s.game.world.wonders.insert(WonderKind::Biosphere, c);
    s.game.board.get_mut(p[4]).unwrap().wonder = Some(WonderKind::Biosphere);
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c).government,
        21
    );
    district(&mut s, c, p[0], DistrictKind::Campus);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("writing".into());
    order(
        &mut s,
        c,
        Production::Project("campus_research_grants".into()),
    );
    production::add(&s.rules, &mut s.game, c, 19).unwrap();
    let before = serde_json::to_string(&s.game).unwrap();
    for _ in 0..3 {
        assert_eq!(
            query::production_yield(&s.rules, &s.game, c, 103),
            quoted_project_work(103, &[41])
        );
        query::city_yields(&s.rules, &s.game, c);
        culture::tourism_to_with_rules(&s.rules, &s.game, PlayerId(0), PlayerId(1));
        unit_economy::resource_income(&s.rules, &s.game, PlayerId(0));
    }
    assert_eq!(serde_json::to_string(&s.game).unwrap(), before);
    // Fixture unlocks are injected rather than researched; discard their old boost investments.
    for (_, player) in s.game.players.iter_mut() {
        player
            .research
            .investments
            .retain(|key, _| !player.technologies.contains(key));
        player
            .civic_research
            .investments
            .retain(|key, _| !player.civics.contains(key));
    }
    let json = s.snapshot_json().unwrap();
    let roundtrip: Ruleset =
        serde_json::from_str(&serde_json::to_string(&*s.rules).unwrap()).unwrap();
    let replay = Simulator::from_snapshot_json(Arc::new(roundtrip), &json).unwrap();
    assert_eq!(replay.snapshot_json().unwrap(), json);
    let mut changed = (*s.rules).clone();
    changed
        .governments
        .get_mut("custom_government")
        .unwrap()
        .abilities = GovernmentAbilities::default();
    assert!(Simulator::from_snapshot_json(Arc::new(changed.clone()), &json).is_err());
    assert_eq!(query::production_yield(&changed, &s.game, c, 103), 103);
    assert_eq!(
        environment::renewable_generation(&changed, &s.game, c).government,
        0
    );
    changed.governments.remove("custom_government");
    assert_eq!(query::production_yield(&changed, &s.game, c, 103), 103);
    assert_eq!(
        environment::renewable_generation(&changed, &s.game, c).government,
        0
    );
    neutral(&mut s);
    assert_eq!(production::progress(&s.game, c), 19);
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c).government,
        0
    );
}

#[test]
fn corporate_all_strategic_types_use_deposits_not_inventory_and_respect_caps() {
    let (mut s, c, _) = fixture(Ruleset::stock());
    let keys = [
        "horses", "iron", "niter", "coal", "oil", "aluminum", "uranium",
    ];
    let plots: Vec<_> = s
        .game
        .board
        .ids()
        .filter(|id| {
            let t = s.game.board.get(*id).unwrap();
            t.city.is_none() && t.district.is_none() && t.wonder.is_none()
        })
        .take(keys.len())
        .collect();
    // Remove generated domestic connections so source quantities are explicit.
    for tile in &mut s.game.board.plots {
        tile.resource = None;
    }
    for (key, &plot) in keys.iter().zip(&plots) {
        let def = &s.rules.resources[*key];
        let tile = s.game.board.get_mut(plot).unwrap();
        tile.owner = Some(PlayerId(0));
        tile.terrain = def.valid_terrains[0];
        tile.resource = Some((*key).into());
        tile.route_pillaged = false;
        tile.improvement = Some(Improvement {
            kind: def.improvement.as_str().into(),
            pillaged: false,
        });
        s.game.cities.get_mut(c).unwrap().territory.insert(plot);
        if let Some(tech) = &def.reveal_technology {
            s.game
                .players
                .get_mut(PlayerId(0))
                .unwrap()
                .technologies
                .insert(tech.clone());
        }
    }
    adopt(&mut s, "corporate_libertarianism");
    let income = unit_economy::resource_income(&s.rules, &s.game, PlayerId(0));
    for key in keys {
        assert_eq!(
            income[key],
            if matches!(key, "coal" | "oil" | "uranium") {
                4
            } else {
                3
            },
            "{key}"
        );
    }
    for key in keys {
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .resources
            .insert(key.into(), 49);
    }
    unit_economy::settle_resources(&s.rules, &mut s.game, PlayerId(0));
    for key in keys {
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().resources[key],
            49 + income[key],
            "{key}"
        );
    }
    let mut deactivating = paired(&s);
    end(&mut deactivating);
    assert_ne!(deactivating.game.active_player, PlayerId(0));
    let player = deactivating.game.players.get(PlayerId(0)).unwrap();
    for key in keys {
        assert_eq!(player.resources[key], 50, "{key}");
    }
    neutral(&mut s);
    let ordinary = unit_economy::resource_income(&s.rules, &s.game, PlayerId(0));
    for key in keys {
        assert_eq!(ordinary[key], income[key] - 1, "{key}");
    }
    s.game
        .board
        .get_mut(plots[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = "farm".into();
    s.game.board.get_mut(plots[1]).unwrap().owner = Some(PlayerId(1));
    adopt(&mut s, "corporate_libertarianism");
    let disconnected = unit_economy::resource_income(&s.rules, &s.game, PlayerId(0));
    assert!(!disconnected.contains_key("horses"));
    assert!(!disconnected.contains_key("iron"));
}

#[test]
fn custom_digital_and_corporate_capabilities_scale_and_clear_without_key_fallback() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    district(&mut s, c, p[0], DistrictKind::Campus);
    district(&mut s, c, p[1], DistrictKind::CommercialHub);
    let unit = add_unit(&mut s, PlayerId(0), p[2], "warrior");
    let mut rules = (*s.rules).clone();
    let mut digital = rules.governments["digital_democracy"].clone();
    digital.requirements = Default::default();
    digital.abilities.culture_per_specialty_district = 350;
    digital.abilities.unit_combat.as_mut().unwrap().strength = -8;
    rules.governments.insert("custom_digital".into(), digital);
    let mut corporate = rules.governments["corporate_libertarianism"].clone();
    corporate.requirements = Default::default();
    corporate.abilities.production_percent_per_district = 7;
    corporate
        .abilities
        .strategic_accumulation_per_improved_deposit = 3;
    rules
        .governments
        .insert("custom_corporate".into(), corporate);
    s.rules = Arc::new(rules);
    neutral(&mut s);
    let strength = query::unit_stats(&s.rules, &s.game, unit).unwrap().melee;
    adopt(&mut s, "custom_digital");
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, unit).unwrap().melee,
        strength - 8
    );
    let enhanced = query::city_yields(&s.rules, &s.game, c).culture;
    let mut cleared = (*s.rules).clone();
    cleared
        .governments
        .get_mut("custom_digital")
        .unwrap()
        .abilities = Default::default();
    assert_eq!(
        query::unit_stats(&cleared, &s.game, unit).unwrap().melee,
        strength
    );
    assert_eq!(
        enhanced - query::city_yields(&cleared, &s.game, c).culture,
        700
    );
    let t = s.game.board.get_mut(p[3]).unwrap();
    t.resource = Some("iron".into());
    t.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    s.game.cities.get_mut(c).unwrap().amenities_bonus = -1;
    adopt(&mut s, "custom_corporate");
    assert_eq!(
        unit_economy::resource_income(&s.rules, &s.game, PlayerId(0))["iron"],
        5
    );
    let enhanced = query::city_yields(&s.rules, &s.game, c).production;
    let mut cleared = (*s.rules).clone();
    cleared
        .governments
        .get_mut("custom_corporate")
        .unwrap()
        .abilities = Default::default();
    assert_eq!(
        enhanced,
        scaled_city_production(query::city_yields(&cleared, &s.game, c).production, 107)
    );
    assert_eq!(
        unit_economy::resource_income(&cleared, &s.game, PlayerId(0))["iron"],
        2
    );
}

#[test]
fn tourism_trade_and_open_border_modifiers_settle_on_both_government_sources() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    district(&mut s, c, p[0], DistrictKind::Campus);
    s.game.board.get_mut(p[1]).unwrap().terrain = Terrain::Mountain;
    s.game.world.wonders.insert(WonderKind::Pyramids, c);
    s.game
        .systems
        .culture
        .people_effects
        .cities
        .entry(c)
        .or_default()
        .insert(culture::CityBonusKind::AdjacencyTourism, 1);
    adopt(&mut s, "synthetic_technocracy");
    let rival = s.game.players.get_mut(PlayerId(1)).unwrap();
    rival.government = "synthetic_technocracy".into();
    rival.government_history = c6_sim::government::initial_history(&rival.government);
    rival.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&s.rules, &rival.government);
    grant_tourism_open_borders(&mut s.game);
    let foreign_plot = p[2];
    let foreign = s.game.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: foreign_plot,
        territory: [foreign_plot].into(),
        ..Default::default()
    });
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .cities
        .push(foreign);
    s.game
        .cities
        .get_mut(c)
        .unwrap()
        .territory
        .remove(&foreign_plot);
    let tile = s.game.board.get_mut(foreign_plot).unwrap();
    tile.city = Some(foreign);
    tile.owner = Some(PlayerId(1));
    let trader = add_unit(&mut s, PlayerId(1), foreign_plot, "trader");
    c6_sim::trade::apply(
        &s.rules,
        &mut s.game,
        PlayerId(1),
        c6_sim::trade::Command::Establish {
            trader,
            destination: c,
        },
    );
    let total = culture::tourism_with_rules(&s.rules, &s.game, PlayerId(0));
    assert!(total > culture::tourism(&s.rules, &s.game, PlayerId(0)));
    let expected = culture::tourism_to_with_rules(&s.rules, &s.game, PlayerId(0), PlayerId(1));
    assert_eq!(
        expected,
        (i64::from(total) / 100 * 256) * 150 / 100 * 100 / 256
    );
    culture::on_player_turn(&s.rules, &mut s.game, PlayerId(0));
    assert_eq!(
        s.game.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        expected
    );
    let mut unpenalized = (*s.rules).clone();
    unpenalized
        .governments
        .get_mut("synthetic_technocracy")
        .unwrap()
        .abilities
        .tourism_percent = 0;
    assert!(
        culture::tourism_to_with_rules(&unpenalized, &s.game, PlayerId(0), PlayerId(1)) > expected
    );
}

#[test]
fn government_return_suppresses_tier4_power_production_and_reopens_slots() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    district(&mut s, c, p[0], DistrictKind::Campus);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("writing".into());
    adopt(&mut s, "synthetic_technocracy");
    order(
        &mut s,
        c,
        Production::Project("campus_research_grants".into()),
    );
    let active = query::production_yield(&s.rules, &s.game, c, 1000);
    assert!(active > 1000);
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c).government,
        3
    );
    adopt(&mut s, "digital_democracy");
    adopt(&mut s, "synthetic_technocracy");
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c).government,
        0
    );
    assert_eq!(query::production_yield(&s.rules, &s.game, c, 1000), 1000);
    assert_eq!(
        ordinary_content::policy_slots(&s.rules, &s.game, PlayerId(0)).unwrap(),
        [0; 4]
    );
    for _ in 0..3 {
        end(&mut s);
        end(&mut s);
    }
    assert_eq!(
        environment::renewable_generation(&s.rules, &s.game, c).government,
        3
    );
    assert_eq!(
        ordinary_content::policy_slots(&s.rules, &s.game, PlayerId(0)).unwrap(),
        [1, 3, 1, 5]
    );
}
