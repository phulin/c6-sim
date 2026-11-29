use super::*;
use crate::{environment::VolcanoSite, rng::Rng};

fn place_volcano(game: &mut Game, plot: PlotId) {
    game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .volcano = true;
    game.systems
        .environment
        .volcano_sites
        .get_or_insert_with(Vec::new)
        .push(VolcanoSite {
            plot,
            discoverer: None,
            name_ordinal: None,
            active_since: None,
        });
}

#[test]
fn volcano_and_river_names_interleave_in_unit_sight_order() {
    let mut rules = crate::rules::Ruleset::stock();
    let names = ["Danube", "Volga", "Rhine"];
    rules.river_names = Some(
        names
            .map(|name| river_names::RiverNameDefinition {
                key: name.into(),
                name: name.into(),
                civilizations: Vec::new(),
            })
            .to_vec(),
    );
    let mut game = sight_scenario(&rules, 0);
    game.board = crate::hex::Board::new(10, 9, false, Plot::default());
    let actor = PlayerId(0);
    let (start, destination) = (PlotId(54), PlotId(55));
    game.players.get_mut(actor).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::America));
    game.systems.environment.hazards.clear();
    game.systems.environment.volcano_sites = None;
    place_volcano(&mut game, PlotId(36));
    place_volcano(&mut game, PlotId(76));
    assert!(game.board.set_river_id(PlotId(36), PlotId(27), RiverId(0)));
    assert!(game.board.set_river_id(PlotId(76), PlotId(87), RiverId(1)));
    let mover = add_sight_unit(&mut game, actor, start, UnitKind::Warrior);

    game.rng.gameplay = Rng::stock_gameplay(913_775);
    let mut expected = game.rng.gameplay.clone();
    refresh_visibility(&rules, &mut game);
    assert_eq!(game.rng.gameplay, expected);
    let mut sites = intelligence::Sites::new(&game);
    game.units.get_mut(mover).unwrap().plot = destination;
    let mut full = game.clone();
    refresh_visibility_with_passage(&rules, &mut full, None, &[mover]);
    assert!(refresh_visibility_for_changes(
        &rules,
        &mut game,
        None,
        &BTreeSet::from([actor]),
        &BTreeSet::from([start, destination]),
        &[mover],
        &mut sites,
        None,
    ));
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
    let mut volcano_names = vec![33, 43, 52, 70, 86, 92, 116];
    let mut river_names = names.to_vec();
    let volcanoes = game.systems.environment.volcano_sites.as_ref().unwrap();
    for (index, river) in [(1, RiverId(1)), (0, RiverId(0))] {
        let name = expected.below(volcano_names.len() as u32).unwrap() as usize;
        let site = volcanoes[index];
        assert_eq!(site.name_ordinal, Some(volcano_names.remove(name)));
        assert_eq!(site.discoverer, Some(actor));
        assert_eq!(site.active_since, None);
        let name = expected.below(river_names.len() as u32).unwrap() as usize;
        assert_eq!(
            game.systems.geography.river_names[&river].name_key(),
            Some(river_names.remove(name))
        );
    }
    assert_eq!(game.rng.gameplay, expected);
    refresh_visibility(&rules, &mut game);
    assert_eq!(game.rng.gameplay, expected);
}

#[test]
fn shared_recipient_sight_credits_the_major_unit_owner() {
    let rules = crate::rules::Ruleset::stock();
    let mut game = sight_scenario(&rules, 0);
    game.systems.environment.hazards.clear();
    game.systems.environment.volcano_sites = None;
    let (ally, actor) = (PlayerId(0), PlayerId(1));
    game.players.get_mut(actor).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::India));
    let (start, destination, volcano) = (PlotId(6), PlotId(7), PlotId(9));
    place_volcano(&mut game, volcano);
    let mover = add_sight_unit(&mut game, actor, start, UnitKind::Warrior);
    crate::lifecycle::insert_city(
        &mut game,
        City {
            owner: actor,
            founder: actor,
            plot: PlotId(10),
            ..City::default()
        },
    );
    refresh_visibility(&rules, &mut game);
    assert!(game.players.get(actor).unwrap().visible.contains(&volcano));
    assert!(!game.players.get(ally).unwrap().visible.contains(&volcano));
    assert_eq!(
        game.systems.environment.volcano_sites.as_ref().unwrap()[0].discoverer,
        None
    );
    game.systems.diplomacy.alliances.insert(
        1,
        crate::diplomacy::Alliance {
            a: ally,
            b: actor,
            kind: crate::diplomacy::AllianceKind::Military,
            experience: 8000,
            until: game.turn + 5,
            boost_elapsed: 0,
        },
    );
    let mut only_sharing = game.clone();
    refresh_visibility(&rules, &mut only_sharing);
    assert!(
        only_sharing
            .players
            .get(ally)
            .unwrap()
            .visible
            .contains(&volcano)
    );
    assert_eq!(
        only_sharing.systems.environment.volcano_sites.unwrap()[0].discoverer,
        None
    );

    let mut expected = game.rng.gameplay.clone();
    expected.below(1).unwrap();
    game.units.get_mut(mover).unwrap().plot = destination;
    let changes = BTreeSet::from([actor]);
    refresh_visibility_for_owners(&rules, &mut game, None, &changes, &[mover]);
    let site = game.systems.environment.volcano_sites.as_ref().unwrap()[0];
    assert_eq!(site.discoverer, Some(actor));
    assert_eq!(site.name_ordinal, Some(10));
    assert_eq!(game.rng.gameplay, expected);
}

#[test]
fn pending_volcanoes_follow_hazard_edits_and_live_terrain_after_reload() {
    use crate::geography::{NaturalWonder, WonderId, WonderInstance};

    let rules = crate::rules::Ruleset::stock();
    let mut game = sight_scenario(&rules, 0);
    game.systems.environment.hazards.clear();
    game.systems.environment.volcano_sites = None;
    let [below_sea, lost_flag, flattened, wonder, ordinary] =
        [PlotId(3), PlotId(5), PlotId(7), PlotId(9), PlotId(11)];
    for plot in [below_sea, lost_flag, flattened, wonder, ordinary] {
        place_volcano(&mut game, plot);
    }
    assert_eq!(
        crate::environment::pending_volcanoes(&rules, &mut game),
        BTreeSet::from([below_sea, lost_flag, flattened, wonder, ordinary])
    );

    let hazards = &mut game.systems.environment.hazards;
    hazards.get_mut(&below_sea).unwrap().submerged = true;
    hazards.entry(lost_flag).or_default().volcano = false;
    game.board.get_mut(flattened).unwrap().terrain = Terrain::Grassland;
    game.systems.geography.wonders.insert(
        WonderId(0),
        WonderInstance {
            kind: NaturalWonder::MountEverest,
            tiles: BTreeSet::from([wonder]),
        },
    );
    let mut reloaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();

    for current in [&mut game, &mut reloaded] {
        assert_eq!(
            crate::environment::pending_volcanoes(&rules, current),
            BTreeSet::from([ordinary])
        );
        let hazards = &mut current.systems.environment.hazards;
        hazards.get_mut(&below_sea).unwrap().submerged = false;
        hazards.entry(lost_flag).or_default().volcano = true;
        assert_eq!(
            crate::environment::pending_volcanoes(&rules, current),
            BTreeSet::from([below_sea, lost_flag, ordinary])
        );
    }
}
