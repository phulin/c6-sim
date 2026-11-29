//! Independent approximate public-reference government profile; no native parity claim.
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, Simulator, culture,
    environment::Age,
    government::GovernmentPhase,
    ids::*,
    model::*,
    modifier::{
        plot_policy_modifiers,
        recipient::{Adjustment, Modifier, PlotCondition, PlotModifier},
    },
    ordinary_content,
    player_view::ConstructionMethod,
    production::ProductionWork,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::sync::Arc;
fn fixture(mut rules: Ruleset) -> (Simulator, CityId, Vec<PlotId>) {
    rules
        .technologies
        .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
        .unwrap()
        .cost = 1_000_000;
    rules
        .civics
        .get_mut(&ResearchKey::Civic(CivicId::CodeOfLaws))
        .unwrap()
        .cost = 1_000_000;
    // A control with no inherent yield, happiness, military or slot bonus.
    rules.governments.insert(
        GovernmentKind::Oligarchy,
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
    crate::founding::found_first_city(&mut s, actor);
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
        p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        p.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        p.gold.set_cents(100_000);
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
    }
    (s, c, plots)
}
fn adopt(s: &mut Simulator, key: GovernmentKind) {
    let actor = s.game.active_player;
    let civic = s.rules.governments[key].requirements.civic.clone();
    if let Some(civic) = civic {
        s.game.players.get_mut(actor).unwrap().civics.insert(civic);
    }
    // Fixture adoptions build the comparison state without settling a world turn.
    let player = s.game.players.get_mut(actor).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    s.execute(actor, Command::SetGovernment { government: key })
        .unwrap();
    configuration_fixture::repair(s, s.game.active_player);
}
fn district(s: &mut Simulator, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    let id = s.game.districts.insert(District {
        city,
        plot,
        kind,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(id);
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
            order(s, city, Production::Unit(UnitKind::Scout.into()));
        }
    }
    configuration_fixture::repair(s, s.game.active_player);
    s.execute(s.game.active_player, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}
fn neutral(s: &mut Simulator) {
    // Benefit comparisons install a fresh control fixture, not a historical return.
    let p = s.game.players.get_mut(s.game.active_player).unwrap();
    p.government = Some(GovernmentKind::Oligarchy);
    p.government_history = c6_sim::government::initial_history(Some(GovernmentKind::Oligarchy));
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&s.rules, Some(GovernmentKind::Oligarchy));
    p.government_phase = c6_sim::government::GovernmentPhase::Stable;
    p.policies.clear();
    configuration_fixture::repair(s, s.game.active_player);
}
fn paired(s: &Simulator) -> Simulator {
    Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    }
}

fn slot_collectivism(s: &mut Simulator) {
    let actor = s.game.active_player;
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut(GovernmentKind::Oligarchy)
        .unwrap()
        .wildcard_slots = 1;
    neutral(s);
    s.game.world.era = Era::Modern;
    s.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = Age::Dark;
    configuration_fixture::select(s, actor, &[PolicyKind::Collectivism]);
}

#[test]
fn collectivism_plot_modifier_follows_operating_farms_and_the_city_owner() {
    let (mut s, city, plots) = fixture(Ruleset::stock());
    let index = s.rules.policies[PolicyKind::Collectivism]
        .modifiers
        .iter()
        .position(|modifier| matches!(modifier, Modifier::Plot(PlotModifier::FlatYields(_))))
        .unwrap();
    let (farm, mine) = (plots[0], plots[1]);
    for (plot, kind) in [(farm, ImprovementKind::Farm), (mine, ImprovementKind::Mine)] {
        s.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind,
            pillaged: false,
        });
    }
    let worked = |s: &Simulator, plot| query::worked_plot_yields(&s.rules, &s.game, city, plot);
    let base = worked(&s, farm);
    let mine_base = worked(&s, mine);

    slot_collectivism(&mut s);
    let bonus = Yields {
        food: 100,
        ..Yields::ZERO
    };
    let grants: Vec<_> = plot_policy_modifiers(&s.rules, &s.game, city, farm).collect();
    let [grant] = grants.as_slice() else {
        panic!("expected one plot adjustment, got {grants:?}");
    };
    assert_eq!(grant.policy, PolicyKind::Collectivism);
    assert_eq!(grant.owner, s.game.active_player);
    assert_eq!(grant.effect_index, index);
    assert_eq!(grant.adjustments.add.yields, bonus);
    assert_eq!(worked(&s, farm), base + bonus);
    assert_eq!(worked(&s, mine), mine_base);

    let preview = |s: &Simulator| ordinary_content::plot_yields(&s.rules, &s.game, city, farm);
    let farm_state = s
        .game
        .board
        .get_mut(farm)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap();
    farm_state.pillaged = true;
    assert_eq!(preview(&s), Yields::ZERO);
    let plot = s.game.board.get_mut(farm).unwrap();
    plot.improvement.as_mut().unwrap().pillaged = false;
    plot.owner = None;
    assert_eq!(worked(&s, farm), Yields::ZERO);
    assert_eq!(preview(&s), bonus);

    let owner = s.game.active_player;
    s.game.players.get_mut(owner).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 0,
    };
    assert_eq!(preview(&s), Yields::ZERO);
    s.game.players.get_mut(owner).unwrap().government_phase = GovernmentPhase::Stable;
    s.game.systems.environment.eras.get_mut(&owner).unwrap().age = Age::Normal;
    assert_eq!(preview(&s), Yields::ZERO);
}

#[test]
fn serialized_plot_modifiers_keep_declaration_order_and_city_context() {
    let plot_grant = |food, assigned| {
        let mut conditions = vec![PlotCondition::OperatingImprovement(ImprovementKind::Farm)];
        if assigned {
            conditions.push(PlotCondition::AssignedToCity);
        }
        Modifier::Plot(PlotModifier::FlatYields(Adjustment {
            conditions,
            value: Yields {
                food,
                ..Yields::ZERO
            },
        }))
    };
    let mut rules = Ruleset::stock();
    let policy = rules.policies.get_mut(PolicyKind::Collectivism).unwrap();
    let modifiers = vec![
        plot_grant(i32::MAX - 40, false),
        plot_grant(100, true),
        plot_grant(-i32::MAX, false),
    ];
    let serialized = serde_json::to_vec(&modifiers).unwrap();
    policy.modifiers = serde_json::from_slice(&serialized).unwrap();
    let (mut s, city, plots) = fixture(rules);
    let plot = plots[0];
    s.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    let worked = |s: &Simulator| query::worked_plot_yields(&s.rules, &s.game, city, plot);
    let base = worked(&s);
    slot_collectivism(&mut s);

    assert_eq!(worked(&s), base);
    let indices = |s: &Simulator| {
        plot_policy_modifiers(&s.rules, &s.game, city, plot)
            .map(|modifier| modifier.effect_index)
            .collect::<Vec<_>>()
    };
    assert_eq!(indices(&s), [0, 1, 2]);
    s.game.cities.get_mut(city).unwrap().territory.remove(&plot);
    assert_eq!(indices(&s), [0, 2]);
    assert_eq!(
        ordinary_content::plot_yields(&s.rules, &s.game, city, plot).food,
        -40
    );
}

#[test]
fn assigned_vs_established_governor_and_population_clauses() {
    for (key, expected) in [
        (
            GovernmentKind::Theocracy,
            Yields {
                faith: 150,
                ..Yields::ZERO
            },
        ),
        (
            GovernmentKind::Communism,
            Yields {
                production: ProductionWork::from_raw_q8(180 * 256 / 100).hundredths(),
                ..Yields::ZERO
            },
        ),
    ] {
        let (mut s, c, _) = fixture(Ruleset::stock());
        neutral(&mut s);
        s.game.cities.get_mut(c).unwrap().population = 3;
        s.game.cities.get_mut(c).unwrap().amenities_bonus = 0;
        // Compare inherent clauses independently of Communism's separate empire Science modifier.
        Arc::make_mut(&mut s.rules)
            .governments
            .get_mut(key)
            .unwrap()
            .modifiers
            .clear();
        adopt(&mut s, key);
        let base = query::city_yields(&s.rules, &s.game, c);
        s.game.cities.get_mut(c).unwrap().governor = Some(GovernorKind::Reyna);
        assert_eq!(query::city_yields(&s.rules, &s.game, c) - base, expected);
        s.game.cities.get_mut(c).unwrap().governor = None;
        assert_eq!(query::city_yields(&s.rules, &s.game, c), base);
    }
    let (mut s, c, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    adopt(&mut s, GovernmentKind::MerchantRepublic);
    s.game.cities.get_mut(c).unwrap().governor = Some(GovernorKind::Reyna);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            city: Some(c),
            established_turn: s.game.turn + 5,
            promotions: Default::default(),
            ..Governor::new(GovernorKind::Reyna)
        });
    let base = query::city_yields(&s.rules, &s.game, c).gold;
    s.game.players.get_mut(PlayerId(0)).unwrap().governors[0].established_turn = s.game.turn;
    // Reyna's existing owner effects apply in both fixtures; remove only the installed government clause.
    let mut control = paired(&s);
    Arc::make_mut(&mut control.rules)
        .governments
        .get_mut(GovernmentKind::MerchantRepublic)
        .unwrap()
        .abilities
        .established_governor_gold_percent = 0;
    let gold = query::city_yields(&control.rules, &control.game, c).gold;
    // Merchant Republic adds 10 percentage points to the Displeased city's
    // -10% yield modifier, restoring the full 5 Gold from the Palace.
    assert_eq!(
        query::happiness(&control.rules, &control.game, c),
        c6_sim::city_economy::HappinessLevel::Displeased
    );
    assert_eq!(base, 450);
    assert_eq!(gold, base);
    assert_eq!(query::city_yields(&s.rules, &s.game, c).gold, 500);
}
#[test]
fn democracy_gold_purchase_advertisement_affordability_and_debit_and_theocracy_special_prices() {
    use c6_sim::engine::Currency;
    let (mut s, c, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game.units = Default::default();
    for (_, p) in s.game.players.iter_mut() {
        p.units.clear();
    }
    let item = Production::Unit(UnitKind::Builder.into());
    let base = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    adopt(&mut s, GovernmentKind::Democracy);
    let cost = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    assert_eq!(cost, base * 85 / 100);
    let command = Command::Purchase {
        city: c,
        item: item.clone(),
        currency: Currency::Gold,
    };
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(cost - 1);
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(PlayerId(0), command.clone()).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(cost);
    let view = s.player_view().unwrap();
    assert_eq!(
        view.assess_construction(c, &item, ConstructionMethod::Purchase(Currency::Gold))
            .unwrap()
            .purchase_cost,
        Some(cost)
    );
    assert!(view.allows(&command).unwrap());
    s.execute(PlayerId(0), command).unwrap();
    assert_eq!(s.game.players.get(PlayerId(0)).unwrap().gold.cents(), 0);
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, u)| u.owner == PlayerId(0) && u.kind == UnitKind::Builder)
    );
    neutral(&mut s);
    let naturalist = culture::naturalist_cost(&s.rules, &s.game, PlayerId(0));
    let rock = c6_sim::rock_bands::purchase_cost(&s.rules, &s.game, PlayerId(0));
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(100_000);
    adopt(&mut s, GovernmentKind::Theocracy);
    assert_eq!(
        culture::naturalist_cost(&s.rules, &s.game, PlayerId(0)),
        naturalist * 85 / 100
    );
    assert_eq!(
        c6_sim::rock_bands::purchase_cost(&s.rules, &s.game, PlayerId(0)),
        rock * 85 / 100
    );
    assert!(!query::faith_purchase_allowed(
        &s.rules,
        &s.game,
        PlayerId(0),
        &Production::Unit(UnitKind::Warrior.into())
    ));
    let center = s.game.cities.get(c).unwrap().plot;
    let chapel = district(&mut s, c, center, DistrictKind::GovernmentPlaza);
    s.game
        .districts
        .get_mut(chapel)
        .unwrap()
        .buildings
        .install(BuildingKind::GrandMastersChapel);
    assert!(query::faith_purchase_allowed(
        &s.rules,
        &s.game,
        PlayerId(0),
        &Production::Unit(UnitKind::Warrior.into())
    ));
    let mut control = paired(&s);
    Arc::make_mut(&mut control.rules)
        .governments
        .get_mut(GovernmentKind::Theocracy)
        .unwrap()
        .abilities
        .faith_purchase_discount = 0;
    let warrior = Production::Unit(UnitKind::Warrior.into());
    let normal = query::purchase_cost(
        &control.rules,
        &control.game,
        PlayerId(0),
        c,
        &warrior,
        true,
    )
    .unwrap();
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &warrior, true).unwrap(),
        (normal * 85 / 100) / 500 * 500
    );
}
#[test]
fn grand_masters_chapel_quotes_follow_pillage_across_cities() {
    use c6_sim::engine::Currency;

    let (mut s, capital, plots) = fixture(Ruleset::stock());
    let actor = s.game.active_player;
    let other = s.game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: plots[1],
        population: 1,
        ..Default::default()
    });
    s.game.players.get_mut(actor).unwrap().cities.push(other);
    district(&mut s, other, plots[2], DistrictKind::Suguba);
    let chapel = district(&mut s, capital, plots[0], DistrictKind::GovernmentPlaza);
    s.game
        .districts
        .get_mut(chapel)
        .unwrap()
        .buildings
        .install(BuildingKind::GrandMastersChapel);
    let item = Production::Unit(UnitKind::Warrior.into());
    let base = s.rules.units[UnitKind::Warrior].cost * 2;
    s.game.players.get_mut(actor).unwrap().faith = base.into();

    for pillaged in [false, true] {
        s.game
            .districts
            .get_mut(chapel)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::GrandMastersChapel, pillaged);
        let view = s.player_view().unwrap();
        for (city, cost) in [(capital, base), (other, 6_000)] {
            let faith = view.assess_construction(
                city,
                &item,
                ConstructionMethod::Purchase(Currency::Faith),
            );
            if pillaged {
                assert!(faith.is_err());
            } else {
                assert_eq!(faith.unwrap().purchase_cost, Some(cost));
            }
            assert_eq!(
                (!pillaged).then_some(cost),
                query::purchase_cost(&s.rules, &s.game, actor, city, &item, true)
            );
            let gold = view
                .assess_construction(city, &item, ConstructionMethod::Purchase(Currency::Gold))
                .unwrap();
            assert_eq!(
                gold.purchase_cost,
                query::purchase_cost(&s.rules, &s.game, actor, city, &item, false)
            );
        }
    }
}

#[test]
fn city_unit_prices_share_construction_and_research_progression() {
    use c6_sim::{engine::Currency, environment::Dedication, production};
    let (mut s, city, _) = fixture(Ruleset::stock());
    let actor = s.game.active_player;
    s.game.systems.environment.speed_percent = 50;
    let era = s.game.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::Monumentality);
    let builder = Production::Unit(UnitKind::Builder.into());
    let cost = |s: &Simulator, item: &Production, faith| {
        query::purchase_cost(&s.rules, &s.game, actor, city, item, faith)
    };
    assert_eq!(cost(&s, &builder, true), Some(3_500));
    assert_eq!(
        cost(&s, &Production::Unit(UnitKind::Settler.into()), true),
        Some(5_500)
    );
    s.game.players.get_mut(actor).unwrap().faith = 3_500.into();
    s.execute(
        actor,
        Command::Purchase {
            city,
            item: builder.clone(),
            currency: Currency::Faith,
        },
    )
    .unwrap();
    let unit = s
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Builder)
        .unwrap()
        .0;
    s.execute(actor, Command::DisbandUnit { unit }).unwrap();

    assert_eq!(cost(&s, &builder, false), Some(7_500));
    assert_eq!(
        query::production_cost_in_city(&s.rules, &s.game, city, &builder),
        Some(2_700)
    );
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: builder.clone(),
        },
    )
    .unwrap();
    production::add(&s.rules, &mut s.game, city, 2_700).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    assert_eq!(cost(&s, &builder, true), Some(4_000));
    assert_eq!(
        cost(&s, &Production::Unit(UnitKind::Settler.into()), true),
        Some(5_500)
    );
    assert_eq!(
        s.game.players.get(actor).unwrap().unit_construction_counts[&UnitKind::Builder],
        2
    );

    let technologies: Vec<_> = s
        .rules
        .technologies
        .keys()
        .take(s.rules.technologies.len().div_ceil(2))
        .cloned()
        .collect();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(technologies.into_iter().filter_map(|key| key.technology()));
    let trader = Production::Unit(UnitKind::Trader.into());
    assert_eq!(
        query::production_cost_in_city(&s.rules, &s.game, city, &trader),
        Some(5_000)
    );
    assert_eq!(cost(&s, &trader, false), Some(20_000));
    assert_eq!(cost(&s, &trader, true), Some(10_000));
    assert_eq!(
        cost(&s, &Production::Unit(UnitKind::Spy.into()), true),
        None
    );
}
#[test]
fn round_favor_uses_legacy_and_anarchy_through_snapshot_restore() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    let walls = district(&mut s, c, p[0], DistrictKind::CityCenter);
    s.game
        .districts
        .get_mut(walls)
        .unwrap()
        .buildings
        .install(BuildingKind::RenaissanceWalls);
    adopt(&mut s, GovernmentKind::Monarchy);
    let initial = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        initial
    );
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        initial + 4
    );
    // Legacy card preserves only wall clauses under a different government.
    adopt(&mut s, GovernmentKind::Democracy);
    s.game
        .systems
        .ordinary_content
        .legacy_cards
        .entry(PlayerId(0))
        .or_default()
        .insert(PolicyKind::GovMonarchy);
    configuration_fixture::select(&mut s, PlayerId(0), &[PolicyKind::GovMonarchy]);
    let prior = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        prior
    );
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        prior + 5
    );
    adopt(&mut s, GovernmentKind::Monarchy);
    assert!(s.game.players.get(PlayerId(0)).unwrap().in_anarchy());
    let before = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    for _ in 0..6 {
        end(&mut s);
        end(&mut restored);
        assert_eq!(
            s.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        before
    );
    assert!(!s.game.players.get(PlayerId(0)).unwrap().in_anarchy());
    end(&mut s);
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        before + 4
    );
    let mut changed = (*s.rules).clone();
    changed
        .governments
        .get_mut(GovernmentKind::Monarchy)
        .unwrap()
        .abilities
        .favor_per_turn = 99;
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &json).is_err());
}
#[test]
fn purchase_composition_district_truth_and_debit_for_gold_and_faith() {
    use c6_sim::engine::Currency;
    for (government, governor, promotions, currency) in [
        (
            GovernmentKind::Democracy,
            GovernorKind::Reyna,
            [
                Promotion::Harbormaster,
                Promotion::TaxCollector,
                Promotion::Contractor,
            ],
            Currency::Gold,
        ),
        (
            GovernmentKind::Theocracy,
            GovernorKind::Moksha,
            [
                Promotion::GrandInquisitor,
                Promotion::LayingOnOfHands,
                Promotion::DivineArchitect,
            ],
            Currency::Faith,
        ),
    ] {
        let (mut s, c, p) = fixture(Ruleset::stock());
        neutral(&mut s);
        adopt(&mut s, government);
        s.game.cities.get_mut(c).unwrap().population = 7;
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .insert(TechnologyId::Writing);
        s.game.cities.get_mut(c).unwrap().governor = Some(governor);
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .governors
            .push(Governor {
                city: Some(c),
                established_turn: s.game.turn,
                promotions: promotions.into(),
                ..Governor::new(governor)
            });
        district(&mut s, c, p[0], DistrictKind::Suguba);
        let plot = p
            .into_iter()
            .find(|plot| {
                query::can_place_district(&s.rules, &s.game, c, *plot, DistrictKind::Campus).is_ok()
            })
            .unwrap();
        let item = Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        };
        let cost = query::purchase_cost(
            &s.rules,
            &s.game,
            PlayerId(0),
            c,
            &item,
            currency == Currency::Faith,
        )
        .unwrap();
        let construction = query::production_cost_in_city(&s.rules, &s.game, c, &item).unwrap();
        let expected = if currency == Currency::Gold {
            (construction / 100 * 4 * 65 / 100) / 5 * 500
        } else {
            (construction / 100 * 2 * 65 / 100) / 5 * 500
        };
        assert_eq!(cost, expected);
        {
            let player = s.game.players.get_mut(PlayerId(0)).unwrap();
            player.gold.set_cents(cost);
            player.faith = cost.into();
        }
        s.execute(
            PlayerId(0),
            Command::Purchase {
                city: c,
                item,
                currency,
            },
        )
        .unwrap();
        let player = s.game.players.get(PlayerId(0)).unwrap();
        assert_eq!(
            if currency == Currency::Gold {
                player.gold.cents()
            } else {
                player.faith.hundredths()
            },
            0
        );
        assert_eq!(
            s.game
                .districts
                .get(s.game.board.get(plot).unwrap().district.unwrap())
                .unwrap()
                .kind,
            DistrictKind::Campus
        );
    }
}
#[test]
fn congress_and_city_purchase_percent_stack_in_documented_stages() {
    use c6_sim::{
        congress::{Enactment, Resolution, Side, Target},
        engine::Currency,
    };
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    district(&mut s, c, p[0], DistrictKind::Suguba);
    let item = Production::Unit(UnitKind::Warrior.into());
    let stock = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    adopt(&mut s, GovernmentKind::Democracy);
    s.game.systems.congress.active.push(Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency(Currency::Gold.into()),
        expires: s.game.turn + 100,
    });
    let actual = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    // Existing Suguba 80%, then the government adds -15 percentage points;
    // Congress halves the unit base before that combined 65% stage.
    assert_eq!(actual, (stock * 100 / 80) * 50 / 100 * 65 / 100);
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut(GovernmentKind::Democracy)
        .unwrap()
        .abilities
        .gold_purchase_discount = 0;
    assert_eq!(
        query::purchase_cost(&removed.rules, &removed.game, PlayerId(0), c, &item, false).unwrap(),
        stock / 2
    );
}
#[test]
fn tier_favor_replaces_flat_upkeep_placeholder_including_chiefdom_and_tier_four() {
    for (key, favor) in [
        (GovernmentKind::Chiefdom, 0),
        (GovernmentKind::DigitalDemocracy, 4),
        (GovernmentKind::SyntheticTechnocracy, 4),
        (GovernmentKind::CorporateLibertarianism, 4),
    ] {
        let (mut s, _, _) = fixture(Ruleset::stock());
        if key != GovernmentKind::Chiefdom {
            neutral(&mut s);
            adopt(&mut s, key);
        }
        let before = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
        end(&mut s);
        end(&mut s);
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
            before + favor,
            "{key}"
        );
    }
}
#[test]
fn theocracy_special_faith_purchases_debit_advertised_prices_and_preserve_rejected_rng() {
    use c6_sim::systems::SystemCommand;
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(100_000);
    adopt(&mut s, GovernmentKind::Theocracy);
    s.game.units = Default::default();
    for (_, player) in s.game.players.iter_mut() {
        player.units.clear();
    }
    let faith = s.game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Faith".into(),
        ..Default::default()
    });
    c6_sim::religion::force_majority(&mut s.game, c, faith);
    s.game.players.get_mut(PlayerId(0)).unwrap().religion = Some(faith);
    let holy = district(&mut s, c, p[0], DistrictKind::HolySite);
    s.game
        .districts
        .get_mut(holy)
        .unwrap()
        .buildings
        .install(BuildingKind::Shrine);
    let item = Production::Unit(UnitKind::Missionary.into());
    let cost = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, true).unwrap();
    assert_eq!(cost, 12_500);
    s.game.players.get_mut(PlayerId(0)).unwrap().faith = cost.into();
    s.execute(
        PlayerId(0),
        Command::System(SystemCommand::Religion(
            c6_sim::religion::Command::Purchase {
                city: c,
                kind: UnitKind::Missionary,
            },
        )),
    )
    .unwrap();
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().faith.hundredths(),
        0
    );
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, u)| u.kind == UnitKind::Missionary)
    );
    assert_eq!(
        s.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .unit_construction_counts[&UnitKind::Missionary],
        1
    );
    assert_eq!(
        c6_sim::religion::purchase_cost(&s.rules, &s.game, c, UnitKind::Missionary).unwrap(),
        13_500
    );
    s.game.units = Default::default();
    s.game.players.get_mut(PlayerId(0)).unwrap().units.clear();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .extend([CivicId::Conservation, CivicId::ColdWar]);
    district(&mut s, c, p[1], DistrictKind::Suguba);
    for rock in [false, true] {
        let item = Production::Unit(
            if rock {
                UnitKind::RockBand
            } else {
                UnitKind::Naturalist
            }
            .into(),
        );
        let cost = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, true).unwrap();
        assert_eq!(cost, 39_000);
        let command = if rock {
            Command::System(SystemCommand::RockBand(
                c6_sim::rock_bands::Command::Purchase {
                    city: c,
                    name: "Discounted".into(),
                },
            ))
        } else {
            Command::System(SystemCommand::Culture(
                culture::Command::PurchaseNaturalist { city: c },
            ))
        };
        s.game.players.get_mut(PlayerId(0)).unwrap().faith = (cost - 1).into();
        let before = s.snapshot_json().unwrap();
        assert!(s.execute(PlayerId(0), command.clone()).is_err());
        assert_eq!(s.snapshot_json().unwrap(), before);
        s.game.players.get_mut(PlayerId(0)).unwrap().faith = cost.into();
        s.execute(PlayerId(0), command).unwrap();
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().faith.hundredths(),
            0
        );
        assert!(s.game.units.iter().any(|(_, u)| u.kind
            == if rock {
                UnitKind::RockBand
            } else {
                UnitKind::Naturalist
            }));
        s.game.units = Default::default();
        s.game.players.get_mut(PlayerId(0)).unwrap().units.clear();
    }
}
