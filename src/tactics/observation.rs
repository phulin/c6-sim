//! Concealment and detection capabilities.
use super::*;
use crate::model::UnitKind;

#[path = "attack_discovery.rs"]
pub(super) mod attack_discovery;
pub(crate) use attack_discovery::{
    attack_availability, attack_options, attack_sight, visit_confirmed_attacks,
};
/// A concealment ability; attack-reveal duration belongs to core unit state.
pub fn concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(|u| {
        rules
            .units
            .get(u.kind)
            .is_some_and(|d| d.class == UnitClass::NavalRaider)
            || u.promotions.contains_id(PromotionId::Camouflage)
            || u.promotions.contains_id(PromotionId::TwilightVeil)
    })
}
/// These units detect stealth inside their own visible sight, beyond adjacency.
pub fn reveals_concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    concealed(rules, game, id)
        || game.units.get(id).is_some_and(|u| {
            matches!(
                rules
                    .unique_content
                    .items
                    .get(u.kind)
                    .and_then(|d| d.replaces)
                    .unwrap_or(u.kind),
                UnitKind::Scout | UnitKind::Destroyer
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::membership::TechnologyId;
    use crate::{
        content::stock_ruleset,
        hex::Board,
        player_view::PlayerView,
        setup::{GameConfig, new_game},
        visibility::refresh_visibility,
    };

    const ACTOR: PlayerId = PlayerId(0);
    const RIVAL: PlayerId = PlayerId(1);

    fn fixture() -> (Ruleset, Game) {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(8, 3, true, Plot::default());
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
            player.discovered.clear();
            player.known_plots.clear();
            player.known_cliff_edges.clear();
        }
        game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        game.players.get_mut(ACTOR).unwrap().met.insert(RIVAL);
        (rules, game)
    }

    fn place(
        game: &mut Game,
        owner: PlayerId,
        kind: UnitKind,
        plot: PlotId,
        embarked: bool,
    ) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                kind,
                plot,
                hp: 100,
                movement: crate::MovementPoints::ONE,
                attacks_remaining: 1,
                embarked,
                ..Unit::default()
            },
        )
    }

    fn capture_targets(rules: &Ruleset, game: &Game, unit: UnitId) -> Vec<UnitId> {
        PlayerView::new(rules, game)
            .unwrap()
            .civilian_capture_options(unit)
            .into_iter()
            .map(|choice| choice.target)
            .collect()
    }

    #[test]
    fn confirmed_attacks_keep_public_target_order_and_report_the_melee_defender() {
        use crate::{
            action_space::{ActionFamily, Availability},
            engine::{AttackMode, AttackTarget},
        };

        let (rules, mut game) = fixture();
        let attacker = place(&mut game, ACTOR, UnitKind::Warrior, PlotId(0), false);
        place(&mut game, RIVAL, UnitKind::Slinger, PlotId(1), false);
        let defender = place(&mut game, RIVAL, UnitKind::Warrior, PlotId(1), false);
        game.units.get_mut(defender).unwrap().hp = 77;
        place(&mut game, RIVAL, UnitKind::Warrior, PlotId(7), false);
        refresh_visibility(&rules, &mut game);

        let published = attack_options(&rules, &game, ACTOR, attacker)
            .into_iter()
            .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
            .flat_map(|family| match family.choices {
                ActionFamily::Attack(attack) => attack
                    .targets
                    .into_iter()
                    .map(move |target| (attack.mode, target)),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        let mut confirmed = Vec::new();
        let entities = game.systems.entity_knowledge.for_player(ACTOR).unwrap();
        visit_confirmed_attacks(
            &rules,
            &game,
            ACTOR,
            attacker,
            entities,
            |mode, target, defender| {
                assert_eq!(defender.owner, RIVAL);
                assert!(!defender.city);
                confirmed.push(((mode, target), defender.hp));
            },
        );
        assert_eq!(
            published,
            confirmed
                .iter()
                .map(|(target, _)| *target)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            confirmed,
            [
                ((AttackMode::Melee, AttackTarget::Plot(PlotId(1))), Some(77)),
                (
                    (AttackMode::Melee, AttackTarget::Plot(PlotId(7))),
                    Some(100)
                ),
            ]
        );
    }

    #[test]
    fn concealment_uses_the_active_catalog_and_accepts_named_kinds() {
        let (_, mut game) = fixture();
        let mut rules = Ruleset::default();
        rules.units.insert(
            UnitKind::Skirmisher,
            UnitDef {
                class: UnitClass::NavalRaider,
                ..UnitDef::default()
            },
        );
        let raider = place(&mut game, RIVAL, UnitKind::Skirmisher, PlotId(2), false);
        assert!(concealed(&rules, &game, raider));

        assert!(concealed(&rules, &game, raider));

        // Author a new, earlier key after the unit has bound its ordinal.
        let mut changed = rules.clone();
        changed.units.insert(
            UnitKind::Archer,
            rules.units.get(UnitKind::Skirmisher).unwrap().clone(),
        );
        changed.units.get_mut(UnitKind::Skirmisher).unwrap().class = UnitClass::Melee;
        assert!(!concealed(&changed, &game, raider));

        let mut detached: Game =
            serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert!(concealed(&rules, &detached, raider));
        assert!(!concealed(&Ruleset::default(), &detached, raider));
        detached
            .units
            .get_mut(raider)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Camouflage);
        assert!(concealed(&Ruleset::default(), &detached, raider));
    }

    #[test]
    fn twilight_veil_conceals_warrior_monks_beyond_adjacency_after_reload() {
        let (rules, mut game) = fixture();
        place(&mut game, ACTOR, UnitKind::Warrior, PlotId(0), false);
        let monk = place(&mut game, RIVAL, UnitKind::WarriorMonk, PlotId(2), false);
        refresh_visibility(&rules, &mut game);
        assert!(crate::visibility::unit_visible(&rules, &game, ACTOR, monk));

        game.units
            .get_mut(monk)
            .unwrap()
            .promotions
            .insert_id(PromotionId::TwilightVeil);
        let mut saved: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        refresh_visibility(&rules, &mut saved);
        assert!(!crate::visibility::unit_visible(
            &rules, &saved, ACTOR, monk
        ));

        place(&mut saved, ACTOR, UnitKind::Warrior, PlotId(1), false);
        refresh_visibility(&rules, &mut saved);
        assert!(crate::visibility::unit_visible(&rules, &saved, ACTOR, monk));
    }

    #[test]
    fn civilian_capture_uses_wrapped_positions_and_stable_unit_order() {
        let (rules, mut game) = fixture();
        let first = place(&mut game, RIVAL, UnitKind::Settler, PlotId(8), false);
        let second = place(&mut game, RIVAL, UnitKind::Settler, PlotId(7), false);
        let attacker = place(&mut game, ACTOR, UnitKind::Warrior, PlotId(0), false);
        refresh_visibility(&rules, &mut game);

        assert_eq!(capture_targets(&rules, &game, attacker), [first, second]);
        let saved: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_eq!(capture_targets(&rules, &saved, attacker), [first, second]);
    }

    #[test]
    fn civilian_capture_checks_occupants_on_the_matching_bridge_surface() {
        let (rules, game) = fixture();
        let plot = PlotId(9);
        for (attacker, embarked, other_surface) in [
            (UnitKind::Warrior, false, UnitKind::Galley),
            (UnitKind::Galley, true, UnitKind::Warrior),
        ] {
            let mut game = game.clone();
            let kind = crate::model::WonderKind::GoldenGateBridge;
            let tile = game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Coast;
            tile.wonder = Some(kind);
            game.world.wonders.insert(kind, CityId(0));
            game.world.wonder_sites.insert(
                plot,
                WonderSite {
                    city: CityId(0),
                    kind,
                    layout: WonderLayout::Bridge { axis: 0 },
                    status: crate::production::ConstructionStatus::Complete,
                    admitted_feature: None,
                },
            );

            let from = game.board.neighbors(plot)[0];
            if attacker == UnitKind::Warrior {
                game.players
                    .get_mut(ACTOR)
                    .unwrap()
                    .technologies
                    .insert(TechnologyId::Shipbuilding);
            } else {
                game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
            }
            let unit = place(&mut game, ACTOR, attacker, from, false);
            let target = place(&mut game, RIVAL, UnitKind::Builder, plot, embarked);
            let guard = place(&mut game, RIVAL, other_surface, plot, false);
            refresh_visibility(&rules, &mut game);
            assert_eq!(capture_targets(&rules, &game, unit), [target]);

            game.units.get_mut(guard).unwrap().kind = attacker.into();
            refresh_visibility(&rules, &mut game);
            assert!(capture_targets(&rules, &game, unit).is_empty());
        }
    }
}
