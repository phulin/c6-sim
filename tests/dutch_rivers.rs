//! Public-rule simulator regressions; these do not establish native game parity.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;
use c6_sim::{
    Command, Simulator,
    civilization::{Ability, ContentKind, UniqueContent, traits::Trait},
    engine::{self, Currency},
    hex::Board,
    ids::*,
    model::*,
    production::{self, ConstructionStatus, ProductionInvestment, ProductionWork},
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
        kind: kind,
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
    p.civilization = "netherlands".into();
    p.leader = "wilhelmina".into();
    p.technologies
        .extend(["celestial_navigation".into(), "computers".into()]);
    g.systems.environment.hazards.clear();
    g.players
        .get_mut(FOREIGN)
        .unwrap()
        .technologies
        .insert("celestial_navigation".into());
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
        kind: "warrior".into(),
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
        kind: kind,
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
    let technology = if sim
        .game
        .players
        .get(DUTCH)
        .unwrap()
        .research
        .selected
        .as_deref()
        == Some("pottery")
    {
        "mining"
    } else {
        "pottery"
    };
    sim.execute(
        DUTCH,
        Command::ChooseResearch {
            technology: technology.into(),
        },
    )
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
        !sim.rules.civilizations["netherlands"]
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
    select(&mut sim, own, Production::Unit("scout".into()));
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
        kind: "pyramids".into(),
        plot,
        layout: Default::default(),
    };
    let unrelated = Production::Unit("warrior".into());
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
                sim.game.board.get_mut(STOLEN).unwrap().wonder = Some("pyramids".into());
                sim.game.world.wonders.insert("pyramids".into(), foreign);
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
            .get_mut("netherlands")
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::GroteRivieren)));
        if enabled {
            sim.game.players.get_mut(DUTCH).unwrap().civilization = "rome".into();
            sim.game.players.get_mut(DUTCH).unwrap().leader = "trajan".into();
            r.civilizations
                .get_mut("rome")
                .unwrap()
                .abilities
                .push(Ability::Rule(Trait::GroteRivieren));
        }
        r.districts.insert(
            DistrictKind::Ikanda,
            r.districts[DistrictKind::Harbor].clone(),
        );
        r.unique_content.insert(
            "ikanda".into(),
            UniqueContent {
                kind: ContentKind::District,
                civilization: Some(if enabled { "rome" } else { "netherlands" }.into()),
                leader: None,
                replaces: Some(DistrictKind::Harbor.to_string()),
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
            select(&mut sim, own, Production::Unit("scout".into()));
        }
        let p = sim.game.players.get_mut(DUTCH).unwrap();
        p.gold.set_cents(1_000_000);
        p.governors.push(Governor {
            kind: "reyna".into(),
            city: Some(own),
            promotions: [
                "harbormaster".into(),
                "tax_collector".into(),
                "contractor".into(),
            ]
            .into(),
            established_turn: sim.game.turn,
            stock_establishment: Some(StockGovernorEstablishment {
                tenure: [(own, c6_sim::diplomacy::GovernorKind::Reyna.establishment())].into(),
                ..Default::default()
            }),
            ..Governor::default()
        });
        sim.game.cities.get_mut(own).unwrap().governor = Some("reyna".into());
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
fn flood_barrier_progress_uses_shared_bonus_and_roundtrips() {
    let (mut sim, own, _, unit) = fixture();
    let lowland = sim.game.board.neighbors(ORIGIN)[0];
    claim(&mut sim.game, own, lowland);
    sim.game
        .systems
        .environment
        .hazards
        .entry(lowland)
        .or_default()
        .lowland = Some(1);
    let item = Production::Building("flood_barrier".into());
    select(&mut sim, own, item.clone());
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, own, 101),
        151
    );
    sim.execute(
        DUTCH,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(DUTCH, Command::SkipUnit { unit }).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let mut control = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    Arc::make_mut(&mut control.rules)
        .civilizations
        .get_mut("netherlands")
        .unwrap()
        .abilities
        .retain(|ability| !matches!(ability, Ability::Rule(Trait::GroteRivieren)));
    owner_activation::next_activation(&mut sim, DUTCH);
    owner_activation::next_activation(&mut replay, DUTCH);
    owner_activation::next_activation(&mut control, DUTCH);
    let work = |s: &Simulator| {
        s.game
            .cities
            .get(own)
            .unwrap()
            .production_bank
            .exact_investment(&item)
    };
    // Apply the bonus before the stock work is converted to displayed hundredths.
    let base = work(&control).raw_q8();
    assert!(base > 0);
    assert_eq!(work(&sim), ProductionWork::from_raw_q8(base * 3 / 2));
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn flood_defense_bonus_is_scoped_installed_and_follows_current_city_owner() {
    let (mut sim, own, _, _) = fixture();
    let dam = Production::District {
        kind: DistrictKind::Dam,
        plot: TRIGGER,
        layout: Default::default(),
    };
    for item in [dam.clone(), Production::Building("flood_barrier".into())] {
        sim.game.cities.get_mut(own).unwrap().production = Some(item.clone());
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, own, 100),
            150
        );
        Arc::make_mut(&mut sim.rules)
            .civilizations
            .get_mut("netherlands")
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::GroteRivieren)));
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, own, 100),
            100
        );
        Arc::make_mut(&mut sim.rules)
            .civilizations
            .get_mut("netherlands")
            .unwrap()
            .abilities
            .push(Ability::Rule(Trait::GroteRivieren));
    }
    // Similar buildings and other infrastructure do not receive the flood-defense modifier.
    for item in [
        Production::Building("monument".into()),
        harbor(DistrictKind::Harbor),
        Production::Unit("warrior".into()),
    ] {
        sim.game.cities.get_mut(own).unwrap().production = Some(item);
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, own, 100),
            100
        );
    }
    let r = Arc::make_mut(&mut sim.rules);
    r.buildings.insert(
        "custom_barrier".into(),
        r.buildings["flood_barrier"].clone(),
    );
    r.unique_content.insert(
        "custom_barrier".into(),
        UniqueContent {
            kind: ContentKind::Building,
            civilization: Some("netherlands".into()),
            leader: None,
            replaces: Some("flood_barrier".into()),
            constructible: true,
        },
    );
    sim.game.cities.get_mut(own).unwrap().production =
        Some(Production::Building("custom_barrier".into()));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, own, 100),
        150
    );
    engine::transfer_city(&sim.rules, &mut sim.game, own, FOREIGN).unwrap();
    sim.game.cities.get_mut(own).unwrap().production =
        Some(Production::Building("custom_barrier".into()));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, own, 100),
        100
    );
    Arc::make_mut(&mut sim.rules)
        .civilizations
        .get_mut(sim.game.players.get(FOREIGN).unwrap().civilization.as_str())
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
fn claiming_non_reference_park_land_preserves_the_park_and_its_tourism() {
    use c6_sim::{culture, hex::Hex, systems::SystemCommand};
    let (mut sim, own, foreign, _) = fixture();
    let h = sim.game.board.hex(STOLEN).unwrap();
    let plots = [
        STOLEN,
        sim.game.board.id_at(Hex { q: h.q + 1, r: h.r }).unwrap(),
        sim.game
            .board
            .id_at(Hex {
                q: h.q + 1,
                r: h.r - 1,
            })
            .unwrap(),
        sim.game.board.id_at(Hex { q: h.q, r: h.r + 1 }).unwrap(),
    ];
    for plot in &mut sim.game.board.plots {
        if plot.terrain == Terrain::Grassland {
            plot.feature = Some(Feature::Woods);
        }
    }
    for plot in plots {
        claim(&mut sim.game, foreign, plot);
    }
    sim.game
        .players
        .get_mut(FOREIGN)
        .unwrap()
        .civics
        .insert("conservation".into());
    let unit = sim.game.units.insert(Unit {
        owner: FOREIGN,
        kind: "naturalist".into(),
        plot: STOLEN,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        charges: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(FOREIGN).unwrap().units.push(unit);
    sim.game.active_player = FOREIGN;
    configuration_fixture::repair(&mut sim, FOREIGN);
    sim.execute(
        FOREIGN,
        Command::System(SystemCommand::Culture(culture::Command::FoundPark {
            unit,
            city: foreign,
            plots,
        })),
    )
    .unwrap();
    sim.game.active_player = DUTCH;
    assert_eq!(
        sim.game.systems.culture.park_designators.get(&plots[3]),
        Some(&FOREIGN)
    );
    assert_eq!(culture::park_amenities(&sim.game, foreign), 0);
    let tourism = culture::tourism(&sim.rules, &sim.game, FOREIGN);
    assert!(tourism > 0);
    assert!(plots.iter().all(|p| culture::protected_plot(&sim.game, *p)));
    select(&mut sim, own, harbor(DistrictKind::Harbor));
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    finish(&mut sim, own);
    finish(&mut replay, own);
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(DUTCH));
    assert_eq!(
        sim.game.board.get(PlotId(64)).unwrap().owner,
        Some(FOREIGN),
        "the park's outer tile remains foreign"
    );
    assert_eq!(sim.game.systems.culture.parks.len(), 1);
    assert!(plots.iter().all(|p| culture::protected_plot(&sim.game, *p)));
    let appeal: i32 = plots
        .into_iter()
        .map(|plot| i32::from(c6_sim::geography::appeal_value(&sim.game, plot)))
        .sum();
    assert_eq!(
        culture::tourism(&sim.rules, &sim.game, FOREIGN),
        appeal * 100
    );
    assert_eq!(culture::tourism(&sim.rules, &sim.game, DUTCH), 0);
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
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
        .remove("computers");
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

#[test]
fn shared_religious_conversion_hook_remains_available_to_custom_trait_combinations() {
    use c6_sim::religion;
    let (mut sim, own, foreign, _) = fixture();
    Arc::make_mut(&mut sim.rules)
        .civilizations
        .get_mut("netherlands")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::LithuanianUnion));
    let faith = sim.game.world.religions.insert(Religion {
        founder: DUTCH,
        holy_city: Some(own),
        name: "Founded faith".into(),
        beliefs: Default::default(),
    });
    sim.game.players.get_mut(DUTCH).unwrap().religion = Some(faith);
    religion::force_majority(&mut sim.game, own, faith);
    let mut replay =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    let rng = sim.game.rng.clone();
    for state in [&mut sim, &mut replay] {
        select(state, own, harbor(DistrictKind::Harbor));
        finish(state, own);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.rng, rng);
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        Some(faith)
    );
    // The ability still uses the shared conversion/reward kernel, but a
    // culture bomb is not the explicit Spread action that creates an offense.
    assert!(
        sim.game
            .systems
            .religion
            .converted
            .contains(&(faith, foreign))
    );
    assert!(
        sim.game
            .systems
            .diplomacy
            .fez_converted
            .contains(&(DUTCH, foreign))
    );
    assert!(sim.game.systems.diplomacy.conversions.is_empty());
    assert!(sim.game.systems.diplomacy.incidents.is_empty());
    assert!(
        sim.game
            .systems
            .congress
            .opportunities
            .iter()
            .all(|o| !matches!(o.kind, c6_sim::congress::EmergencyKind::Religious { .. }))
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}
