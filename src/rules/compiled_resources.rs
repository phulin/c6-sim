//! Dense resource identities shared by plot deposits and player balances.
use super::{ResourceDef, Ruleset, rule_keys::rule_kind};
use crate::ids::Id;
use std::sync::Arc;

rule_kind!(
    /// A plot deposit's ruleset key, stored by ordinal in an installed catalog.
    ResourceKind,
    ResourceTypeId,
    ResourceTypeNames
);

impl ResourceTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.resources)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.resources)
    }

    pub(crate) fn kind(self: &Arc<Self>, id: ResourceTypeId) -> ResourceKind {
        ResourceKind(self.bound_key(id))
    }
}

pub(crate) struct CompiledResources<'r> {
    rules: &'r Ruleset,
    pub(super) names: Arc<ResourceTypeNames>,
    definitions: Option<Box<[&'r ResourceDef]>>,
}

impl<'r> CompiledResources<'r> {
    pub(super) fn new(rules: &'r Ruleset, names: Arc<ResourceTypeNames>) -> Self {
        Self {
            rules,
            definitions: names
                .matches(rules)
                .then(|| rules.resources.values().collect()),
            names,
        }
    }

    pub(crate) fn definition(&self, kind: &ResourceKind) -> Option<&'r ResourceDef> {
        let Some(definitions) = &self.definitions else {
            return self.rules.resources.get(kind.as_str());
        };
        let id = kind.0.id_for(&self.names)?;
        definitions.get(id.index()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Simulator,
        model::Game,
        resources::ResourceBalances,
        rules::ResourceClass,
        setup::{GameConfig, StartPosition, new_game},
        visibility::refresh_visibility,
    };

    #[test]
    fn resource_ordinals_resolve_by_name_across_catalogs() {
        let mut source_rules = Ruleset::default();
        for key in ["shared", "zinc"] {
            source_rules
                .resources
                .insert(key.into(), ResourceDef::default());
        }
        let source = ResourceTypeNames::new(&source_rules);
        let mut shared = source.kind(source.resolve("shared").unwrap());
        let mut zinc = source.kind(source.resolve("zinc").unwrap());

        let mut target_rules = Ruleset::default();
        for (key, class) in [
            ("aluminum", ResourceClass::Strategic),
            ("shared", ResourceClass::Luxury),
        ] {
            target_rules.resources.insert(
                key.into(),
                ResourceDef {
                    class,
                    ..ResourceDef::default()
                },
            );
        }
        let target = ResourceTypeNames::new(&target_rules);
        let aluminum = target.kind(target.resolve("aluminum").unwrap());
        assert_ne!(shared, aluminum);
        assert_eq!(shared.0.bound_id(&source), aluminum.0.bound_id(&target));

        for names in [&source, &target] {
            let compiled = CompiledResources::new(&target_rules, Arc::clone(names));
            assert_eq!(
                compiled.definition(&shared).unwrap().class,
                ResourceClass::Luxury
            );
            assert_eq!(
                compiled.definition(&aluminum).unwrap().class,
                ResourceClass::Strategic
            );
            assert!(compiled.definition(&zinc).is_none());
        }

        let mut balances = ResourceBalances::default();
        balances.insert("shared".into(), 5);
        balances.bind(&target);
        shared.bind(&target);
        zinc.bind(&target);
        assert_eq!(
            balances.get_installed(&target, shared.0.bound_id(&target).unwrap()),
            Some(&5)
        );
        assert!(zinc.0.bound_id(&target).is_none());
        assert_eq!(serde_json::to_string(&shared).unwrap(), r#""shared""#);
        let authored: ResourceKind = serde_json::from_str(r#""shared""#).unwrap();
        assert_eq!(authored, shared);
        assert!(authored.0.bound_id(&target).is_none());
    }

    #[test]
    fn live_and_remembered_resources_keep_names_across_setup_and_restore() {
        let mut rules = Ruleset::stock();
        let key = "authored_ore";
        let def = rules.resources["iron"].clone();
        let reveal = def.reveal_technology.clone().unwrap();
        rules.resources.insert(key.into(), def);
        let rules = Arc::new(rules);
        let config = GameConfig {
            seed: 42,
            start_position: StartPosition::Legendary,
            ..GameConfig::default()
        };
        let mut game = new_game(&rules, config.clone()).unwrap();
        let rerun = new_game(&rules, config).unwrap();
        assert_eq!(game.board.plots, rerun.board.plots);
        assert_eq!(game.rng.map.state, rerun.rng.map.state);
        let actor = game.active_player;
        let player = game.players.get(actor).unwrap();
        let names = player.resources.names().unwrap();
        let deposits: Vec<_> = game
            .board
            .plots
            .iter()
            .filter_map(|plot| plot.resource.as_ref())
            .collect();
        assert!(!deposits.is_empty());
        assert!(
            deposits
                .iter()
                .all(|resource| resource.0.bound_id(names).is_some())
        );

        let plot = game.units.get(*player.units.first().unwrap()).unwrap().plot;
        game.board.get_mut(plot).unwrap().resource = Some(key.into());
        let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        refresh_visibility(&rules, &mut sim.game);
        let player = sim.game.players.get(actor).unwrap();
        assert!(player.visible.contains(&plot));
        assert!(player.known_plots[&plot].resource.is_none());
        assert_eq!(
            sim.game.board.get(plot).unwrap().resource.as_deref(),
            Some(key)
        );

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(reveal);
        refresh_visibility(&rules, &mut sim.game);
        let player = sim.game.players.get(actor).unwrap();
        let names = player.resources.names().unwrap();
        let actual = sim.game.board.get(plot).unwrap().resource.as_ref().unwrap();
        let known = player.known_plots[&plot].resource.as_ref().unwrap();
        assert_eq!(actual.0.bound_id(names), known.0.bound_id(names));
        assert!(actual.0.bound_id(names).is_some());
        assert_eq!(
            serde_json::to_value(&player.known_plots[&plot]).unwrap()["resource"],
            key
        );

        let game_json = serde_json::to_string(&sim.game).unwrap();
        let unbound: Game = serde_json::from_str(&game_json).unwrap();
        assert!(
            unbound
                .players
                .get(actor)
                .unwrap()
                .resources
                .names()
                .is_none()
        );
        assert_eq!(serde_json::to_string(&unbound).unwrap(), game_json);
        let snapshot = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        let player = restored.game.players.get(actor).unwrap();
        let names = player.resources.names().unwrap();
        assert!(
            player.known_plots[&plot]
                .resource
                .as_ref()
                .unwrap()
                .0
                .bound_id(names)
                .is_some()
        );

        // Direct fixture edits retain string semantics during an ordinary decision session.
        restored.game.board.get_mut(plot).unwrap().resource = Some(key.into());
        let _ = restored.decision_session();
        let player = restored.game.players.get(actor).unwrap();
        let authored = restored
            .game
            .board
            .get(plot)
            .unwrap()
            .resource
            .as_ref()
            .unwrap();
        assert!(
            authored
                .0
                .bound_id(player.resources.names().unwrap())
                .is_none()
        );
        assert_eq!(player.known_plots[&plot].resource.as_ref(), Some(authored));
    }
}
