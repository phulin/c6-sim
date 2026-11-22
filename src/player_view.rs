//! Read-only knowledge borrowed at the active player's decision boundary.
use crate::{
    MovementPoints,
    action_space::{ActionSpace, Availability, FoundCityOptions, NameConstraint, from_observation},
    engine::{Command, Error, Obligation, observed_obligations},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Game, Phase, Player, PlayerKind, Plot, Production, Unit},
    query::construction::player::ConstructionView,
    query::movement::{Navigation, StepAssessment},
    research::{ResearchKind, planning::Compiled, policy::Choices as ResearchChoices},
    rules::Ruleset,
    visibility::{Observation, observe_with_rules},
};
use std::sync::OnceLock;

pub use crate::query::construction::player::{
    ConstructionCategory, ConstructionChoice, ConstructionMethod,
};

/// The active player's own state and observations. A view can be held until the
/// simulator next needs mutable access. Export an `Observation` to keep a snapshot.
pub struct PlayerView<'g> {
    rules: &'g Ruleset,
    game: &'g Game,
    player: &'g Player,
    actor: PlayerId,
    obligations: OnceLock<Vec<Obligation>>,
    research: Option<&'g Compiled>,
    decision_rules: Option<&'g crate::rules::DecisionRules<'g>>,
}

impl<'g> PlayerView<'g> {
    pub(crate) fn new(rules: &'g Ruleset, game: &'g Game) -> Result<Self, Error> {
        if game.phase == Phase::Finished || game.world.winner.is_some() {
            return Err(Error::GameOver);
        }
        let actor = game.active_player;
        let player = game
            .players
            .get(actor)
            .ok_or_else(|| Error::Invalid("unknown player".into()))?;
        Ok(Self {
            rules,
            game,
            player,
            actor,
            obligations: OnceLock::new(),
            research: None,
            decision_rules: None,
        })
    }

    pub(crate) fn with_research(mut self, research: &'g Compiled) -> Self {
        self.research = Some(research);
        self
    }

    pub(crate) fn with_decision_rules(
        mut self,
        compiled: &'g crate::rules::DecisionRules<'g>,
    ) -> Self {
        self.decision_rules = Some(compiled);
        self
    }

    fn construction(&self) -> ConstructionView<'g, 'g> {
        ConstructionView::new(self.rules, self.game, self.actor, self.decision_rules)
            .expect("known player")
    }

    pub fn player(&self) -> PlayerId {
        self.actor
    }

    pub fn turn(&self) -> u32 {
        self.game.turn
    }

    pub fn kind(&self) -> PlayerKind {
        self.player.kind
    }

    pub fn is_alive(&self) -> bool {
        self.player.alive
    }

    pub fn is_visible(&self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
    }

    /// The player's most recent observed fact, even after a plot leaves sight.
    pub fn known_plot(&self, plot: PlotId) -> Option<&Plot> {
        self.player.known_plots.get(&plot)
    }

    pub fn known_plots(&self) -> impl Iterator<Item = (PlotId, &Plot)> {
        self.player.known_plots.iter().map(|(&id, plot)| (id, plot))
    }

    pub fn owned_unit(&self, unit: UnitId) -> Option<&Unit> {
        self.game.units.get(unit).filter(|u| u.owner == self.actor)
    }

    pub fn owned_units(&self) -> impl Iterator<Item = (UnitId, &Unit)> {
        self.player
            .units
            .iter()
            .filter_map(|&id| self.owned_unit(id).map(|unit| (id, unit)))
    }

    pub fn owned_city(&self, city: CityId) -> Option<&City> {
        self.game.cities.get(city).filter(|c| c.owner == self.actor)
    }

    pub fn owned_cities(&self) -> impl Iterator<Item = (CityId, &City)> {
        self.player
            .cities
            .iter()
            .filter_map(|&id| self.owned_city(id).map(|city| (id, city)))
    }

    pub fn obligations(&self) -> &[Obligation] {
        self.obligations
            .get_or_init(|| observed_obligations(self.rules, self.game, self.actor))
    }

    /// Create the named, fully populated decision observation.
    pub fn export(&self) -> Result<Observation, Error> {
        observe_with_rules(self.rules, self.game, self.actor).map_err(Error::Invalid)
    }

    /// Materialize all advertised action families and their availability.
    pub fn action_space(&self) -> Result<ActionSpace, Error> {
        Ok(self.action_space_for(&self.export()?))
    }

    pub(crate) fn action_space_for(&self, observation: &Observation) -> ActionSpace {
        from_observation(self.rules, observation)
    }

    /// Check the order against the player's decision facts. Optional or hidden
    /// infrastructure checks during execution can still reject an admitted order.
    /// Commands without a borrowed assessment use the exported mask.
    pub fn allows(&self, command: &Command) -> Result<bool, Error> {
        match command {
            Command::FoundCity { settler, name } => Ok(self.can_offer_founding()
                && self.owned_unit(*settler).is_some_and(|unit| {
                    self.founder_available(*settler, unit) && city_name_constraint().contains(name)
                })),
            Command::MoveUnit { unit, to } => Ok(self
                .navigation(*unit)
                .is_some_and(|navigation| navigation.accepts_step(*to))),
            Command::MoveTo { unit, destination } => Ok(self
                .navigation(*unit)
                .is_some_and(|navigation| navigation.accepts_move_to(*destination))),
            Command::EndTurn => Ok(self.can_end_turn()),
            Command::ChooseResearch { .. }
            | Command::ChooseCivic { .. }
            | Command::ChooseResearchDestination { .. }
            | Command::CancelResearchDestination { .. } => {
                Ok(self.is_alive() && self.research_choices().contains(command) == Some(true))
            }
            Command::SetProduction { city, production } => Ok(construction_selectable(
                self.assess_construction(*city, production, ConstructionMethod::Select),
            )),
            Command::Purchase {
                city,
                item,
                currency,
            } => Ok(construction_selectable(self.assess_construction(
                *city,
                item,
                ConstructionMethod::Purchase(*currency),
            ))),
            Command::EditProductionQueue { city, edit } => Ok(construction_selectable(
                self.assess_production_queue(*city, edit),
            )),
            _ => Ok(self.action_space()?.contains(command)),
        }
    }

    /// Selectable research commands for one tree, in direct, destination and
    /// cancellation order. Future Era choices follow the actor's disclosures.
    pub fn research_options(&self, kind: ResearchKind) -> Vec<Command> {
        if self.is_alive() {
            self.research_choices().track(kind).collect()
        } else {
            Vec::new()
        }
    }

    fn research_choices(&self) -> ResearchChoices<'_> {
        ResearchChoices::new(
            self.rules,
            self.game,
            self.actor,
            self.obligations(),
            self.research,
        )
    }

    /// Selectable adjacent destinations and known tunnel exits for one owned unit.
    pub fn move_unit_destinations(&self, unit: UnitId) -> Vec<PlotId> {
        self.navigation(unit)
            .map_or_else(Vec::new, |navigation| navigation.destinations())
    }

    /// Estimated remaining movement after an admitted step using disclosed facts.
    /// An unpriced step or unavailable order has no estimate.
    pub fn move_unit_remaining(&self, unit: UnitId, to: PlotId) -> Option<MovementPoints> {
        match self.navigation(unit)?.step(to) {
            StepAssessment::Known { remaining } => Some(remaining),
            StepAssessment::Blocked | StepAssessment::Conditional => None,
        }
    }

    /// Nearby visible endpoints for suggesting a persistent Move To order.
    pub fn move_to_suggestions(&self, unit: UnitId) -> Vec<PlotId> {
        self.navigation(unit)
            .map_or_else(Vec::new, |navigation| navigation.move_to_suggestions())
    }

    /// All charted Move To endpoints for one owned unit, in plot order.
    pub fn move_to_endpoints(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.navigation(unit)
            .into_iter()
            .flat_map(Navigation::charted_endpoints)
    }

    fn navigation(&self, unit: UnitId) -> Option<Navigation<'g>> {
        if !self.is_alive()
            || self
                .obligations()
                .iter()
                .any(|need| need.priority().blocking_message().is_some())
        {
            return None;
        }
        Navigation::new(self.rules, self.game, self.actor, unit).ok()
    }

    /// Assess an order in an owned city. A denied order returns its disclosed reason.
    pub fn assess_construction(
        &self,
        city: CityId,
        item: &Production,
        method: ConstructionMethod,
    ) -> Result<ConstructionChoice, String> {
        self.construction().assess(city, item, method)
    }

    /// Discover one method and category of orders for an owned city.
    pub fn construction_candidates(
        &self,
        city: CityId,
        category: ConstructionCategory,
        method: ConstructionMethod,
    ) -> Result<Vec<(Production, ConstructionChoice)>, String> {
        self.construction().candidates(city, category, method)
    }

    /// Assess a modification of an owned city's production queue.
    pub fn assess_production_queue(
        &self,
        city: CityId,
        edit: &crate::production::QueueEdit,
    ) -> Result<ConstructionChoice, String> {
        self.construction().assess_queue_edit(city, edit)
    }

    /// End Turn can be offered when the actor has resolved all obligations.
    pub fn can_end_turn(&self) -> bool {
        self.is_alive() && self.obligations().is_empty()
    }

    /// The End Turn order, when the actor can select it.
    pub fn end_turn_option(&self) -> Option<Command> {
        self.can_end_turn().then_some(Command::EndTurn)
    }

    /// Selectable Found City families in ascending unit ID order. As in the
    /// observation export, this reveals the bounded founding permission at an
    /// owned unit's current plot, including the effect of hidden city spacing.
    pub fn founding_options(&self) -> impl Iterator<Item = FoundCityOptions> {
        self.eligible_founders()
            .into_iter()
            .map(|settler| self.founding_option(settler))
    }

    pub(crate) fn eligible_founders(&self) -> Vec<UnitId> {
        let mut founders = Vec::new();
        if self.can_offer_founding() {
            founders.extend(
                self.owned_units()
                    .filter_map(|(id, unit)| self.founder_available(id, unit).then_some(id)),
            );
            founders.sort_unstable();
        }
        founders
    }

    pub(crate) fn founding_option(&self, settler: UnitId) -> FoundCityOptions {
        FoundCityOptions {
            settler,
            name: city_name_constraint(),
            suggested_name: format!("City {}", self.player.cities.len() + 1),
        }
    }

    fn can_offer_founding(&self) -> bool {
        self.is_alive()
            && self.kind() == PlayerKind::Major
            && !self
                .obligations()
                .iter()
                .any(|need| need.priority().blocking_message().is_some())
    }

    fn founder_available(&self, settler: UnitId, unit: &Unit) -> bool {
        unit.hp > 0
            && !unit.movement.is_empty()
            && crate::unit_orders::has_route_domain(self.rules, unit)
            && crate::founding::assess(self.rules, self.game, self.actor, settler)
                .is_some_and(|fact| fact.allowed_at(unit.plot))
    }
}

fn construction_selectable(result: Result<ConstructionChoice, String>) -> bool {
    result.is_ok_and(|choice| !matches!(choice.availability, Availability::Unconfirmed { .. }))
}

fn city_name_constraint() -> NameConstraint {
    NameConstraint {
        max_bytes: 128,
        excluded: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Simulator,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn borrowed_knowledge_ignores_truth_outside_sight() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                seed: 42,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let player = game.players.get(actor).unwrap();
        let (foreign_id, foreign) = game
            .units
            .iter()
            .find(|(_, unit)| unit.owner != actor && !player.visible.contains(&unit.plot))
            .unwrap();
        let hidden = foreign.plot;
        assert!(!player.known_plots.contains_key(&hidden));

        let mut remembered = game.clone();
        let memory = game.board.get(hidden).unwrap().clone();
        let own = remembered.players.get_mut(actor).unwrap();
        own.discovered.insert(hidden);
        own.known_plots.insert(hidden, memory.clone());
        let mut changed = remembered.clone();
        changed.units.get_mut(foreign_id).unwrap().movement = Default::default();
        changed.board.get_mut(hidden).unwrap().road = crate::RouteTier::Railroad;

        let first = Simulator {
            rules: Arc::clone(&rules),
            game: remembered,
        };
        let second = Simulator {
            rules,
            game: changed,
        };
        let a = first.player_view().unwrap();
        let b = second.player_view().unwrap();
        assert_eq!(
            (a.player(), a.turn(), a.kind()),
            (b.player(), b.turn(), b.kind())
        );
        assert!(!a.is_visible(hidden) && !b.is_visible(hidden));
        assert_eq!(a.known_plot(hidden), Some(&memory));
        assert_eq!(b.known_plot(hidden), Some(&memory));
        assert_eq!(
            a.known_plots().collect::<Vec<_>>(),
            b.known_plots().collect::<Vec<_>>()
        );
        assert!(a.owned_unit(foreign_id).is_none() && b.owned_unit(foreign_id).is_none());
        assert_eq!(a.owned_units().count(), b.owned_units().count());
        assert_eq!(a.owned_cities().count(), b.owned_cities().count());
        assert_eq!(a.obligations(), b.obligations());
        assert_eq!(a.can_end_turn(), b.can_end_turn());
        assert!(
            !b.allows(&Command::FoundCity {
                settler: foreign_id,
                name: "Foreign City".into()
            })
            .unwrap()
        );
        let json = |view: &PlayerView<'_>| {
            serde_json::to_vec(&view.founding_options().collect::<Vec<_>>()).unwrap()
        };
        assert_eq!(json(&a), json(&b));
        assert_eq!(
            serde_json::to_vec(&a.export().unwrap()).unwrap(),
            serde_json::to_vec(&b.export().unwrap()).unwrap()
        );
    }
}
