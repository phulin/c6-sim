//! Concealment and detection capabilities.
use super::*;

#[path = "attack_discovery.rs"]
pub(super) mod attack_discovery;
pub(crate) use attack_discovery::{
    attack_availability, attack_options, attack_options_with_entities, attack_sight,
};
/// A concealment ability; attack-reveal duration belongs to core unit state.
pub fn concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(|u| {
        rules
            .units
            .get(u.kind.as_str())
            .is_some_and(|d| d.class == UnitClass::NavalRaider)
            || u.promotions.contains("camouflage")
            || u.promotions.contains("twilight_veil")
    })
}
/// These units detect stealth inside their own visible sight, beyond adjacency.
pub fn reveals_concealed(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    concealed(rules, game, id)
        || game.units.get(id).is_some_and(|u| {
            matches!(
                rules
                    .unique_content
                    .get(u.kind.as_str())
                    .and_then(|d| d.replaces.as_deref())
                    .unwrap_or(&u.kind),
                "scout" | "destroyer"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        content::stock_ruleset,
        setup::{GameConfig, new_game},
        visibility::{self, UnitView},
    };

    const ACTOR: PlayerId = PlayerId(0);
    const RIVAL: PlayerId = PlayerId(1);

    fn fixture() -> (Ruleset, visibility::Observation) {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        game.players.get_mut(ACTOR).unwrap().met.insert(RIVAL);
        let mut o = visibility::observe_with_rules(&rules, &game, ACTOR).unwrap();
        o.width = 8;
        o.height = 3;
        o.wrap_x = true;
        o.known_tiles = (0..24)
            .map(|p| {
                (
                    PlotId(p),
                    Plot {
                        terrain: Terrain::Grassland,
                        ..Plot::default()
                    },
                )
            })
            .collect();
        o.visible = o.known_tiles.keys().copied().collect();
        o.known_cliff_edges.clear();
        o.domains = visibility::DomainViews {
            tactics: Some(Observation::default()),
            ..Default::default()
        };
        o.units = (100..132)
            .map(|id| entry(PlayerId(2), id, "builder", 23))
            .collect();
        (rules, o)
    }

    fn entry(owner: PlayerId, id: u32, kind: &str, plot: u32) -> (UnitId, UnitView) {
        (
            UnitId(id),
            UnitView::from_unit(
                &Unit {
                    owner,
                    kind: kind.into(),
                    plot: PlotId(plot),
                    hp: 100,
                    ..Unit::default()
                },
                ACTOR,
            ),
        )
    }

    fn commands(rules: &Ruleset, o: &visibility::Observation) -> Vec<Command> {
        action_options(rules, o)
            .into_iter()
            .filter_map(|family| match family.choices {
                ActionFamily::Tactics(commands) => Some(commands),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn indexed_tactical_choices_preserve_imported_unit_positions_and_order() {
        let (rules, mut o) = fixture();
        let mut actor = entry(ACTOR, 9, "warrior", 0);
        actor.1.owned.as_mut().unwrap().movement = crate::MovementPoints::ONE;
        let mut builder = entry(ACTOR, 7, "builder", 0);
        builder.1.plot = PlotId(18);
        // Both projections of this Warrior are nearby, across different edges.
        let mut across_wrap = entry(ACTOR, 6, "warrior", 7);
        across_wrap.1.plot = PlotId(1);
        let other = entry(ACTOR, 2, "warrior", 0);
        let right = entry(RIVAL, 8, "settler", 8);
        let left = entry(RIVAL, 1, "settler", 7);
        o.units.extend([
            actor,
            builder.clone(),
            across_wrap.clone(),
            right,
            other,
            builder,
            left.clone(),
            across_wrap,
            left,
        ]);
        o.domains.tactics.as_mut().unwrap().formation_limits =
            [(UnitId(9), 2), (UnitId(6), 2), (UnitId(2), 2)].into();
        let o: visibility::Observation =
            serde_json::from_slice(&serde_json::to_vec(&o).unwrap()).unwrap();
        let actual: Vec<_> = commands(&rules, &o)
            .into_iter()
            .filter_map(|command| match command {
                Command::LinkEscort {
                    military: UnitId(9),
                    civilian,
                } => Some(civilian),
                Command::FormFormation {
                    unit: UnitId(9),
                    other,
                } => Some(other),
                Command::CaptureCivilian {
                    unit: UnitId(9),
                    target,
                } => Some(target),
                _ => None,
            })
            .collect();
        assert_eq!(actual, [7, 7, 6, 2, 6, 8, 1, 1].map(UnitId));
    }

    #[test]
    fn indexed_civilian_capture_checks_occupants_on_the_matching_bridge_band() {
        let (rules, mut o) = fixture();
        let plot = PlotId(9);
        let kind = String::from("golden_gate_bridge");
        let tile = o.known_tiles.get_mut(&plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.wonder = Some(kind.clone());
        o.construction = Some(crate::query::construction::ConstructionFacts {
            wonder_sites: [(
                plot,
                WonderSite {
                    city: CityId(0),
                    kind,
                    layout: WonderLayout::Bridge { axis: 0 },
                    status: crate::production::ConstructionStatus::Complete,
                    admitted_feature: None,
                },
            )]
            .into(),
            ..Default::default()
        });
        let capture = Command::CaptureCivilian {
            unit: UnitId(9),
            target: UnitId(1),
        };
        for (attacker, embarked, other_band) in
            [("warrior", false, "galley"), ("galley", true, "warrior")]
        {
            let mut actor = entry(ACTOR, 9, attacker, plot.0);
            actor.1.owned.as_mut().unwrap().movement = crate::MovementPoints::ONE;
            let mut target = entry(RIVAL, 1, "builder", plot.0);
            target.1.embarked = embarked;
            o.units
                .extend([actor, target, entry(RIVAL, 3, other_band, plot.0)]);
            assert!(commands(&rules, &o).contains(&capture));
            o.units.last_mut().unwrap().1.kind = attacker.into();
            assert!(!commands(&rules, &o).contains(&capture));
            o.units.truncate(32);
        }
    }
}
