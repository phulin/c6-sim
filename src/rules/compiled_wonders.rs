//! Dense world wonder identities scoped to one installed ruleset.
use super::{
    Ruleset, WonderDef,
    compiled_construction::{CompiledConstruction, Prerequisites},
    rule_keys::rule_kind,
};
use crate::{ids::Id, model::Era, setup::start_era::wonder_era};
use std::{borrow::Borrow, sync::Arc};

rule_kind!(
    /// The ruleset key shared by world wonder orders, sites, plots, and ownership.
    WonderKind,
    WonderTypeId,
    WonderTypeNames
);

impl WonderTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.wonders)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.wonders)
    }

    fn kind(self: &Arc<Self>, id: WonderTypeId) -> WonderKind {
        WonderKind(self.bound_key(id))
    }
}

impl WonderKind {
    pub(crate) fn is_bound_to(&self, names: &Arc<WonderTypeNames>) -> bool {
        self.0.bound_id(names).is_some()
    }

    pub(crate) fn unbind(&mut self) {
        self.0.unbind();
    }
}

impl PartialEq<str> for WonderKind {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl Borrow<str> for WonderKind {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

pub(crate) struct CompiledWonders<'r> {
    names: Arc<WonderTypeNames>,
    entries: Vec<WonderType<'r>>,
}

pub(super) struct WonderType<'r> {
    pub(super) definition: &'r WonderDef,
    pub(super) requirements: Prerequisites<'r>,
    pub(super) era: Era,
}

impl<'r> CompiledWonders<'r> {
    pub(super) fn new(
        rules: &'r Ruleset,
        names: Option<&Arc<WonderTypeNames>>,
        construction: &CompiledConstruction<'r>,
    ) -> Self {
        Self {
            names: names
                .filter(|names| names.matches(rules))
                .map_or_else(|| WonderTypeNames::new(rules), Arc::clone),
            entries: rules
                .wonders
                .values()
                .map(|definition| WonderType {
                    definition,
                    requirements: construction.compile(&definition.requirements),
                    era: wonder_era(rules, definition),
                })
                .collect(),
        }
    }

    pub(super) fn entry_for(&self, kind: &WonderKind) -> Option<&WonderType<'r>> {
        let id = kind.0.id_for(&self.names)?;
        self.entries.get(id.index())
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (WonderKind, &WonderType<'r>)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, wonder)| (self.names.kind(WonderTypeId::from_index(index)), wonder))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        action_space::{ActionFamily, Availability},
        engine::{Command, Simulator, complete_city_production, transfer_city},
        ids::CityId,
        model::{Game, PlayerKind, Plot, Production, WonderLayout},
        production::{self, ConstructionStatus, QueueEdit},
        research::membership::Domains,
        resources::ResourceTypeNames,
        rules::rule_keys::RuleKey,
        setup::{GameConfig, new_game},
    };
    use std::collections::BTreeMap;

    #[test]
    fn wonder_ordinals_are_checked_against_the_installed_names() {
        let mut source = Ruleset::default();
        for key in ["shared", "source_only"] {
            source.wonders.insert(key.into(), WonderDef::default());
        }
        let mut target = Ruleset::default();
        for (key, cost) in [("authored", 20), ("shared", 40)] {
            target.wonders.insert(
                key.into(),
                WonderDef {
                    cost,
                    ..WonderDef::default()
                },
            );
        }
        let source_names = WonderTypeNames::new(&source);
        let target_names = WonderTypeNames::new(&target);
        let construction = CompiledConstruction::new(
            &target,
            Domains::new(&target),
            ResourceTypeNames::new(&target),
        );
        let mut shared = source_names.kind(WonderTypeId(0));
        let mut removed = source_names.kind(WonderTypeId(1));
        let compiled = CompiledWonders::new(&target, Some(&source_names), &construction);
        assert_eq!(compiled.entry_for(&shared).unwrap().definition.cost, 40);
        assert!(compiled.entry_for(&removed).is_none());

        shared.bind(&target_names);
        removed.bind(&target_names);
        assert_eq!(shared.0.bound_id(&target_names), Some(WonderTypeId(1)));
        assert!(matches!(removed.0, RuleKey::Named(_)));
        assert_eq!(removed, "source_only");

        let installed = CompiledWonders::new(&target, Some(&target_names), &construction);
        for (index, (kind, wonder)) in installed.iter().enumerate() {
            assert_eq!(kind.0.bound_id(&target_names), Some(WonderTypeId(index)));
            assert!(std::ptr::eq(
                installed.entry_for(&kind).unwrap().definition,
                wonder.definition,
            ));
        }

        let world_wonders = BTreeMap::from([
            (shared, CityId(4)),
            (target_names.kind(WonderTypeId(0)), CityId(5)),
            (removed, CityId(6)),
        ]);
        let json = serde_json::to_string(&world_wonders).unwrap();
        assert_eq!(json, r#"{"authored":5,"shared":4,"source_only":6}"#);
        let decoded: BTreeMap<WonderKind, CityId> = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, world_wonders);
        assert_eq!(decoded.get("shared"), Some(&CityId(4)));
        assert!(
            decoded
                .keys()
                .all(|kind| matches!(kind.0, RuleKey::Named(_)))
        );
    }

    #[test]
    fn wonder_commands_bind_orders_and_live_and_remembered_sites() {
        let key = "authored_world_wonder";
        let mut rules = Ruleset::stock();
        rules.wonders.insert(
            key.into(),
            WonderDef {
                name: "Authored World Wonder".into(),
                cost: 500,
                ..WonderDef::default()
            },
        );
        let rules = Arc::new(rules);
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        let actor = sim.game.active_player;
        let founding = sim
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| Command::FoundCity {
                settler: option.settler,
                name: option.suggested_name,
            })
            .unwrap();
        sim.execute(actor, founding).unwrap();
        let command = {
            let session = sim.decision_session();
            session
                .player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .families
                .into_iter()
                .filter(|family| family.availability == Availability::Known)
                .filter_map(|family| match family.choices {
                    ActionFamily::Base(commands) => Some(commands),
                    _ => None,
                })
                .flatten()
                .find(|command| {
                    matches!(command, Command::SetProduction {
                        production: Production::Wonder { kind, layout: WonderLayout::SinglePlot, .. },
                        ..
                    } if kind == key)
                })
                .expect("the installed wonder is advertised on a visible owned plot")
        };
        assert!(matches!(&command, Command::SetProduction {
            production: Production::Wonder { kind, .. }, ..
        } if matches!(kind.0, RuleKey::Bound { .. })));

        let wire = serde_json::to_string(&command).unwrap();
        let command = serde_json::from_str::<Command>(&wire).unwrap();
        let Command::SetProduction {
            city,
            production: order @ Production::Wonder { plot, .. },
        } = command.clone()
        else {
            panic!("expected a Wonder order");
        };
        assert!(
            matches!(&order, Production::Wonder { kind, .. } if matches!(kind.0, RuleKey::Named(_)))
        );

        let check = |game: &Game, active: bool| {
            let names = game.systems.wonder_types.as_ref().unwrap();
            let installed = names.resolve(key).unwrap();
            let site = &game.world.wonder_sites[&plot];
            assert_eq!(site.kind.0.bound_id(names), Some(installed));
            assert_eq!(site.status, ConstructionStatus::Placed);
            let city = game.cities.get(city).unwrap();
            let current = if active {
                city.production.as_ref().unwrap()
            } else {
                city.production_bank.queue.first().unwrap()
            };
            for item in [
                current,
                &city.production_bank.investment(&order).unwrap().item,
            ] {
                let Production::Wonder { kind, .. } = item else {
                    panic!("expected the reserved Wonder order");
                };
                assert_eq!(item, &order);
                assert_eq!(kind.0.bound_id(names), Some(installed));
            }
        };

        sim.decision_session().execute(actor, command).unwrap();
        check(&sim.game, true);
        production::add(&rules, &mut sim.game, city, 123).unwrap();
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit("scout".into()),
            },
        )
        .unwrap();
        sim.decision_session()
            .execute(
                actor,
                Command::EditProductionQueue {
                    city,
                    edit: QueueEdit::Append {
                        item: order.clone(),
                    },
                },
            )
            .unwrap();
        check(&sim.game, false);

        let json = sim.snapshot_json().unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(&json).unwrap();
        let named: Game = serde_json::from_value(snapshot["game"].clone()).unwrap();
        assert!(matches!(
            named.world.wonder_sites[&plot].kind.0,
            RuleKey::Named(_)
        ));
        let mut reloaded = Simulator::from_snapshot_json(rules, &json).unwrap();
        assert_eq!(reloaded.snapshot_json().unwrap(), json);
        check(&reloaded.game, false);
        reloaded
            .decision_session()
            .execute(
                actor,
                Command::EditProductionQueue {
                    city,
                    edit: QueueEdit::SwapActive { index: 0 },
                },
            )
            .unwrap();
        check(&reloaded.game, true);
        assert_eq!(production::progress(&reloaded.game, city), 123);

        production::add(&reloaded.rules, &mut reloaded.game, city, 377).unwrap();
        assert!(complete_city_production(
            &reloaded.rules,
            &mut reloaded.game,
            city,
            &mut Vec::new(),
        ));
        let names = reloaded.game.systems.wonder_types.as_ref().unwrap();
        let (completed, owner) = reloaded.game.world.wonders.get_key_value(key).unwrap();
        assert_eq!(*owner, city);
        assert_eq!(completed.0.bound_id(names), names.resolve(key));
        let site = &reloaded.game.world.wonder_sites[&plot];
        assert_eq!(site.kind.0.bound_id(names), completed.0.bound_id(names));
        assert_eq!(site.status, ConstructionStatus::Complete);
        assert_eq!(
            crate::query::can_produce(&reloaded.rules, &reloaded.game, city, &order).unwrap_err(),
            "wonder already completed",
        );

        let check_plot = |tile: &Plot, names: &Arc<WonderTypeNames>| {
            assert_eq!(
                tile.wonder.as_ref().unwrap().0.bound_id(names),
                names.resolve(key)
            );
        };
        check_plot(reloaded.game.board.get(plot).unwrap(), names);

        crate::visibility::refresh_visibility(&reloaded.rules, &mut reloaded.game);
        let remembered = |game: &Game| game.players.get(actor).unwrap().known_plots.clone();
        let remembered_plots = remembered(&reloaded.game);
        check_plot(
            &remembered_plots[&plot],
            reloaded.game.systems.wonder_types.as_ref().unwrap(),
        );
        let _ = reloaded.decision_session();
        assert!(std::ptr::eq(
            &*remembered_plots,
            &*remembered(&reloaded.game)
        ));

        let json = reloaded.snapshot_json().unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(&json).unwrap();
        let named: Game = serde_json::from_value(snapshot["game"].clone()).unwrap();
        for tile in [named.board.get(plot).unwrap(), &remembered(&named)[&plot]] {
            assert!(matches!(tile.wonder.as_ref().unwrap().0, RuleKey::Named(_)));
        }
        let mut restored =
            Simulator::from_snapshot_json(Arc::clone(&reloaded.rules), &json).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), json);
        let names = Arc::clone(restored.game.systems.wonder_types.as_ref().unwrap());
        check_plot(restored.game.board.get(plot).unwrap(), &names);
        check_plot(&remembered(&restored.game)[&plot], &names);

        let recipient = restored
            .game
            .players
            .iter()
            .find(|&(id, player)| id != actor && player.kind == PlayerKind::Major)
            .unwrap()
            .0;
        transfer_city(&restored.rules, &mut restored.game, city, recipient).unwrap();
        let tile = restored.game.board.get(plot).unwrap();
        assert_eq!(tile.owner, Some(recipient));
        check_plot(tile, &names);
        assert_eq!(
            restored
                .game
                .world
                .wonders
                .get(tile.wonder.as_ref().unwrap()),
            Some(&city)
        );
    }
}
