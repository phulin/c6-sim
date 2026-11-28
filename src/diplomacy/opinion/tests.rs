use crate::model::UnitKind;
use super::*;
use crate::model::ImprovementKind;
use crate::research::{membership::CivicId, membership::TechnologyId};
use crate::{
    MovementPoints, culture,
    diplomacy::{
        AgendaVisibility, Alliance, AllianceKind, DiplomaticMission, directed_key, on_players_met,
    },
    geography::{NaturalWonder, WonderId, WonderInstance},
    hex::Hex,
    ids::{DistrictId, PlotId},
    model::{City, Diplomacy, Feature, Improvement, Player, Plot, Unit},
    player_view::PlayerView,
    rules::Ruleset,
    setup::{DifficultySettings, GameConfig, GameDifficulty, GameSpeed, new_game},
};

const OWNER: PlayerId = PlayerId(0);
const SUBJECT: PlayerId = PlayerId(1);

fn fixture(agenda: HiddenAgenda) -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            game_speed: GameSpeed::Marathon,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.met.clear();
    }
    let state = &mut game.systems.diplomacy;
    state.agenda_observations = AgendaObservations::default();
    state.hidden_agendas.clear();
    state
        .hidden_agendas
        .entry(OWNER)
        .or_default()
        .push(agenda, AgendaVisibility::Open);
    state
        .hidden_agendas
        .entry(SUBJECT)
        .or_default()
        .push(agenda, AgendaVisibility::Open);
    (rules, game)
}

fn meet(rules: &Ruleset, game: &mut Game, owner: PlayerId, subject: PlayerId) {
    assert!(game.players.get_mut(owner).unwrap().met.insert(subject));
    on_players_met(rules, game, owner, subject);
}

fn add_city(game: &mut Game, owner: PlayerId, population: u32) {
    game.cities.insert(City {
        owner,
        population,
        ..City::default()
    });
}

fn agenda_modifier(game: &Game, owner: PlayerId, subject: PlayerId) -> Option<i8> {
    contributions_with_visibility(game, owner, subject)
        .find(|(source, _, _)| matches!(source, OpinionSource::HiddenAgenda(_)))
        .map(|(_, modifier, _)| modifier)
}

#[test]
fn populous_uses_asymmetric_q8_ratios_and_a_three_person_minimum() {
    for (owner, subject, expected) in [
        (1, 3, 0),
        (3, 1, 0),
        (1, 4, 6),
        (4, 1, -6),
        (256, 280, 0),
        (256, 281, 6),
        (281, 256, 0),
        (282, 256, -6),
    ] {
        assert_eq!(populous(owner, subject), expected, "{owner} vs {subject}");
    }
}

#[test]
fn only_the_direction_with_known_contact_matures_after_thirty_unscaled_turns() {
    let (rules, mut game) = fixture(HiddenAgenda::Populous);
    add_city(&mut game, OWNER, 2);
    add_city(&mut game, SUBJECT, 2);
    add_city(&mut game, SUBJECT, 3);
    game.turn = 12;
    meet(&rules, &mut game, OWNER, SUBJECT);
    game.turn = 21;
    meet(&rules, &mut game, SUBJECT, OWNER);
    game.turn = 41;
    on_activation(&mut game, OWNER);
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), None);
    game.turn = 42;
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), None);
    on_activation(&mut game, OWNER);
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), Some(6));
    assert_eq!(agenda_modifier(&game, SUBJECT, OWNER), None);

    let mut checkpoint: Game =
        serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    validate(&checkpoint).unwrap();
    checkpoint.turn = 51;
    on_activation(&mut checkpoint, SUBJECT);
    assert_eq!(agenda_modifier(&checkpoint, SUBJECT, OWNER), Some(-6));
    on_players_met(&rules, &mut checkpoint, OWNER, SUBJECT);
    assert_eq!(agenda_modifier(&checkpoint, OWNER, SUBJECT), Some(6));
    let mut changed = checkpoint.clone();
    add_city(&mut changed, OWNER, 2);
    assert_eq!(agenda_modifier(&changed, OWNER, SUBJECT), None);
    assert_eq!(agenda_modifier(&changed, SUBJECT, OWNER), None);

    let mut legacy = serde_json::to_value(&checkpoint).unwrap();
    legacy["systems"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("agenda_observations");
    let legacy: Game = serde_json::from_value(legacy).unwrap();
    assert!(legacy.players.get(OWNER).unwrap().met.contains(&SUBJECT));
    assert_eq!(agenda_modifier(&legacy, OWNER, SUBJECT), None);
}

#[test]
fn exploitative_uses_all_city_territory_and_counts_pillaged_improvements() {
    let (_, mut game) = fixture(HiddenAgenda::Exploitative);
    game.systems.geography.wonders.clear();
    for tile in &mut game.board.plots[..27] {
        *tile = Default::default();
    }
    game.cities.insert(City {
        owner: SUBJECT,
        territory: (0..14).map(PlotId).collect(),
        ..City::default()
    });
    game.cities.insert(City {
        owner: SUBJECT,
        territory: (14..27).map(PlotId).collect(),
        ..City::default()
    });
    // Count water, wonders and pillaged improvements. Exclude Districts, Mountains and Natural Wonders.
    game.board.plots[0].terrain = Terrain::Coast;
    game.board.plots[1].wonder = Some(crate::model::WonderKind::Pyramids);
    game.board.plots[2].district = Some(DistrictId(0));
    game.board.plots[3].terrain = Terrain::Mountain;
    game.systems.geography.wonders.insert(
        WonderId(0),
        WonderInstance {
            kind: NaturalWonder::CraterLake,
            tiles: [PlotId(4)].into(),
        },
    );
    for plot in [
        0, 1, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
    ] {
        game.board.plots[plot].improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: plot == 0,
        });
    }
    assert_eq!(improvement_percent(&game, SUBJECT), 75);
    game.board.plots[21].improvement = game.board.plots[0].improvement.clone();
    assert_eq!(improvement_percent(&game, SUBJECT), 78);
    assert_eq!(improvement_percent(&game, OWNER), 0);
}

#[test]
fn exploitative_requires_a_raw_score_of_fifteen_and_clamps_to_ten() {
    for (percent, removals, national_parks, expected) in [
        (34, 0, 0, 0),
        (34, 4, 1, -10),
        (34, 5, 1, 0),
        (35, 4, 1, 0),
        (75, 6, 0, 0),
        (76, 5, 0, 0),
        (76, 6, 0, 10),
        (76, 15, 1, 0),
        (76, 16, 1, 10),
        (75, 0, 2, -10),
        (76, u64::MAX, 0, 10),
        (76, 0, u64::MAX, -10),
    ] {
        let history = ExploitativeHistory {
            removals,
            national_parks,
        };
        assert_eq!(exploitative(percent, Some(&history)), expected);
    }
}

#[test]
fn feature_changes_use_the_plot_owner_and_observers_who_had_met_at_the_time() {
    let (rules, mut game) = fixture(HiddenAgenda::Exploitative);
    let later_observer = game.players.insert(Player {
        alive: true,
        ..Player::default()
    });
    game.systems
        .diplomacy
        .hidden_agendas
        .entry(later_observer)
        .or_default()
        .push(HiddenAgenda::Exploitative, AgendaVisibility::Open);
    let plot = PlotId(0);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(SUBJECT);
    tile.feature = None;
    crate::vegetation::set_feature(&mut game, plot, Some(Feature::Woods));
    meet(&rules, &mut game, OWNER, SUBJECT);
    crate::vegetation::set_feature(&mut game, plot, Some(Feature::Woods));
    crate::vegetation::set_feature(&mut game, plot, Some(Feature::Rainforest));
    meet(&rules, &mut game, later_observer, SUBJECT);
    crate::vegetation::set_feature(&mut game, plot, None);
    crate::vegetation::set_feature(&mut game, plot, Some(Feature::Woods));
    game.board.get_mut(plot).unwrap().owner = None;
    crate::vegetation::set_feature(&mut game, plot, None);
    on_national_park(&mut game, SUBJECT);

    let state = &game.systems.diplomacy.agenda_observations;
    for (observer, removals) in [(OWNER, 3), (later_observer, 2)] {
        assert_eq!(
            state.exploitative_history(observer, SUBJECT),
            Some(&ExploitativeHistory {
                removals,
                national_parks: 1,
            })
        );
    }
    assert!(state.exploitative_history(SUBJECT, SUBJECT).is_none());
    let resumed: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    validate(&resumed).unwrap();
    assert_eq!(resumed.systems.diplomacy.agenda_observations, *state);
}

#[test]
fn only_a_successful_park_designation_changes_exploitative_opinion() {
    let (rules, mut game) = fixture(HiddenAgenda::Exploitative);
    meet(&rules, &mut game, OWNER, SUBJECT);
    game.turn += AGENDA_DELAY;
    on_activation(&mut game, OWNER);
    let hex = Hex { q: 5, r: 5 };
    let plots = [hex, hex.neighbor(0), hex.neighbor(1), hex.neighbor(5)]
        .map(|hex| game.board.id_at(hex).unwrap());
    for plot in plots {
        *game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(SUBJECT),
            terrain: Terrain::Mountain,
            ..Plot::default()
        };
    }
    let city = crate::lifecycle::insert_city(
        &mut game,
        City {
            owner: SUBJECT,
            population: 1,
            territory: plots.into(),
            ..City::default()
        },
    );
    let unit = crate::lifecycle::insert_unit(
        &mut game,
        Unit {
            owner: SUBJECT,
            plot: plots[0],
            kind: UnitKind::Naturalist,
            hp: 100,
            charges: 1,
            movement: MovementPoints::from_whole(1),
            ..Unit::default()
        },
    );
    let command = culture::Command::FoundPark { unit, city, plots };
    assert!(culture::validate(&rules, &game, SUBJECT, &command).is_err());
    culture::apply(&rules, &mut game, SUBJECT, command.clone());
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), None);

    game.players
        .get_mut(SUBJECT)
        .unwrap()
        .civics
        .insert(CivicId::Conservation);
    assert_eq!(
        culture::apply(&rules, &mut game, SUBJECT, command),
        ["culture action completed"]
    );
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), None);
    game.turn += 1;
    on_activation(&mut game, SUBJECT);
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), None);
    on_activation(&mut game, OWNER);
    assert_eq!(agenda_modifier(&game, OWNER, SUBJECT), Some(-10));

    let mut resumed: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    validate(&resumed).unwrap();
    let changed_plot = PlotId(27);
    let tile = resumed.board.get_mut(changed_plot).unwrap();
    tile.owner = Some(SUBJECT);
    tile.feature = None;
    for feature in [
        Some(Feature::Woods),
        None,
        Some(Feature::Woods),
        None,
        Some(Feature::Woods),
    ] {
        crate::vegetation::set_feature(&mut resumed, changed_plot, feature);
    }
    assert_eq!(agenda_modifier(&resumed, OWNER, SUBJECT), Some(-10));
    resumed.turn += 1;
    on_activation(&mut resumed, OWNER);
    assert_eq!(agenda_modifier(&resumed, OWNER, SUBJECT), None);
}

#[test]
fn opinion_shows_incoming_scores_and_discloses_reasons_and_identities_separately() {
    let (rules, mut game) = fixture(HiddenAgenda::Populous);
    game.world.difficulty = Some(DifficultySettings {
        human_player: SUBJECT,
        level: GameDifficulty::Deity,
    });
    add_city(&mut game, OWNER, 2);
    add_city(&mut game, SUBJECT, 5);
    meet(&rules, &mut game, OWNER, SUBJECT);
    game.turn += AGENDA_DELAY;
    on_activation(&mut game, OWNER);

    game.active_player = SUBJECT;
    let view = PlayerView::new(&rules, &game).unwrap();
    assert_eq!(view.diplomatic_opinion(OWNER), None);
    assert_eq!(view.diplomatic_opinion(SUBJECT), None);
    meet(&rules, &mut game, SUBJECT, OWNER);

    for (from, to) in [(OWNER, SUBJECT), (SUBJECT, OWNER)] {
        game.systems.diplomacy.missions.insert(
            directed_key(from, to),
            DiplomaticMission {
                from,
                to,
                embassy: false,
            },
        );
        let view = PlayerView::new(&rules, &game).unwrap();
        let modifiers = view.diplomatic_opinion(OWNER).unwrap();
        assert_eq!(modifiers.len(), 2);
        assert!(modifiers[1].modifier < 0);
        if from == OWNER {
            assert_eq!(modifiers[1].source, None);
            assert_eq!(modifiers[1].reason, "Unknown Reason");
        } else {
            assert_eq!(modifiers[1].source, Some(OpinionSource::FirstImpression));
            assert_eq!(modifiers[1].reason, "First impressions of you");
        }
        assert_eq!(
            modifiers[0],
            OpinionContribution {
                modifier: 6,
                source: None,
                reason: if from == OWNER {
                    "Unknown Reason"
                } else {
                    "They are pleased to see a civilization with high population"
                },
            }
        );
        assert!(view.diplomatic_agendas(OWNER).unwrap().hidden.is_empty());
    }

    game.players
        .get_mut(SUBJECT)
        .unwrap()
        .technologies
        .insert(TechnologyId::Printing);
    let view = PlayerView::new(&rules, &game).unwrap();
    assert_eq!(
        view.diplomatic_opinion(OWNER).unwrap()[0].source,
        Some(OpinionSource::HiddenAgenda(HiddenAgenda::Populous))
    );

    let outsider = game.players.insert(Player {
        alive: true,
        met: [OWNER, SUBJECT].into(),
        ..Player::default()
    });
    game.active_player = outsider;
    let view = PlayerView::new(&rules, &game).unwrap();
    assert!(view.diplomatic_opinion(OWNER).unwrap().is_empty());
    assert!(view.diplomatic_opinion(SUBJECT).unwrap().is_empty());
}

#[test]
fn both_agendas_contribute_and_their_sources_require_separate_access_levels() {
    let (rules, mut game) = fixture(HiddenAgenda::Populous);
    game.systems
        .diplomacy
        .hidden_agendas
        .get_mut(&OWNER)
        .unwrap()
        .push(HiddenAgenda::Exploitative, AgendaVisibility::Secret);
    add_city(&mut game, OWNER, 2);
    add_city(&mut game, SUBJECT, 5);
    meet(&rules, &mut game, OWNER, SUBJECT);
    meet(&rules, &mut game, SUBJECT, OWNER);
    on_national_park(&mut game, SUBJECT);
    game.turn += AGENDA_DELAY;
    on_activation(&mut game, OWNER);

    game.active_player = SUBJECT;
    game.players
        .get_mut(SUBJECT)
        .unwrap()
        .technologies
        .insert(TechnologyId::Printing);
    game.systems.diplomacy.missions.insert(
        directed_key(SUBJECT, OWNER),
        DiplomaticMission {
            from: SUBJECT,
            to: OWNER,
            embassy: false,
        },
    );
    let open = PlayerView::new(&rules, &game)
        .unwrap()
        .diplomatic_opinion(OWNER)
        .unwrap();
    assert_eq!(
        open[0].source,
        Some(OpinionSource::HiddenAgenda(HiddenAgenda::Populous))
    );
    let exploitative = open.last().unwrap();
    assert_eq!(exploitative.modifier, -10);
    assert_eq!(exploitative.source, None);

    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(OWNER, SUBJECT),
        Alliance {
            a: OWNER,
            b: SUBJECT,
            kind: AllianceKind::Research,
            experience: 0,
            until: game.turn + 30,
            boost_elapsed: 0,
        },
    );
    let secret = PlayerView::new(&rules, &game)
        .unwrap()
        .diplomatic_opinion(OWNER)
        .unwrap();
    assert_eq!(secret.len(), open.len());
    assert_eq!(
        secret.last().unwrap().source,
        Some(OpinionSource::HiddenAgenda(HiddenAgenda::Exploitative))
    );
}
