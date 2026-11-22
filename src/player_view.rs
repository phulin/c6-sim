//! Read-only knowledge borrowed at the active player's decision boundary.
use crate::{
    MovementPoints,
    action_space::{
        ActionSpace, Availability, Family, FoundCityOptions, NameConstraint, from_observation,
    },
    city_economy::policy::Choices as CityEconomyChoices,
    engine::{
        AttackMode, AttackTarget, Command, Error, Obligation, blocking_obligations,
        observed_obligations, workers,
    },
    geography::Sight,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Game, Phase, Player, PlayerKind, Plot, Production, Unit},
    query::construction::player::ConstructionView,
    query::movement::{Navigation, StepAssessment},
    research::{ResearchKind, planning::Compiled, policy::Choices as ResearchChoices},
    rules::Ruleset,
    unit_orders::policy as unit_orders,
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

    pub(crate) fn has_ordinary_attack_modes(&self, unit: &Unit) -> bool {
        self.rules.units.get(unit.kind.as_str()).is_some_and(|def| {
            def.domain != crate::rules::Domain::Air && !def.attack_modes.is_empty()
        })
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

    /// Check whether the player can attempt the command. Execution can reject
    /// an admitted command when it depends on facts outside the player's view.
    /// Other commands use the exported mask.
    pub fn allows(&self, command: &Command) -> Result<bool, Error> {
        if let Some(unit) = unit_orders::unit(command) {
            return Ok(self.can_offer_unit_orders()
                && unit_orders::Orders::new(self.rules, self.game, self.actor, self.player)
                    .allows(unit, command));
        }
        if let Some(builder) = workers::builder(command) {
            return Ok(self.is_alive()
                && self.can_offer_unit_orders()
                && self.worker_orders().allows(builder, command));
        }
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
            Command::Attack {
                attacker,
                mode,
                target,
            } => Ok(self.attack_sight(*attacker, *mode, *target) == Some(Sight::Clear)),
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
            Command::SetCitizenFocus { city, focus } => Ok(self
                .city_economy_choices(*city)
                .is_some_and(|choices| choices.allows_focus(*focus))),
            Command::AssignCitizen { city, plot, worked } => Ok(self
                .city_economy_choices(*city)
                .is_some_and(|choices| choices.allows_assignment(*plot, *worked))),
            Command::System(crate::systems::SystemCommand::CityEconomy(command)) => Ok(self
                .city_economy_choices(command.city())
                .is_some_and(|choices| choices.allows(command))),
            _ => Ok(self.action_space()?.contains(command)),
        }
    }

    /// Selectable citizen focus, tile and specialist orders for one owned city.
    pub fn city_economy_options(&self, city: CityId) -> Vec<Command> {
        self.city_economy_choices(city)
            .map_or_else(Vec::new, |choices| choices.options())
    }

    fn city_economy_choices(&self, city: CityId) -> Option<CityEconomyChoices<'g>> {
        let choices = CityEconomyChoices::new(self.rules, self.game, self.actor, city)?;
        (self.is_alive()
            && blocking_obligations(self.rules, self.game, self.actor)
                .next()
                .is_none())
        .then_some(choices)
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

    /// Available attention and exploration orders for this unit in advertisement order.
    pub fn unit_order_options(&self, unit: UnitId) -> impl Iterator<Item = Command> + '_ {
        unit_orders::Orders::new(self.rules, self.game, self.actor, self.player)
            .options(unit, self.can_offer_unit_orders())
    }

    /// Selectable tile work and resource harvest orders for one owned unit, in
    /// the order used by the exported action space.
    pub fn worker_options(&self, unit: UnitId) -> Vec<Command> {
        if self.is_alive() && self.can_offer_unit_orders() {
            self.worker_orders().options(unit)
        } else {
            Vec::new()
        }
    }

    fn worker_orders(&self) -> workers::Orders<'g> {
        workers::Orders::new(self.rules, self.game, self.actor, self.player)
    }

    fn can_offer_unit_orders(&self) -> bool {
        blocking_obligations(self.rules, self.game, self.actor)
            .next()
            .is_none()
    }

    /// Tactical choices for one owned attacker, grouped by mode and availability.
    pub fn attack_options(&self, attacker: UnitId) -> Vec<Family> {
        if !self.can_offer_attacks() {
            return Vec::new();
        }
        crate::tactics::attack_options(self.rules, self.game, self.actor, attacker)
    }

    /// Availability of one attack against a currently observed target.
    pub fn attack_availability(
        &self,
        attacker: UnitId,
        mode: AttackMode,
        target: AttackTarget,
    ) -> Option<Availability> {
        crate::tactics::attack_availability(self.attack_sight(attacker, mode, target)?)
    }

    fn attack_sight(
        &self,
        attacker: UnitId,
        mode: AttackMode,
        target: AttackTarget,
    ) -> Option<Sight> {
        if !self.can_offer_attacks() {
            return None;
        }
        crate::tactics::attack_sight(self.rules, self.game, self.actor, attacker, mode, target)
    }

    fn can_offer_attacks(&self) -> bool {
        self.is_alive()
            && blocking_obligations(self.rules, self.game, self.actor)
                .next()
                .is_none()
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
        MovementPoints,
        engine::{Simulator, observed_primitive_choices},
        model::StandingOrder,
        setup::{GameConfig, new_game},
        visibility::observe_movement,
    };
    use std::sync::Arc;

    fn unit_order_fixture() -> Simulator {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                seed: 42,
                major_players: 2,
                city_states: 0,
                ..Default::default()
            },
        )
        .unwrap();
        game.units = Default::default();
        game.systems.entity_knowledge = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
        }
        Simulator { rules, game }
    }

    fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str, hp: i32) -> UnitId {
        let id = game.units.insert(Unit {
            owner,
            plot,
            kind: kind.into(),
            hp,
            movement: MovementPoints::ONE,
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().units.push(id);
        id
    }

    fn add_worker(sim: &mut Simulator, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
        let id = add_unit(&mut sim.game, owner, plot, kind, 100);
        sim.game.units.get_mut(id).unwrap().charges = 2;
        id
    }

    fn remember_work_plot(sim: &mut Simulator, plot: PlotId) {
        let tile = sim.game.board.get(plot).unwrap().clone();
        let actor = sim.game.players.get_mut(sim.game.active_player).unwrap();
        actor.visible.insert(plot);
        actor.known_plots.insert(plot, tile);
    }

    fn add_beneficiary(sim: &mut Simulator, owner: PlayerId, plot: PlotId) -> CityId {
        let id = sim.game.cities.insert(City {
            owner,
            founder: owner,
            territory: [plot].into_iter().collect(),
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().cities.push(id);
        id
    }

    fn work_tile(sim: &mut Simulator, plot: PlotId) -> &mut Plot {
        let tile = sim.game.board.get_mut(plot).unwrap();
        *tile = Plot {
            owner: Some(sim.game.active_player),
            terrain: crate::model::Terrain::Grassland,
            ..Default::default()
        };
        tile
    }

    fn assert_worker_options(sim: &Simulator, unit: UnitId) -> Vec<Command> {
        let view = sim.player_view().unwrap();
        let exported = crate::action_space::from_observation(&sim.rules, &view.export().unwrap());
        let legacy: Vec<_> = exported
            .representative_commands()
            .into_iter()
            .filter(|command| workers::builder(command) == Some(unit))
            .collect();
        let borrowed = view.worker_options(unit);
        assert_eq!(borrowed, legacy);
        for order in &borrowed {
            assert!(view.allows(order).unwrap(), "{order:?}");
        }
        borrowed
    }

    #[test]
    fn borrowed_worker_options_match_export_in_improvement_and_beneficiary_order() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let center = PlotId(0);
        let neighbors = sim.game.board.neighbors(center);
        work_tile(&mut sim, center).resource = Some("rice".into());
        remember_work_plot(&mut sim, center);
        for &neighbor in &neighbors {
            work_tile(&mut sim, neighbor);
            remember_work_plot(&mut sim, neighbor);
        }
        let worker = add_worker(&mut sim, actor, center, "builder");
        let first_city = add_beneficiary(&mut sim, actor, center);
        let second_city = add_beneficiary(&mut sim, actor, center);
        let foreign = add_beneficiary(&mut sim, PlayerId(1), center);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.cities.reverse();
        player.technologies.insert("pottery".into());
        Arc::make_mut(&mut sim.rules)
            .improvements
            .get_mut("farm")
            .unwrap()
            .work_target = crate::rules::WorkTarget::AdjacentOrUnderUnit;

        let options = assert_worker_options(&sim, worker);
        let farms: Vec<_> = options
            .iter()
            .filter_map(|command| match command {
                Command::ImproveTile {
                    plot, improvement, ..
                } if improvement == "farm" => Some(*plot),
                _ => None,
            })
            .collect();
        assert_eq!(farms, [vec![center], neighbors].concat());
        assert!(options.ends_with(&[
            Command::HarvestResource {
                builder: worker,
                city: first_city
            },
            Command::HarvestResource {
                builder: worker,
                city: second_city
            },
        ]));
        for city in [foreign, CityId(u32::MAX)] {
            assert!(
                !sim.player_view()
                    .unwrap()
                    .allows(&Command::HarvestResource {
                        builder: worker,
                        city
                    },)
                    .unwrap()
            );
        }

        let harvest = Command::HarvestResource {
            builder: worker,
            city: first_city,
        };
        assert!(sim.validate(actor, &harvest).is_ok());
        sim.game.units.get_mut(worker).unwrap().charges = 0;
        assert!(assert_worker_options(&sim, worker).is_empty());
        assert!(!sim.player_view().unwrap().allows(&harvest).unwrap());
    }

    #[test]
    fn borrowed_worker_options_observe_maintenance_and_clearing_variants() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let owned = PlotId(0);
        let neutral = PlotId(1);
        let woods = PlotId(2);
        work_tile(&mut sim, owned).improvement = Some(crate::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        let tile = work_tile(&mut sim, neutral);
        tile.owner = None;
        tile.improvement = Some(crate::model::Improvement {
            kind: "fort".into(),
            pillaged: true,
        });
        work_tile(&mut sim, woods).feature = Some(crate::model::Feature::Woods);
        for plot in [owned, neutral, woods] {
            remember_work_plot(&mut sim, plot);
        }
        let worker = add_worker(&mut sim, actor, owned, "builder");
        let engineer = add_worker(&mut sim, actor, neutral, "military_engineer");
        let forester = add_worker(&mut sim, actor, woods, "builder");
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("mining".into());

        let repair = Command::RepairTile { builder: worker };
        let remove = Command::RemoveImprovement { builder: worker };
        assert_eq!(
            assert_worker_options(&sim, worker),
            [repair.clone(), remove.clone()]
        );
        assert_eq!(
            assert_worker_options(&sim, engineer),
            [
                Command::RepairTile { builder: engineer },
                Command::RemoveImprovement { builder: engineer },
            ],
        );
        let clear = Command::RemoveFeature { builder: forester };
        assert_eq!(assert_worker_options(&sim, forester).first(), Some(&clear));

        sim.game
            .systems
            .environment
            .hazards
            .entry(owned)
            .or_default()
            .drought_until = sim.game.turn + 1;
        assert_eq!(assert_worker_options(&sim, worker), [remove]);
        assert!(!sim.player_view().unwrap().allows(&repair).unwrap());
        sim.game
            .systems
            .congress
            .active
            .push(crate::congress::Enactment {
                resolution: crate::congress::Resolution::DeforestationTreaty,
                side: crate::congress::Side::B,
                target: crate::congress::Target::Feature(crate::congress::ClearableFeature::Woods),
                expires: sim.game.turn + 1,
            });
        assert!(!assert_worker_options(&sim, forester).contains(&clear));
        assert!(!sim.player_view().unwrap().allows(&clear).unwrap());
        sim.game.systems.congress.active.clear();
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove("mining");
        assert!(!assert_worker_options(&sim, forester).contains(&clear));
        assert!(!sim.player_view().unwrap().allows(&clear).unwrap());
    }

    #[test]
    fn borrowed_worker_options_apply_actor_and_obligation_gates() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let plot = PlotId(0);
        work_tile(&mut sim, plot);
        remember_work_plot(&mut sim, plot);
        let worker = add_worker(&mut sim, actor, plot, "builder");
        let foreign = add_worker(&mut sim, rival, plot, "builder");
        let command = |builder| Command::ImproveTile {
            builder,
            plot,
            improvement: "farm".into(),
        };
        let view = sim.player_view().unwrap();
        assert!(view.allows(&command(worker)).unwrap());
        for id in [foreign, UnitId(u32::MAX)] {
            assert!(view.worker_options(id).is_empty());
            assert!(!view.allows(&command(id)).unwrap());
        }

        sim.game.trade_routes.insert(crate::trade::TradeRoute {
            owner: actor,
            origin: CityId(0),
            destination: CityId(1),
            trader: worker,
            path: vec![plot],
            path_domains: Vec::new(),
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
        });
        assert!(assert_worker_options(&sim, worker).is_empty());
        assert!(!sim.player_view().unwrap().allows(&command(worker)).unwrap());
        sim.game.trade_routes = Default::default();

        sim.game.systems.pending_captures.insert(
            CityId(0),
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        assert!(assert_worker_options(&sim, worker).is_empty());
        assert!(!sim.player_view().unwrap().allows(&command(worker)).unwrap());
        sim.game.systems.pending_captures.clear();

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .policies
            .insert("unknown_card".into());
        assert!(
            sim.player_view()
                .unwrap()
                .obligations()
                .contains(&Obligation::PolicyLoadout)
        );
        assert!(assert_worker_options(&sim, worker).is_empty());
        assert!(!sim.player_view().unwrap().allows(&command(worker)).unwrap());
        sim.game.players.get_mut(actor).unwrap().policies.clear();

        sim.game.players.get_mut(actor).unwrap().alive = false;
        assert!(assert_worker_options(&sim, worker).is_empty());
        assert!(!sim.player_view().unwrap().allows(&command(worker)).unwrap());
    }

    #[test]
    fn borrowed_worker_options_respect_target_visibility_and_remembered_resources() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let origin = PlotId(0);
        let adjacent = sim.game.board.neighbors(origin)[0];
        work_tile(&mut sim, origin).resource = Some("rice".into());
        work_tile(&mut sim, adjacent);
        remember_work_plot(&mut sim, origin);
        remember_work_plot(&mut sim, adjacent);
        let worker = add_worker(&mut sim, actor, origin, "builder");
        let city = add_beneficiary(&mut sim, actor, origin);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.insert("pottery".into());
        player.visible.remove(&adjacent);

        let prep = Arc::make_mut(&mut sim.rules)
            .improvements
            .get_mut("farm")
            .unwrap();
        prep.work_target = crate::rules::WorkTarget::AdjacentOrUnderUnit;
        let remote = Command::ImproveTile {
            builder: worker,
            plot: adjacent,
            improvement: "farm".into(),
        };
        let harvest = Command::HarvestResource {
            builder: worker,
            city,
        };
        assert!(!sim.player_view().unwrap().allows(&remote).unwrap());

        // A board mutation at a fogged target cannot grant this order. The live
        // resource at the visible site is also outside the remembered harvest facts.
        work_tile(&mut sim, adjacent).owner = Some(PlayerId(1));
        sim.game.board.get_mut(origin).unwrap().resource = Some("iron".into());
        let options = assert_worker_options(&sim, worker);
        assert!(!options.contains(&remote));
        assert!(options.contains(&harvest));
        assert!(sim.validate(actor, &harvest).is_err());

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&origin);
        assert!(assert_worker_options(&sim, worker).is_empty());
        assert!(!sim.player_view().unwrap().allows(&harvest).unwrap());
    }

    fn exported_orders(sim: &Simulator, id: UnitId) -> Vec<Command> {
        let actor = sim.game.active_player;
        let mut view = observe_movement(&sim.rules, &sim.game, actor).unwrap();
        view.pending_obligations = observed_obligations(&sim.rules, &sim.game, actor);
        observed_primitive_choices(&sim.rules, &sim.game, &view)
            .into_iter()
            .filter(|command| unit_orders::unit(command) == Some(id))
            .collect()
    }

    #[test]
    fn borrowed_unit_orders_match_exported_primitives_in_order() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let warrior = add_unit(&mut sim.game, actor, PlotId(0), "warrior", 65);
        let galley = add_unit(&mut sim.game, actor, PlotId(1), "galley", 75);
        let scout = add_unit(&mut sim.game, actor, PlotId(2), "scout", 100);
        sim.game.units.get_mut(scout).unwrap().standing_order = StandingOrder::Sleep;
        sim.game.units.get_mut(scout).unwrap().movement = MovementPoints::ZERO;
        let view = sim.player_view().unwrap();
        for (unit, expected) in [
            (
                warrior,
                vec![
                    Command::SkipUnit { unit: warrior },
                    Command::FortifyUnit { unit: warrior },
                    Command::FortifyUntilHealed { unit: warrior },
                    Command::SleepUnit { unit: warrior },
                    Command::AlertUnit { unit: warrior },
                    Command::AutomateExploration { unit: warrior },
                ],
            ),
            (
                galley,
                vec![
                    Command::SkipUnit { unit: galley },
                    Command::RestAndRepair { unit: galley },
                    Command::SleepUnit { unit: galley },
                    Command::AlertUnit { unit: galley },
                    Command::AutomateExploration { unit: galley },
                ],
            ),
            (
                scout,
                vec![
                    Command::WakeUnit { unit: scout },
                    Command::DisbandUnit { unit: scout },
                    Command::AutomateExploration { unit: scout },
                ],
            ),
        ] {
            assert_eq!(expected, exported_orders(&sim, unit));
            assert_eq!(expected, view.unit_order_options(unit).collect::<Vec<_>>());
            for order in expected {
                assert!(view.allows(&order).unwrap());
            }
        }
        assert!(
            !view
                .allows(&Command::DisbandUnit { unit: warrior })
                .unwrap()
        );
        assert!(!view.allows(&Command::SkipUnit { unit: scout }).unwrap());
    }

    #[test]
    fn borrowed_unit_orders_use_the_actor_and_blocking_obligations() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let plot = PlotId(0);
        let trader = add_unit(&mut sim.game, actor, plot, "trader", 100);
        let warrior = add_unit(&mut sim.game, actor, plot, "warrior", 100);
        let foreign = add_unit(&mut sim.game, rival, plot, "warrior", 100);
        sim.game.trade_routes.insert(crate::trade::TradeRoute {
            owner: actor,
            origin: CityId(0),
            destination: CityId(1),
            trader,
            path: vec![plot],
            path_domains: Vec::new(),
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
        });
        let view = sim.player_view().unwrap();
        for unit in [trader, foreign, UnitId(u32::MAX)] {
            assert_eq!(view.unit_order_options(unit).count(), 0);
            assert!(!view.allows(&Command::SkipUnit { unit }).unwrap());
            assert!(!view.allows(&Command::DisbandUnit { unit }).unwrap());
        }
        let skip = Command::SkipUnit { unit: warrior };
        assert!(view.allows(&skip).unwrap());
        sim.game.systems.pending_captures.insert(
            CityId(0),
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        let view = sim.player_view().unwrap();
        assert_eq!(view.unit_order_options(warrior).count(), 0);
        assert!(!view.allows(&skip).unwrap());
        assert!(sim.validate(actor, &skip).is_err());

        sim.game.systems.pending_captures.clear();
        sim.game.trade_routes = Default::default();
        sim.game.players.get_mut(actor).unwrap().alive = false;
        let view = sim.player_view().unwrap();
        assert_eq!(view.unit_order_options(warrior).count(), 0);
        assert!(!view.allows(&skip).unwrap());
        assert!(exported_orders(&sim, warrior).is_empty());
    }

    #[test]
    fn borrowed_unit_orders_ignore_hidden_spies_and_patrolling_aircraft() {
        let mut clear = unit_order_fixture();
        let actor = clear.game.active_player;
        let rival = PlayerId(1);
        let fogged = PlotId(0);
        let visible = PlotId(1);
        let warrior = add_unit(&mut clear.game, actor, fogged, "warrior", 100);
        let scout = add_unit(&mut clear.game, actor, visible, "scout", 100);
        clear
            .game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .insert(visible);
        let mut hidden = Simulator {
            rules: Arc::clone(&clear.rules),
            game: clear.game.clone(),
        };
        add_unit(&mut hidden.game, rival, visible, "spy", 100);
        let fighter = add_unit(&mut hidden.game, rival, fogged, "fighter", 100);
        hidden.game.systems.air.aircraft.insert(
            fighter,
            crate::air::Aircraft {
                base: crate::air::Base::City(CityId(0)),
                patrol: Some(fogged),
            },
        );
        let a = clear.player_view().unwrap();
        let b = hidden.player_view().unwrap();
        for unit in [warrior, scout] {
            let skip = Command::SkipUnit { unit };
            assert!(a.allows(&skip).unwrap());
            assert!(b.allows(&skip).unwrap());
            let choices = a.unit_order_options(unit).collect::<Vec<_>>();
            assert_eq!(choices, b.unit_order_options(unit).collect::<Vec<_>>());
            assert_eq!(choices, exported_orders(&hidden, unit));
        }
        let skip = Command::SkipUnit { unit: warrior };
        assert!(clear.validate(actor, &skip).is_ok());
        let error = hidden.validate(actor, &skip).unwrap_err();
        assert!(error.to_string().contains("overstacked"));

        crate::visibility::refresh_visibility(&hidden.rules, &mut hidden.game);
        let known = hidden
            .game
            .systems
            .entity_knowledge
            .for_player(actor)
            .unwrap();
        assert!(known.current_units_at(fogged).any(|(id, _)| id == fighter));
        let view = hidden.player_view().unwrap();
        assert!(view.is_visible(fogged));
        assert!(!view.allows(&skip).unwrap());
        assert!(!exported_orders(&hidden, warrior).contains(&skip));
    }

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
