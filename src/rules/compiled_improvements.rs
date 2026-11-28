//! Dense improvement definitions scoped to an installed ruleset.
use super::{ImprovementDef, Ruleset, rule_keys::rule_kind};
use crate::ids::Id;
use std::sync::Arc;

rule_kind!(
    /// A plot improvement's lexical key, stored by ordinal in an installed game.
    ImprovementKind,
    ImprovementTypeId,
    ImprovementTypeNames
);

impl ImprovementTypeNames {
    pub(crate) fn new(rules: &Ruleset) -> Arc<Self> {
        Self::from_map(&rules.improvements)
    }

    pub(crate) fn matches(&self, rules: &Ruleset) -> bool {
        self.matches_map(&rules.improvements)
    }

    pub(crate) fn kind(self: &Arc<Self>, id: ImprovementTypeId) -> ImprovementKind {
        ImprovementKind(self.bound_key(id))
    }
}

impl ImprovementKind {
    pub(crate) fn unbind(&mut self) {
        self.0.unbind();
    }
}

pub(crate) fn definition<'r>(
    rules: &'r Ruleset,
    compiled: Option<&CompiledImprovements<'r>>,
    kind: &ImprovementKind,
) -> Option<&'r ImprovementDef> {
    match compiled {
        Some(catalog) => catalog.definition(kind),
        None => rules.improvements.get(kind.as_str()),
    }
}

pub(crate) struct CompiledImprovements<'r> {
    names: Arc<ImprovementTypeNames>,
    definitions: Box<[&'r ImprovementDef]>,
}

impl<'r> CompiledImprovements<'r> {
    pub(crate) fn new(rules: &'r Ruleset, installed: Option<&Arc<ImprovementTypeNames>>) -> Self {
        Self {
            names: installed
                .filter(|names| names.matches(rules))
                .map_or_else(|| ImprovementTypeNames::new(rules), Arc::clone),
            definitions: rules.improvements.values().collect(),
        }
    }

    pub(crate) fn resolve(&self, key: &str) -> Option<(ImprovementKind, &'r ImprovementDef)> {
        let id = self.names.resolve(key)?;
        Some((self.names.kind(id), self.definitions[id.index()]))
    }

    pub(crate) fn definition(&self, kind: &ImprovementKind) -> Option<&'r ImprovementDef> {
        let id = kind.0.id_for(&self.names)?;
        self.definitions.get(id.index()).copied()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (ImprovementKind, &'r ImprovementDef)> {
        self.definitions
            .iter()
            .enumerate()
            .map(|(index, &def)| (self.names.kind(ImprovementTypeId::from_index(index)), def))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MovementPoints,
        engine::{Command, Simulator, transfer_city},
        ids::{CityId, PlayerId, PlotId, UnitId},
        model::{
            Game, Improvement, PlayerKind, Plot, Terrain, Unit, VictoryConditions, VictoryKind,
        },
        setup::{GameConfig, new_game},
        visibility::refresh_visibility,
        yields::Yields,
    };

    const AUTHORED: &str = "authored_improvement";

    fn fixture() -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
        let mut rules = Ruleset::stock();
        rules.improvements.insert(
            AUTHORED.into(),
            ImprovementDef {
                name: "Authored Improvement".into(),
                yields: Yields {
                    production: 700,
                    ..Yields::ZERO
                },
                ..ImprovementDef::default()
            },
        );
        let rules = Arc::new(rules);
        let game = new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                victory_conditions: VictoryConditions::from_enabled(
                    VictoryKind::ALL
                        .into_iter()
                        .filter(|&kind| kind != VictoryKind::Domination),
                ),
                ..Default::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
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
        let plot = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|&plot| {
                let tile = sim.game.board.get(plot).unwrap();
                tile.city.is_none()
                    && tile.district.is_none()
                    && crate::geography::natural_wonder_at(&sim.game, plot).is_none()
            })
            .unwrap();
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            terrain: Terrain::Grassland,
            ..Default::default()
        };
        let builder = add_builder(&mut sim.game, actor, plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        (sim, actor, city, builder, plot)
    }

    fn add_builder(game: &mut Game, actor: PlayerId, plot: PlotId) -> UnitId {
        let builder = game.units.insert(Unit {
            kind: "builder".into(),
            owner: actor,
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            charges: 3,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().units.push(builder);
        builder
    }

    fn build(builder: UnitId, plot: PlotId, key: &str) -> Command {
        Command::ImproveTile {
            builder,
            plot,
            improvement: key.into(),
        }
    }

    fn installed(game: &Game, improvement: &Improvement, key: &str, pillaged: bool) {
        let names = game.systems.improvement_types.as_ref().unwrap();
        assert_eq!(
            improvement.kind.0.bound_id(names),
            Some(names.resolve(key).unwrap())
        );
        assert_eq!(improvement.pillaged, pillaged);
        assert_eq!(serde_json::to_value(improvement).unwrap()["kind"], key);
    }

    fn installed_board(sim: &Simulator, plot: PlotId, key: &str, pillaged: bool) {
        let improvement = sim
            .game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        installed(&sim.game, improvement, key, pillaged);
    }

    #[test]
    fn capture_and_rebuild_keep_the_previous_owners_fogged_improvement() {
        let (mut sim, actor, city, builder, plot) = fixture();
        sim.execute(actor, build(builder, plot, "farm")).unwrap();
        installed_board(&sim, plot, "farm", false);
        let captor = sim
            .game
            .players
            .iter()
            .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
            .unwrap()
            .0;
        transfer_city(&sim.rules, &mut sim.game, city, captor).unwrap();
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(captor));
        installed_board(&sim, plot, "farm", false);
        let far = (0..u32::try_from(sim.game.board.plots.len()).unwrap())
            .map(PlotId)
            .find(|&site| {
                sim.game
                    .board
                    .distance(plot, site)
                    .is_some_and(|distance| distance > 5)
            })
            .unwrap();
        for &id in &sim.game.players.get(actor).unwrap().units {
            sim.game.units.get_mut(id).unwrap().plot = far;
        }
        sim.game.active_player = captor;
        let builder = add_builder(&mut sim.game, captor, plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        let remove = Command::RemoveImprovement { builder };
        let rebuild = build(builder, plot, AUTHORED);
        {
            let mut session = sim.decision_session();
            assert!(
                session
                    .player_view()
                    .unwrap()
                    .worker_options(builder)
                    .contains(&remove)
            );
            session.execute(captor, remove).unwrap();
        }
        sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ONE;
        sim.execute(captor, rebuild).unwrap();
        installed_board(&sim, plot, AUTHORED, false);
        sim.game.active_player = actor;
        let previous_owner = sim.player_view().unwrap();
        assert!(!previous_owner.is_visible(plot));
        let remembered = previous_owner
            .known_plot(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        installed(&sim.game, remembered, "farm", false);
    }
}
