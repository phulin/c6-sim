//! Public-reference Nkisi scenarios for the independent approximate simulator.
use crate::owner_activation::next_activation;
use c6_sim::{
    Command, Simulator,
    civilization::{Ability, traits::Trait},
    culture::{self, ArtKind, Slot, Work, WorkKind},
    engine,
    ids::*,
    model::*,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, CityId) {
    let r = Ruleset::stock();
    let g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(r.clone()), g).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = "kongo".into();
    p.leader = "mvemba_a_nzinga".into();
    (r, sim.game, city)
}
fn work(g: &mut Game, city: CityId, building: &str, index: u8, kind: WorkKind) {
    g.systems.culture.works.push(Work {
        name: format!("work-{index}"),
        creator: format!("creator-{index}"),
        kind,
        era: Era::Ancient,
        origin: PlayerId(u32::from(index)),
        location: Slot {
            city,
            building: building.into(),
            index,
        }.into(),
    });
}
fn district(g: &mut Game, city: CityId, kind: &str, building: &str) -> DistrictId {
    let plot = g.cities.get(city).unwrap().plot;
    let id = g.districts.insert(District {
        city,
        kind: kind.into(),
        plot,
        buildings: [building.into()].into_iter().collect(),
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    id
}
fn without_nkisi(r: &Ruleset) -> Ruleset {
    let mut stripped = r.clone();
    stripped
        .civilizations
        .get_mut("kongo")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::Nkisi)));
    stripped
}
fn bonus(r: &Ruleset, g: &Game, city: CityId) -> Yields {
    let a = culture::city_yields(r, g, city);
    let b = culture::city_yields(&without_nkisi(r), g, city);
    Yields {
        food: a.food - b.food,
        production: a.production - b.production,
        gold: a.gold - b.gold,
        faith: a.faith - b.faith,
        culture: a.culture - b.culture,
        science: a.science - b.science,
    }
}
fn expected(n: i32, faith: i32) -> Yields {
    Yields {
        food: n * 200,
        production: n * 200,
        gold: n * 400,
        faith,
        ..Yields::ZERO
    }
}
#[test]
fn eligible_work_types_in_palace_have_bonus_but_other_works_do_not() {
    for kind in [
        WorkKind::Relic,
        WorkKind::Artifact,
        WorkKind::Art(ArtKind::Sculpture),
        WorkKind::Writing,
        WorkKind::Music,
        WorkKind::Art(ArtKind::Religious),
        WorkKind::Art(ArtKind::Portrait),
        WorkKind::Art(ArtKind::Landscape),
        WorkKind::Art(ArtKind::Unclassified),
        WorkKind::Product,
    ] {
        let (r, mut g, city) = fixture();
        work(&mut g, city, "palace", 0, kind);
        let eligible = matches!(
            kind,
            WorkKind::Relic | WorkKind::Artifact | WorkKind::Art(ArtKind::Sculpture)
        );
        assert_eq!(
            bonus(&r, &g, city),
            if eligible {
                expected(1, 100)
            } else {
                Yields::ZERO
            },
            "{kind:?}"
        );
        g.systems.culture.destroyed_works.insert(0);
        assert_eq!(bonus(&r, &g, city), Yields::ZERO);
    }
}
#[test]
fn themed_museums_double_all_nkisi_yields_without_relic_multipliers() {
    for (building, kind) in [
        ("art_museum", WorkKind::Art(ArtKind::Sculpture)),
        ("archaeological_museum", WorkKind::Artifact),
    ] {
        let (r, mut g, city) = fixture();
        district(&mut g, city, "theater_square", building);
        for i in 0..3 {
            work(&mut g, city, building, i, kind);
        }
        assert!(culture::themed(&g, city, building));
        assert_eq!(bonus(&r, &g, city), expected(6, 600));
        g.systems.culture.works[2].era = Era::Classical;
        g.systems.culture.works[2].creator = "creator-0".into();
        assert!(!culture::themed(&g, city, building));
        assert_eq!(bonus(&r, &g, city), expected(3, 300));
    }
}
#[test]
fn replacement_storage_retains_work_bonuses_when_pillaged() {
    let (r, mut g, city) = fixture();
    let id = district(&mut g, city, "holy_site", "stave_church");
    work(&mut g, city, "stave_church", 0, WorkKind::Relic);
    assert!(
        culture::slots(&g, city)
            .iter()
            .any(|s| s.building == "stave_church")
    );
    let assert_relic_yields = |g: &Game| {
        assert_eq!(bonus(&r, g, city), expected(1, 100));
        assert_eq!(culture::city_yields(&r, g, city).faith, 500);
        assert_eq!(
            culture::tourism_sources_in_city(&r, g, PlayerId(0), city).religious,
            800
        );
    };
    assert_relic_yields(&g);
    g.districts
        .get_mut(id)
        .unwrap()
        .buildings
        .set_pillaged("stave_church", true);
    assert_relic_yields(&g);
    g.districts
        .get_mut(id)
        .unwrap()
        .buildings
        .set_pillaged("stave_church", false);
    g.districts.get_mut(id).unwrap().pillaged = true;
    assert_relic_yields(&g);
    g.districts.get_mut(id).unwrap().pillaged = false;
    g.districts.get_mut(id).unwrap().construction = c6_sim::production::ConstructionStatus::Placed;
    assert_eq!(bonus(&r, &g, city), Yields::ZERO);
    g.districts.get_mut(id).unwrap().construction =
        c6_sim::production::ConstructionStatus::Complete;
    assert_relic_yields(&g);
}
#[test]
fn reliquaries_triples_total_relic_faith_and_st_basil_changes_only_tourism() {
    let (r, mut g, city) = fixture();
    work(&mut g, city, "palace", 0, WorkKind::Relic);
    assert_eq!(culture::city_yields(&r, &g, city).faith, 500);
    let rel = g.world.religions.insert(Religion {
        founder: PlayerId(0),
        holy_city: None,
        name: "Test".into(),
        beliefs: ["reliquaries".into()].into(),
    });
    c6_sim::religion::force_majority(&mut g, city, rel);
    assert_eq!(culture::city_yields(&r, &g, city).faith, 1500);
    assert_eq!(bonus(&r, &g, city), expected(1, 300));
    let before = culture::tourism_sources(&r, &g, PlayerId(0)).religious;
    g.world.wonders.insert("st_basils_cathedral".into(), city);
    assert_eq!(culture::city_yields(&r, &g, city).faith, 1500);
    assert!(culture::tourism_sources(&r, &g, PlayerId(0)).religious > before);
    let alternate = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        holy_city: None,
        name: "Alternate".into(),
        beliefs: Default::default(),
    });
    c6_sim::religion::force_majority(&mut g, city, alternate);
    assert_eq!(culture::city_yields(&r, &g, city).faith, 500);
}
#[test]
fn moves_capture_and_custom_trait_definitions_follow_current_owner_and_location() {
    let (mut r, mut g, city) = fixture();
    district(&mut g, city, "holy_site", "stave_church");
    work(&mut g, city, "palace", 0, WorkKind::Relic);
    let actor = g.cities.get(city).unwrap().owner;
    let move_work = culture::Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            building: "stave_church".into(),
            index: 0,
        },
    };
    culture::validate(&r, &g, actor, &move_work).unwrap();
    culture::apply(&r, &mut g, actor, move_work);
    assert_eq!(bonus(&r, &g, city), expected(1, 100));
    let foreign = PlayerId(1);
    g.players.get_mut(foreign).unwrap().civilization = "rome".into();
    g.players.get_mut(foreign).unwrap().leader = "trajan".into();
    engine::transfer_city(&r, &mut g, city, foreign).unwrap();
    assert_eq!(culture::city_yields(&r, &g, city).faith, 400);
    assert_eq!(g.systems.culture.works[0].location.slot().unwrap().city, city);
    let mut custom = r.civilizations["rome"].clone();
    custom.abilities.push(Ability::Rule(Trait::Nkisi));
    r.civilizations.insert("custom_nkisi".into(), custom);
    g.players.get_mut(foreign).unwrap().civilization = "custom_nkisi".into();
    assert_eq!(culture::city_yields(&r, &g, city).faith, 500);
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    assert_eq!(sim.player_view().unwrap().culture_work_ids().next(), None);
    sim.game.active_player = foreign;
    let snapshot = serde_json::to_string(&sim.game).unwrap();
    let restored: Game = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(culture::city_yields(&sim.rules, &restored, city).faith, 500);
    let _ = query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(
        sim.player_view().unwrap().culture_work_ids().next(),
        Some(0)
    );
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), snapshot);
    Arc::make_mut(&mut sim.rules)
        .civilizations
        .get_mut("custom_nkisi")
        .unwrap()
        .abilities
        .clear();
    assert_eq!(culture::city_yields(&sim.rules, &sim.game, city).faith, 400);
}
#[test]
fn opening_activation_collects_the_bonus_into_faith_stock_once_and_snapshot_replays() {
    let (r, mut g, city) = fixture();
    let actor = g.active_player;
    work(&mut g, city, "palace", 0, WorkKind::Relic);
    work(&mut g, city, "palace", 1, WorkKind::Art(ArtKind::Sculpture));
    work(&mut g, city, "palace", 2, WorkKind::Artifact);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    for civic in [false, true] {
        let command = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|c| {
                if civic {
                    matches!(c, Command::ChooseCivic { .. })
                } else {
                    matches!(c, Command::ChooseResearch { .. })
                }
            })
            .unwrap();
        sim.execute(actor, command).unwrap();
    }
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let faith = sim.game.players.get(actor).unwrap().faith.hundredths();
    let yields = query::city_yields(&sim.rules, &sim.game, city);
    let baseline = query::city_yields(&without_nkisi(&sim.rules), &sim.game, city);
    assert_eq!(yields.faith - baseline.faith, 300);
    let json = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    next_activation(&mut sim, actor);
    next_activation(&mut replay, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths() - faith,
        yields.faith
    );
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}
