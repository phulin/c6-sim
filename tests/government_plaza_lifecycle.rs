//! Independent approximate Plaza lifecycle; no native parity claim.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    culture::{Slot, Work, WorkKind},
    engine, government,
    ids::*,
    model::*,
    ordinary_content, production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
const ACTOR: PlayerId = PlayerId(0);

fn fixture(mut rules: Ruleset) -> (Simulator, CityId, PlotId) {
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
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
    s.execute(ACTOR, found).unwrap();
    let city = s.game.players.get(ACTOR).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    let neighbors = s.game.board.neighbors(center);
    for plot in &neighbors {
        s.game.cities.get_mut(city).unwrap().territory.insert(*plot);
        let tile = s.game.board.get_mut(*plot).unwrap();
        tile.owner = Some(ACTOR);
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
        tile.resource = None;
        tile.improvement = None;
    }
    s.game.cities.get_mut(city).unwrap().population = 10;
    for (_, p) in s.game.players.iter_mut() {
        p.gold = 1_000_000;
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    unlock(&mut s, "state_workforce");
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    (s, city, neighbors[0])
}
fn adopt(s: &mut Simulator, key: &str) {
    if let Some(civic) = &s.rules.governments[key].requirements.civic {
        let civic = civic.clone();
        unlock(s, &civic);
    }
    // Fixture adoptions build the comparison state without settling a world turn.
    let player = s.game.players.get_mut(ACTOR).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    s.execute(
        ACTOR,
        Command::SetGovernment {
            government: key.into(),
        },
    )
    .unwrap();
    configuration_fixture::repair(s, s.game.active_player);
}
fn order(s: &mut Simulator, city: CityId, item: Production) {
    let description = format!("{item:?}");
    configuration_fixture::repair(s, s.game.active_player);
    s.execute(
        ACTOR,
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap_or_else(|e| panic!("{description}: {e:?}; {:?}", s.game.cities.get(city)));
}
fn unlock(s: &mut Simulator, civic: &str) {
    let p = s.game.players.get_mut(ACTOR).unwrap();
    p.civics.insert(civic.into());
    p.civic_research.investments.remove(civic);
}
fn flush(s: &mut Simulator, city: CityId) {
    let key =
        if s.game.cities.get(city).unwrap().production == Some(Production::Unit("scout".into())) {
            "builder"
        } else {
            "scout"
        };
    order(s, city, Production::Unit(key.into()));
}
fn complete(s: &mut Simulator, city: CityId, item: Production) {
    order(s, city, item.clone());
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    flush(s, city);
}
fn plaza(s: &mut Simulator, city: CityId, plot: PlotId) -> DistrictId {
    complete(
        s,
        city,
        Production::District {
            kind: "government_plaza".into(),
            plot,
            layout: Default::default(),
        },
    );
    s.game.board.get(plot).unwrap().district.unwrap()
}
fn cards(s: &Simulator) -> Vec<String> {
    s.game
        .systems
        .ordinary_content
        .legacy_cards
        .get(&ACTOR)
        .map(|s| s.iter().cloned().collect())
        .unwrap_or_default()
}
fn assert_roundtrip(s: &Simulator) {
    let json = s.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    assert_eq!(json, restored.snapshot_json().unwrap());
}

#[test]
fn every_stock_government_earns_only_its_matching_tier_through_actual_completion() {
    for (key, tier) in [
        ("autocracy", 1),
        ("oligarchy", 1),
        ("classical_republic", 1),
        ("monarchy", 2),
        ("merchant_republic", 2),
        ("theocracy", 2),
        ("democracy", 3),
        ("fascism", 3),
        ("communism", 3),
    ] {
        let (mut s, city, plot) = fixture(Ruleset::stock());
        adopt(&mut s, key);
        plaza(&mut s, city, plot);
        for building in ["ancestral_hall", "foreign_ministry", "royal_society"]
            .into_iter()
            .take(tier)
        {
            complete(&mut s, city, Production::Building(building.into()));
        }
        assert_eq!(cards(&s), vec![format!("gov_{key}")], "{key}");
        assert_eq!(
            s.game.players.get(ACTOR).unwrap().governor_titles,
            tier as u32 + 1
        );
        assert_roundtrip(&s);
    }
}

#[test]
fn adoption_order_return_anarchy_and_late_lower_tier_awards_are_distinct_from_counts() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    plaza(&mut s, city, plot);
    adopt(&mut s, "oligarchy");
    adopt(&mut s, "classical_republic");
    adopt(&mut s, "oligarchy"); // latest tier 1 is the destination, even during anarchy
    let before = serde_json::to_value(&s.game.rng).unwrap();
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "ancestral_hall").unwrap());
    let json = s.snapshot_json().unwrap(); // real queued completion survives restore
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    flush(&mut s, city);
    flush(&mut restored, city);
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(cards(&s), ["gov_oligarchy"]);
    assert!(s.game.players.get(ACTOR).unwrap().in_anarchy());
    assert!(ordinary_content::policy_allowed(&s.rules, &s.game, ACTOR, "gov_oligarchy").is_err());
    assert_eq!(serde_json::to_value(&s.game.rng).unwrap(), before);
    // Finish the actual owner settlements; the foreign interval at zero remains anarchy.
    for _ in 0..6 {
        let actor = s.game.active_player;
        configuration_fixture::repair(&mut s, actor);
        s.execute(s.game.active_player, Command::EndTurn).unwrap();
    }
    assert!(!s.game.players.get(ACTOR).unwrap().in_anarchy());
    adopt(&mut s, "monarchy");
    complete(
        &mut s,
        city,
        Production::Building("foreign_ministry".into()),
    );
    assert_eq!(cards(&s), ["gov_monarchy", "gov_oligarchy"]);
    assert_roundtrip(&s);

    let (mut late, city, plot) = fixture(Ruleset::stock());
    adopt(&mut late, "classical_republic");
    adopt(&mut late, "oligarchy");
    adopt(&mut late, "democracy");
    plaza(&mut late, city, plot);
    complete(
        &mut late,
        city,
        Production::Building("ancestral_hall".into()),
    );
    assert_eq!(cards(&late), ["gov_oligarchy"]);
}

#[test]
fn chiefdom_higher_tier_grants_skipped_history_and_future_governments_are_explicit() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    let id = plaza(&mut s, city, plot);
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "foreign_ministry").unwrap());
    flush(&mut s, city);
    assert!(cards(&s).is_empty()); // title independent of card eligibility
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 2);
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .remove("foreign_ministry");
    adopt(&mut s, "monarchy");
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "foreign_ministry").unwrap());
    flush(&mut s, city);
    assert_eq!(cards(&s), ["gov_monarchy"]);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 2);
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .remove("foreign_ministry");
    adopt(&mut s, "theocracy");
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "grand_masters_chapel").unwrap());
    flush(&mut s, city);
    assert_eq!(cards(&s), ["gov_monarchy"]); // at most one identity per tier
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 2);

    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "oligarchy");
    adopt(&mut s, "digital_democracy");
    plaza(&mut s, city, plot);
    for key in ["ancestral_hall", "foreign_ministry", "royal_society"] {
        complete(&mut s, city, Production::Building(key.into()));
    }
    assert_eq!(cards(&s), ["gov_oligarchy"]); // missing tier 2/3 history is never fabricated
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 4);
    assert_roundtrip(&s);
}

#[test]
fn aliases_and_queens_bibliotheque_share_definition_owned_tiers() {
    let mut rules = Ruleset::stock();
    let mut government = rules.governments["monarchy"].clone();
    government.requirements = Default::default();
    rules
        .governments
        .insert("custom_government".into(), government);
    let mut card = rules.policies["gov_monarchy"].clone();
    card.eligibility.legacy_government = Some("custom_government".into());
    rules.policies.insert("custom_legacy".into(), card);
    for (key, replaces) in [
        ("alias_one", "foreign_ministry"),
        ("alias_two", "alias_one"),
    ] {
        let definition = rules.buildings[replaces].clone();
        rules.buildings.insert(key.into(), definition);
        rules.unique_content.insert(
            key.into(),
            c6_sim::civilization::UniqueContent {
                kind: c6_sim::civilization::ContentKind::Building,
                replaces: Some(replaces.into()),
                constructible: true,
                civilization: None,
                leader: None,
            },
        );
    }
    let (mut s, city, plot) = fixture(rules);
    adopt(&mut s, "autocracy");
    plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::Building("alias_two".into())
        )
        .is_err()
    );
    adopt(&mut s, "custom_government");
    complete(&mut s, city, Production::Building("alias_two".into()));
    assert!(cards(&s).contains(&"custom_legacy".into()));
    assert_roundtrip(&s);

    let (mut s, city, plot) = fixture(Ruleset::stock());
    s.game.players.get_mut(ACTOR).unwrap().civilization = "sweden".into();
    s.game.players.get_mut(ACTOR).unwrap().leader = "kristina".into();
    adopt(&mut s, "merchant_republic");
    plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    complete(
        &mut s,
        city,
        Production::Building("queens_bibliotheque".into()),
    );
    assert_eq!(cards(&s), ["gov_merchant_republic"]);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 3);
}

#[test]
fn transfer_destroys_plaza_sites_buildings_work_slots_and_pending_investments() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "monarchy");
    let id = plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "queens_bibliotheque").unwrap());
    flush(&mut s, city);
    let theatre_plot = s
        .game
        .board
        .neighbors(s.game.cities.get(city).unwrap().plot)[1];
    unlock(&mut s, "drama_and_poetry");
    complete(
        &mut s,
        city,
        Production::District {
            kind: "theater_square".into(),
            plot: theatre_plot,
            layout: Default::default(),
        },
    );
    complete(&mut s, city, Production::Building("amphitheater".into()));
    let work = |building: &str| Work {
        name: building.into(),
        creator: "test".into(),
        kind: WorkKind::Writing,
        era: Era::Classical,
        origin: ACTOR,
        location: Slot {
            city,
            building: building.into(),
            index: 0,
        }.into(),
    };
    s.game
        .systems
        .culture
        .works
        .extend([work("queens_bibliotheque"), work("amphitheater")]);
    // A paused investment also belongs to the removed physical building site.
    adopt(&mut s, "democracy");
    production::select(
        &s.rules,
        &mut s.game,
        city,
        Production::Building("royal_society".into()),
    )
    .unwrap();
    flush(&mut s, city);
    let rng = serde_json::to_value(&s.game.rng).unwrap();
    let titles = s.game.players.get(ACTOR).unwrap().governor_titles;
    let earned = cards(&s);
    engine::transfer_city(&s.rules, &mut s.game, city, PlayerId(1)).unwrap();
    assert!(!s.game.districts.contains(id));
    assert_eq!(s.game.board.get(plot).unwrap().district, None);
    assert!(!s.game.cities.get(city).unwrap().districts.contains(&id));
    assert!(
        !s.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investments
            .iter()
            .any(|e| matches!(&e.item, Production::Building(_)))
    );
    assert_eq!(s.game.systems.culture.works.len(), 2);
    assert!(s.game.systems.culture.destroyed_works.contains(&0));
    assert!(!s.game.systems.culture.destroyed_works.contains(&1));
    assert_eq!(s.game.systems.culture.works[0].origin, ACTOR);
    assert_eq!(cards(&s), earned);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    assert_eq!(s.game.players.get(PlayerId(1)).unwrap().governor_titles, 0);
    assert_eq!(serde_json::to_value(&s.game.rng).unwrap(), rng);
    engine::transfer_city(&s.rules, &mut s.game, city, ACTOR).unwrap();
    // Trusted transfer helpers leave knowledge refresh to the next checked command.
    flush(&mut s, city);
    let next = plaza(&mut s, city, plot);
    assert_ne!(id, next);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    assert!(s.game.systems.culture.destroyed_works.contains(&0)); // no resurrection
}

#[test]
fn malformed_history_rewards_definitions_and_multiple_physical_plazas_reject() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "oligarchy");
    let before = s.snapshot_json().unwrap();
    assert!(
        s.execute(
            ACTOR,
            Command::SetGovernment {
                government: "oligarchy".into()
            }
        )
        .is_err()
    );
    assert_eq!(s.snapshot_json().unwrap(), before);
    let mut game = s.game.clone();
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .last_adopted_government_by_tier
        .clear();
    assert!(Simulator::new(s.rules.clone(), game).is_err());
    let mut game = s.game.clone();
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .last_adopted_government_by_tier
        .insert(2, "oligarchy".into());
    assert!(Simulator::new(s.rules.clone(), game).is_err());
    let mut game = s.game.clone();
    game.systems
        .ordinary_content
        .legacy_cards
        .entry(ACTOR)
        .or_default()
        .insert("discipline".into());
    assert!(Simulator::new(s.rules.clone(), game).is_err());
    let mut rules = (*s.rules).clone();
    rules.governments.get_mut("oligarchy").unwrap().tier = 5;
    assert!(Simulator::new(Arc::new(rules), s.game.clone()).is_err());
    plaza(&mut s, city, plot);
    let mut game = s.game.clone();
    let id = game.districts.insert(District {
        city,
        plot: PlotId(plot.0 + 1),
        kind: "government_plaza".into(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    assert!(Simulator::new(s.rules.clone(), game).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&s.snapshot_json().unwrap()).unwrap();
    value["version"] = (engine::SNAPSHOT_VERSION - 1).into();
    assert!(Simulator::from_snapshot_json(s.rules.clone(), &value.to_string()).is_err());
    assert_eq!(
        government::initial_tier_history(&s.rules, "chiefdom"),
        Default::default()
    );
}

#[test]
fn physical_uniqueness_reserves_placed_pillaged_sites_and_allows_same_site_resume() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    let item = Production::District {
        kind: "government_plaza".into(),
        plot,
        layout: Default::default(),
    };
    order(&mut s, city, item.clone());
    let first = s.game.board.get(plot).unwrap().district.unwrap();
    flush(&mut s, city);
    order(&mut s, city, item.clone());
    assert_eq!(s.game.board.get(plot).unwrap().district, Some(first));
    let second_plot = s
        .game
        .board
        .neighbors(s.game.cities.get(city).unwrap().plot)[1];
    let second_city = s.game.cities.insert(City {
        owner: ACTOR,
        founder: ACTOR,
        plot: second_plot,
        population: 10,
        hp: 200,
        loyalty: 100,
        territory: [second_plot].into(),
        ..Default::default()
    });
    s.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .cities
        .push(second_city);
    let another = Production::District {
        kind: "government_plaza".into(),
        plot: second_plot,
        layout: Default::default(),
    };
    assert!(query::can_produce(&s.rules, &s.game, second_city, &another).is_err());
    let before = serde_json::to_value(&s.game.rng).unwrap();
    assert!(
        s.validate(
            ACTOR,
            &Command::SetProduction {
                city: second_city,
                production: another.clone()
            }
        )
        .is_err()
    );
    assert!(
        !s.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&Command::SetProduction {
                city: second_city,
                production: another.clone()
            })
    );
    // A pillaged completed site also reserves the sole physical identity.
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    flush(&mut s, city);
    s.game.districts.get_mut(first).unwrap().pillaged = true;
    assert!(query::can_produce(&s.rules, &s.game, second_city, &another).is_err());
    assert_eq!(serde_json::to_value(&s.game.rng).unwrap(), before);
}

#[test]
fn agency_callback_rebuild_and_actual_repairs_are_separate_from_lifetime_rewards() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "monarchy");
    let id = plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    complete(
        &mut s,
        city,
        Production::Building("intelligence_agency".into()),
    );
    let spies = |s: &Simulator| {
        s.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == ACTOR && u.kind == "spy")
            .count()
    };
    assert_eq!(spies(&s), 1);
    let titles = s.game.players.get(ACTOR).unwrap().governor_titles;
    let earned = cards(&s);
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .set_pillaged("intelligence_agency", true);
    complete(
        &mut s,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::Building {
            district: id,
            building: "intelligence_agency".into(),
        }),
    );
    assert_eq!(spies(&s), 1);
    assert_eq!(cards(&s), earned);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    // Simulate physical loss, then actual rebuilding through the production owner.
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .remove("intelligence_agency");
    complete(
        &mut s,
        city,
        Production::Building("intelligence_agency".into()),
    );
    assert_eq!(spies(&s), 2);
    assert_eq!(cards(&s), earned);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, titles);
    assert!(!engine::grant_building(&s.rules, &mut s.game, city, "intelligence_agency").unwrap());
    flush(&mut s, city);
    assert_eq!(spies(&s), 2);
    assert_roundtrip(&s);
}

#[test]
fn actual_capture_removes_plaza_before_external_keep_and_liberation() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "oligarchy");
    let id = plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    let earned = cards(&s);
    let center = s.game.cities.get(city).unwrap().plot;
    s.game.cities.get_mut(city).unwrap().hp = 1;
    let from = s.game.board.neighbors(center)[2];
    let attacker = s.game.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: from,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(attacker);
    s.game.diplomacy.relation_mut(ACTOR, PlayerId(1)).at_war = true;
    s.game.active_player = PlayerId(1);
    configuration_fixture::repair(&mut s, PlayerId(1));
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        PlayerId(1),
        Command::Attack {
            mode: engine::AttackMode::Melee,
            attacker,
            target: engine::AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(s.game.cities.get(city).unwrap().owner, PlayerId(1));
    assert!(!s.game.districts.contains(id));
    assert!(s.game.systems.pending_captures.contains_key(&city));
    assert_eq!(cards(&s), earned);
    let pending = s.snapshot_json().unwrap();
    let mut liberated = Simulator::from_snapshot_json(s.rules.clone(), &pending).unwrap();
    liberated
        .execute(
            PlayerId(1),
            Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
                city,
                disposition: c6_sim::systems::CaptureDisposition::Liberate,
            }),
        )
        .unwrap();
    assert_eq!(liberated.game.cities.get(city).unwrap().owner, ACTOR);
    assert!(!liberated.game.districts.contains(id));
    assert_eq!(cards(&liberated), earned);
    assert_roundtrip(&liberated);
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &pending).unwrap();
    let command = Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
        city,
        disposition: c6_sim::systems::CaptureDisposition::Keep,
    });
    s.execute(PlayerId(1), command.clone()).unwrap();
    restored.execute(PlayerId(1), command).unwrap();
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert!(!s.game.districts.contains(id));
}

fn found_extra(s: &mut Simulator, owner: PlayerId) -> CityId {
    let plot = s
        .game
        .board
        .ids()
        .find(|p| {
            s.game
                .board
                .get(*p)
                .is_some_and(|t| t.owner.is_none() && t.city.is_none() && t.district.is_none())
                && s.game
                    .cities
                    .iter()
                    .all(|(_, c)| s.game.board.distance(c.plot, *p).is_some_and(|d| d >= 5))
                && !s.game.units.iter().any(|(_, u)| u.plot == *p)
        })
        .unwrap();
    for p in std::iter::once(plot).chain(s.game.board.neighbors(plot)) {
        let tile = s.game.board.get_mut(p).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
        tile.resource = None;
    }
    let settler = s.game.units.insert(Unit {
        owner,
        kind: "settler".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(settler);
    s.game.active_player = owner;
    configuration_fixture::repair(s, owner);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        owner,
        Command::FoundCity {
            settler,
            name: "Additional".into(),
        },
    )
    .unwrap();
    s.game.board.get(plot).unwrap().city.unwrap()
}

#[test]
fn builder_charge_policies_cover_training_purchase_and_ancestral_hall() {
    for (card, civic, legacy, trained_bonus, hall_bonus) in [
        ("serfdom", "feudalism", false, 2, 2),
        ("public_works", "civil_engineering", false, 2, 2),
        ("serfdom", "feudalism", true, 4, 0),
    ] {
        let mut rules = Ruleset::stock();
        if legacy {
            rules.policies.get_mut(card).unwrap().effects =
                vec![serde_json::from_str(r#"{"BuilderCharges":4}"#).unwrap()];
        }
        let (mut s, city, plot) = fixture(rules);
        adopt(&mut s, "classical_republic");
        plaza(&mut s, city, plot);
        complete(&mut s, city, Production::Building("ancestral_hall".into()));
        unlock(&mut s, civic);
        configuration_fixture::select(&mut s, ACTOR, &[card]);

        assert_eq!(
            ordinary_content::trained_builder_charges(&s.rules, &s.game, ACTOR),
            trained_bonus
        );
        let item = Production::Unit("builder".into());
        complete(&mut s, city, item.clone());
        s.execute(
            ACTOR,
            Command::Purchase {
                city,
                item,
                currency: engine::Currency::Gold,
            },
        )
        .unwrap();
        let charges: Vec<_> = s
            .game
            .units
            .iter()
            .filter(|(_, u)| u.owner == ACTOR && u.kind == "builder")
            .map(|(_, u)| u.charges)
            .collect();
        assert_eq!(charges, [3 + trained_bonus, 3 + trained_bonus]);

        let founded = found_extra(&mut s, ACTOR);
        let center = s.game.cities.get(founded).unwrap().plot;
        let granted: Vec<_> = s
            .game
            .units
            .iter()
            .filter(|(_, u)| u.owner == ACTOR && u.kind == "builder" && u.plot == center)
            .map(|(_, u)| u.charges)
            .collect();
        assert_eq!(granted, [3 + hall_bonus]);
        assert_roundtrip(&s);
    }
}

#[test]
fn deferred_ancestral_hall_builder_uses_current_policy_on_snapshot_replay() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "classical_republic");
    plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    let territory = s.game.cities.get(city).unwrap().territory.clone();
    let mut blockers = Vec::new();
    for plot in territory {
        let blocker = s.game.units.insert(Unit {
            owner: ACTOR,
            kind: "builder".into(),
            plot,
            hp: 100,
            charges: 3,
            movement: c6_sim::MovementPoints::from_whole(2),
            ..Default::default()
        });
        s.game.players.get_mut(ACTOR).unwrap().units.push(blocker);
        blockers.push(blocker);
    }
    ordinary_content::on_event(
        &s.rules,
        &mut s.game,
        &engine::GameEvent::CityFounded { actor: ACTOR, city },
    );
    let pending = ordinary_content::pending_unit_grants(&s.game, ACTOR);
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].source,
        ordinary_content::UnitGrantSource::AncestralHall
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let mut invalid = restored.game.clone();
    invalid.systems.ordinary_content.pending_units[0].order = "spy".into();
    assert!(matches!(
        Simulator::new(s.rules.clone(), invalid),
        Err(engine::Error::Snapshot(message)) if message.contains("pending Ancestral Hall Builder")
    ));

    for sim in [&mut s, &mut restored] {
        unlock(sim, "feudalism");
        configuration_fixture::select(sim, ACTOR, &["serfdom"]);
        sim.execute(ACTOR, Command::DisbandUnit { unit: blockers[0] })
            .unwrap();
        sim.execute(ACTOR, Command::EndTurn).unwrap();
        configuration_fixture::repair(sim, PlayerId(1));
        sim.execute(PlayerId(1), Command::EndTurn).unwrap();
        assert!(ordinary_content::pending_unit_grants(&sim.game, ACTOR).is_empty());
        let charges: Vec<_> = sim
            .game
            .units
            .iter()
            .filter(|(id, u)| u.owner == ACTOR && u.kind == "builder" && !blockers.contains(id))
            .map(|(_, u)| u.charges)
            .collect();
        assert_eq!(charges, [5]);
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn agency_blocked_deployment_retries_and_imported_inventory_never_synthesizes_rewards() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "monarchy");
    let id = plaza(&mut s, city, plot);
    complete(&mut s, city, Production::Building("ancestral_hall".into()));
    let mut blockers = Vec::new();
    for p in s.game.cities.get(city).unwrap().territory.clone() {
        let id = s.game.units.insert(Unit {
            owner: ACTOR,
            kind: "builder".into(),
            plot: p,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(2),
            ..Default::default()
        });
        s.game.players.get_mut(ACTOR).unwrap().units.push(id);
        blockers.push(id);
    }
    complete(
        &mut s,
        city,
        Production::Building("intelligence_agency".into()),
    );
    assert_eq!(
        ordinary_content::pending_unit_grants(&s.game, ACTOR).len(),
        1
    );
    assert_roundtrip(&s);
    let unblock = blockers[0];
    s.game.units.remove(unblock);
    s.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .retain(|id| *id != unblock);
    configuration_fixture::repair(&mut s, ACTOR);
    s.execute(ACTOR, Command::EndTurn).unwrap();
    configuration_fixture::repair(&mut s, PlayerId(1));
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    assert!(ordinary_content::pending_unit_grants(&s.game, ACTOR).is_empty());
    assert_eq!(
        s.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == ACTOR && u.kind == "spy")
            .count(),
        1
    );
    assert!(
        s.game
            .districts
            .get(id)
            .unwrap()
            .buildings
            .is_installed("intelligence_agency")
    );

    let (mut s, city, plot) = fixture(Ruleset::stock());
    let id = s.game.districts.insert(District {
        city,
        kind: "government_plaza".into(),
        plot,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(id);
    s.game.board.get_mut(plot).unwrap().district = Some(id);
    s.game
        .districts
        .get_mut(id)
        .unwrap()
        .buildings
        .install("intelligence_agency".into());
    assert_roundtrip(&s);
    assert!(!engine::grant_building(&s.rules, &mut s.game, city, "intelligence_agency").unwrap());
    flush(&mut s, city);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 0);
    assert!(cards(&s).is_empty());
    assert!(!s.game.units.iter().any(|(_, u)| u.kind == "spy"));
}

#[test]
fn actual_noncapital_capture_allows_external_raze_after_plaza_teardown() {
    let (mut s, _, _) = fixture(Ruleset::stock());
    adopt(&mut s, "oligarchy");
    let city = found_extra(&mut s, ACTOR);
    let center = s.game.cities.get(city).unwrap().plot;
    let plot = s.game.board.neighbors(center)[0];
    s.game.cities.get_mut(city).unwrap().territory.insert(plot);
    s.game.board.get_mut(plot).unwrap().owner = Some(ACTOR);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let id = plaza(&mut s, city, plot);
    s.game.cities.get_mut(city).unwrap().hp = 1;
    let attacker = s.game.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: s.game.board.neighbors(center)[2],
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(attacker);
    s.game.active_player = PlayerId(1);
    configuration_fixture::repair(&mut s, PlayerId(1));
    s.game.diplomacy.relation_mut(ACTOR, PlayerId(1)).at_war = true;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        PlayerId(1),
        Command::Attack {
            mode: engine::AttackMode::Melee,
            attacker,
            target: engine::AttackTarget::City(city),
        },
    )
    .unwrap();
    assert!(!s.game.districts.contains(id));
    s.execute(
        PlayerId(1),
        Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city,
            disposition: c6_sim::systems::CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert!(!s.game.cities.contains(city));
    assert_eq!(s.game.board.get(plot).unwrap().district, None);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 1);
}

#[test]
fn production_uses_government_at_completion_and_lower_tier_cannot_continue() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    plaza(&mut s, city, plot);
    adopt(&mut s, "classical_republic");
    let item = Production::Building("ancestral_hall".into());
    order(&mut s, city, item.clone());
    adopt(&mut s, "oligarchy");
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    flush(&mut s, city);
    assert_eq!(cards(&s), ["gov_oligarchy"]);
    adopt(&mut s, "monarchy");
    let item = Production::Building("foreign_ministry".into());
    order(&mut s, city, item.clone());
    adopt(&mut s, "autocracy");
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    let before = s.snapshot_json().unwrap();
    assert!(!engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert_eq!(cards(&s), ["gov_oligarchy"]);
}

#[test]
fn queued_completion_keeps_recorded_actor_when_recipient_already_has_a_plaza() {
    let (mut s, city, plot) = fixture(Ruleset::stock());
    adopt(&mut s, "oligarchy");
    let removed = plaza(&mut s, city, plot);
    let other = found_extra(&mut s, PlayerId(1));
    let other_plot = s
        .game
        .board
        .neighbors(s.game.cities.get(other).unwrap().plot)[0];
    s.game
        .cities
        .get_mut(other)
        .unwrap()
        .territory
        .insert(other_plot);
    s.game.board.get_mut(other_plot).unwrap().owner = Some(PlayerId(1));
    // Imported physical inventory has no historical completion reward.
    let retained = s.game.districts.insert(District {
        city: other,
        plot: other_plot,
        kind: "government_plaza".into(),
        ..Default::default()
    });
    s.game
        .cities
        .get_mut(other)
        .unwrap()
        .districts
        .push(retained);
    s.game.board.get_mut(other_plot).unwrap().district = Some(retained);
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "ancestral_hall").unwrap());
    engine::transfer_city(&s.rules, &mut s.game, city, PlayerId(1)).unwrap();
    assert!(!s.game.districts.contains(removed));
    assert!(s.game.districts.contains(retained));
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        PlayerId(1),
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    assert_eq!(cards(&s), ["gov_oligarchy"]);
    assert_eq!(s.game.players.get(ACTOR).unwrap().governor_titles, 2);
    assert_eq!(s.game.players.get(PlayerId(1)).unwrap().governor_titles, 0);
    assert!(
        !s.game
            .systems
            .ordinary_content
            .legacy_cards
            .contains_key(&PlayerId(1))
    );
    assert_roundtrip(&s);
}
