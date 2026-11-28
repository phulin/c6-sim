//! Independent public-description profile, without native parity claims.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    trade::{self},
};
fn base_fixture(width: u32) -> (Ruleset, Game, CityId, CityId, UnitId) {
    let mut rules = stock_ruleset();
    let mut g = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(width, 2, false, Plot::default());
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.trade_routes = Default::default();
    g.systems.trade = Default::default();
    g.systems.geography = Default::default();
    g.systems.environment = Default::default();
    g.systems.civilization = Default::default();
    for (id, p) in g.players.iter_mut() {
        p.units.clear();
        p.known_plots.clear();
        p.cities.clear();
        p.capital = None;
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
        if p.kind == PlayerKind::Major {
            p.civilization = "america".into();
            p.leader = "teddy_roosevelt".into();
            p.civics.insert("foreign_trade".into());
            p.met.insert(PlayerId(1 - id.0));
        }
    }
    let a = city(&mut g, PlayerId(0), PlotId(0));
    let b = city(&mut g, PlayerId(0), PlotId(width - 1));
    let u = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "trader".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(u);
    configuration_fixture::repair_state(&mut rules, &mut g, PlayerId(0));
    configuration_fixture::repair_state(&mut rules, &mut g, PlayerId(1));
    for (_, p) in g.players.iter_mut() {
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
    }
    (rules, g, a, b, u)
}
fn city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let capital = g.players.get(owner).unwrap().capital.is_none();
    let center = g.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    let c = g.cities.get_mut(id).unwrap();
    c.districts.push(center);
    g.board.get_mut(plot).unwrap().city = Some(id);
    g.board.get_mut(plot).unwrap().district = Some(center);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    let p = g.players.get_mut(owner).unwrap();
    p.cities.push(id);
    if capital {
        p.capital = Some(id);
    }
    id
}
fn foreign(g: &mut Game, b: CityId) {
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .retain(|id| *id != b);
    g.players.get_mut(PlayerId(1)).unwrap().cities.push(b);
    g.cities.get_mut(b).unwrap().owner = PlayerId(1);
    let plot = g.cities.get(b).unwrap().plot;
    g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
}
fn fixture() -> (Ruleset, Game, CityId, CityId, UnitId, UnitId) {
    let (r, mut g, a, b, trader) = base_fixture(9);
    foreign(&mut g, b);
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "portugal".into();
    for (_, p) in g.players.iter_mut() {
        p.technologies.insert("cartography".into());
    }
    // The host has not closed its borders; ordinary diplomatic access applies.
    for id in [2, 6] {
        let plot = PlotId(id);
        g.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
        g.cities.get_mut(b).unwrap().territory.insert(plot);
    }
    for id in [1, 7] {
        g.board.get_mut(PlotId(id)).unwrap().resource = Some("wheat".into());
    }
    // A continuous coastal shipping lane has adjacent land to the south.
    for id in 1..8 {
        g.board.get_mut(PlotId(id)).unwrap().terrain = Terrain::Coast;
    }
    for id in 9..18 {
        g.board.get_mut(PlotId(id)).unwrap().resource = Some("wheat".into());
    }
    g.board.get_mut(PlotId(7)).unwrap().terrain = Terrain::Coast;
    g.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Coast;
    let nau = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "nau".into(),
        plot: PlotId(2),
        hp: 100,
        charges: 2,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(nau);
    let known: std::collections::BTreeMap<PlotId, Plot> = g
        .board
        .ids()
        .map(|id| (id, g.board.get(id).unwrap().clone()))
        .collect();
    for (_, p) in g.players.iter_mut() {
        p.known_plots = known.clone().into();
    }
    (r, g, a, b, trader, nau)
}
fn build(r: &Ruleset, g: &mut Game, nau: UnitId, plot: u32) {
    // Position the charged unit in this focused fixture, then use normal admission/application.
    g.units.get_mut(nau).unwrap().plot = PlotId(plot);
    g.units.get_mut(nau).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    let cmd = c6_sim::civilization::actions::Command::CreateInfrastructure {
        unit: nau,
        kind: "feitoria".into(),
        plot: PlotId(plot),
    };
    c6_sim::civilization::actions::validate(r, g, PlayerId(0), &cmd).unwrap();
    c6_sim::civilization::actions::apply(r, g, PlayerId(0), cmd);
}
fn start(r: &Ruleset, g: &mut Game, trader: UnitId, b: CityId) -> TradeRouteId {
    let cmd = trade::Command::Establish {
        trader,
        destination: b,
    };
    trade::validate(r, g, PlayerId(0), &cmd).unwrap();
    trade::apply(r, g, PlayerId(0), cmd);
    g.trade_routes.iter().next().unwrap().0
}
#[test]
fn charges_host_yields_routes_stack_and_live_turn_income() {
    use c6_sim::engine::{Command, Simulator};
    use std::sync::Arc;
    let (r, mut g, a, b, u, nau) = fixture();
    let before = c6_sim::query::worked_plot_yields(&r, &g, b, PlotId(2));
    build(&r, &mut g, nau, 2);
    assert_eq!(g.units.get(nau).unwrap().charges, 1);
    let after = c6_sim::query::worked_plot_yields(&r, &g, b, PlotId(2));
    assert_eq!(after.gold - before.gold, 400);
    assert_eq!(after.production - before.production, 100);
    let id = start(&r, &mut g, u, b);
    let one = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    build(&r, &mut g, nau, 6);
    assert_eq!(g.units.get(nau).map_or(0, |u| u.charges), 0);
    let two = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(two.gold - one.gold, 600);
    assert_eq!(two.production - one.production, 150);
    let mut baseline = g.clone();
    baseline.board.get_mut(PlotId(6)).unwrap().improvement = None;
    let r = Arc::new(r);
    let mut sim = Simulator {
        rules: r.clone(),
        game: g,
    };
    let mut control = Simulator {
        rules: r,
        game: baseline,
    };
    for s in [&mut sim, &mut control] {
        for (_, p) in s.game.players.iter_mut() {
            p.research.selected = Some("pottery".into());
            p.civic_research.selected = Some("code_of_laws".into());
        }
        s.execute(
            PlayerId(0),
            Command::SetProduction {
                city: a,
                production: Production::Unit("warrior".into()),
            },
        )
        .unwrap();
        super::owner_activation::next_activation(s, PlayerId(0));
    }
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().gold.cents()
            - control.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        600
    );
}
#[test]
fn admission_rejects_closed_borders_strategic_and_adjacent_atomically() {
    let (r, mut g, _, _, _, nau) = fixture();
    let cmd = c6_sim::civilization::actions::Command::CreateInfrastructure {
        unit: nau,
        kind: "feitoria".into(),
        plot: PlotId(2),
    };
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .insert("early_empire".into());
    let before = serde_json::to_value(&g).unwrap();
    assert!(c6_sim::civilization::actions::validate(&r, &g, PlayerId(0), &cmd).is_err());
    assert_eq!(before, serde_json::to_value(&g).unwrap());
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .remove("early_empire");
    for id in g.board.neighbors(PlotId(2)) {
        g.board.get_mut(id).unwrap().resource = Some("iron".into());
    }
    assert!(c6_sim::civilization::actions::validate(&r, &g, PlayerId(0), &cmd).is_err());
    for id in g.board.neighbors(PlotId(2)) {
        g.board.get_mut(id).unwrap().resource = Some("wheat".into());
    }
    g.board.get_mut(PlotId(3)).unwrap().improvement = Some(Improvement {
        kind: "feitoria".into(),
        pillaged: true,
    });
    assert!(c6_sim::civilization::actions::validate(&r, &g, PlayerId(0), &cmd).is_err());
}
#[test]
fn operational_definition_trait_ownership_reload_and_rng_authority() {
    let (mut r, mut g, _, b, u, nau) = fixture();
    build(&r, &mut g, nau, 2);
    build(&r, &mut g, nau, 6);
    let id = start(&r, &mut g, u, b);
    let full = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    let before = serde_json::to_value(&g).unwrap();
    for _ in 0..3 {
        assert_eq!(
            trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
            full
        );
    }
    assert_eq!(before, serde_json::to_value(&g).unwrap());
    g = serde_json::from_value(before).unwrap();
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        full
    );
    g.board
        .get_mut(PlotId(2))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    let pillaged = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(full.gold - pillaged.gold, 600);
    g.board
        .get_mut(PlotId(2))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    g.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(0));
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        pillaged
    );
    g.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(1));
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "america".into();
    let ordinary = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    r.improvements
        .get_mut("feitoria")
        .unwrap()
        .destination_route_yields = None;
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        ordinary
    );
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "portugal".into();
    let no_bonus = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(full.gold - no_bonus.gold, 1200);
    r.improvements.remove("feitoria");
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        no_bonus
    );
}
#[test]
fn preview_hides_foreign_infrastructure_and_marks_incomplete() {
    let (r, mut g, _, b, u, nau) = fixture();
    build(&r, &mut g, nau, 2);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let end = g.cities.get(b).unwrap().plot;
    let tile = g.board.get(end).unwrap().clone();
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.visible = (0..18).map(PlotId).collect();
    p.known_plots.insert(end, tile);
    let full = trade::preview(&r, &g, PlayerId(0), u, b).unwrap();
    assert!(full.yields_complete);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&PlotId(2));
    let hidden = trade::preview(&r, &g, PlayerId(0), u, b).unwrap();
    assert!(!hidden.yields_complete);
    assert_eq!(full.yields.gold - hidden.yields.gold, 600);
    g.board.get_mut(PlotId(2)).unwrap().improvement = None;
    assert_eq!(
        hidden.yields,
        trade::preview(&r, &g, PlayerId(0), u, b).unwrap().yields
    );
}

#[test]
fn normal_pillage_repair_permanence_and_city_transfer() {
    use c6_sim::{
        city_economy,
        engine::{Command, Simulator},
        tactics::{self, PillageTarget},
    };
    use std::sync::Arc;
    let (r, mut g, _, b, u, nau) = fixture();
    g.cities.get_mut(b).unwrap().amenities_bonus = 1;
    city_economy::apply(
        &r,
        &mut g,
        PlayerId(1),
        city_economy::Command::LockTile {
            city: b,
            plot: PlotId(6),
            locked: true,
        },
    );
    assert_eq!(city_economy::citizen_tiles(&r, &g, b), [PlotId(6)]);
    let host_before = c6_sim::query::city_yields(&r, &g, b);
    build(&r, &mut g, nau, 6);
    let host_after = c6_sim::query::city_yields(&r, &g, b);
    assert_eq!(host_after.gold - host_before.gold, 400);
    assert_eq!(host_after.production - host_before.production, 100);
    let id = start(&r, &mut g, u, b);
    let full = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    g.units.get_mut(nau).unwrap().movement = c6_sim::MovementPoints::from_whole(10);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let pillage = tactics::Command::Pillage {
        unit: nau,
        target: PillageTarget::Improvement,
    };
    tactics::validate(&r, &g, PlayerId(0), &pillage).unwrap();
    let gold_before = g.players.get(PlayerId(0)).unwrap().gold.cents();
    tactics::apply(&r, &mut g, PlayerId(0), pillage);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold_before
    );
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    let suspended = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(full.gold - suspended.gold, 600);
    let builder = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "builder".into(),
        plot: PlotId(6),
        hp: 100,
        charges: 3,
        movement: c6_sim::MovementPoints::from_whole(2),
        embarked: true,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(builder);
    g.active_player = PlayerId(1);
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_value(&sim.game).unwrap();
    assert!(
        sim.execute(PlayerId(1), Command::RemoveImprovement { builder })
            .is_err()
    );
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    sim.execute(PlayerId(1), Command::RepairTile { builder })
        .unwrap();
    assert_eq!(
        trade::route_yields(
            &sim.rules,
            &sim.game,
            sim.game.trade_routes.get(id).unwrap()
        ),
        full
    );
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, b, PlayerId(0)).unwrap();
    assert_eq!(
        sim.game.board.get(PlotId(6)).unwrap().owner,
        Some(PlayerId(0))
    );
    assert!(sim.game.board.get(PlotId(6)).unwrap().improvement.is_none());
    let snapshot = serde_json::to_value(&sim.game).unwrap();
    let reloaded: Game = serde_json::from_value(snapshot.clone()).unwrap();
    assert_eq!(snapshot, serde_json::to_value(&reloaded).unwrap());
    assert!(reloaded.trade_routes.is_empty());
    // City transfer cancels incompatible routes; no one-off award survives.
    assert_eq!(
        c6_sim::query::city_yields(
            &sim.rules,
            &reloaded,
            reloaded.cities.iter().next().unwrap().0
        ),
        c6_sim::query::city_yields(
            &sim.rules,
            &sim.game,
            sim.game.cities.iter().next().unwrap().0
        )
    );
}

#[test]
fn options_share_placement_and_keep_hidden_neighbors_conditional() {
    use c6_sim::{
        action_space::{ActionFamily, Availability},
        civilization::complete as civ,
    };
    let (rules, game, _, _, _, nau) = fixture();
    let mut sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let actor = PlayerId(0);
    let host = PlayerId(1);
    let site = PlotId(6);
    sim.game.units.get_mut(nau).unwrap().plot = site;
    let command = civ::Command::CreateInfrastructure {
        unit: nau,
        kind: "feitoria".into(),
        plot: site,
    };
    let availability = |sim: &c6_sim::Simulator| {
        sim.player_view()
            .unwrap()
            .civilization_unit_options(nau)
            .into_iter()
            .find_map(|family| match family.choices {
                ActionFamily::Civilization(commands) if commands.contains(&command) => {
                    Some(family.availability)
                }
                _ => None,
            })
    };
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(availability(&sim), Some(Availability::Known));

    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("nau")
        .unwrap()
        .sight = 0;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert!(view.is_visible(site));
    assert!(
        sim.game
            .board
            .neighbors(site)
            .iter()
            .any(|&plot| !view.is_visible(plot))
    );
    assert!(matches!(
        availability(&sim),
        Some(Availability::Conditional { .. })
    ));

    sim.game
        .players
        .get_mut(host)
        .unwrap()
        .civics
        .insert("early_empire".into());
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        !sim.player_view()
            .unwrap()
            .known_player(host)
            .unwrap()
            .open_borders
    );
    assert_eq!(availability(&sim), None);
}

#[test]
fn custom_installed_grant_and_origin_trait_are_authoritative() {
    use c6_sim::civilization::{Ability, traits::Trait};
    let (mut r, mut g, _, b, u, nau) = fixture();
    build(&r, &mut g, nau, 2);
    let id = start(&r, &mut g, u, b);
    let standard = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    r.civilizations
        .get_mut("portugal")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::CasaIndia)));
    let removed = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "america".into();
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        removed
    );
    r.civilizations
        .get_mut("america")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::CasaIndia));
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        standard
    );
    let custom = r
        .improvements
        .get_mut("feitoria")
        .unwrap()
        .destination_route_yields
        .as_mut()
        .unwrap();
    custom.yields.gold = 200;
    custom.yields.production = 50;
    let changed = trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap());
    assert_eq!(standard.gold - changed.gold, 300);
    assert_eq!(standard.production - changed.production, 75);
}

#[test]
fn stock_city_transfer_removes_portugals_feitorias_from_a_foreign_city() {
    let (r, mut g, _, b, _, nau) = fixture();
    build(&r, &mut g, nau, 2);
    build(&r, &mut g, nau, 6);
    for id in [2, 6] {
        assert_eq!(g.improvement_owner(PlotId(id)), Some(PlayerId(0)));
    }
    let third = g.players.insert(Player {
        civilization: "america".into(),
        alive: true,
        ..Default::default()
    });
    let free = super::free_cities(&g);
    let base = g.clone();
    let mut rng = g.rng.clone();
    // The corner has three adjacent plots, leaving three picks for each major.
    for _ in 0..3 {
        rng.gameplay.next_u64();
    }
    c6_sim::engine::transfer_city(&r, &mut g, b, third).unwrap();
    for id in [2, 6] {
        assert!(g.board.get(PlotId(id)).unwrap().improvement.is_none());
    }
    assert_eq!(g.rng, rng);
    let snapshot = serde_json::to_value(&base).unwrap();
    g = serde_json::from_value(snapshot).unwrap();
    c6_sim::engine::transfer_city(&r, &mut g, b, PlayerId(0)).unwrap();
    for id in [2, 6] {
        assert!(g.board.get(PlotId(id)).unwrap().improvement.is_none());
    }
    assert_eq!(g.rng, rng);
    let mut g = base.clone();
    c6_sim::engine::transfer_city(&r, &mut g, b, free).unwrap();
    for id in [2, 6] {
        assert!(g.board.get(PlotId(id)).unwrap().improvement.is_none());
    }
    assert_eq!(g.rng, base.rng);
}

#[test]
fn authored_feitoria_capture_follows_improvement_owner_change_rules() {
    let (mut custom, mut base, _, b, _, nau) = fixture();
    custom.id = "authored-feitoria-capture".into();
    base.ruleset_id = custom.id.clone();
    build(&custom, &mut base, nau, 2);
    let third = base.players.insert(Player {
        civilization: "america".into(),
        alive: true,
        ..Default::default()
    });
    let mut g = base.clone();
    c6_sim::engine::transfer_city(&custom, &mut g, b, third).unwrap();
    assert!(g.board.get(PlotId(2)).unwrap().improvement.is_some());
    custom
        .improvements
        .get_mut("feitoria")
        .unwrap()
        .owner_change = None;
    let mut g = base.clone();
    c6_sim::engine::transfer_city(&custom, &mut g, b, PlayerId(0)).unwrap();
    assert!(g.board.get(PlotId(2)).unwrap().improvement.is_some());
    let mut g = base;
    custom
        .improvements
        .get_mut("feitoria")
        .unwrap()
        .owner_change = Some(c6_sim::rules::ImprovementOwnerChangeRule {
        remove_for_trait: Some(c6_sim::civilization::traits::Trait::CasaIndia),
        remove_for_free_cities: false,
    });
    custom
        .civilizations
        .get_mut("america")
        .unwrap()
        .abilities
        .push(c6_sim::civilization::Ability::Rule(
            c6_sim::civilization::traits::Trait::CasaIndia,
        ));
    c6_sim::engine::transfer_city(&custom, &mut g, b, third).unwrap();
    assert!(g.board.get(PlotId(2)).unwrap().improvement.is_none());
}

#[test]
fn stock_purchase_and_culture_bomb_recreate_mines_with_different_pillage() {
    use c6_sim::{
        RouteTier, city_economy, civilization::complete::culture_bomb, engine::GameEvent,
    };

    let buyer = PlayerId(0);
    let former_owner = PlayerId(1);
    let plot = PlotId(1);
    let (rules, mut base, city, former_city, _) = base_fixture(7);
    foreign(&mut base, former_city);
    let tile = base.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.resource = Some("iron".into());
    tile.road = RouteTier::Ancient;
    tile.route_pillaged = true;
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    let known_tile = tile.clone();
    let player = base.players.get_mut(buyer).unwrap();
    player.gold.add_cents(20_000);
    player.technologies.insert("bronze_working".into());
    player.known_plots.insert(plot, known_tile);
    let before_iron = player.resources.clone();

    for foreign_plot in [false, true] {
        let mut game = base.clone();
        if foreign_plot {
            game.board.get_mut(plot).unwrap().owner = Some(former_owner);
            game.cities
                .get_mut(former_city)
                .unwrap()
                .territory
                .insert(plot);
            culture_bomb(&rules, &mut game, buyer, PlotId(0), true);
            assert!(
                !game
                    .cities
                    .get(former_city)
                    .unwrap()
                    .territory
                    .contains(&plot)
            );
        } else {
            city_economy::apply(
                &rules,
                &mut game,
                buyer,
                city_economy::Command::BuyTile { city, plot },
            );
        }
        assert!(game.cities.get(city).unwrap().territory.contains(&plot));
        let tile = game.board.get(plot).unwrap();
        assert_eq!(tile.owner, Some(buyer));
        let improvement = tile.improvement.as_ref().unwrap();
        assert_eq!(improvement.kind, "mine");
        assert_eq!(improvement.pillaged, foreign_plot);
        assert_eq!(tile.road, RouteTier::Ancient);
        assert!(tile.route_pillaged);
        let provenance = &game.systems.improvement_ownership[&plot];
        assert_eq!(provenance.owner, Some(buyer));
        assert_eq!(provenance.original_builder, Some(buyer));
        let player = game.players.get(buyer).unwrap();
        assert!(player.boosted_techs.contains("iron_working"));
        assert_eq!(player.resources, before_iron);
        assert!(!game.flow.pending_events.iter().any(|event| {
            matches!(event, GameEvent::ImprovementBuilt { plot: built, .. } if *built == plot)
        }));
    }
}

#[test]
fn stock_culture_bomb_checks_foreign_feitorias_against_the_receiving_civilization() {
    use c6_sim::civilization::complete::culture_bomb;

    let (rules, mut base, receiver, host, _, nau) = fixture();
    let builder = PlayerId(0);
    let host_owner = PlayerId(1);
    let trigger = PlotId(1);
    let plot = PlotId(2);
    build(&rules, &mut base, nau, 2);
    base.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    base.board.get_mut(trigger).unwrap().owner = Some(builder);
    base.cities
        .get_mut(receiver)
        .unwrap()
        .territory
        .insert(trigger);
    let third_party = base.players.insert(Player {
        civilization: "america".into(),
        alive: true,
        ..Default::default()
    });

    for (recipient, land_owner, expected_pillage) in [
        ("portugal", Some(host_owner), Some(true)),
        ("america", Some(host_owner), None),
        ("america", None, Some(false)),
    ] {
        let mut game = base.clone();
        let player = game.players.get_mut(builder).unwrap();
        player.civilization = recipient.into();
        player.technologies.remove("cartography");
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = land_owner;
        tile.resource = Some("iron".into());
        if land_owner.is_none() {
            game.cities.get_mut(host).unwrap().territory.remove(&plot);
        }
        game.systems
            .improvement_ownership
            .get_mut(&plot)
            .unwrap()
            .owner = Some(third_party);
        let charges = game.units.get(nau).unwrap().charges;
        culture_bomb(&rules, &mut game, builder, trigger, true);
        let tile = game.board.get(plot).unwrap();
        assert_eq!(tile.owner, Some(builder));
        assert_eq!(
            tile.improvement.as_ref().map(|site| site.pillaged),
            expected_pillage
        );
        assert_eq!(
            game.improvement_owner(plot),
            expected_pillage.map(|_| builder)
        );
        assert_eq!(game.units.get(nau).unwrap().charges, charges);
    }
}

#[test]
fn stock_foreign_culture_bomb_records_creation_moments_even_when_damage_is_restored() {
    use c6_sim::{
        civilization::complete::culture_bomb,
        environment::{Event, HistoricMoment},
    };

    let actor = PlayerId(0);
    let plot = PlotId(1);
    let (rules, mut game, city, former_city, _) = base_fixture(7);
    foreign(&mut game, former_city);
    game.cities
        .get_mut(former_city)
        .unwrap()
        .territory
        .insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: "seaside_resort".into(),
        pillaged: true,
    });
    culture_bomb(&rules, &mut game, actor, PlotId(0), true);
    assert!(game.cities.get(city).unwrap().territory.contains(&plot));
    assert!(
        game.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(game.systems.environment.events.iter().any(|event| matches!(
        event,
        Event::HistoricMoment {
            player,
            moment: HistoricMoment::SeasideResort { plot: site },
            ..
        } if *player == actor && *site == plot
    )));
}

#[test]
fn stock_foreign_culture_bomb_checks_resident_aircraft_before_rebuilding_airstrip() {
    use c6_sim::{
        air::{Aircraft, Base},
        civilization::complete::culture_bomb,
    };

    let actor = PlayerId(0);
    let plot = PlotId(1);
    let (rules, mut base, _, former_city, _) = base_fixture(7);
    foreign(&mut base, former_city);
    let tile = base.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    base.systems.air.airstrip_owners.insert(plot, actor);
    let fighter = base.units.insert(Unit {
        owner: actor,
        kind: "fighter".into(),
        plot,
        hp: 100,
        ..Default::default()
    });
    base.players.get_mut(actor).unwrap().units.push(fighter);
    base.systems.air.aircraft.insert(
        fighter,
        Aircraft {
            base: Base::Airstrip(plot),
            patrol: None,
        },
    );

    let mut neutral = base.clone();
    culture_bomb(&rules, &mut neutral, actor, PlotId(0), true);
    assert_eq!(
        neutral.systems.air.aircraft[&fighter].base,
        Base::Airstrip(plot)
    );

    base.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    base.cities
        .get_mut(former_city)
        .unwrap()
        .territory
        .insert(plot);
    culture_bomb(&rules, &mut base, actor, PlotId(0), true);
    assert_eq!(
        base.systems.air.aircraft[&fighter].base,
        Base::Airstrip(plot)
    );
    assert_eq!(base.improvement_owner(plot), Some(actor));
    assert_eq!(
        base.board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        "airstrip"
    );
}
