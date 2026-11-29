//! Independent approximate public-reference availability; no native parity claim.
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::UnitKind;
use c6_sim::modifier::recipient::{
    CityModifier::ProductionOrderPercent, Modifier as RecipientModifier, OrderProductionRate,
    ProductionOrderModifier, ProductionOrderSelector,
};
use c6_sim::production_rules::UnitSelector;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use super::city_state_opening::found_city_state_capital;
use super::owner_activation::next_activation;
use c6_sim::{
    Command, Simulator,
    civilization::{CivilizationSelection, ContentKind, UniqueContent},
    diplomacy::{self as d, Quest},
    engine::{self, Currency, GameEvent},
    ids::{CityId, PlayerId},
    model::{
        City, District, Era, Governor, Production, Terrain, UnitFormation, UnitOrder,
        VictoryConditions, VictoryKind,
    },
    player_view::ConstructionMethod,
    production::{self, QueueEdit},
    query,
    rules::{Ruleset, UnitAcquisition},
    setup::{GameConfig, new_game_with_roster},
    systems::SystemCommand,
    unit_economy,
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn opening_fixture() -> (Simulator, PlayerId, CityId, PlayerId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
        &[CivilizationSelection {
            civilization: CivilizationKind::America,
            leader: rules.civilizations[CivilizationKind::America]
                .default_leader
                .unwrap(),
        }],
    )
    .unwrap();
    let mut s = Simulator::new(rules, game).unwrap();
    let actor = s.game.active_player;
    let settler = s
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| s.game.units.get(*id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    s.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    let cs = PlayerId(1);
    s.game.systems.environment.hazards.clear();
    configuration_fixture::repair(&mut s, actor);
    (s, actor, city, cs)
}
fn fixture() -> (Simulator, PlayerId, CityId, PlayerId) {
    let (mut s, actor, city, cs) = opening_fixture();
    s.game.players.get_mut(actor).unwrap().met.insert(cs);
    s.game.players.get_mut(cs).unwrap().met.insert(actor);
    s.game.players.get_mut(actor).unwrap().envoys.clear();
    (s, actor, city, cs)
}
fn quest_fixture() -> (Simulator, PlayerId, CityId, PlayerId) {
    let (mut s, actor, city, cs) = opening_fixture();
    found_city_state_capital(&mut s, cs);
    assert!(s.game.players.get_mut(actor).unwrap().met.insert(cs));
    d::on_players_met(&s.rules, &mut s.game, actor, cs);
    assert!(s.game.players.get(cs).unwrap().met.contains(&actor));
    assert_eq!(s.game.players.get(actor).unwrap().envoys.get(&cs), Some(&1));
    // Clear the automatic first-contact quest so these cases can test manual offers.
    s.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&cs)
        .unwrap()
        .quests
        .remove(&actor);
    (s, actor, city, cs)
}
fn available(s: &Simulator, actor: PlayerId, kind: UnitKind) -> unit_economy::UnitAvailability {
    unit_economy::availability(&s.rules, s.game.players.get(actor).unwrap(), kind).unwrap()
}
fn quest_command(actor: PlayerId, kind: UnitKind) -> d::Command {
    d::Command::IssueQuest {
        target: actor,
        quest: Quest::TrainUnit(kind.into()),
    }
}
fn issue(s: &mut Simulator, actor: PlayerId, cs: PlayerId, kind: UnitKind) {
    s.game.active_player = cs;
    s.execute(
        cs,
        Command::System(SystemCommand::Diplomacy(quest_command(actor, kind))),
    )
    .unwrap();
    s.game.active_player = actor;
}
fn import_train_unit_quest(s: &mut Simulator, actor: PlayerId, cs: PlayerId, kind: UnitKind) {
    s.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&cs)
        .unwrap()
        .quests
        .insert(actor, Quest::TrainUnit(kind.into()));
}
fn offered(s: &Simulator, actor: PlayerId, command: &Command) -> bool {
    let view = s.player_view().unwrap();
    assert_eq!(view.player(), actor);
    match command {
        Command::SetProduction { city, production } => {
            view.assess_construction(*city, production, ConstructionMethod::Select)
        }
        Command::EditProductionQueue { city, edit } => view.assess_production_queue(*city, edit),
        Command::Purchase {
            city,
            item,
            currency,
        } => view.assess_construction(*city, item, ConstructionMethod::Purchase(*currency)),
        _ => panic!("expected a construction command, got {command:?}"),
    }
    .is_ok()
}
fn unlock(s: &mut Simulator, actor: PlayerId, kind: UnitKind) {
    let def = &s.rules.units[kind];
    let player = s.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(def.requirements.technology.clone());
    player.civics.extend(def.requirements.civic.clone());
    player.gold.set_cents(10_000_000);
    for key in s.rules.resources.keys() {
        player.resources.insert(key.clone(), 100);
    }
}
fn cutoff(s: &mut Simulator, actor: PlayerId, kind: UnitKind) -> (ResearchKey, bool) {
    let def = &s.rules.units[kind];
    let player = s.game.players.get_mut(actor).unwrap();
    if let Some(key) = &def.obsolete_technology {
        player.technologies.insert(key.clone());
        ((*key).into(), false)
    } else {
        let key = def.obsolete_civic.clone().unwrap();
        player.civics.insert(key.clone());
        (key.into(), true)
    }
}
fn emit(s: &mut Simulator, actor: PlayerId, key: ResearchKey, civic: bool) {
    d::on_citystate_event(
        &s.rules,
        &mut s.game,
        &GameEvent::ResearchCompleted { actor, key, civic },
    );
}

#[test]
fn formation_recruitment_respects_replacement_unlock_and_obsolescence() {
    use c6_sim::action_space::Availability;

    let (mut s, actor, city, _) = fixture();
    enable_land_formations(&mut s, actor, city);
    let rules = Arc::make_mut(&mut s.rules);
    let replacement = UnitKind::Ranger;
    let mut def = rules.units[UnitKind::Scout].clone();
    def.requirements.technology = Some(TechnologyId::Pottery);
    def.obsolete_civic = Some(CivicId::Craftsmanship);
    def.upgrades_to = None;
    rules.units.insert(replacement.into(), def);
    rules.unique_content.items.insert(
        replacement.into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: Some(CivilizationKind::America),
            leader: None,
            replaces: Some(UnitKind::Scout),
        },
    );
    let order = |kind| UnitOrder::new(kind, UnitFormation::CorpsOrFleet);
    let append = |kind| QueueEdit::Append {
        item: Production::Unit(order(kind)),
    };
    s.game.cities.get_mut(city).unwrap().production =
        Some(Production::Unit(UnitKind::Builder.into()));
    for (technology, civic, should_offer) in [
        (None, None, false),
        (Some(TechnologyId::Pottery), None, true),
        (
            Some(TechnologyId::Pottery),
            Some(CivicId::Craftsmanship),
            false,
        ),
    ] {
        let player = s.game.players.get_mut(actor).unwrap();
        player.technologies.remove(&TechnologyId::Pottery);
        player.civics.remove(&CivicId::Craftsmanship);
        player.technologies.extend(technology);
        player.civics.extend(civic);
        let view = s.player_view().unwrap();
        let choice = view.assess_production_queue(city, &append(replacement));
        assert_eq!(choice.is_ok(), should_offer, "{choice:?}");
        if let Ok(choice) = choice {
            assert_eq!(choice.availability, Availability::Known);
        }
        assert!(
            view.assess_production_queue(city, &append(UnitKind::Scout))
                .is_err()
        );
    }
}

#[test]
fn quest_offers_use_exact_identity_trainability_and_the_prerequisite_era() {
    let (mut s, actor, city, cs) = quest_fixture();
    let rules = Arc::make_mut(&mut s.rules);
    let mut replacement = rules.units[UnitKind::Swordsman].clone();
    replacement.requirements.technology = None;
    replacement.requirements.civic = Some(CivicId::Feudalism);
    replacement.obsolete_technology = None;
    replacement.obsolete_civic = None;
    rules.units.insert(UnitKind::Impi, replacement);
    rules.unique_content.items.insert(
        UnitKind::Impi,
        UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: Some(CivilizationKind::America),
            leader: None,
            replaces: Some(UnitKind::Swordsman),
        },
    );
    let player = s.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::IronWorking);
    player.era = Era::Classical;
    assert!(!available(&s, actor, UnitKind::Swordsman).owned_identity);
    assert!(!available(&s, actor, UnitKind::Impi).unlocked);
    s.game.active_player = cs;
    let quest_offered = |s: &Simulator, kind| {
        let order = Command::System(SystemCommand::Diplomacy(quest_command(actor, kind)));
        s.player_view()
            .unwrap()
            .diplomatic_quest_options(actor)
            .iter()
            .any(|family| family.choices.contains(&order))
    };
    for kind in [
        UnitKind::Swordsman,
        UnitKind::Impi,
        UnitKind::Legion,
        UnitKind::ComandanteGeneral,
    ] {
        assert!(!quest_offered(&s, kind));
        assert!(
            d::validate(&s.rules, &s.game, cs, &quest_command(actor, kind)).is_err(),
            "{kind}"
        );
    }
    s.game.players.get_mut(actor).unwrap().era = Era::Medieval;
    assert!(quest_offered(&s, UnitKind::Impi));
    assert!(!available(&s, actor, UnitKind::Impi).unlocked);
    assert!(d::validate(&s.rules, &s.game, cs, &quest_command(actor, UnitKind::Impi)).is_ok());
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::Unit(UnitKind::Impi.into())
        )
        .is_err()
    );
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Impi)
        .unwrap()
        .acquisition = UnitAcquisition::PurchaseOnly;
    assert!(d::validate(&s.rules, &s.game, cs, &quest_command(actor, UnitKind::Impi)).is_err());
}

#[test]
fn hard_training_cutoff_alone_leaves_an_existing_quest_pending() {
    for kind in [UnitKind::HeavyChariot, UnitKind::Archer] {
        let (mut s, actor, _, cs) = quest_fixture();
        unlock(&mut s, actor, kind);
        issue(&mut s, actor, cs, kind);
        let rng = serde_json::to_string(&s.game.rng).unwrap();
        let (key, civic) = cutoff(&mut s, actor, kind);
        emit(&mut s, actor, key.clone(), civic);
        emit(&mut s, actor, key, civic);
        d::on_round(&s.rules, &mut s.game);
        assert_eq!(
            s.game.systems.diplomacy.city_states[&cs].quests.get(&actor),
            Some(&Quest::TrainUnit(kind.into()))
        );
        assert!(!s.game.systems.diplomacy.quest_failed_era.contains(&(
            cs,
            actor,
            s.game.world.era
        )));
        assert!(!s.game.systems.diplomacy.quest_completed_era.contains(&(
            cs,
            actor,
            s.game.world.era
        )));
        assert_eq!(s.game.players.get(actor).unwrap().envoys.get(&cs), Some(&1));
        assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
    }
}

#[test]
fn imported_hidden_identity_quests_are_untouched_by_round_reconciliation() {
    for kind in [UnitKind::Legion, UnitKind::ComandanteGeneral] {
        let (mut s, actor, _, cs) = fixture();
        import_train_unit_quest(&mut s, actor, cs, kind);
        d::on_round(&s.rules, &mut s.game);
        assert_eq!(
            s.game.systems.diplomacy.city_states[&cs].quests.get(&actor),
            Some(&Quest::TrainUnit(kind.into()))
        );
        assert!(!s.game.systems.diplomacy.quest_failed_era.contains(&(
            cs,
            actor,
            s.game.world.era
        )));
    }
}

fn vacate_starting_warrior(s: &mut Simulator, actor: PlayerId, city: CityId) {
    let home = s.game.cities.get(city).unwrap();
    let reserve = home
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != home.plot
                && s.game
                    .board
                    .get(plot)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    for (_, unit) in s.game.units.iter_mut() {
        if unit.owner == actor && unit.kind == UnitKind::Warrior && unit.plot == home.plot {
            unit.plot = reserve;
        }
    }
}

#[test]
fn superseded_waiting_unit_pops_at_front_and_banked_unit_stays_available_to_direct_selection() {
    let (mut s, actor, city, _) = fixture();
    unlock(&mut s, actor, UnitKind::Swordsman);
    let warrior = Production::Unit(UnitKind::Warrior.into());
    let scout = Production::Unit(UnitKind::Scout.into());
    let edit = |edit| Command::EditProductionQueue { city, edit };
    let append = edit(QueueEdit::Append {
        item: warrior.clone(),
    });
    let set_stock = |s: &mut Simulator, amount| {
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Iron, amount);
    };
    set_stock(&mut s, 19);
    production::select(&s.rules, &mut s.game, city, warrior.clone()).unwrap();
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    production::select(&s.rules, &mut s.game, city, scout).unwrap();
    assert!(offered(&s, actor, &append));
    s.execute(actor, append).unwrap();
    set_stock(&mut s, 20);
    let swap = edit(QueueEdit::SwapActive { index: 0 });
    assert!(!offered(&s, actor, &swap));
    assert!(s.execute(actor, swap).is_err());
    s.execute(actor, edit(QueueEdit::RemoveActive)).unwrap();
    let current = s.game.cities.get(city).unwrap();
    assert!(current.production.is_none());
    assert!(current.production_bank.queue.is_empty());
    assert_eq!(current.production_bank.invested(&warrior), 123);
    let resume = Command::SetProduction {
        city,
        production: warrior.clone(),
    };
    assert!(offered(&s, actor, &resume));
    s.execute(actor, resume).unwrap();
    assert_eq!(production::progress(&s.game, city), 123);
    assert_eq!(
        s.game.players.get(actor).unwrap().resources[ResourceKind::Iron],
        20
    );
    assert!(query::can_purchase(&s.rules, &s.game, city, &warrior, false).is_err());
}

#[test]
fn newer_affordable_kind_suppresses_past_unfunded_tiers_after_actual_unlocks() {
    let (mut s, actor, city, _) = fixture();
    let rules = Arc::make_mut(&mut s.rules);
    let mut replacement = rules.units[UnitKind::Swordsman].clone();
    replacement.requirements.technology = None;
    replacement.requirements.civic = Some(CivicId::Feudalism);
    replacement.resource_cost.as_mut().unwrap().acquisition = 7;
    rules.units.insert(UnitKind::Impi, replacement);
    rules.unique_content.items.insert(
        UnitKind::Impi,
        UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: Some(CivilizationKind::America),
            leader: None,
            replaces: Some(UnitKind::Swordsman),
        },
    );
    let newer = rules.units.get_mut(UnitKind::ManAtArms).unwrap();
    newer.resource_cost.as_mut().unwrap().resource = ResourceKind::Niter;
    newer.gold_cost = 0;
    unlock(&mut s, actor, UnitKind::Swordsman);
    unlock(&mut s, actor, UnitKind::ManAtArms);
    let warrior = Production::Unit(UnitKind::Warrior.into());
    let replacement = Production::Unit(UnitKind::Impi.into());
    let newer = Production::Unit(UnitKind::ManAtArms.into());
    assert!(query::can_produce(&s.rules, &s.game, city, &warrior).is_ok());
    assert!(query::can_produce(&s.rules, &s.game, city, &replacement).is_err());

    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Feudalism);
    for (iron, niter, expected) in [(6, 19, &warrior), (7, 19, &replacement), (6, 20, &newer)] {
        let player = s.game.players.get_mut(actor).unwrap();
        player.resources.insert(ResourceKind::Iron, iron);
        player.resources.insert(ResourceKind::Niter, niter);
        for item in [&warrior, &replacement, &newer] {
            assert_eq!(
                query::can_produce(&s.rules, &s.game, city, item).is_ok(),
                item == expected
            );
        }
    }
    // This successor can be trained but has no Gold purchase price in this ruleset.
    let command = Command::Purchase {
        city,
        item: warrior.clone(),
        currency: Currency::Gold,
    };
    assert!(query::can_purchase(&s.rules, &s.game, city, &warrior, false).is_ok());
    assert!(offered(&s, actor, &command));
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::ManAtArms)
        .unwrap()
        .upgrades_to = Some(UnitKind::Warrior);
    assert!(query::can_produce(&s.rules, &s.game, city, &warrior).is_ok());
    assert!(query::can_produce(&s.rules, &s.game, city, &newer).is_ok());
}

fn enable_land_formations(s: &mut Simulator, actor: PlayerId, city: CityId) {
    let center = s.game.cities.get(city).unwrap().plot;
    let plot = s.game.board.neighbors(center)[0];
    let district = s.game.districts.insert(District {
        fortification: Some(Default::default()),
        city,
        kind: DistrictKind::Encampment,
        plot,
        buildings: [
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ]
        .into(),
        ..Default::default()
    });
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    s.game.board.get_mut(plot).unwrap().district = Some(district);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .extend([CivicId::Nationalism, CivicId::Mobilization]);
}

#[test]
fn ready_obsolete_front_can_deploy_when_successor_training_fails() {
    let (mut s, actor, city, _) = fixture();
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .obsolete_technology = Some(TechnologyId::Pottery);
    unlock(&mut s, actor, UnitKind::Swordsman);
    let source = Production::Unit(UnitKind::Swordsman.into());
    production::select(&s.rules, &mut s.game, city, source.clone()).unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &source).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    let player = s.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend([TechnologyId::Pottery, TechnologyId::Apprenticeship]);
    player.resources.insert(ResourceKind::Iron, 19);

    production::add(&s.rules, &mut s.game, city, 200).unwrap();
    assert_eq!(production::progress(&s.game, city), cost);
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut Vec::new()
    ));
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Swordsman)
    );
    assert!(
        s.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&source)
            .is_none()
    );
    assert_eq!(
        s.game.players.get(actor).unwrap().resources[ResourceKind::Iron],
        19
    );
}

#[test]
fn successor_affordability_uses_city_resource_discounts_and_purchase_currency() {
    let (mut s, actor, city, _) = fixture();
    unlock(&mut s, actor, UnitKind::Swordsman);
    let active_item = Production::Unit(UnitKind::Builder.into());
    s.game.cities.get_mut(city).unwrap().production = Some(active_item.clone());

    let second_plot = s
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = s.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && !matches!(
                    tile.terrain,
                    Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                )
                && tile.district.is_none()
                && s.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let second = s.game.cities.insert(City {
        owner: actor,
        founder: actor,
        name: "Second city".into(),
        plot: second_plot,
        population: 1,
        territory: [second_plot].into(),
        production: Some(active_item),
        ..Default::default()
    });
    let tile = s.game.board.get_mut(second_plot).unwrap();
    tile.owner = Some(actor);
    tile.city = Some(second);
    let chapel = s.game.districts.insert(District {
        city,
        kind: DistrictKind::GovernmentPlaza,
        buildings: [BuildingKind::GrandMastersChapel].into(),
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(chapel);

    let warrior = Production::Unit(UnitKind::Warrior.into());
    let swordsman = Production::Unit(UnitKind::Swordsman.into());
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .gold_cost = 0;
    let gold_price = |s: &Simulator, city, item| {
        query::purchase_cost(&s.rules, &s.game, actor, city, item, false).unwrap()
    };
    let spendable_gold = gold_price(&s, second, &warrior);
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &swordsman, false),
        None
    );
    assert!(query::purchase_cost(&s.rules, &s.game, actor, city, &swordsman, true).is_some());
    let stock = unit_economy::acquisition_cost(&s.rules.units[UnitKind::Swordsman], 20)
        .unwrap()
        .amount;
    let player = s.game.players.get_mut(actor).unwrap();
    player.cities.push(second);
    player.gold.set_cents(spendable_gold);
    player.faith = 10_000_000.into();
    player.resources.insert(ResourceKind::Iron, stock);
    player.governors.push(Governor {
        promotions: [Promotion::BlackMarketeer].into(),
        city: Some(city),
        established_turn: s.game.turn,
        ..Governor::new(GovernorKind::Magnus)
    });
    refresh_visibility(&s.rules, &mut s.game);

    let view = s.player_view().unwrap();
    let methods = [
        ConstructionMethod::Select,
        ConstructionMethod::Append,
        ConstructionMethod::Purchase(Currency::Gold),
        ConstructionMethod::Purchase(Currency::Faith),
    ];
    for (city, expected) in [(city, [false, false, true, false]), (second, [true; 4])] {
        for (method, should_offer) in methods.into_iter().zip(expected) {
            let choice = view.assess_construction(city, &warrior, method);
            assert_eq!(
                choice.is_ok(),
                should_offer,
                "{city:?} {method:?}: {choice:?}"
            );
        }
        let quote = view
            .assess_construction(city, &warrior, ConstructionMethod::Purchase(Currency::Gold))
            .unwrap();
        assert_eq!(quote.purchase_cost, Some(gold_price(&s, city, &warrior)));
    }
}

#[test]
fn rollover_overwrites_banked_successor_and_debits_full_formation_cost() {
    let (mut s, actor, city, _) = fixture();
    enable_land_formations(&mut s, actor, city);
    unlock(&mut s, actor, UnitKind::Swordsman);
    let old = Production::Unit(UnitOrder::new(
        UnitKind::Swordsman,
        UnitFormation::CorpsOrFleet,
    ));
    let next = Production::Unit(UnitOrder::new(
        UnitKind::ManAtArms,
        UnitFormation::CorpsOrFleet,
    ));
    production::select(&s.rules, &mut s.game, city, old.clone()).unwrap();
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    let player = s.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend([TechnologyId::Apprenticeship, TechnologyId::ReplaceableParts]);
    player.resources.insert(ResourceKind::Iron, 25);
    let bank = &mut s.game.cities.get_mut(city).unwrap().production_bank;
    bank.overflow = 100.into();
    bank.investments.push(production::ProductionInvestment {
        item: next.clone(),
        invested: 999.into(),
        completion_overflow: None,
        upfront_resources: [(ResourceKind::Iron, 30)].into(),
        pending_unit_carbon_payer: None,
        started_turn: s.game.turn,
    });

    production::add(&s.rules, &mut s.game, city, 200).unwrap();

    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.production, Some(next.clone()));
    let source = c.production_bank.investment(&old).unwrap();
    assert_eq!(source.invested, -300);
    assert!(source.upfront_resources.is_empty());
    let entry = c.production_bank.investment(&next).unwrap();
    assert_eq!(entry.invested, 423);
    assert_eq!(entry.upfront_resources[&ResourceKind::Iron], 30);
    assert_eq!(c.production_bank.overflow, 0);
    assert_eq!(
        s.game.players.get(actor).unwrap().resources[ResourceKind::Iron],
        0
    );
    let snapshot = s.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn owner_activation_migrates_selected_corps_past_hard_obsolete_successor() {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case {
        Funded,
        AlreadyBanked,
        InsufficientStock,
        MissingIntermediateUnlock,
        Cycle,
    }

    for case in [
        Case::Funded,
        Case::AlreadyBanked,
        Case::InsufficientStock,
        Case::MissingIntermediateUnlock,
        Case::Cycle,
    ] {
        let (mut s, actor, city, _) = fixture();
        enable_land_formations(&mut s, actor, city);
        unlock(&mut s, actor, UnitKind::Swordsman);
        configuration_fixture::repair(&mut s, actor);
        let corps = |kind| Production::Unit(UnitOrder::new(kind, UnitFormation::CorpsOrFleet));
        let old = corps(UnitKind::Swordsman);
        let skipped = corps(UnitKind::ManAtArms);
        let next = corps(UnitKind::Musketman);
        s.execute(
            actor,
            Command::SetProduction {
                city,
                production: old.clone(),
            },
        )
        .unwrap();
        production::add(&s.rules, &mut s.game, city, 123).unwrap();

        let player = s.game.players.get_mut(actor).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        player
            .technologies
            .extend([TechnologyId::Gunpowder, TechnologyId::ReplaceableParts]);
        if case != Case::MissingIntermediateUnlock {
            player.technologies.insert(TechnologyId::Apprenticeship);
        }
        let niter = if case == Case::InsufficientStock {
            29
        } else {
            30
        };
        player.resources.insert(ResourceKind::Niter, niter);
        let iron = player.resources[ResourceKind::Iron];
        if case == Case::Cycle {
            Arc::make_mut(&mut s.rules)
                .units
                .get_mut(UnitKind::ManAtArms)
                .unwrap()
                .upgrades_to = Some(UnitKind::Swordsman);
        }
        let bank = &mut s.game.cities.get_mut(city).unwrap().production_bank;
        if case == Case::AlreadyBanked {
            bank.investments.push(production::ProductionInvestment {
                item: next.clone(),
                invested: 77.into(),
                completion_overflow: None,
                upfront_resources: [(ResourceKind::Niter, 40)].into(),
                pending_unit_carbon_payer: None,
                started_turn: s.game.turn,
            });
        }
        let before = serde_json::to_value(&bank.investments).unwrap();

        next_activation(&mut s, actor);

        let c = s.game.cities.get(city).unwrap();
        let bank = &c.production_bank;
        let stock = &s.game.players.get(actor).unwrap().resources;
        assert_eq!(stock[ResourceKind::Iron], iron, "{case:?}");
        assert!(bank.investment(&skipped).is_none(), "{case:?}");
        match case {
            Case::Funded | Case::AlreadyBanked | Case::InsufficientStock => {
                assert_eq!(
                    c.production.as_ref(),
                    (case != Case::InsufficientStock).then_some(&next)
                );
                assert!(bank.invested(&old) < 0);
                let investment = bank.investment(&next).unwrap();
                assert_eq!(
                    investment.invested.raw_q8() + bank.exact_investment(&old).raw_q8(),
                    123 * 256 / 100,
                );
                if case == Case::AlreadyBanked {
                    assert_eq!(investment.upfront_resources[&ResourceKind::Niter], 40);
                } else {
                    assert!(investment.upfront_resources.is_empty());
                }
                assert_eq!(stock[ResourceKind::Niter], 0);
            }
            Case::MissingIntermediateUnlock | Case::Cycle => {
                assert!(c.production.is_none(), "{case:?}");
                assert_eq!(
                    serde_json::to_value(&bank.investments).unwrap(),
                    before,
                    "{case:?}"
                );
                assert_eq!(stock[ResourceKind::Niter], niter, "{case:?}");
            }
        }
    }
}

#[test]
fn civil_engineering_reconciles_battering_ram_and_siege_tower_production() {
    for (kind, technologies, expected) in [
        (
            UnitKind::BatteringRam,
            &[TechnologyId::Machinery, TechnologyId::Sanitation][..],
            Some(UnitKind::Medic),
        ),
        (
            UnitKind::SiegeTower,
            &[TechnologyId::Sanitation][..],
            Some(UnitKind::Medic),
        ),
        (
            UnitKind::BatteringRam,
            &[
                TechnologyId::Machinery,
                TechnologyId::Sanitation,
                TechnologyId::Combustion,
            ][..],
            Some(UnitKind::SupplyConvoy),
        ),
        (
            UnitKind::BatteringRam,
            &[TechnologyId::Machinery][..],
            Some(UnitKind::BatteringRam),
        ),
        (
            UnitKind::BatteringRam,
            &[TechnologyId::Sanitation][..],
            None,
        ),
    ] {
        let (mut s, actor, city, _) = fixture();
        unlock(&mut s, actor, kind);
        let old = Production::Unit(kind.into());
        production::select(&s.rules, &mut s.game, city, old.clone()).unwrap();
        production::add(&s.rules, &mut s.game, city, 123).unwrap();
        let original = s
            .game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&old)
            .unwrap()
            .clone();
        let player = s.game.players.get_mut(actor).unwrap();
        player.technologies.extend(technologies.iter().copied());
        let stock = player.resources.clone();

        engine::grant_research(
            &s.rules,
            &mut s.game,
            actor,
            &ResearchKey::Civic(CivicId::CivilEngineering),
            true,
        )
        .unwrap();
        configuration_fixture::repair(&mut s, actor);
        assert_eq!(
            s.game.cities.get(city).unwrap().production.as_ref(),
            Some(&old)
        );

        production::add(&s.rules, &mut s.game, city, 200).unwrap();

        let c = s.game.cities.get(city).unwrap();
        let next = expected.map(|key| Production::Unit(key.into()));
        assert_eq!(c.production, next, "{kind}, {technologies:?}");
        let source = c.production_bank.investment(&old).unwrap();
        assert_eq!(source.started_turn, original.started_turn);
        assert_eq!(source.upfront_resources, original.upfront_resources);
        if let Some(next) = next.filter(|next| next != &old) {
            assert_eq!(source.invested, -200);
            assert_eq!(
                c.production_bank.invested(&next),
                original.invested.hundredths() + 200
            );
        } else {
            assert_eq!(source.invested, original.invested);
        }
        assert_eq!(s.game.players.get(actor).unwrap().resources, stock);
    }
}

#[test]
fn owner_activation_carries_observation_balloon_production_to_drone() {
    let (mut s, actor, city, _) = fixture();
    unlock(&mut s, actor, UnitKind::ObservationBalloon);
    // Isolate the Drone production bonus from the luxuries seeded by unlock.
    s.game.players.get_mut(actor).unwrap().resources.clear();
    let balloon = Production::Unit(UnitKind::ObservationBalloon.into());
    let drone = Production::Unit(UnitKind::Drone.into());
    production::select(&s.rules, &mut s.game, city, balloon.clone()).unwrap();
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    let scout = Production::Unit(UnitKind::Scout.into());
    s.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: scout.clone(),
            },
        },
    )
    .unwrap();
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut(GovernmentKind::Chiefdom)
        .unwrap()
        .wildcard_slots = 1;
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::CodeOfLaws);
    configuration_fixture::repair(&mut s, actor);
    let policy = s
        .game
        .players
        .get(actor)
        .unwrap()
        .policies
        .iter()
        .next()
        .unwrap();
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut(policy)
        .unwrap()
        .modifiers
        .push(RecipientModifier::City(ProductionOrderPercent(
            ProductionOrderModifier {
                conditions: Vec::new(),
                selector: ProductionOrderSelector::Units(UnitSelector::Key(UnitKind::Drone)),
                rate: OrderProductionRate(50),
            },
        )));
    let player = s.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Computers);
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::Craftsmanship));

    let base = query::city_yields(&s.rules, &s.game, city).production;
    next_activation(&mut s, actor);

    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&drone));
    assert_eq!(c.production_bank.queue, [scout]);
    assert_eq!(c.production_bank.invested(&balloon), -base * 3 / 2);
    let investment = c.production_bank.investment(&drone).unwrap();
    assert_eq!(
        investment.invested,
        123 - c.production_bank.invested(&balloon)
    );
    assert!(investment.upfront_resources.is_empty());
}

#[test]
fn existing_obsolete_field_unit_survives_and_upgrades_normally() {
    let (mut s, actor, _, _) = fixture();
    unlock(&mut s, actor, UnitKind::Swordsman);
    let unit = s
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| s.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    s.game.units.get_mut(unit).unwrap().plot = center;
    s.game.board.get_mut(center).unwrap().owner = Some(actor);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Gunpowder);
    assert_eq!(s.game.units.get(unit).unwrap().kind, UnitKind::Warrior);
    refresh_visibility(&s.rules, &mut s.game);
    let unit = upgrade_replacement::upgrade(&mut s, actor, unit);
    assert_eq!(s.game.units.get(unit).unwrap().kind, UnitKind::Swordsman);
}

#[test]
fn warrior_cutoff_leaves_quest_pending_while_stale_order_waits_for_production_credit() {
    let (mut s, actor, city, cs) = fixture();
    import_train_unit_quest(&mut s, actor, cs, UnitKind::Warrior);
    production::select(
        &s.rules,
        &mut s.game,
        city,
        Production::Unit(UnitKind::Warrior.into()),
    )
    .unwrap();
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    engine::grant_research(
        &s.rules,
        &mut s.game,
        actor,
        &ResearchKey::Technology(TechnologyId::Gunpowder),
        false,
    )
    .unwrap();
    let unit = s.game.players.get(actor).unwrap().units[0];
    s.execute(actor, Command::SkipUnit { unit }).unwrap();
    assert_eq!(
        s.game.cities.get(city).unwrap().production,
        Some(Production::Unit(UnitKind::Warrior.into()))
    );
    production::add(&s.rules, &mut s.game, city, 200).unwrap();
    assert!(s.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(
        s.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&Production::Unit(UnitKind::Warrior.into())),
        123
    );
    assert_eq!(
        s.game.systems.diplomacy.city_states[&cs].quests.get(&actor),
        Some(&Quest::TrainUnit(UnitKind::Warrior))
    );
}

#[test]
fn rollover_single_precheck_keeps_old_front_until_stock_covers_the_successor() {
    let (mut s, actor, city, _) = fixture();
    enable_land_formations(&mut s, actor, city);
    unlock(&mut s, actor, UnitKind::Swordsman);
    configuration_fixture::repair(&mut s, actor);
    let old = Production::Unit(UnitOrder::new(
        UnitKind::Swordsman,
        UnitFormation::CorpsOrFleet,
    ));
    let successor = Production::Unit(UnitOrder::new(
        UnitKind::ManAtArms,
        UnitFormation::CorpsOrFleet,
    ));
    let waiting = Production::Unit(UnitKind::Scout.into());
    let rules = Arc::make_mut(&mut s.rules);
    rules
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .obsolete_technology = Some(TechnologyId::ReplaceableParts);
    rules.units.get_mut(UnitKind::Scout).unwrap().resource_cost =
        rules.units[UnitKind::Swordsman].resource_cost.clone();
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: old.clone(),
        },
    )
    .unwrap();
    s.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: waiting.clone(),
            },
        },
    )
    .unwrap();

    let player = s.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend([TechnologyId::Apprenticeship, TechnologyId::ReplaceableParts]);
    // Thirty Iron belongs to the old Corps. Another city holds ten.
    player.reserved_resources.insert(ResourceKind::Iron, 40);
    player.resources.insert(ResourceKind::Iron, 59);
    production::add(&s.rules, &mut s.game, city, 100).unwrap();
    assert_eq!(
        s.game.cities.get(city).unwrap().production.as_ref(),
        Some(&old)
    );
    assert_eq!(
        s.game.players.get(actor).unwrap().reserved_resources[ResourceKind::Iron],
        40
    );

    // The single precheck now passes. The Scout books first after the old Corps retires.
    for (scout_cost, accepts_corps, reserved_after_debit) in [(20, true, 30), (21, false, 22)] {
        let mut rules = s.rules.clone();
        let mut game = s.game.clone();
        Arc::make_mut(&mut rules)
            .units
            .get_mut(UnitKind::Scout)
            .unwrap()
            .resource_cost
            .as_mut()
            .unwrap()
            .acquisition = scout_cost;
        game.players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Iron, 60);
        production::add(&rules, &mut game, city, 100).unwrap();

        let c = game.cities.get(city).unwrap();
        if accepts_corps {
            assert_eq!(c.production.as_ref(), Some(&successor));
            assert_eq!(c.production_bank.queue, std::slice::from_ref(&waiting));
        } else {
            // Rejecting the Corps brings back the Scout, which books again.
            assert_eq!(c.production.as_ref(), Some(&waiting));
            assert!(c.production_bank.queue.is_empty());
        }
        assert_eq!(c.production_bank.invested(&old), -100);
        assert_eq!(c.production_bank.invested(&successor), 100);
        let p = game.players.get(actor).unwrap();
        assert_eq!(p.resources[ResourceKind::Iron], 30);
        assert_eq!(
            p.reserved_resources[ResourceKind::Iron],
            reserved_after_debit
        );
    }
}

#[test]
fn later_production_credits_do_not_repeat_the_rollover_payment() {
    let (mut s, actor, city, _) = fixture();
    unlock(&mut s, actor, UnitKind::Swordsman);
    let rules = Arc::make_mut(&mut s.rules);
    rules
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .obsolete_technology = Some(TechnologyId::Pottery);
    rules
        .units
        .get_mut(UnitKind::ManAtArms)
        .unwrap()
        .resource_cost
        .as_mut()
        .unwrap()
        .resource = ResourceKind::Niter;
    let old = Production::Unit(UnitKind::Swordsman.into());
    production::select(&s.rules, &mut s.game, city, old.clone()).unwrap();
    production::add(&s.rules, &mut s.game, city, 321).unwrap();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend([TechnologyId::Pottery, TechnologyId::Apprenticeship]);
    production::add(&s.rules, &mut s.game, city, 200).unwrap();
    production::add(&s.rules, &mut s.game, city, 100).unwrap();
    let next = Production::Unit(UnitKind::ManAtArms.into());
    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&next));
    let source = c.production_bank.investment(&old).unwrap();
    assert_eq!(source.invested, -200);
    assert!(source.upfront_resources.is_empty());
    let successor = c.production_bank.investment(&next).unwrap();
    assert_eq!(successor.invested, 621);
    assert!(successor.upfront_resources.is_empty());
    assert_eq!(
        s.game.players.get(actor).unwrap().resources[ResourceKind::Niter],
        80
    );
}

#[test]
fn specialized_acquisition_modes_do_not_leak_into_train_unit_offers() {
    let (mut s, actor, _, cs) = quest_fixture();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .extend([CivicId::ColdWar, CivicId::Conservation]);
    for kind in [
        UnitKind::Missionary,
        UnitKind::Apostle,
        UnitKind::Inquisitor,
        UnitKind::Guru,
        UnitKind::GreatProphet,
        UnitKind::WarriorMonk,
        UnitKind::RockBand,
        UnitKind::Naturalist,
        UnitKind::Nihang,
    ] {
        assert!(!available(&s, actor, kind).can_train(), "{kind}");
        assert!(
            d::validate(&s.rules, &s.game, cs, &quest_command(actor, kind)).is_err(),
            "{kind}"
        );
    }
    s.game.players.get_mut(actor).unwrap().era = Era::Ancient;
    assert!(available(&s, actor, UnitKind::BatteringRam).owned_identity);
    assert!(
        d::validate(
            &s.rules,
            &s.game,
            cs,
            &quest_command(actor, UnitKind::BatteringRam)
        )
        .is_err()
    );
}

#[test]
fn specialized_purchase_uses_domain_action_and_existing_exact_kind_quest_completes_once() {
    let (mut s, actor, city, cs) = fixture();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::ColdWar);
    s.game.players.get_mut(actor).unwrap().faith = 1_000_000.into();
    configuration_fixture::repair(&mut s, actor);
    let item = Production::Unit(UnitKind::RockBand.into());
    for command in [
        Command::SetProduction {
            city,
            production: item.clone(),
        },
        Command::Purchase {
            city,
            item: item.clone(),
            currency: Currency::Gold,
        },
        Command::Purchase {
            city,
            item,
            currency: Currency::Faith,
        },
    ] {
        let before = s.snapshot_json().unwrap();
        assert!(!offered(&s, actor, &command));
        assert!(s.execute(actor, command).is_err());
        assert_eq!(s.snapshot_json().unwrap(), before);
    }
    // Historical/imported requests may predate the corrected offer filter.
    import_train_unit_quest(&mut s, actor, cs, UnitKind::RockBand);
    let command = c6_sim::rock_bands::Command::Purchase {
        city,
        name: "The Policies".into(),
    };
    c6_sim::rock_bands::validate(&s.rules, &s.game, actor, &command).unwrap();
    s.execute(actor, Command::System(SystemCommand::RockBand(command)))
        .unwrap();
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::RockBand)
    );
    assert_eq!(s.game.players.get(actor).unwrap().envoys.get(&cs), Some(&1));
    d::on_unit_acquired(&s.rules, &mut s.game, actor, UnitKind::RockBand);
    d::on_unit_acquired(&s.rules, &mut s.game, actor, UnitKind::RockBand);
    assert_eq!(s.game.players.get(actor).unwrap().envoys.get(&cs), Some(&1));
}

#[test]
fn actual_production_purchase_and_upgrade_fulfill_exact_kind_once() {
    for method in ["production", "purchase", "upgrade"] {
        let (mut s, actor, city, cs) = quest_fixture();
        let kind = if method == "upgrade" {
            UnitKind::Swordsman
        } else {
            UnitKind::Archer
        };
        unlock(&mut s, actor, kind);
        s.game.players.get_mut(actor).unwrap().era = s.rules.units[kind].era;
        issue(&mut s, actor, cs, kind);
        let item = Production::Unit(kind.into());
        if method != "upgrade" {
            vacate_starting_warrior(&mut s, actor, city);
        }
        match method {
            "production" => {
                production::select(&s.rules, &mut s.game, city, item.clone()).unwrap();
                production::add(&s.rules, &mut s.game, city, s.rules.units[kind].cost).unwrap();
                assert!(engine::complete_city_production(
                    &s.rules,
                    &mut s.game,
                    city,
                    &mut Vec::new()
                ));
                let unit = s.game.players.get(actor).unwrap().units[0];
                s.execute(actor, Command::SkipUnit { unit }).unwrap();
            }
            "purchase" => {
                s.execute(
                    actor,
                    Command::Purchase {
                        city,
                        item,
                        currency: Currency::Gold,
                    },
                )
                .unwrap();
            }
            "upgrade" => {
                let center = s.game.cities.get(city).unwrap().plot;
                let unit = s
                    .game
                    .players
                    .get(actor)
                    .unwrap()
                    .units
                    .iter()
                    .copied()
                    .find(|id| s.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
                    .unwrap();
                s.game.units.get_mut(unit).unwrap().plot = center;
                s.execute(actor, Command::UpgradeUnit { unit }).unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(
            s.game.players.get(actor).unwrap().envoys.get(&cs),
            Some(&2),
            "{method}"
        );
        d::on_unit_acquired(&s.rules, &mut s.game, actor, kind);
        d::on_unit_acquired(&s.rules, &mut s.game, actor, kind);
        assert_eq!(
            s.game.players.get(actor).unwrap().envoys.get(&cs),
            Some(&2),
            "{method}"
        );
    }
}

#[test]
fn round_leaves_imported_quest_and_unavailable_production_until_credit() {
    let (mut s, actor, city, cs) = fixture();
    import_train_unit_quest(&mut s, actor, cs, UnitKind::Warrior);
    let item = Production::Unit(UnitKind::Warrior.into());
    production::select(&s.rules, &mut s.game, city, item.clone()).unwrap();
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    cutoff(&mut s, actor, UnitKind::Warrior);
    c6_sim::systems::on_round(&s.rules, &mut s.game);
    assert_eq!(
        s.game.cities.get(city).unwrap().production.as_ref(),
        Some(&item)
    );
    production::add(&s.rules, &mut s.game, city, 200).unwrap();
    assert!(s.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(
        s.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&item),
        123
    );
    assert_eq!(
        s.game.systems.diplomacy.city_states[&cs].quests.get(&actor),
        Some(&Quest::TrainUnit(UnitKind::Warrior))
    );
}

#[test]
fn stock_support_progression_supersedes_fresh_training() {
    for (old, next) in [
        (UnitKind::BatteringRam, UnitKind::SiegeTower),
        (UnitKind::SiegeTower, UnitKind::Medic),
        (UnitKind::Medic, UnitKind::SupplyConvoy),
        (UnitKind::ObservationBalloon, UnitKind::Drone),
        (UnitKind::AntiAirGun, UnitKind::MobileSam),
    ] {
        let (mut s, actor, city, _) = fixture();
        unlock(&mut s, actor, old);
        let previous = Production::Unit(old.into());
        let successor = Production::Unit(next.into());
        let train = |item: &Production| Command::SetProduction {
            city,
            production: item.clone(),
        };
        assert!(offered(&s, actor, &train(&previous)), "{old}");
        assert!(!offered(&s, actor, &train(&successor)), "{next}");

        unlock(&mut s, actor, next);
        assert!(available(&s, actor, old).can_train(), "{old}");
        assert!(!offered(&s, actor, &train(&previous)), "{old}");
        assert!(offered(&s, actor, &train(&successor)), "{next}");
        let before = s.snapshot_json().unwrap();
        assert!(s.execute(actor, train(&previous)).is_err(), "{old}");
        assert_eq!(s.snapshot_json().unwrap(), before);
        s.execute(actor, train(&successor)).unwrap();

        let purchase = Command::Purchase {
            city,
            item: previous,
            currency: Currency::Gold,
        };
        assert!(offered(&s, actor, &purchase), "{old}");
        s.execute(actor, purchase).unwrap();
    }
}

#[test]
fn support_supersession_needs_successor_stock_and_operating_local_building() {
    let (mut s, actor, city, _) = fixture();
    let drone = Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Drone)
        .unwrap();
    drone.required_local_building = Some(BuildingKind::Monument);
    drone.resource_cost = Some(unit_economy::UnitResourceCost {
        resource: ResourceKind::Aluminum,
        acquisition: 20,
        upkeep: 0,
    });
    unlock(&mut s, actor, UnitKind::ObservationBalloon);
    unlock(&mut s, actor, UnitKind::Drone);
    let center = s.game.cities.get(city).unwrap().districts[0];
    let balloon = Production::Unit(UnitKind::ObservationBalloon.into());
    let drone = Production::Unit(UnitKind::Drone.into());
    for (monument, aluminum, usable) in [(false, 20, false), (true, 19, false), (true, 20, true)] {
        if monument {
            s.game
                .districts
                .get_mut(center)
                .unwrap()
                .buildings
                .install(BuildingKind::Monument);
        }
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Aluminum, aluminum);
        for (item, expected) in [(&balloon, !usable), (&drone, usable)] {
            assert_eq!(
                query::can_produce(&s.rules, &s.game, city, item).is_ok(),
                expected
            );
            let command = Command::SetProduction {
                city,
                production: item.clone(),
            };
            assert_eq!(offered(&s, actor, &command), expected);
        }
    }
}
