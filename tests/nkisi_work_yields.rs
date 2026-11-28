//! Public-reference Nkisi scenarios for the independent approximate simulator.
use crate::owner_activation::next_activation;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, Simulator,
    civilization::{Ability, traits::Trait},
    culture::{self, ArtKind, Slot, Work, WorkKind},
    ids::*,
    model::*,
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
        }
        .into(),
    });
}
fn district(g: &mut Game, city: CityId, kind: DistrictKind, building: &str) -> DistrictId {
    let plot = g.cities.get(city).unwrap().plot;
    let id = g.districts.insert(District {
        city,
        kind,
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
fn replacement_storage_retains_work_bonuses_when_pillaged() {
    let (r, mut g, city) = fixture();
    let id = district(&mut g, city, DistrictKind::HolySite, "stave_church");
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
