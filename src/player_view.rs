//! Read-only knowledge borrowed at the active player's decision boundary.
mod action_space;
mod air;
mod city;
mod civilization;
mod culture;
mod diplomacy;
mod environment;
mod espionage;
mod geography;
mod npc;
mod religion;
mod required_systems;
mod space_race;
mod tactics;
mod trade;
use crate::{
    MovementPoints,
    action_space::{
        Availability, Family, FoundCityOptions, NameConstraint, PolicyLoadoutOptions, TermsBudget,
    },
    city_economy::policy::Choices as CityEconomyChoices,
    engine::{
        AttackMode, AttackTarget, Command, Error, Obligation, blocking_obligations_with_rules,
        check_action_gate, observed_obligations, preflight_end_turn, workers,
    },
    fortifications::FortifiedSiteId,
    geography::Sight,
    government::{self, ConfigurationQuote},
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    model::{
        City, District, Game, Phase, Player, PlayerKind, Plot, Production, Unit, UnitFormation,
        UnplacedUnit,
    },
    ordinary_content,
    query::construction::player::ConstructionView,
    query::movement::{self, Affordability, Navigation, StepAssessment},
    research::{
        ResearchKind, layout,
        planning::{self, Compiled},
        policy::Choices as ResearchChoices,
    },
    rules::Ruleset,
    systems::SystemCommand,
    tactics::{Command as TacticalCommand, local_actions::Borrowed as LocalTactics},
    unit_orders::policy as unit_orders,
    visibility::{intelligence::PlayerEntityKnowledge, known_player},
};
use std::sync::OnceLock;

pub use crate::query::construction::player::{
    ConstructionCategory, ConstructionChoice, ConstructionMethod,
};
pub use crate::visibility::KnownPlayer;

pub use crate::tactics::local_actions::{TacticalAvailability, TacticalTarget};
pub use culture::VisibleGreatPerson;
pub use trade::{OwnedTradeRouteView, TradeRouteView};

/// An owned unit registered without a map location.
#[derive(Clone, Copy, Debug)]
pub struct OwnedUnplacedUnit<'g> {
    pub kind: &'g str,
    pub formation: UnitFormation,
    pub hp: i32,
    /// Remaining movement, once assigned at the start of an owner activation.
    pub movement: Option<MovementPoints>,
    /// Remaining attacks, once assigned at the start of an owner activation.
    pub attacks_remaining: Option<u32>,
}

impl<'g> OwnedUnplacedUnit<'g> {
    fn new(unit: &'g UnplacedUnit) -> Self {
        Self {
            kind: unit.kind.as_str(),
            formation: unit.formation,
            hp: unit.hp(),
            movement: unit.readiness.map(|readiness| readiness.movement),
            attacks_remaining: unit.readiness.map(|readiness| readiness.attacks_remaining),
        }
    }
}

/// Read-only access to the active player's own state, knowledge and choices.
pub struct PlayerView<'g> {
    rules: &'g Ruleset,
    game: &'g Game,
    player: &'g Player,
    actor: PlayerId,
    obligations: OnceLock<Vec<Obligation>>,
    unit_orders_allowed: OnceLock<bool>,
    local_npc_sightings: OnceLock<PlayerEntityKnowledge>,
    terms_budget: TermsBudgetCache<'g>,
    research: Option<&'g Compiled>,
    published_sightings: bool,
    decision_rules: Option<&'g crate::rules::DecisionRules<'g>>,
}

enum TermsBudgetCache<'g> {
    Local(OnceLock<TermsBudget>),
    Shared(&'g OnceLock<TermsBudget>),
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
            unit_orders_allowed: OnceLock::new(),
            local_npc_sightings: OnceLock::new(),
            terms_budget: TermsBudgetCache::Local(OnceLock::new()),
            research: None,
            published_sightings: false,
            decision_rules: None,
        })
    }

    pub(crate) fn with_research(mut self, research: &'g Compiled) -> Self {
        self.research = Some(research);
        self
    }

    pub(crate) fn with_terms_budget(mut self, budget: &'g OnceLock<TermsBudget>) -> Self {
        self.terms_budget = TermsBudgetCache::Shared(budget);
        self
    }

    pub(crate) fn with_decision_rules(
        mut self,
        compiled: &'g crate::rules::DecisionRules<'g>,
    ) -> Self {
        self.decision_rules = Some(compiled);
        self
    }

    pub(crate) fn with_published_sightings(mut self, published: bool) -> Self {
        // The exclusive decision session has published these sightings since
        // it last allowed callers to edit the underlying game.
        self.published_sightings = published;
        self
    }

    pub(crate) fn has_published_sightings(&self) -> bool {
        self.published_sightings
    }

    pub(crate) fn construction(&self) -> ConstructionView<'g, 'g> {
        ConstructionView::new(self.rules, self.game, self.actor, self.decision_rules)
            .expect("known player")
            .with_published_sightings(self.has_published_sightings())
    }

    pub fn player(&self) -> PlayerId {
        self.actor
    }

    pub fn turn(&self) -> u32 {
        self.game.turn
    }

    /// Public difficulty settings selected for this game.
    pub fn difficulty(&self) -> Option<crate::setup::DifficultySettings> {
        self.game.world.difficulty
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

    pub(crate) fn movement_facts(&self) -> crate::query::movement::observed::Facts<'g> {
        crate::query::movement::observed::Facts {
            game: self.game,
            actor: self.actor,
            player: self.player,
        }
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

    pub fn owned_unplaced_unit(&self, id: UnitId) -> Option<OwnedUnplacedUnit<'g>> {
        self.game
            .units
            .unplaced(id)
            .filter(|unit| unit.owner == self.actor)
            .map(OwnedUnplacedUnit::new)
    }

    /// Live unplaced units in owner-local slot order.
    pub fn owned_unplaced_units(
        &self,
    ) -> impl Iterator<Item = (UnitId, OwnedUnplacedUnit<'g>)> + '_ {
        self.game
            .units
            .unplaced_units_in_slot_order(self.actor)
            .map(|(id, unit)| (id, OwnedUnplacedUnit::new(unit)))
    }

    pub(crate) fn has_ordinary_attack_modes(&self, unit: &Unit) -> bool {
        self.rules.units.get(unit.kind.as_str()).is_some_and(|def| {
            def.domain != crate::rules::Domain::Air && !def.attack_modes.is_empty()
        })
    }

    /// Necessary unit-local conditions for an ordinary worker order.
    pub(crate) fn may_offer_worker_options(&self, id: UnitId, unit: &Unit) -> bool {
        if unit.movement.is_empty() {
            return false;
        }
        let capabilities = workers::capabilities(self.rules, unit);
        let removal = capabilities.remove_improvements
            && (!capabilities.survives_last_charge || unit.charges > 0);
        let charged_work = unit.charges > 0
            && (workers::has_build_charge(self.rules, unit)
                || !capabilities.clear_features.is_empty()
                || self
                    .rules
                    .units
                    .get(unit.kind.as_str())
                    .is_some_and(|def| def.can_improve || def.can_harvest_resources));
        (removal || charged_work) && !crate::trade::is_active_trader(self.game, id)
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

    /// Authoritative district state for a district in an owned city's roster.
    pub fn owned_district(&self, id: DistrictId) -> Option<&District> {
        let district = self.game.districts.get(id)?;
        let city = self.owned_city(district.city)?;
        city.districts.contains(&id).then_some(district)
    }

    /// Owned districts in city and district roster order.
    pub fn owned_districts(&self) -> impl Iterator<Item = (DistrictId, &District)> {
        self.owned_cities().flat_map(move |(city_id, city)| {
            city.districts.iter().filter_map(move |&id| {
                let district = self.game.districts.get(id)?;
                (district.city == city_id).then_some((id, district))
            })
        })
    }

    /// Published foreign entity sightings for this actor. Last-seen facts can
    /// persist after current detection ends. `None` means no entity knowledge
    /// has been published for this actor yet.
    pub fn entity_knowledge(&self) -> Option<&'g PlayerEntityKnowledge> {
        self.game.systems.entity_knowledge.for_player(self.actor)
    }

    /// Public metadata and access for a player the actor has met.
    pub fn known_player(&self, id: PlayerId) -> Option<KnownPlayer<'g>> {
        if !self.player.met.contains(&id) {
            return None;
        }
        known_player(self.rules, self.game, self.actor, id)
    }

    /// Met players in player ID order.
    pub fn known_players(&self) -> impl Iterator<Item = (PlayerId, KnownPlayer<'g>)> {
        self.player.met.iter().filter_map(move |&id| {
            known_player(self.rules, self.game, self.actor, id).map(|contact| (id, contact))
        })
    }

    pub fn obligations(&self) -> &[Obligation] {
        self.obligations.get_or_init(|| {
            observed_obligations(self.rules, self.game, self.actor, self.decision_rules)
        })
    }

    /// Victory progress for this player and the major civilizations they have met.
    pub fn world_rankings(&self) -> Option<crate::visibility::world_rankings::WorldRankings> {
        crate::visibility::world_rankings::observe(self.rules, self.game, self.actor)
    }

    /// Check whether the player can attempt the command. Execution can reject
    /// an admitted command when it depends on facts outside the player's view.
    pub fn allows(&self, command: &Command) -> Result<bool, Error> {
        if matches!(self.game.phase, Phase::WorldCongress(_)) {
            return Ok(matches!(
                command,
                Command::System(SystemCommand::Congress(order)) if self.allows_congress(order)
            ));
        }
        if check_action_gate(
            self.rules,
            self.game,
            self.actor,
            command,
            self.decision_rules,
        )
        .is_err()
        {
            return Ok(false);
        }
        match command {
            Command::SkipUnit { unit }
            | Command::FortifyUnit { unit }
            | Command::FortifyUntilHealed { unit }
            | Command::RestAndRepair { unit }
            | Command::SleepUnit { unit }
            | Command::AlertUnit { unit }
            | Command::WakeUnit { unit }
            | Command::DisbandUnit { unit }
            | Command::AutomateExploration { unit } => Ok(self.can_offer_unit_orders()
                && unit_orders::Orders::new(self.rules, self.game, self.actor, self.player)
                    .allows(*unit, command)),
            Command::ImproveTile { builder, .. }
            | Command::RepairTile { builder }
            | Command::RemoveFeature { builder }
            | Command::HarvestResource { builder, .. }
            | Command::RemoveImprovement { builder } => Ok(self.is_alive()
                && self.can_offer_unit_orders()
                && self.worker_orders().allows(*builder, command)),
            Command::FoundCity { settler, name } => Ok(self.can_offer_founding()
                && self.founder_available(*settler)
                && city_name_constraint().contains(name)),
            Command::MoveUnit { unit, to } => Ok(self
                .navigation(*unit)
                .is_some_and(|navigation| navigation.accepts_step(*to))),
            Command::SwapUnits { unit, to } => Ok(self.allows_swap(*unit, *to)),
            Command::MoveTo { unit, destination } => Ok(self
                .navigation(*unit)
                .is_some_and(|navigation| navigation.accepts_move_to(*destination))),
            Command::WanderNearCamp { unit } => Ok(self.is_alive()
                && crate::unit_orders::stock_free_city_wander_home(
                    self.rules, self.game, self.actor, *unit,
                )
                .is_some()),
            Command::Attack {
                attacker,
                mode,
                target,
            } => Ok(self.attack_sight(*attacker, *mode, *target) == Some(Sight::Clear)),
            Command::PriorityTarget { unit, plot } => Ok(self.can_offer_attacks()
                && crate::tactics::combat_assessment::priority_target::sight(
                    self.rules, self.game, self.actor, *unit, *plot,
                ) == Some(Sight::Clear)),
            Command::System(crate::systems::SystemCommand::Tactics(
                TacticalCommand::CityRangedAttack { city, target },
            )) => Ok(self.allows_defensive_strike(FortifiedSiteId::City(*city), *target)),
            Command::System(crate::systems::SystemCommand::Tactics(
                TacticalCommand::DistrictRangedAttack { district, target },
            )) => Ok(self.allows_defensive_strike(FortifiedSiteId::District(*district), *target)),
            Command::System(crate::systems::SystemCommand::Tactics(
                TacticalCommand::CaptureCivilian { unit, target },
            )) => Ok(self
                .local_tactics()
                .is_some_and(|choices| choices.allows_capture(*unit, *target))),
            Command::System(crate::systems::SystemCommand::Tactics(TacticalCommand::Promote {
                unit,
                promotion,
            })) => Ok(self.can_promote(*unit, promotion)),
            Command::PromoteUnit { .. } => Ok(false),
            Command::UpgradeUnit { unit } => Ok(self.upgrade_option(*unit).is_some()),
            Command::SetGovernment { government } => {
                Ok(self.government_option(government).is_some())
            }
            Command::UnlockPolicies => Ok(self.policy_unlock_option().is_some()),
            Command::SetPolicies { policies } => Ok(self.can_configure_government()
                && ordinary_content::policy_loadout_allowed_with_rules(
                    self.rules,
                    self.game,
                    self.actor,
                    policies,
                    self.decision_rules,
                )
                .is_ok()
                && government::policy_change_quote(
                    self.rules,
                    self.game,
                    self.actor,
                    !ordinary_content::policy_loadout_ready(
                        self.rules,
                        self.game,
                        self.actor,
                        self.decision_rules,
                    ),
                )
                .is_ok_and(|quote| quote.affordable)),
            Command::EndTurn => Ok(self.can_end_turn()),
            Command::ChooseResearch { .. }
            | Command::ChooseCivic { .. }
            | Command::ChooseResearchDestination { .. }
            | Command::AppendResearchDestination { .. }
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
            Command::System(SystemCommand::Culture(order)) => {
                Ok(self.culture_availability(order).is_some())
            }
            Command::System(SystemCommand::RockBand(order)) => {
                Ok(self.rock_band_availability(order).is_some())
            }
            Command::System(SystemCommand::Espionage(order)) => Ok(self.allows_espionage(order)),
            Command::System(SystemCommand::Tactics(order)) => Ok(self
                .tactical_orders()
                .is_some_and(|orders| orders.allows(order))),
            Command::System(SystemCommand::Air(order)) => {
                Ok(self.air_orders().is_some_and(|orders| orders.allows(order)))
            }
            Command::System(SystemCommand::Religion(order)) => Ok(self.allows_religion(order)),
            Command::System(SystemCommand::Civilization(order)) => {
                Ok(self.allows_civilization(order))
            }
            Command::System(SystemCommand::Trade(order)) => Ok(self.allows_trade(order)),
            Command::System(SystemCommand::ResolveCapturedCity { city, disposition }) => {
                Ok(self.allows_capture(*city, *disposition))
            }
            Command::System(SystemCommand::Congress(order)) => Ok(self.allows_congress(order)),
            Command::System(SystemCommand::Environment(
                crate::environment::Command::ChooseDedication { dedication },
            )) => Ok(self.allows_dedication(*dedication)),
            Command::System(SystemCommand::Environment(
                crate::environment::Command::ClaimUnitReward { kind, plot },
            )) => Ok(self.allows_unit_reward(kind, *plot)),
            Command::System(SystemCommand::Diplomacy(
                crate::diplomacy::Command::RespondDefection { city, accept },
            )) => Ok(self.allows_defection(*city, *accept)),
            Command::System(SystemCommand::Diplomacy(order)) => Ok(self.allows_diplomacy(order)),
            // These execution aliases have no advertised PlayerView choices.
            Command::System(
                SystemCommand::EstablishTradeRoute { .. }
                | SystemCommand::DeclareWar { .. }
                | SystemCommand::ProposeDeal { .. }
                | SystemCommand::RespondDeal { .. }
                | SystemCommand::SendEnvoy { .. }
                | SystemCommand::FoundReligion { .. }
                | SystemCommand::SpreadReligion { .. }
                | SystemCommand::RecruitGreatPerson
                | SystemCommand::AppointGovernor { .. }
                | SystemCommand::CongressVote { .. },
            ) => Ok(false),
        }
    }

    /// Selectable government changes and their Gold quotes, in government key order.
    pub fn government_options(&self) -> Vec<(String, ConfigurationQuote)> {
        if !self.can_configure_government() {
            return Vec::new();
        }
        government::government_options(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.decision_rules,
        )
    }

    /// The Gold quote for a selectable change to this government.
    pub fn government_option(&self, government: &str) -> Option<ConfigurationQuote> {
        if !self.can_configure_government() {
            return None;
        }
        government::government_configuration_quote_with_rules(
            self.rules,
            self.game,
            self.actor,
            government,
            self.decision_rules,
        )
        .ok()
        .filter(|quote| quote.affordable)
    }

    /// The Gold quote for a currently selectable Unlock Policies decision.
    pub fn policy_unlock_option(&self) -> Option<ConfigurationQuote> {
        if !self.can_configure_government() || !self.can_offer_unit_orders() {
            return None;
        }
        government::policy_unlock_quote_with_rules(
            self.rules,
            self.game,
            self.actor,
            self.decision_rules,
        )
        .ok()
        .filter(|quote| quote.affordable)
    }

    pub(crate) fn government_orders(&self) -> impl Iterator<Item = Command> {
        self.government_options()
            .into_iter()
            .map(|(government, _)| Command::SetGovernment { government })
            .chain(self.policy_unlock_option().map(|_| Command::UnlockPolicies))
    }

    /// Selectable complete replacements for the current policy loadout.
    pub fn policy_loadout_options(&self) -> Result<Option<PolicyLoadoutOptions>, Error> {
        if !self.can_configure_government() {
            return Ok(None);
        }
        ordinary_content::policy_loadout_options(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.decision_rules,
        )
        .map_err(Error::Invalid)
    }

    pub(crate) fn may_offer_government_options(&self) -> bool {
        self.can_configure_government()
            && (self.policy_unlock_option().is_some()
                || government::has_affordable_government_destination(
                    self.rules,
                    self.game,
                    self.player,
                )
                || ordinary_content::may_replace_policies(
                    self.rules,
                    self.game,
                    self.actor,
                    self.player,
                    self.decision_rules,
                ))
    }

    fn can_configure_government(&self) -> bool {
        self.game.phase == Phase::Decisions
            && self.is_alive()
            && self.kind() == PlayerKind::Major
            && !self.player.in_anarchy()
            && (self.rules.id == crate::content::STOCK_RULESET_ID
                || !self
                    .game
                    .systems
                    .pending_captures
                    .values()
                    .any(|capture| capture.captor == self.actor))
    }

    /// Selectable citizen focus, tile and specialist orders for one owned city.
    pub fn city_economy_options(&self, city: CityId) -> Vec<Command> {
        self.city_economy_choices(city)
            .map_or_else(Vec::new, |choices| choices.options())
    }

    fn city_economy_choices(&self, city: CityId) -> Option<CityEconomyChoices<'g>> {
        let choices = CityEconomyChoices::new(self.rules, self.game, self.actor, city)?;
        (self.is_alive() && self.can_offer_unit_orders()).then_some(choices)
    }

    /// One disclosed Future Era node and its current price for the active player.
    pub fn future_research_node(&self, kind: ResearchKind, key: &str) -> Option<layout::NodeView> {
        layout::disclosed_node(self.rules, self.game, self.player, kind, key)
    }

    /// Price an unfinished destination whose unfinished prerequisites are all disclosed.
    /// This readout is independent of when the player may select a research destination.
    pub fn research_destination_quote(
        &self,
        kind: ResearchKind,
        destination: &str,
    ) -> Option<planning::Plan> {
        planning::plan(
            self.rules,
            self.game,
            self.player,
            kind,
            destination,
            self.research,
        )
    }

    /// The selected task followed by its scheduled successors in this tree.
    pub fn research_queue(&self, kind: ResearchKind) -> Vec<String> {
        crate::research::scheduled_items(self.rules, self.game, self.player, kind)
            .into_iter()
            .filter(|key| layout::revealed(self.rules, self.game, kind, self.player, key))
            .map(|key| key.to_string())
            .collect()
    }

    /// Quote the resulting schedule and total cost of appending a disclosed destination.
    pub fn research_append_quote(
        &self,
        kind: ResearchKind,
        destination: &str,
    ) -> Option<planning::Plan> {
        crate::research::SelectionPlan::append_quote(
            self.rules,
            self.game,
            self.player,
            kind,
            destination,
            self.research,
        )
    }

    /// Selectable direct, replacement, append, and cancellation commands for one tree.
    /// Future Era choices follow the actor's disclosures.
    pub fn research_options(&self, kind: ResearchKind) -> Vec<Command> {
        if self.game.phase == Phase::Decisions && self.is_alive() {
            self.research_choices().track(kind).collect()
        } else {
            Vec::new()
        }
    }

    fn research_choices(&self) -> ResearchChoices<'_> {
        ResearchChoices::new(self.rules, self.game, self.actor, self.research)
    }

    /// Selectable adjacent destinations and known tunnel exits for one owned unit.
    pub fn move_unit_destinations(&self, unit: UnitId) -> Vec<PlotId> {
        self.navigation(unit)
            .map_or_else(Vec::new, |navigation| navigation.destinations())
    }

    /// Whether the disclosed terrain cost fits the unit's remaining movement.
    /// An unseen step or unavailable cost may leave affordability unresolved.
    pub fn move_unit_affordability(&self, unit: UnitId, to: PlotId) -> Affordability {
        movement::fact_affordability(
            self.rules,
            self.movement_facts(),
            self.has_published_sightings(),
            unit,
            to,
        )
    }

    /// Find a lowest estimated movement-cost route through charted plots.
    /// The route excludes the unit's origin and uses stable tie breaking.
    /// Returns no route when known facts preclude passage or the search reaches its work limit.
    pub fn plan_move_to(&self, unit: UnitId, destination: PlotId) -> Option<Vec<PlotId>> {
        let facts = self.movement_facts();
        let allow_attack = facts.visible(destination)
            && (facts.owned_unit(unit).is_some_and(|unit| {
                unit.attacks_remaining > 0 && crate::tactics::military_kind(self.rules, &unit.kind)
            }) || facts
                .stock_enemy_defensive_district(self.rules, destination)
                .is_some());
        crate::unit_orders::plan_move_to_route(
            self.rules,
            facts,
            self.has_published_sightings(),
            unit,
            destination,
            allow_attack,
        )
        .map(|route| route.into_plots())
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
        if !self.is_alive() || !self.can_offer_unit_orders() {
            return None;
        }
        Navigation::new(self.rules, self.game, self.actor, unit)
            .ok()
            .map(|navigation| navigation.with_published_sightings(self.has_published_sightings()))
    }

    fn allows_swap(&self, unit: UnitId, to: PlotId) -> bool {
        self.is_alive()
            && self.can_offer_unit_orders()
            && crate::engine::allows_observed_swap(self.rules, self.game, self.actor, unit, to)
    }

    /// Adjacent plots whose disclosed units and movement allow Swap Units.
    pub fn swap_unit_destinations(&self, unit: UnitId) -> Vec<PlotId> {
        let Some(mover) = self.game.units.get(unit).filter(|mover| {
            self.rules.id == crate::content::STOCK_RULESET_ID
                && mover.owner == self.actor
                && !mover.movement.is_empty()
        }) else {
            return Vec::new();
        };
        let mut destinations = self.game.board.neighbors(mover.plot);
        destinations.retain(|&to| self.allows_swap(unit, to));
        destinations.sort_unstable();
        destinations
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
        Ok(self.construction().city(city)?.candidates(category, method))
    }

    /// Whether disclosed conditions rule out deployment for an ordinary stock unit purchase.
    /// Purchase offers and price quotes are available separately.
    pub fn purchase_deployment_blocked(&self, city: CityId, item: &Production) -> bool {
        self.construction()
            .city(city)
            .is_ok_and(|local| local.purchase_deployment_blocked(item))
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
    /// the order used by the action space.
    pub fn worker_options(&self, unit: UnitId) -> Vec<Command> {
        if self.is_alive() && self.can_offer_unit_orders() {
            self.worker_orders().options(unit)
        } else {
            Vec::new()
        }
    }

    fn worker_orders(&self) -> workers::Orders<'g> {
        workers::Orders::new(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.decision_rules
                .map(crate::rules::compiled_construction::ConstructionCatalog::new),
        )
    }

    fn can_offer_unit_orders(&self) -> bool {
        self.game.phase == Phase::Decisions
            && *self.unit_orders_allowed.get_or_init(|| {
                // Policies usually ask for the complete obligations before optional orders.
                // A caller asking only for one unit's orders needs just the blocking checks.
                if let Some(needs) = self.obligations.get() {
                    return !needs.iter().any(|need| match need {
                        Obligation::PolicyLoadout => true,
                        Obligation::CapturedCity(_) => {
                            self.rules.id != crate::content::STOCK_RULESET_ID
                        }
                        _ => false,
                    });
                }
                blocking_obligations_with_rules(
                    self.rules,
                    self.game,
                    self.actor,
                    self.decision_rules,
                )
                .next()
                .is_none()
            })
    }

    /// Selectable named promotions for one owned unit, in promotion tree order.
    pub fn promotion_options(&self, unit: UnitId) -> impl Iterator<Item = &'static str> + '_ {
        (self.is_alive() && self.can_offer_unit_orders())
            .then(|| crate::tactics::available_promotions(self.rules, self.game, self.actor, unit))
            .into_iter()
            .flatten()
    }

    /// Whether the unit can select this promotion by its canonical key.
    pub fn can_promote(&self, unit: UnitId, promotion: &str) -> bool {
        self.promotion_options(unit).any(|key| key == promotion)
    }

    pub(crate) fn may_offer_promotion_options(&self, id: UnitId, unit: &Unit) -> bool {
        crate::tactics::promotion_ready(self.game, self.actor, id, unit)
            && self.rules.units.contains_key(unit.kind.as_str())
    }

    /// The selectable field upgrade for an owned unit and its Gold and resource quote.
    pub fn upgrade_option(&self, unit: UnitId) -> Option<crate::unit_economy::UpgradePlan<'g>> {
        let u = self.owned_unit(unit)?;
        if !self.is_alive() || !self.can_offer_unit_orders() {
            return None;
        }
        crate::unit_economy::adapter::upgrade_option(
            self.rules,
            self.game,
            self.actor,
            self.player,
            unit,
            u,
        )
    }

    pub(crate) fn may_offer_upgrade_option(&self, unit: &Unit) -> bool {
        use crate::civilization::{ContentKind, replacement_for};

        if (self.rules.id == crate::content::STOCK_RULESET_ID
            && (unit.hp <= 0 || self.player.kind == PlayerKind::Barbarian))
            || unit.movement.is_empty()
            || !self.is_visible(unit.plot)
            || !self.known_plot(unit.plot).is_some_and(|plot| {
                crate::territory::from_visible_border(
                    self.game,
                    self.actor,
                    self.player,
                    plot.owner,
                )
                .is_friendly()
            })
        {
            return false;
        }
        self.rules
            .units
            .get(unit.kind.as_str())
            .and_then(|def| def.upgrades_to.as_deref())
            .map(|base| replacement_for(self.rules, self.player, ContentKind::Unit, base))
            .and_then(|target| crate::unit_economy::availability(self.rules, self.player, target))
            .is_some_and(|state| state.owned_identity && state.unlocked)
    }

    /// Tactical choices for one owned attacker, grouped by mode and availability.
    /// Ordinary stock unit attacks identify the plot, which selects the defender.
    pub fn attack_options(&self, attacker: UnitId) -> Vec<Family> {
        if !self.can_offer_attacks() {
            return Vec::new();
        }
        crate::tactics::attack_options(self.rules, self.game, self.actor, attacker)
    }

    /// Availability of one attack against a currently observed target. A typed
    /// target in ordinary stock combat must be the defender selected for its plot.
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
        self.is_alive() && self.can_offer_unit_orders()
    }

    /// Defensive strike targets for one owned City Center or fortified district.
    /// Unconfirmed lines of sight precede selectable targets.
    pub fn defensive_strike_options(&self, site: FortifiedSiteId) -> Vec<TacticalTarget> {
        self.local_tactics()
            .map_or_else(Vec::new, |choices| choices.strike_options(site))
    }

    /// Selectable civilian capture targets for one owned unit, in ascending unit ID order.
    pub fn civilian_capture_options(&self, unit: UnitId) -> Vec<TacticalTarget> {
        self.local_tactics()
            .map_or_else(Vec::new, |choices| choices.capture_options(unit))
    }

    pub(crate) fn may_offer_civilian_captures(&self, id: UnitId, unit: &Unit) -> bool {
        use crate::rules::Domain;

        let stock = self.rules.id == crate::content::STOCK_RULESET_ID;
        unit.hp > 0
            && crate::tactics::military_kind(self.rules, &unit.kind)
            && self
                .rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|def| matches!(def.domain, Domain::Land | Domain::Sea))
            && if stock {
                !crate::query::remaining_movement(self.rules, self.game, id).is_empty()
            } else {
                !unit.movement.is_empty() && !crate::tactics::is_escorted(self.game, id)
            }
    }

    pub(crate) fn has_civilian_capture_contacts(&self) -> bool {
        self.has_hostile_unit_contact(|kind| {
            crate::tactics::capturable_civilian_kind(self.rules, kind)
        })
    }

    pub(crate) fn has_defensive_strike_contacts(&self) -> bool {
        self.has_hostile_unit_contact(|kind| crate::tactics::military_kind(self.rules, kind))
    }

    fn has_hostile_unit_contact(&self, kind_matches: impl Fn(&str) -> bool) -> bool {
        self.entity_knowledge().is_some_and(|knowledge| {
            knowledge.units.current_entries().any(|(_, unit)| {
                kind_matches(&unit.kind) && crate::query::at_war(self.game, self.actor, unit.owner)
            })
        })
    }

    pub(crate) fn defensive_strike_sites(&self) -> impl Iterator<Item = FortifiedSiteId> + '_ {
        self.owned_cities()
            .map(|(id, _)| FortifiedSiteId::City(id))
            .chain(
                self.owned_districts()
                    .map(|(id, _)| FortifiedSiteId::District(id)),
            )
            .filter(|&id| {
                crate::fortifications::ready_strike_site(self.rules, self.game, self.actor, id)
                    .is_some()
            })
    }

    fn allows_defensive_strike(&self, site: FortifiedSiteId, target: UnitId) -> bool {
        self.local_tactics()
            .and_then(|choices| choices.strike_availability(site, target))
            == Some(TacticalAvailability::Conditional)
    }

    fn local_tactics(&self) -> Option<LocalTactics<'g>> {
        self.can_offer_attacks()
            .then(|| LocalTactics::new(self.rules, self.game, self.actor))
            .flatten()
    }

    /// End Turn requires resolved obligations and a valid turn transition.
    pub fn can_end_turn(&self) -> bool {
        self.game.phase == Phase::Decisions
            && self.is_alive()
            && self.obligations().is_empty()
            && preflight_end_turn(self.rules, self.game, self.actor).is_ok()
    }

    /// The End Turn order, when the actor can select it.
    pub fn end_turn_option(&self) -> Option<Command> {
        self.can_end_turn().then_some(Command::EndTurn)
    }

    /// Selectable Found City families in ascending unit ID order. This reveals
    /// founding permission at the owned unit's current plot, including the
    /// effect of hidden city spacing.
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
                    .filter_map(|(id, _)| self.founder_available(id).then_some(id)),
            );
            founders.sort_unstable();
        }
        founders
    }

    pub(crate) fn founding_option(&self, settler: UnitId) -> FoundCityOptions {
        FoundCityOptions {
            settler,
            name: city_name_constraint(),
            suggested_name: if self.kind() == PlayerKind::CityState {
                self.player.name.clone()
            } else {
                format!("City {}", self.player.cities.len() + 1)
            },
        }
    }

    fn can_offer_founding(&self) -> bool {
        self.is_alive()
            && crate::founding::player_can_found(self.rules, self.game, self.player)
            && self.can_offer_unit_orders()
    }

    fn founder_available(&self, settler: UnitId) -> bool {
        crate::founding::assess(self.rules, self.game, self.actor, settler)
            .is_some_and(|assessment| assessment.blocker.is_none())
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
    use crate::model::DistrictKind;
    use crate::{
        MovementPoints,
        engine::Simulator,
        model::StandingOrder,
        setup::{GameConfig, new_game},
        visibility::refresh_visibility,
    };
    use std::sync::Arc;

    mod entity_knowledge {
        use super::*;
        use crate::{
            diplomacy::{Terms, Treaty},
            hex::Board,
            lifecycle::insert_city,
            production::ConstructionStatus,
            visibility::intelligence::bootstrap,
        };

        fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
            let city = insert_city(
                game,
                City {
                    owner,
                    founder: owner,
                    plot,
                    name: format!("City {}", owner.0),
                    population: 3,
                    hp: 175,
                    ..Default::default()
                },
            );
            game.board.get_mut(plot).unwrap().city = Some(city);
            city
        }

        fn add_district(game: &mut Game, city: CityId, plot: PlotId) -> DistrictId {
            let district = game.insert_district(District {
                city,
                kind: DistrictKind::Campus,
                plot,
                construction: ConstructionStatus::Placed,
                construction_cost: 93,
                ..Default::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            game.board.get_mut(plot).unwrap().district = Some(district);
            district
        }

        #[test]
        fn borrowed_public_knowledge_retains_fogged_sightings_across_game_roundtrip() {
            let mut sim = unit_order_fixture();
            sim.game.board = Board::new(18, 1, false, Plot::default());
            sim.game.systems.geography = Default::default();
            for (_, player) in sim.game.players.iter_mut() {
                player.met.clear();
                player.discovered.clear();
                player.known_plots.clear();
                player.known_cliff_edges.clear();
                player.civics.insert("early_empire".into());
            }
            let actor = sim.game.active_player;
            let rival = PlayerId(1);
            sim.game.players.get_mut(rival).unwrap().name = "Known Rival".into();
            let plot = PlotId(4);
            let district_plot = PlotId(3);
            let watcher = add_unit(&mut sim.game, actor, PlotId(2), "warrior", 100);
            let unit = add_unit(&mut sim.game, rival, plot, "warrior", 72);
            let concealed = add_unit(&mut sim.game, rival, plot, "privateer", 100);
            let full_attacks = crate::tactics::attacks_per_turn(&sim.game, concealed);
            sim.game.units.get_mut(concealed).unwrap().attacks_remaining = full_attacks;
            let city = add_city(&mut sim.game, rival, plot);
            let district = add_district(&mut sim.game, city, district_plot);
            let own_city = add_city(&mut sim.game, actor, PlotId(17));
            let own_district = add_district(&mut sim.game, own_city, PlotId(16));
            sim.game.systems.diplomacy.treaties.push(Treaty {
                agreement: 0,
                from: rival,
                to: actor,
                terms: Terms {
                    open_borders: true,
                    ..Default::default()
                },
                until: sim.game.turn + 10,
            });
            refresh_visibility(&sim.rules, &mut sim.game);

            let view = sim.player_view().unwrap();
            let known = view.entity_knowledge().unwrap();
            assert!(std::ptr::eq(
                known,
                sim.game.systems.entity_knowledge.for_player(actor).unwrap()
            ));
            assert_eq!(known.units.current_entries().count(), 1);
            let (id, public) = known.current_units_at(plot).next().unwrap();
            assert_eq!(id, unit);
            assert!(known.units.last_seen(concealed).is_none());
            assert!(known.units.last_seen(watcher).is_none());
            assert_eq!(public.owner, rival);
            assert_eq!(public.kind.as_str(), "warrior");
            assert_eq!(public.plot, plot);
            assert_eq!(public.hp, 72);
            assert!(!public.embarked);
            assert!(!public.patrolling);
            assert!(!public.grounded_at_airfield);

            let (id, public) = known.current_cities_at(plot).next().unwrap();
            assert_eq!(id, city);
            assert_eq!(public.owner, rival);
            assert_eq!(public.founder, rival);
            assert_eq!(public.name, "City 1");
            assert_eq!(public.plot, plot);
            assert_eq!(public.population, 3);
            assert_eq!(public.hp, 175);
            assert_eq!(public.walls, 0);
            assert!(!public.capital);
            assert!(!public.protected_capital);

            let (id, public) = known.current_districts_at(district_plot).next().unwrap();
            assert_eq!(id, district);
            assert_eq!(view.known_plot(district_plot).unwrap().district, Some(id));
            assert_eq!(public.owner, rival);
            assert_eq!(public.plot, district_plot);
            assert_eq!(public.kind, DistrictKind::Campus);
            assert_eq!(public.construction, ConstructionStatus::Placed);
            assert!(known.districts.last_seen(own_district).is_none());
            assert!(view.owned_district(district).is_none());
            let (id, own) = view.owned_districts().next().unwrap();
            assert_eq!(view.owned_districts().count(), 1);
            assert_eq!(id, own_district);
            assert!(std::ptr::eq(own, view.owned_district(id).unwrap()));
            assert_eq!(own.construction_cost, 93);

            let (id, contact) = view.known_players().next().unwrap();
            assert_eq!(view.known_players().count(), 1);
            assert_eq!(id, rival);
            assert_eq!(view.known_player(id), Some(contact));
            assert_eq!(contact.name, "Known Rival");
            assert_eq!(contact.kind, PlayerKind::Major);
            assert!(contact.alive);
            assert!(!contact.at_war);
            assert!(contact.open_borders);
            sim.game.active_player = rival;
            let reverse = sim.player_view().unwrap();
            assert!(!reverse.known_player(actor).unwrap().open_borders);
            let reverse_known = reverse.entity_knowledge().unwrap();
            assert!(reverse_known.units.last_seen(unit).is_none());
            assert!(reverse_known.cities.last_seen(city).is_none());
            assert!(reverse_known.districts.last_seen(district).is_none());
            sim.game.active_player = actor;

            sim.game.units.get_mut(watcher).unwrap().plot = PlotId(12);
            let hidden = PlotId(6);
            let moved = sim.game.units.get_mut(unit).unwrap();
            moved.plot = hidden;
            moved.hp = 8;
            sim.game.cities.get_mut(city).unwrap().population = 5;
            sim.game.districts.get_mut(district).unwrap().pillaged = true;
            refresh_visibility(&sim.rules, &mut sim.game);

            let encoded = serde_json::to_vec(&sim.game).unwrap();
            let decoded: Game = serde_json::from_slice(&encoded).unwrap();
            let view = PlayerView::new(&sim.rules, &decoded).unwrap();
            let known = view.entity_knowledge().unwrap();
            assert!(!view.is_visible(plot));
            assert!(!view.is_visible(hidden));
            assert!(known.current_units_at(plot).next().is_none());
            assert!(known.current_units_at(hidden).next().is_none());
            assert!(known.current_cities_at(plot).next().is_none());
            assert!(known.current_districts_at(district_plot).next().is_none());
            assert!(known.units.current(unit).is_none());
            assert!(known.cities.current(city).is_none());
            assert!(known.districts.current(district).is_none());
            assert_eq!(known.units.last_seen(unit).unwrap().plot, plot);
            assert_eq!(known.units.last_seen(unit).unwrap().hp, 72);
            assert_eq!(known.cities.last_seen(city).unwrap().population, 3);
            assert!(!known.districts.last_seen(district).unwrap().pillaged);
            assert!(known.units.last_seen(concealed).is_none());
        }

        #[test]
        fn borrowed_public_knowledge_respects_publication_and_met_roster() {
            let mut sim = unit_order_fixture();
            let actor = sim.game.active_player;
            let rival = PlayerId(1);
            let plot = PlotId(4);
            let unit = add_unit(&mut sim.game, rival, plot, "warrior", 100);
            let hidden = add_unit(&mut sim.game, rival, PlotId(5), "warrior", 100);
            let player = sim.game.players.get_mut(actor).unwrap();
            player.met.clear();
            player.visible.insert(plot);

            let view = sim.player_view().unwrap();
            assert!(view.entity_knowledge().is_none());
            assert!(view.known_player(rival).is_none());

            bootstrap(&sim.rules, &mut sim.game);
            let view = sim.player_view().unwrap();
            let known = view.entity_knowledge().unwrap();
            assert!(known.units.current(unit).is_some());
            assert!(known.units.last_seen(hidden).is_none());
            assert_eq!(known.current_units_at(plot).next().unwrap().0, unit);
            assert!(view.known_player(rival).is_none());
            assert_eq!(view.known_players().count(), 0);
        }
    }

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

    mod trade_selection {
        use super::*;
        use crate::{
            hex::Board,
            modifier,
            trade::{self, Command as Order},
        };

        struct TradeFixture {
            sim: Simulator,
            actor: PlayerId,
            rival: PlayerId,
            origin: CityId,
            destination: CityId,
            alternate: CityId,
            trader: UnitId,
        }

        impl TradeFixture {
            fn new() -> Self {
                let mut sim = unit_order_fixture();
                sim.game.board = Board::new(12, 1, false, Plot::default());
                sim.game.systems.geography = Default::default();
                let actor = sim.game.active_player;
                let rival = PlayerId(1);
                for (_, player) in sim.game.players.iter_mut() {
                    player.known_plots.clear();
                    player.known_cliff_edges.clear();
                    player.discovered = sim.game.board.ids().collect();
                    player.met.clear();
                }
                let player = sim.game.players.get_mut(actor).unwrap();
                player
                    .civics
                    .extend(["code_of_laws".into(), "foreign_trade".into()]);
                player.policies.insert("discipline".into());
                player.policies.insert("god_king".into());
                let mut add_city = |owner, plot: PlotId| {
                    let city = crate::lifecycle::insert_city(
                        &mut sim.game,
                        City {
                            owner,
                            founder: owner,
                            name: format!("City {}", plot.0),
                            plot,
                            hp: 200,
                            population: 1,
                            territory: [plot].into_iter().collect(),
                            ..Default::default()
                        },
                    );
                    sim.game.board.get_mut(plot).unwrap().city = Some(city);
                    city
                };
                let origin = add_city(actor, PlotId(0));
                let destination = add_city(rival, PlotId(5));
                let alternate = add_city(actor, PlotId(11));
                let trader = add_unit(&mut sim.game, actor, PlotId(0), "trader", 100);
                Self {
                    sim,
                    actor,
                    rival,
                    origin,
                    destination,
                    alternate,
                    trader,
                }
            }

            fn establish(&self, trader: UnitId) -> Order {
                Order::Establish {
                    trader,
                    destination: self.destination,
                }
            }

            fn change_origin(&self, trader: UnitId) -> Order {
                Order::ChangeOrigin {
                    trader,
                    city: self.alternate,
                }
            }

            fn remember_destination(&mut self) {
                let game = &mut self.sim.game;
                let plot = game.cities.get(self.destination).unwrap().plot;
                let player = game.players.get_mut(self.actor).unwrap();
                player.met.insert(self.rival);
                player
                    .known_plots
                    .insert(plot, game.board.get(plot).unwrap().clone());
            }

            fn check(&self, trader: UnitId, order: Order, expected: bool) {
                let view = self.sim.player_view().unwrap();
                let choices = view.trade_options(trader);
                let space = view.action_space().unwrap();
                assert_eq!(choices.contains(&order), expected);
                let command = Command::System(SystemCommand::Trade(order));
                assert_eq!(view.allows(&command).unwrap(), expected);
                assert_eq!(
                    space.availability(&command),
                    expected.then_some(&Availability::Known)
                );
            }
        }

        #[test]
        fn borrowed_trade_orders_require_exact_charted_city_and_contact() {
            let mut f = TradeFixture::new();
            let order = f.establish(f.trader);
            let plot = f.sim.game.cities.get(f.destination).unwrap().plot;
            f.check(f.trader, order.clone(), false);

            let watcher = add_unit(&mut f.sim.game, f.actor, PlotId(4), "warrior", 100);
            refresh_visibility(&f.sim.rules, &mut f.sim.game);
            assert!(f.sim.player_view().unwrap().is_visible(plot));
            f.check(f.trader, order.clone(), true);

            f.sim.game.units.get_mut(watcher).unwrap().plot = PlotId(0);
            refresh_visibility(&f.sim.rules, &mut f.sim.game);
            let view = f.sim.player_view().unwrap();
            assert!(!view.is_visible(plot));
            assert!(
                view.entity_knowledge()
                    .unwrap()
                    .cities
                    .last_seen(f.destination)
                    .is_some()
            );
            f.check(f.trader, order.clone(), true);

            f.sim.game.systems.entity_knowledge = Default::default();
            f.check(f.trader, order.clone(), true);
            f.sim
                .game
                .players
                .get_mut(f.actor)
                .unwrap()
                .met
                .remove(&f.rival);
            f.check(f.trader, order.clone(), false);
            f.remember_destination();

            f.sim.game.cities.remove(f.destination);
            let replacement = f.sim.game.cities.insert(City {
                owner: f.rival,
                founder: f.rival,
                plot,
                ..Default::default()
            });
            f.sim.game.board.get_mut(plot).unwrap().city = Some(replacement);
            assert_eq!(
                f.sim.player_view().unwrap().known_plot(plot).unwrap().city,
                Some(f.destination)
            );
            f.check(f.trader, order, false);
            for destination in [replacement, CityId(u32::MAX)] {
                f.check(
                    f.trader,
                    Order::Establish {
                        trader: f.trader,
                        destination,
                    },
                    false,
                );
            }
        }

        #[test]
        fn borrowed_trade_orders_enforce_trader_transfer_and_route_constraints() {
            let mut f = TradeFixture::new();
            f.remember_destination();
            let order = f.establish(f.trader);
            let transfer = f.change_origin(f.trader);
            f.check(f.trader, order.clone(), true);
            f.check(f.trader, transfer.clone(), true);
            let view = f.sim.player_view().unwrap();
            let expected = [
                order.clone(),
                Order::Establish {
                    trader: f.trader,
                    destination: f.alternate,
                },
                transfer.clone(),
            ];
            assert_eq!(view.trade_options(f.trader), expected);
            assert_eq!(view.trade_orders(), expected);
            let advertised = view
                .action_space()
                .unwrap()
                .representative_commands()
                .into_iter()
                .filter_map(|command| match command {
                    Command::System(SystemCommand::Trade(order)) => Some(order),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(advertised, expected);
            for city in [f.origin, f.destination, CityId(u32::MAX)] {
                f.check(
                    f.trader,
                    Order::ChangeOrigin {
                        trader: f.trader,
                        city,
                    },
                    false,
                );
            }
            let foreign = add_unit(&mut f.sim.game, f.rival, PlotId(0), "trader", 100);
            let warrior = add_unit(&mut f.sim.game, f.actor, PlotId(0), "warrior", 100);
            let stranded = add_unit(&mut f.sim.game, f.actor, PlotId(1), "trader", 100);
            let other = add_unit(&mut f.sim.game, f.actor, PlotId(0), "trader", 100);
            f.sim
                .game
                .players
                .get_mut(f.actor)
                .unwrap()
                .units
                .push(foreign);
            for trader in [foreign, warrior, UnitId(u32::MAX)] {
                f.check(trader, f.establish(trader), false);
                f.check(trader, f.change_origin(trader), false);
            }
            f.check(stranded, f.establish(stranded), false);
            f.check(stranded, f.change_origin(stranded), true);
            f.sim.game.units.get_mut(f.trader).unwrap().movement = MovementPoints::ZERO;
            f.check(f.trader, order.clone(), false);
            f.check(f.trader, transfer.clone(), false);
            f.sim.game.units.get_mut(f.trader).unwrap().movement = MovementPoints::ONE;

            let blocker = f.sim.game.board.get_mut(PlotId(2)).unwrap();
            let terrain = std::mem::replace(&mut blocker.terrain, crate::model::Terrain::Mountain);
            f.check(f.trader, order.clone(), false);
            f.sim.game.board.get_mut(PlotId(2)).unwrap().terrain = terrain;
            trade::apply(
                &f.sim.rules,
                &mut f.sim.game,
                f.actor,
                Order::Establish {
                    trader: other,
                    destination: f.destination,
                },
            );
            f.sim.game.units.get_mut(other).unwrap().movement = MovementPoints::ONE;
            f.check(other, f.change_origin(other), false);
            let different = Order::Establish {
                trader: f.trader,
                destination: f.alternate,
            };
            f.check(f.trader, different.clone(), false);
            f.check(f.trader, transfer, true);
            f.sim
                .game
                .players
                .get_mut(f.actor)
                .unwrap()
                .modifiers
                .push(modifier::Modifier {
                    target: modifier::Target::Player,
                    condition: modifier::Condition::Always,
                    effect: modifier::Effect::TradeCapacity(1),
                });
            f.check(f.trader, different, true);
            f.check(f.trader, order, false);
            f.sim.game.systems.pending_captures.insert(
                f.origin,
                crate::systems::PendingCapture {
                    captor: f.actor,
                    previous_owner: f.rival,
                },
            );
            f.check(f.trader, f.change_origin(f.trader), true);
        }

        #[test]
        fn borrowed_trade_orders_apply_the_policy_barrier_for_unknown_government() {
            let mut f = TradeFixture::new();
            f.remember_destination();
            f.sim.game.players.get_mut(f.actor).unwrap().government = "unknown_government".into();
            let view = f.sim.player_view().unwrap();
            assert!(
                matches!(view.action_space(), Err(Error::Invalid(message)) if message == "unknown government")
            );
            assert!(view.trade_orders().is_empty());
            for order in [f.establish(f.trader), f.change_origin(f.trader)] {
                assert!(trade::allows_order(
                    &f.sim.rules,
                    &f.sim.game,
                    f.actor,
                    &order
                ));
                assert!(view.trade_options(f.trader).is_empty());
                assert!(
                    !view
                        .allows(&Command::System(SystemCommand::Trade(order)))
                        .unwrap()
                );
            }
        }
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
        let borrowed = view.worker_options(unit);
        for order in &borrowed {
            assert!(view.allows(order).unwrap(), "{order:?}");
        }
        borrowed
    }

    #[test]
    fn authored_worker_options_keep_improvement_and_beneficiary_order() {
        let mut sim = unit_order_fixture();
        Arc::make_mut(&mut sim.rules).id = "authored-workers".into();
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
                city: Some(first_city)
            },
            Command::HarvestResource {
                builder: worker,
                city: Some(second_city)
            },
        ]));
        for city in [foreign, CityId(u32::MAX)] {
            assert!(
                !sim.player_view()
                    .unwrap()
                    .allows(&Command::HarvestResource {
                        builder: worker,
                        city: Some(city)
                    },)
                    .unwrap()
            );
        }

        let harvest = Command::HarvestResource {
            builder: worker,
            city: Some(first_city),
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
    fn managed_worker_research_matches_standalone_for_installed_and_undefined_technologies() {
        for authored in [false, true] {
            let mut sim = unit_order_fixture();
            let actor = sim.game.active_player;
            let resource_plot = PlotId(0);
            let feature_plot = sim.game.board.neighbors(resource_plot)[0];
            work_tile(&mut sim, resource_plot).resource = Some("rice".into());
            let woods = work_tile(&mut sim, feature_plot);
            woods.feature = Some(crate::model::Feature::Woods);
            woods.original_vegetation = crate::vegetation::initial(woods.feature);
            let harvester = add_worker(&mut sim, actor, resource_plot, "builder");
            let forester = add_worker(&mut sim, actor, feature_plot, "builder");
            let city = add_beneficiary(&mut sim, actor, resource_plot);

            let harvest_tech = if authored {
                "legacy_harvest"
            } else {
                "pottery"
            };
            let rules = Arc::make_mut(&mut sim.rules);
            if authored {
                rules.id = "authored-worker-research".into();
                rules.technologies.remove("mining").unwrap();
            }
            let rice = rules.resources.get_mut("rice").unwrap();
            rice.harvest.as_mut().unwrap().technology = harvest_tech.into();
            rice.reveal_technology = Some("writing".into());
            remember_work_plot(&mut sim, resource_plot);
            remember_work_plot(&mut sim, feature_plot);

            let harvest = Command::HarvestResource {
                builder: harvester,
                city: Some(city),
            };
            let clear = Command::RemoveFeature { builder: forester };
            for (resource_revealed, harvest_error) in [
                (false, "no known harvestable resource"),
                (true, "resource harvest technology missing"),
            ] {
                if resource_revealed {
                    sim.game
                        .systems
                        .culture
                        .people_effects
                        .revealed_resources
                        .entry(actor)
                        .or_default()
                        .insert("rice".into());
                }
                let orders = [
                    (harvester, &harvest, harvest_error),
                    (forester, &clear, "feature removal technology missing"),
                ];
                for (_, command, reason) in orders {
                    assert_eq!(
                        sim.validate(actor, command),
                        Err(Error::Invalid(reason.into()))
                    );
                }
                let mut session = sim.decision_session();
                for (unit, command, reason) in orders {
                    {
                        let view = session.player_view().unwrap();
                        assert!(!view.allows(command).unwrap());
                        assert!(!view.worker_options(unit).contains(command));
                    }
                    assert_eq!(
                        session.execute(actor, command.clone()).unwrap_err(),
                        Error::Invalid(reason.into()),
                    );
                }
            }

            let player = sim.game.players.get_mut(actor).unwrap();
            player.technologies.insert(harvest_tech.into());
            player.technologies.insert("mining".into());
            let orders = [(harvester, harvest), (forester, clear)];
            let mut standalone = Simulator {
                rules: Arc::clone(&sim.rules),
                game: sim.game.clone(),
            };
            let mut session = sim.decision_session();
            for (unit, command) in orders {
                let view = session.player_view().unwrap();
                assert_eq!(
                    view.worker_options(unit),
                    standalone.player_view().unwrap().worker_options(unit),
                );
                assert!(view.allows(&command).unwrap());
                assert!(view.worker_options(unit).contains(&command));
                let expected = standalone.execute(actor, command.clone()).unwrap();
                let actual = session.execute(actor, command).unwrap();
                assert_eq!(actual.events, expected.events);
                assert_eq!(session.game().units.get(unit).unwrap().charges, 1);
            }
            assert!(
                session
                    .game()
                    .board
                    .get(resource_plot)
                    .unwrap()
                    .resource
                    .is_none()
            );
            assert!(
                session
                    .game()
                    .board
                    .get(feature_plot)
                    .unwrap()
                    .feature
                    .is_none()
            );
        }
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
            started_turn: None,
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
        assert!(assert_worker_options(&sim, worker).contains(&command(worker)));
        assert!(sim.player_view().unwrap().allows(&command(worker)).unwrap());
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
    fn order_admission_is_independent_of_when_obligations_are_requested() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let city = CityId(0);
        sim.game.systems.pending_captures.insert(
            city,
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: PlayerId(1),
            },
        );

        for stock in [true, false] {
            if !stock {
                Arc::make_mut(&mut sim.rules).id = "authored-captures".into();
            }
            for needs_loadout in [false, true] {
                let policies = &mut sim.game.players.get_mut(actor).unwrap().policies;
                policies.clear();
                if needs_loadout {
                    policies.insert("unknown_card".into());
                }

                for read_obligations_first in [false, true] {
                    let view = sim.player_view().unwrap();
                    let check_obligations = || {
                        let needs = view.obligations();
                        assert!(needs.contains(&Obligation::CapturedCity(city)));
                        assert_eq!(needs.contains(&Obligation::PolicyLoadout), needs_loadout);
                    };
                    if read_obligations_first {
                        check_obligations();
                    }
                    assert_eq!(view.can_configure_government(), stock);
                    assert_eq!(view.can_offer_unit_orders(), stock && !needs_loadout);
                    if needs_loadout || !stock {
                        assert!(view.policy_unlock_option().is_none());
                    }
                    check_obligations();
                    assert_eq!(view.can_offer_unit_orders(), stock && !needs_loadout);
                }
            }
        }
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
            city: Some(city),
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

    fn local_tactics_fixture() -> Simulator {
        let mut sim = unit_order_fixture();
        sim.game.board = crate::hex::Board::new(12, 8, false, Plot::default());
        sim.game.systems.geography = Default::default();
        sim.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .known_plots
            .clear();
        sim.game
            .players
            .get_mut(PlayerId(1))
            .unwrap()
            .known_plots
            .clear();
        sim.game
            .diplomacy
            .relation_mut(PlayerId(0), PlayerId(1))
            .at_war = true;
        sim
    }

    fn assert_residual_tactics(sim: &Simulator, unit: UnitId) -> Vec<TacticalCommand> {
        let collect = |published| {
            let view = sim
                .player_view()
                .unwrap()
                .with_published_sightings(published);
            view.tactical_options(unit)
                .into_iter()
                .flat_map(|family| {
                    let crate::action_space::ActionFamily::Tactics(orders) = family.choices else {
                        panic!("expected a tactical family");
                    };
                    for order in &orders {
                        use crate::tactics::PillageTarget;
                        let conditional = matches!(
                            order,
                            TacticalCommand::CoastalRaid {
                                target: PillageTarget::TribalVillage
                                    | PillageTarget::Improvement
                                    | PillageTarget::Civilian(_)
                                    | PillageTarget::GreatPerson(_),
                                ..
                            } | TacticalCommand::Engineer { .. }
                                | TacticalCommand::Jump { .. }
                                | TacticalCommand::Paradrop { .. }
                                | TacticalCommand::PlunderTradeRoute { .. }
                        );
                        if conditional {
                            assert!(matches!(
                                family.availability,
                                Availability::Conditional { .. }
                            ));
                        } else {
                            assert_eq!(family.availability, Availability::Known);
                        }
                        assert!(view.allows(&tactical(order.clone())).unwrap());
                    }
                    orders
                        .into_iter()
                        .map(move |order| (order, family.availability.clone()))
                })
                .collect::<Vec<_>>()
        };
        let published = collect(true);
        assert_eq!(collect(false), published);
        published.into_iter().map(|(order, _)| order).collect()
    }

    #[test]
    fn borrowed_pillage_and_repair_use_visible_infrastructure() {
        use crate::{RouteTier, tactics::PillageTarget::*};
        let mut sim = local_tactics_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let work = PlotId(27);
        let enemy = PlotId(28);
        let builder = add_worker(&mut sim, actor, work, "builder");
        let warrior = add_unit(&mut sim.game, actor, enemy, "warrior", 100);
        sim.game.units.get_mut(warrior).unwrap().movement = crate::MovementPoints::from_whole(2);
        let tile = work_tile(&mut sim, work);
        tile.improvement = Some(crate::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        tile.road = RouteTier::Ancient;
        tile.route_pillaged = true;
        let tile = work_tile(&mut sim, enemy);
        tile.owner = Some(rival);
        tile.road = RouteTier::Ancient;
        tile.improvement = Some(crate::model::Improvement {
            kind: "farm".into(),
            pillaged: false,
        });

        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            assert_residual_tactics(&sim, builder),
            [
                TacticalCommand::Repair {
                    unit: builder,
                    target: Improvement
                },
                TacticalCommand::Repair {
                    unit: builder,
                    target: Route
                }
            ]
        );
        assert_eq!(
            assert_residual_tactics(&sim, warrior),
            [
                TacticalCommand::Pillage {
                    unit: warrior,
                    target: Route
                },
                TacticalCommand::Pillage {
                    unit: warrior,
                    target: Improvement
                }
            ]
        );
        sim.game
            .systems
            .environment
            .hazards
            .entry(work)
            .or_default()
            .drought_until = sim.game.turn + 1;
        assert_eq!(
            assert_residual_tactics(&sim, builder),
            [TacticalCommand::Repair {
                unit: builder,
                target: Route
            }]
        );
        let drought_blocked = tactical(TacticalCommand::Repair {
            unit: builder,
            target: Improvement,
        });
        assert!(!sim.player_view().unwrap().allows(&drought_blocked).unwrap());
        let foreign = tactical(TacticalCommand::Repair {
            unit: warrior,
            target: Improvement,
        });
        assert!(!sim.player_view().unwrap().allows(&foreign).unwrap());
    }

    #[test]
    fn borrowed_coastal_raids_and_trade_plunder_follow_local_sight() {
        use crate::{
            environment::{Age, Dedication},
            model::{Improvement, Terrain},
            tactics::PillageTarget,
            trade::{RouteDomain, TradeRoute},
        };
        let mut sim = local_tactics_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let water = PlotId(27);
        let land = PlotId(28);
        work_tile(&mut sim, water).terrain = Terrain::Coast;
        let tile = work_tile(&mut sim, land);
        tile.owner = Some(rival);
        tile.improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
        let raider = add_unit(&mut sim.game, actor, water, "privateer", 100);
        sim.game.units.get_mut(raider).unwrap().movement = MovementPoints::from_whole(3);
        let trader = add_unit(&mut sim.game, rival, water, "trader", 100);
        let civilian = add_unit(&mut sim.game, rival, land, "builder", 100);
        sim.game.systems.npc.villages.insert(land);
        let route = sim.game.trade_routes.insert(TradeRoute {
            owner: rival,
            trader,
            origin: CityId(0),
            destination: CityId(1),
            path: vec![water, PlotId(29)],
            path_domains: vec![RouteDomain::Sea; 2],
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
            started_turn: None,
        });
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let raid = |target| TacticalCommand::CoastalRaid {
            unit: raider,
            plot: land,
            target,
        };
        let plunder = TacticalCommand::PlunderTradeRoute {
            unit: raider,
            route,
        };
        let expected = [raid(PillageTarget::Civilian(civilian)), plunder.clone()];
        let orders = assert_residual_tactics(&sim, raider);
        assert_eq!(orders, expected);
        let command = tactical(plunder.clone());
        assert!(sim.validate(actor, &command).is_ok());
        let era = sim.game.systems.environment.eras.entry(rival).or_default();
        era.age = Age::Golden;
        era.dedications.insert(Dedication::ReformTheCoinage);
        sim.game.trade_routes.get_mut(route).unwrap().path[1] = PlotId(40);
        assert_eq!(assert_residual_tactics(&sim, raider), expected);
        assert!(sim.validate(actor, &command).is_err());

        let visible = &mut sim.game.players.get_mut(actor).unwrap().visible;
        visible.remove(&land);
        visible.remove(&water);
        let view = sim.player_view().unwrap();
        assert!(view.tactical_options(raider).is_empty());
        assert!(!view.allows(&command).unwrap());
        assert!(
            !view
                .allows(&tactical(raid(PillageTarget::Civilian(civilian))))
                .unwrap()
        );
    }

    #[test]
    fn borrowed_engineer_formation_escort_and_jump_use_owned_and_charted_state() {
        use crate::{model::Terrain, tactics::EngineerWork};
        let mut sim = local_tactics_fixture();
        let actor = sim.game.active_player;
        let origin = PlotId(27);
        let mountain = PlotId(28);
        let exit = PlotId(29);
        let army = PlotId(39);
        let formation_peer = PlotId(40);
        let unit = add_unit(&mut sim.game, actor, origin, "giant_death_robot", 100);
        let worker = add_worker(&mut sim, actor, origin, "military_engineer");
        let pair = add_unit(&mut sim.game, actor, army, "warrior", 100);
        let second = add_unit(&mut sim.game, actor, formation_peer, "warrior", 100);
        let civilian = add_worker(&mut sim, actor, army, "builder");
        work_tile(&mut sim, origin);
        work_tile(&mut sim, mountain).terrain = Terrain::Mountain;
        work_tile(&mut sim, exit);
        work_tile(&mut sim, army);
        work_tile(&mut sim, formation_peer);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.insert("nationalism".into());
        player.technologies.extend(
            [
                "steam_power",
                "siege_tactics",
                "rocketry",
                "flight",
                "chemistry",
                "cybernetics",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        player.resources.insert("iron".into(), 10);
        player.resources.insert("coal".into(), 10);
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        remember_work_plot(&mut sim, exit);

        let loadout = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::SetPolicies { .. }))
            .expect("Nationalism opens a policy change");
        sim.execute(actor, loadout).unwrap();

        let engineer = |work| TacticalCommand::Engineer { unit: worker, work };
        let orders = assert_residual_tactics(&sim, worker);
        for work in [
            EngineerWork::Railroad,
            EngineerWork::Fort,
            EngineerWork::MissileSilo,
            EngineerWork::Airstrip,
            EngineerWork::MountainTunnel { plot: mountain },
        ] {
            assert!(orders.contains(&engineer(work)));
        }
        assert!(!orders.contains(&engineer(EngineerWork::Road)));
        let orders = assert_residual_tactics(&sim, pair);
        assert!(orders.contains(&TacticalCommand::LinkEscort {
            military: pair,
            civilian
        }));
        assert!(orders.contains(&TacticalCommand::FormFormation {
            unit: pair,
            other: second
        }));
        sim.game.units.get_mut(unit).unwrap().movement =
            crate::readiness::individual_allowance(&sim.rules, &sim.game, unit);
        let jump = TacticalCommand::Jump { unit, to: exit };
        assert!(assert_residual_tactics(&sim, unit).contains(&jump));
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .known_plots
            .remove(&exit);
        assert!(!sim.player_view().unwrap().allows(&tactical(jump)).unwrap());
    }

    #[test]
    fn borrowed_paradrop_uses_charted_landing_and_disclosed_occupancy() {
        let mut sim = local_tactics_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let origin = PlotId(27);
        let destination = PlotId(29);
        let unit = add_unit(&mut sim.game, actor, origin, "spec_ops", 100);
        sim.game.units.get_mut(unit).unwrap().movement =
            crate::readiness::individual_allowance(&sim.rules, &sim.game, unit);
        work_tile(&mut sim, origin);
        work_tile(&mut sim, destination).owner = None;
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let drop = TacticalCommand::Paradrop {
            unit,
            to: destination,
        };
        assert!(assert_residual_tactics(&sim, unit).contains(&drop));

        let occupant = add_unit(&mut sim.game, rival, destination, "warrior", 100);
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert!(!assert_residual_tactics(&sim, unit).contains(&drop));
        assert!(
            !sim.player_view()
                .unwrap()
                .allows(&tactical(drop.clone()))
                .unwrap()
        );
        sim.game
            .units
            .get_mut(occupant)
            .unwrap()
            .promotions
            .insert("camouflage".into());
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert!(assert_residual_tactics(&sim, unit).contains(&drop));
        let action = tactical(drop);
        assert!(sim.player_view().unwrap().allows(&action).unwrap());
        let outcome = sim.execute(actor, action).unwrap();
        assert!(
            outcome
                .events
                .iter()
                .any(|event| event.contains("Paradrop aborted"))
        );
    }

    fn tactical(command: TacticalCommand) -> Command {
        Command::System(crate::systems::SystemCommand::Tactics(command))
    }

    fn promote(unit: UnitId, promotion: &str) -> Command {
        tactical(TacticalCommand::Promote {
            unit,
            promotion: promotion.into(),
        })
    }

    #[track_caller]
    fn assert_promotion_options(sim: &Simulator, unit: UnitId, expected: &[&str]) {
        let view = sim.player_view().unwrap();
        let space = view.action_space().unwrap();
        let advertised: Vec<_> = space
            .representative_commands()
            .into_iter()
            .filter_map(|command| match command {
                Command::System(crate::systems::SystemCommand::Tactics(
                    TacticalCommand::Promote {
                        unit: id,
                        promotion,
                    },
                )) if id == unit => Some(promotion),
                _ => None,
            })
            .collect();
        assert_eq!(advertised, expected);
        assert_eq!(view.promotion_options(unit).collect::<Vec<_>>(), expected);
        for key in ["battlecry", "tortoise", "commando", "volley", "unknown"] {
            assert_eq!(
                view.allows(&promote(unit, key)).unwrap(),
                expected.contains(&key)
            );
        }
        assert!(!view.allows(&Command::PromoteUnit { unit }).unwrap());
    }

    #[test]
    fn borrowed_promotions_follow_readiness_tree_and_retries() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let plot = PlotId(0);
        let unit = add_unit(&mut sim.game, actor, plot, "warrior", 40);
        let foreign = add_unit(&mut sim.game, PlayerId(1), plot, "warrior", 100);
        let dead = add_unit(&mut sim.game, actor, plot, "warrior", 0);
        sim.game.systems.environment.speed_percent = crate::setup::GameSpeed::Quick.percent();
        for id in [foreign, dead] {
            sim.game.units.get_mut(id).unwrap().promotion_ready = true;
            assert_promotion_options(&sim, id, &[]);
        }
        assert_promotion_options(&sim, UnitId(u32::MAX), &[]);

        let warrior = sim.game.units.get_mut(unit).unwrap();
        warrior.promotions.insert("battlecry".into());
        warrior.promotions.insert("authored_ability".into());
        warrior.experience = 44;
        sim.game.systems.tactics.promotion_levels.insert(unit, 1);
        assert_promotion_options(&sim, unit, &[]);
        sim.game.units.get_mut(unit).unwrap().experience = 45;
        assert_promotion_options(&sim, unit, &["tortoise", "commando"]);
        assert!(!sim.player_view().unwrap().is_visible(plot));

        sim.game.units.get_mut(unit).unwrap().experience = 0;
        crate::tactics::grant_free_promotion(&sim.rules, &mut sim.game, unit, 1).unwrap();
        assert_promotion_options(&sim, unit, &["tortoise", "commando"]);
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
        assert_promotion_options(&sim, unit, &[]);
        let command = promote(unit, "commando");
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, command.clone()).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        let warrior = sim.game.units.get_mut(unit).unwrap();
        warrior.movement = MovementPoints::ONE;
        warrior.promotion_ready = true;
        assert_promotion_options(&sim, unit, &["tortoise", "commando"]);
        sim.execute(actor, command.clone()).unwrap();
        let warrior = sim.game.units.get(unit).unwrap();
        assert_eq!(warrior.hp, 90);
        assert!(warrior.promotions.contains("commando"));
        assert_eq!(crate::tactics::free_promotion_count(&sim.game, unit), 1);
        assert_eq!(crate::tactics::promotion_level(&sim.game, unit), 2);
        assert_promotion_options(&sim, unit, &[]);
        assert!(sim.execute(actor, command).is_err());
        assert!(sim.execute(actor, Command::PromoteUnit { unit }).is_err());
    }

    fn upgrade_fixture() -> (Simulator, PlayerId, UnitId, PlotId) {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let plot = PlotId(0);
        add_defensive_city(&mut sim.game, actor, plot);
        remember_work_plot(&mut sim, plot);
        let unit = add_unit(&mut sim.game, actor, plot, "warrior", 100);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.insert("iron_working".into());
        player.gold.set_cents(11_000);
        player.resources.insert("iron".into(), 20);
        (sim, actor, unit, plot)
    }

    #[track_caller]
    fn assert_upgrade_option(sim: &Simulator, unit: UnitId, expected: bool) {
        let view = sim.player_view().unwrap();
        let command = Command::UpgradeUnit { unit };
        assert_eq!(view.upgrade_option(unit).is_some(), expected);
        assert_eq!(view.allows(&command).unwrap(), expected);
        assert_eq!(
            view.action_space().unwrap().availability(&command),
            expected.then_some(&Availability::Known)
        );
    }

    #[test]
    fn borrowed_upgrades_require_funds_levy_and_readiness() {
        let (mut sim, actor, unit, _) = upgrade_fixture();
        let command = Command::UpgradeUnit { unit };
        assert_upgrade_option(&sim, unit, true);
        let quote = sim.player_view().unwrap().upgrade_option(unit).unwrap();
        assert_eq!(quote.target, "swordsman");
        assert_eq!(quote.quote.gold, 11_000);
        assert_eq!(quote.quote.resource.unwrap().amount, 20);

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .gold
            .set_cents(10_999);
        assert_upgrade_option(&sim, unit, false);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold.set_cents(11_000);
        player.resources.insert("iron".into(), 19);
        assert_upgrade_option(&sim, unit, false);
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, command.clone()).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        let player = sim.game.players.get_mut(actor).unwrap();
        player.civilization = "hungary".into();
        player.leader = "matthias_corvinus".into();
        player.gold.set_cents(2_500);
        player.resources.insert("iron".into(), 5);
        sim.game
            .systems
            .diplomacy
            .levies
            .push(crate::diplomacy::ArmyLevy {
                city_state: PlayerId(1),
                controller: actor,
                units: vec![unit],
                expires: sim.game.turn + 30,
                paid: 0,
                returned: false,
                stock_turns_remaining: None,
            });
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
        assert_upgrade_option(&sim, unit, false);
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ONE;
        assert_upgrade_option(&sim, unit, true);
        let plan = sim.player_view().unwrap().upgrade_option(unit).unwrap();
        assert_eq!(plan.quote.gold, 2_500);
        let resource = plan.quote.resource.unwrap();
        assert_eq!((resource.resource.as_str(), resource.amount), ("iron", 5));
        sim.execute(actor, command).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(player.gold.cents(), 0);
        assert_eq!(player.resources["iron"], 0);
        assert_upgrade_option(&sim, unit, false);
    }

    #[test]
    fn borrowed_advancement_preserves_disclosed_territory_and_action_gates() {
        let (mut sim, actor, unit, plot) = upgrade_fixture();
        let rival = PlayerId(1);
        assert_ne!(actor, rival);
        let foreign = add_unit(&mut sim.game, rival, plot, "warrior", 100);
        assert_upgrade_option(&sim, foreign, false);
        assert_upgrade_option(&sim, UnitId(u32::MAX), false);
        sim.game.units.get_mut(unit).unwrap().promotion_ready = true;

        sim.game.board.get_mut(plot).unwrap().owner = Some(rival);
        let upgrade = Command::UpgradeUnit { unit };
        assert_upgrade_option(&sim, unit, true);
        assert!(sim.validate(actor, &upgrade).is_err());
        remember_work_plot(&mut sim, plot);
        assert_upgrade_option(&sim, unit, false);
        sim.game.players.get_mut(actor).unwrap().met.remove(&rival);
        sim.game.systems.diplomacy.alliances.insert(
            crate::model::Diplomacy::key(actor, rival),
            crate::diplomacy::Alliance {
                a: actor,
                b: rival,
                kind: crate::diplomacy::AllianceKind::Economic,
                experience: 0,
                until: sim.game.turn + 30,
                boost_elapsed: 0,
            },
        );
        assert_upgrade_option(&sim, unit, true);
        sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
        assert_upgrade_option(&sim, unit, false);
        sim.game.diplomacy.relation_mut(actor, rival).at_war = false;

        sim.game.systems.diplomacy.alliances.clear();
        sim.game.players.get_mut(rival).unwrap().kind = PlayerKind::CityState;
        sim.game.players.get_mut(actor).unwrap().met.insert(rival);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(rival, 3);
        assert_upgrade_option(&sim, unit, false);
        sim.game.systems.diplomacy.city_states.insert(
            rival,
            crate::diplomacy::CityState {
                identity: crate::diplomacy::CityStateIdentity::Geneva,
                category: crate::diplomacy::CityStateCategory::Scientific,
                quests: Default::default(),
            },
        );
        assert_upgrade_option(&sim, unit, true);
        sim.game.players.get_mut(actor).unwrap().met.remove(&rival);
        assert_upgrade_option(&sim, unit, false);
        sim.game.players.get_mut(actor).unwrap().met.insert(rival);

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&plot);
        assert_upgrade_option(&sim, unit, false);
        assert_promotion_options(&sim, unit, &["battlecry", "tortoise"]);
        remember_work_plot(&mut sim, plot);
        sim.game.trade_routes.insert(crate::trade::TradeRoute {
            owner: actor,
            origin: CityId(0),
            destination: CityId(1),
            trader: unit,
            path: vec![plot],
            path_domains: Vec::new(),
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
            started_turn: None,
        });
        assert_upgrade_option(&sim, unit, false);
        sim.game.trade_routes = Default::default();

        sim.game.systems.pending_captures.insert(
            CityId(0),
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        assert_upgrade_option(&sim, unit, true);
        assert_promotion_options(&sim, unit, &["battlecry", "tortoise"]);
        sim.game.systems.pending_captures.clear();
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .policies
            .insert("unknown_card".into());
        assert_upgrade_option(&sim, unit, false);
        assert_promotion_options(&sim, unit, &[]);
        sim.game.players.get_mut(actor).unwrap().policies.clear();
        sim.game.players.get_mut(actor).unwrap().alive = false;
        assert_upgrade_option(&sim, unit, false);
        assert_promotion_options(&sim, unit, &[]);
    }

    fn add_defensive_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            hp: 200,
            population: 1,
            territory: [plot].into(),
            ..Default::default()
        });
        let district = game.districts.insert(crate::model::District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            buildings: ["ancient_walls".to_owned()].into_iter().collect(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.players.get_mut(owner).unwrap().cities.push(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.district = Some(district);
        tile.owner = Some(owner);
        city
    }

    fn add_defensive_district(
        game: &mut Game,
        city: CityId,
        plot: PlotId,
    ) -> crate::ids::DistrictId {
        let district = game.districts.insert(crate::model::District {
            city,
            kind: DistrictKind::Encampment,
            plot,
            fortification: Some(Default::default()),
            ..Default::default()
        });
        let city = game.cities.get_mut(city).unwrap();
        city.districts.push(district);
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = Some(district);
        tile.owner = Some(city.owner);
        district
    }

    fn advertised_tactical_targets(
        view: &PlayerView<'_>,
        select: impl Fn(&TacticalCommand) -> Option<UnitId>,
    ) -> Vec<TacticalTarget> {
        let space = view.action_space().unwrap();
        space
            .families
            .iter()
            .filter_map(|family| match &family.choices {
                crate::action_space::ActionFamily::Tactics(commands) => Some(commands),
                _ => None,
            })
            .flatten()
            .filter_map(|order| {
                let target = select(order)?;
                let command = tactical(order.clone());
                let availability = match space.availability(&command)? {
                    Availability::Conditional { .. } => TacticalAvailability::Conditional,
                    Availability::Unconfirmed { .. } => TacticalAvailability::Unconfirmed,
                    Availability::Known => panic!("unexpected known tactical command {command:?}"),
                };
                assert_eq!(
                    view.allows(&command).unwrap(),
                    availability == TacticalAvailability::Conditional
                );
                Some(TacticalTarget {
                    target,
                    availability,
                })
            })
            .collect()
    }

    #[test]
    fn borrowed_defensive_strikes_report_targets_and_line_of_sight() {
        let mut sim = local_tactics_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let city = add_defensive_city(&mut sim.game, actor, PlotId(27));
        let district = add_defensive_district(&mut sim.game, city, PlotId(39));
        let foreign_city = add_defensive_city(&mut sim.game, rival, PlotId(38));
        let protected = add_unit(&mut sim.game, rival, PlotId(38), "warrior", 100);
        let first = add_unit(&mut sim.game, rival, PlotId(40), "warrior", 100);
        let second = add_unit(&mut sim.game, rival, PlotId(26), "slinger", 100);
        let fogged = add_unit(&mut sim.game, rival, PlotId(29), "warrior", 100);
        let concealed = add_unit(&mut sim.game, rival, PlotId(29), "warrior", 100);
        sim.game
            .units
            .get_mut(concealed)
            .unwrap()
            .promotions
            .insert("camouflage".into());
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert!(
            sim.game
                .players
                .get(actor)
                .unwrap()
                .visible
                .contains(&PlotId(29))
        );
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&PlotId(28));

        let city_site = FortifiedSiteId::City(city);
        let district_site = FortifiedSiteId::District(district);
        let city_command = |target| tactical(TacticalCommand::CityRangedAttack { city, target });
        let district_command =
            |target| tactical(TacticalCommand::DistrictRangedAttack { district, target });
        let view = sim.player_view().unwrap();
        let conditional = |target| TacticalTarget {
            target,
            availability: TacticalAvailability::Conditional,
        };
        let city_targets = [
            TacticalTarget {
                target: fogged,
                availability: TacticalAvailability::Unconfirmed,
            },
            conditional(first),
            conditional(second),
        ];
        let district_targets = [conditional(first), conditional(second), conditional(fogged)];
        assert_eq!(view.defensive_strike_options(city_site), city_targets);
        assert_eq!(
            view.defensive_strike_options(district_site),
            district_targets
        );
        assert_eq!(
            advertised_tactical_targets(&view, |c| match *c {
                TacticalCommand::CityRangedAttack { city: id, target } if id == city =>
                    Some(target),
                _ => None,
            }),
            city_targets
        );
        assert_eq!(
            advertised_tactical_targets(&view, |c| match *c {
                TacticalCommand::DistrictRangedAttack {
                    district: id,
                    target,
                } if id == district => Some(target),
                _ => None,
            }),
            district_targets
        );
        assert!(
            view.defensive_strike_options(FortifiedSiteId::City(foreign_city))
                .is_empty()
        );
        assert!(
            !view
                .allows(&tactical(TacticalCommand::CityRangedAttack {
                    city: foreign_city,
                    target: first,
                }))
                .unwrap()
        );
        for target in [protected, concealed] {
            assert!(!view.allows(&city_command(target)).unwrap());
            assert!(!view.allows(&district_command(target)).unwrap());
        }
        assert!(!view.allows(&city_command(fogged)).unwrap());

        // Current knowledge of an intervening mountain resolves the same ray as blocked.
        let player = sim.game.players.get_mut(actor).unwrap();
        player.visible.insert(PlotId(28));
        player.known_plots.get_mut(&PlotId(28)).unwrap().terrain = crate::model::Terrain::Mountain;
        assert!(
            !sim.player_view()
                .unwrap()
                .defensive_strike_options(city_site)
                .iter()
                .any(|entry| entry.target == fogged)
        );

        sim.game.systems.pending_captures.insert(
            CityId(100),
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        let view = sim.player_view().unwrap();
        assert!(view.allows(&city_command(first)).unwrap());
        assert!(view.allows(&district_command(first)).unwrap());
        sim.game.systems.pending_captures.clear();
        sim.execute(actor, city_command(second)).unwrap();
        sim.execute(actor, district_command(first)).unwrap();
        let view = sim.player_view().unwrap();
        assert!(view.defensive_strike_options(city_site).is_empty());
        assert!(view.defensive_strike_options(district_site).is_empty());
    }

    #[test]
    fn defensive_strike_readiness_preserves_site_order_and_victors_second_shot() {
        use crate::fortifications::{self, FortifiedSiteId::*};

        for authored in [false, true] {
            let mut sim = local_tactics_fixture();
            if authored {
                sim.game.ruleset_id = "authored-defensive-strikes".into();
                Arc::make_mut(&mut sim.rules).id = sim.game.ruleset_id.clone();
            }
            let actor = sim.game.active_player;
            let rival = PlayerId(1);
            let city = add_defensive_city(&mut sim.game, actor, PlotId(27));
            let district = add_defensive_district(&mut sim.game, city, PlotId(39));
            let other_city = add_defensive_city(&mut sim.game, actor, PlotId(64));
            let other_district = add_defensive_district(&mut sim.game, other_city, PlotId(65));
            let player = sim.game.players.get_mut(actor).unwrap();
            player.cities.reverse();
            player.governors.push(crate::model::Governor {
                kind: "victor".into(),
                city: Some(city),
                promotions: ["garrison_commander".into(), "embrasure".into()].into(),
                ..Default::default()
            });
            let target = add_unit(&mut sim.game, rival, PlotId(40), "giant_death_robot", 100);
            refresh_visibility(&sim.rules, &mut sim.game);

            let city_shot = tactical(TacticalCommand::CityRangedAttack { city, target });
            let district_shot =
                tactical(TacticalCommand::DistrictRangedAttack { district, target });
            let sites = |sim: &Simulator| {
                sim.player_view()
                    .unwrap()
                    .defensive_strike_sites()
                    .collect::<Vec<_>>()
            };
            let assert_strike = |sim: &Simulator, site, order: &Command, ready| {
                let view = sim.player_view().unwrap();
                assert_eq!(!view.defensive_strike_options(site).is_empty(), ready);
                assert_eq!(view.allows(order).unwrap(), ready);
                assert_eq!(sim.validate(actor, order).is_ok(), ready);
            };

            assert_eq!(
                sites(&sim),
                [
                    City(other_city),
                    City(city),
                    District(other_district),
                    District(district)
                ]
            );
            let without_district = [City(other_city), City(city), District(other_district)];
            let capacity = fortifications::capacity(&sim.rules, &sim.game, city);
            fortifications::outer_mut(&mut sim.game, District(district))
                .unwrap()
                .damage = capacity;
            assert_eq!(sites(&sim), without_district);
            assert_strike(&sim, District(district), &district_shot, false);
            fortifications::outer_mut(&mut sim.game, District(district))
                .unwrap()
                .damage = 0;
            assert_strike(&sim, District(district), &district_shot, true);
            sim.execute(actor, district_shot.clone()).unwrap();
            assert_strike(&sim, District(district), &district_shot, false);
            assert_eq!(sites(&sim), without_district);

            assert_strike(&sim, City(city), &city_shot, true);
            sim.execute(actor, city_shot.clone()).unwrap();
            assert_eq!(sites(&sim), without_district);
            let mut legacy = Simulator {
                rules: Arc::clone(&sim.rules),
                game: sim.game.clone(),
            };
            assert_eq!(
                legacy.game.systems.tactics.city_attack_counts.remove(&city),
                Some(1)
            );
            for sim in [&mut sim, &mut legacy] {
                assert_strike(sim, City(city), &city_shot, true);
                sim.execute(actor, city_shot.clone()).unwrap();
                assert_eq!(
                    sim.game.systems.tactics.city_attack_counts.get(&city),
                    Some(&2)
                );
                assert!(sim.game.units.get(target).is_some_and(|unit| unit.hp > 0));
                assert_strike(sim, City(city), &city_shot, false);
                assert_eq!(sites(sim), [City(other_city), District(other_district)]);
            }
        }
    }

    #[test]
    fn borrowed_civilian_capture_follows_movement_and_published_occupancy() {
        let mut sim = local_tactics_fixture();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let warrior = add_unit(&mut sim.game, actor, PlotId(27), "warrior", 100);
        sim.game.units.get_mut(warrior).unwrap().attacks_remaining = 1;
        let first = add_unit(&mut sim.game, rival, PlotId(28), "settler", 100);
        let second = add_unit(&mut sim.game, rival, PlotId(26), "builder", 100);
        let guard = add_unit(&mut sim.game, rival, PlotId(25), "warrior", 100);
        sim.game.units.get_mut(guard).unwrap().attacks_remaining = 1;
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let capture = |target| {
            tactical(TacticalCommand::CaptureCivilian {
                unit: warrior,
                target,
            })
        };
        let check = |sim: &Simulator, expected: &[UnitId]| {
            let view = sim.player_view().unwrap();
            let expected: Vec<_> = expected
                .iter()
                .map(|&target| TacticalTarget {
                    target,
                    availability: TacticalAvailability::Conditional,
                })
                .collect();
            assert_eq!(view.civilian_capture_options(warrior), expected);
            assert_eq!(
                advertised_tactical_targets(&view, |c| match *c {
                    TacticalCommand::CaptureCivilian { unit, target } if unit == warrior =>
                        Some(target),
                    _ => None,
                }),
                expected
            );
            assert!(
                !view
                    .allows(&tactical(TacticalCommand::CaptureCivilian {
                        unit: guard,
                        target: second,
                    }))
                    .unwrap()
            );
        };
        check(&sim, &[first, second]);

        sim.game.diplomacy.relation_mut(actor, rival).at_war = false;
        check(&sim, &[]);
        sim.game.diplomacy.relation_mut(actor, rival).at_war = true;

        sim.game.active_player = rival;
        let mut session = sim.decision_session();
        session
            .execute(
                rival,
                Command::MoveUnit {
                    unit: guard,
                    to: PlotId(26),
                },
            )
            .unwrap();
        session
            .execute(
                rival,
                Command::MoveUnit {
                    unit: first,
                    to: PlotId(29),
                },
            )
            .unwrap();
        drop(session);
        sim.game.active_player = actor;
        check(&sim, &[]);
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&capture(first)).unwrap());
        assert!(!view.allows(&capture(second)).unwrap());
    }

    fn advertised_orders(space: &crate::action_space::ActionSpace, id: UnitId) -> Vec<Command> {
        space
            .representative_commands()
            .into_iter()
            .filter(|command| unit_orders::unit(command) == Some(id))
            .collect()
    }

    #[test]
    fn borrowed_unit_orders_keep_primitive_order_and_availability() {
        let mut sim = unit_order_fixture();
        let actor = sim.game.active_player;
        let warrior = add_unit(&mut sim.game, actor, PlotId(0), "warrior", 65);
        let galley_plot = PlotId(1);
        *sim.game.board.get_mut(galley_plot).unwrap() = Plot {
            terrain: crate::model::Terrain::Coast,
            owner: Some(actor),
            ..Plot::default()
        };
        let galley = add_unit(&mut sim.game, actor, galley_plot, "galley", 75);
        let scout = add_unit(&mut sim.game, actor, PlotId(2), "scout", 100);
        sim.game.units.get_mut(scout).unwrap().standing_order = StandingOrder::Sleep;
        sim.game.units.get_mut(scout).unwrap().movement = MovementPoints::ZERO;
        let view = sim.player_view().unwrap();
        let space = view.action_space().unwrap();
        for (unit, expected) in [
            (
                warrior,
                vec![
                    Command::SkipUnit { unit: warrior },
                    Command::FortifyUnit { unit: warrior },
                    Command::FortifyUntilHealed { unit: warrior },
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
                    Command::AlertUnit { unit: scout },
                    Command::WakeUnit { unit: scout },
                    Command::DisbandUnit { unit: scout },
                    Command::AutomateExploration { unit: scout },
                ],
            ),
        ] {
            assert_eq!(expected, advertised_orders(&space, unit));
            assert_eq!(expected, view.unit_order_options(unit).collect::<Vec<_>>());
            for order in expected {
                assert_eq!(space.availability(&order), Some(&Availability::Known));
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
    fn borrowed_unit_orders_keep_actor_scope_during_stock_capture() {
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
            started_turn: None,
        });
        let view = sim.player_view().unwrap();
        for unit in [trader, foreign, UnitId(u32::MAX)] {
            assert_eq!(view.unit_order_options(unit).count(), 0);
            assert!(!view.allows(&Command::SkipUnit { unit }).unwrap());
            assert!(!view.allows(&Command::DisbandUnit { unit }).unwrap());
        }
        let skip = Command::SkipUnit { unit: warrior };
        assert!(view.allows(&skip).unwrap());
        let checked_skip = sim.validate(actor, &skip);
        sim.game.systems.pending_captures.insert(
            CityId(0),
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: rival,
            },
        );
        let view = sim.player_view().unwrap();
        assert!(view.unit_order_options(warrior).any(|order| order == skip));
        assert!(view.allows(&skip).unwrap());
        assert_eq!(sim.validate(actor, &skip), checked_skip);

        sim.game.systems.pending_captures.clear();
        sim.game.trade_routes = Default::default();
        sim.game.players.get_mut(actor).unwrap().alive = false;
        let view = sim.player_view().unwrap();
        assert_eq!(view.unit_order_options(warrior).count(), 0);
        assert!(!view.allows(&skip).unwrap());
        assert!(advertised_orders(&view.action_space().unwrap(), warrior).is_empty());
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
        let advertised = b.action_space().unwrap();
        for unit in [warrior, scout] {
            let skip = Command::SkipUnit { unit };
            assert!(a.allows(&skip).unwrap());
            assert!(b.allows(&skip).unwrap());
            let choices = a.unit_order_options(unit).collect::<Vec<_>>();
            assert_eq!(choices, b.unit_order_options(unit).collect::<Vec<_>>());
            assert_eq!(choices, advertised_orders(&advertised, unit));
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
        assert!(!advertised_orders(&view.action_space().unwrap(), warrior).contains(&skip));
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
            serde_json::to_vec(&a.action_space().unwrap()).unwrap(),
            serde_json::to_vec(&b.action_space().unwrap()).unwrap()
        );
    }
}
