use super::{
    MovementScorePlots, NpcPolicy, PolicyFacts, ScoutRoutes, npc_unit_order_selectable,
    npc_unit_ready, selectable_defensive_strikes,
    tournament::{Family, Rank, SelectionWork, Tournament},
    unit_ready,
};
use crate::{
    action_space::{ActionFamily, Availability, Family as ActionOptions},
    engine::{AttackMode, AttackTarget, Command, Currency, Error, Obligation},
    ids::{CityId, PlotId, UnitId},
    model::{PlayerKind, Production, Unit},
    player_view::{PlayerView, TacticalAvailability},
    research::ResearchKind,
    rng::Rng,
    systems::SystemCommand,
    tactics::{Command as Tactical, borrowed::UnitOptionGroups},
    unit_orders::policy::{Kind as UnitOrderKind, Order as UnitOrder},
};
use std::cell::OnceCell;

#[derive(Default)]
pub(super) struct BorrowedChoices {
    pub(super) commands: Vec<Command>,
    pub(super) ranked: bool,
}

pub(super) enum OptionalChoice {
    Tournament,
    Ordered(Best),
    Forced(Command, bool),
}

impl OptionalChoice {
    pub(super) fn count(&self, tournament: &Option<Tournament>) -> usize {
        match self {
            Self::Tournament => tournament.as_ref().unwrap().rank().count,
            Self::Ordered(best) => best.winners.len(),
            Self::Forced(_, _) => 1,
        }
    }

    pub(super) fn command(&self, index: usize, tournament: &Option<Tournament>) -> Command {
        match self {
            Self::Tournament => tournament.as_ref().unwrap().command(index),
            Self::Ordered(best) => best.winners[index].command(),
            Self::Forced(command, _) => command.clone(),
        }
    }
}

impl NpcPolicy {
    #[cfg(test)]
    pub(super) fn borrowed_choices(&self, view: &PlayerView<'_>) -> Result<BorrowedChoices, Error> {
        if let Some(required) = self.borrowed_required(view)? {
            return Ok(required);
        }
        let mut tree = None;
        let choice = self.borrowed_optional(view, &mut tree, true, None);
        let commands = (0..choice.count(&tree))
            .map(|index| choice.command(index, &tree))
            .collect();
        Ok(BorrowedChoices {
            commands,
            ranked: true,
        })
    }

    pub(super) fn borrowed_required(
        &self,
        view: &PlayerView<'_>,
    ) -> Result<Option<BorrowedChoices>, Error> {
        let fixed = |commands| BorrowedChoices {
            commands,
            ..Default::default()
        };
        if !view.is_alive() {
            return Ok(Some(BorrowedChoices::default()));
        }
        let obligations = view.obligations();
        if let Some(commands) = view.captured_city_options() {
            return Ok(Some(fixed(commands)));
        }
        if obligations.contains(&Obligation::PolicyLoadout) {
            let loadout = view.policy_loadout_options()?;
            let mut commands: Vec<_> = view.government_orders().collect();
            commands.extend(
                loadout.and_then(|options| {
                    ActionFamily::PolicyLoadout(options).sample(&mut Rng::new(0))
                }),
            );
            return Ok(Some(fixed(commands)));
        }
        if !obligations.is_empty() {
            let mut commands = required_orders(view);
            if self.activation.current == Some((view.turn(), view.player())) {
                commands.retain(|command| self.activation.can_attempt_production(command));
            }
            if !commands.is_empty() {
                return Ok(Some(fixed(commands)));
            }
        }
        if self.activation.current == Some((view.turn(), view.player()))
            && self.activation.count >= self.activation.budget
        {
            if let Some(wander) = view
                .npc_wander_near_camp_orders()
                .find(|order| self.activation.unused(order))
            {
                return Ok(Some(fixed(vec![wander])));
            }
            if view.kind() == PlayerKind::FreeCities
                && let Some(skip) =
                    free_city_worker_skip(view, &view.npc_policy_facts(), |command| {
                        self.unused_unit_order(command)
                    })
            {
                return Ok(Some(fixed(vec![skip])));
            }
            return Ok(Some(fixed(view.end_turn_option().into_iter().collect())));
        }
        Ok(None)
    }

    pub(super) fn borrowed_optional(
        &self,
        view: &PlayerView<'_>,
        tournament: &mut Option<Tournament>,
        eager: bool,
        mut stats: Option<&mut SelectionWork>,
    ) -> OptionalChoice {
        let facts = view.npc_policy_facts();
        let current = self.activation.current == Some((view.turn(), view.player()));
        let rebuilding = tournament.is_none();
        let tree = tournament.get_or_insert_with(|| Tournament::for_view(view));
        if let Some(stats) = stats.as_deref_mut() {
            stats.rebuilds += usize::from(rebuilding);
            stats.roster_units += tree.units.len();
        }
        let allowed_from = |ready_source, command: &Command| {
            Self::optional_useful(&facts, command)
                && npc_unit_ready(command, |id| {
                    ready_source == Some(id) || unit_ready(&facts, id)
                })
                && (!current || self.activation.unused(command))
        };
        let allowed = |command: &Command| allowed_from(None, command);
        let allowed_unit_order = |order: UnitOrder| {
            npc_unit_order_selectable(order.kind) && (!current || self.unused_unit_order(order))
        };
        let score_unit_order = |order: UnitOrder| Self::score_unit_order(facts.kind(), order.kind);
        let movement_plots = MovementScorePlots::default();
        let no_routes = ScoutRoutes::default();
        let score = |command: &Command| Self::score(&facts, command, &no_routes, &movement_plots);
        let rank = |orders: Vec<_>| Best::from_orders(orders, &allowed, &score);
        let Some(tactics) = view.tactical_orders() else {
            return OptionalChoice::Ordered(Best::default());
        };

        let research = ResearchKind::ALL.map(|kind| {
            if facts.needs_research(kind) {
                view.research_options(kind)
            } else {
                Vec::new()
            }
        });
        let [mut direct, mut destinations] = [Best::default(), Best::default()];
        direct.extend(
            research
                .iter()
                .flatten()
                .filter(|c| is_direct_research(c))
                .cloned(),
            &allowed,
            &score,
        );
        destinations.extend(
            research
                .into_iter()
                .flatten()
                .filter(|c| matches!(c, Command::ChooseResearchDestination { .. })),
            &allowed,
            &score,
        );
        tree.replace(Tournament::DIRECT, direct);
        tree.replace(Tournament::DESTINATION, destinations);
        tree.replace(Tournament::QUESTS, Best::default());
        tree.replace(Tournament::PRODUCTION, Best::default());
        let has_captures = view.npc_has_civilian_capture_contacts();
        let strike_orders = view.npc_has_defensive_strike_contacts().then(|| {
            selectable_defensive_strikes(view).filter(|command| match command {
                Command::System(SystemCommand::Tactics(
                    Tactical::DistrictRangedAttack { target, .. }
                    | Tactical::CityRangedAttack { target, .. },
                )) => view.npc_attack_unit_owner_disclosed(*target),
                _ => false,
            })
        });
        tree.replace(
            Tournament::STRIKES,
            Best::from_orders(strike_orders.into_iter().flatten(), &allowed, &score),
        );

        for position in 0..tree.ready_len() {
            let (index, id) = tree.ready_unit(position);
            let state = view.owned_unit(id).unwrap();
            let eligible = unit_ready(&facts, id)
                && !view.npc_assigned_builder(id)
                && !view.npc_spent_free_city_defender(id)
                && !view.npc_assigned_city_defender(id)
                && !view.npc_free_city_worker(state);
            tree.set_eligible(index, eligible);
            if !eligible {
                continue;
            }
            if tree.needs(Family::Hold, index) {
                if let Some(stats) = stats.as_deref_mut() {
                    stats.holds += 1;
                }
                let mut best = Best::default();
                best.extend_unit_orders(
                    view.npc_attention_orders(id, allowed_unit_order),
                    score_unit_order,
                );
                tree.refresh(Family::Hold, index, best);
            }
            if tree.needs(Family::Work, index) {
                if let Some(stats) = stats.as_deref_mut() {
                    stats.work += 1;
                }
                let work = view
                    .may_offer_worker_options(id, state)
                    .then(|| view.worker_options(id));
                tree.refresh(
                    Family::Work,
                    index,
                    Best::from_orders(
                        work.into_iter().flatten().filter(|order| {
                            matches!(
                                order,
                                Command::ImproveTile { .. } | Command::RepairTile { .. }
                            )
                        }),
                        |command| allowed_from(Some(id), command),
                        &score,
                    ),
                );
            }
            if tree.needs(Family::Attack, index) {
                if let Some(stats) = stats.as_deref_mut() {
                    stats.attacks += 1;
                }
                tree.refresh(
                    Family::Attack,
                    index,
                    self.rank_attacks(view, &facts, id, state, current),
                );
            }
            let groups = UnitOptionGroups {
                known: tree.needs(Family::Known, index),
                paradrop: tree.needs(Family::Paradrop, index),
                conditional: tree.needs(Family::Conditional, index),
            };
            if groups.known || groups.paradrop || groups.conditional {
                if let Some(stats) = stats.as_deref_mut() {
                    stats.tactics += 1;
                }
                let options = tactics.options_for(id, groups, Some(&tree.units));
                let allowed = |command: &Command| allowed_from(Some(id), command);
                if groups.known {
                    let mut known =
                        Best::from_orders(promotions(view, id, state), &allowed, &score);
                    known.extend(options.known.into_iter().map(tactical), &allowed, &score);
                    tree.refresh(Family::Known, index, known);
                }
                if groups.paradrop {
                    tree.refresh(
                        Family::Paradrop,
                        index,
                        Best::from_orders(
                            options.paradrop.into_iter().map(tactical),
                            &allowed,
                            &score,
                        ),
                    );
                }
                if groups.conditional {
                    let mut conditional = Best::from_orders(
                        options.before_capture.into_iter().map(tactical),
                        &allowed,
                        &score,
                    );
                    if has_captures {
                        conditional.extend(captures(view, id, state), &allowed, &score);
                    }
                    conditional.extend(
                        options.after_capture.into_iter().map(tactical),
                        &allowed,
                        &score,
                    );
                    tree.refresh(Family::Conditional, index, conditional);
                }
            }
        }

        let used_moves = OnceCell::new();
        let founders = OnceCell::new();
        let mut movement_floor = tree.rank().score;
        for position in 0..tree.ready_len() {
            let (index, id) = tree.ready_unit(position);
            if !tree.eligible(index) || !tree.needs(Family::Move, index) {
                continue;
            }
            let state = view.owned_unit(id).unwrap();
            let mut best = Best::default();
            let can_found = founders
                .get_or_init(|| view.eligible_founders())
                .binary_search(&id)
                .is_ok();
            if eager || can_found || view.npc_move_can_tie(&facts, id, state, movement_floor) {
                let mut destinations = Vec::new();
                let used_moves = used_moves.get_or_init(|| {
                    UsedMoves::new(current.then_some(self.activation.used.as_slice()))
                });
                view.visit_move_unit_destinations(
                    id,
                    |to| !used_moves.contains(id, to),
                    |to| destinations.push(to),
                );
                if let Some(stats) = stats.as_deref_mut() {
                    stats.navigation += 1;
                    stats.movement_scores += destinations.len();
                }
                let routes = ScoutRoutes::for_unit(&facts, id, &destinations);
                for to in destinations {
                    best.offer(
                        Self::score_move(&facts, id, to, &routes, &movement_plots),
                        Candidate::Move(id, to),
                    );
                }
            } else {
                if let Some(stats) = stats.as_deref_mut() {
                    stats.bounded_navigation += 1;
                }
                continue;
            }
            if can_found {
                best.extend(
                    [Command::FoundCity {
                        settler: id,
                        name: view.founding_option(id).suggested_name,
                    }],
                    |command| allowed_from(Some(id), command),
                    &score,
                );
            }
            movement_floor = movement_floor.max(best.rank().score);
            tree.refresh(Family::Move, index, best);
        }

        if tree.rank().score <= 7100 {
            let mut production = Best::default();
            let cities = city_ids(view, |id| facts.needs_production(id));
            if let Some(stats) = stats.as_deref_mut() {
                stats.production_cities += cities.len();
            }
            let has_builder = !cities.is_empty() && facts.has_builder();
            view.npc_visit_productions(cities, false, |city, item, _| {
                if let Some(stats) = stats.as_deref_mut() {
                    stats.production_items += 1;
                }
                if !current
                    || !self.activation.production_rejected(city, &item)
                        && !self.activation.used.iter().any(|command| {
                            matches!(command, Command::SetProduction { city: used_city, production }
                            if *used_city == city && production == &item)
                        })
                {
                    production.offer(
                        Self::score_production(&item, || has_builder),
                        Candidate::Production(city, item),
                    );
                }
            });
            tree.replace(Tournament::PRODUCTION, production);
        }
        if tree.rank().score <= 2000 && view.kind() == PlayerKind::CityState {
            tree.replace(Tournament::QUESTS, rank(view.npc_quest_orders()));
        }
        let highest = tree.rank().score;
        if highest <= 600
            && let Some(wander) = view.npc_wander_near_camp_orders().find(&allowed)
        {
            return OptionalChoice::Forced(wander, false);
        }
        if highest > 0 {
            return OptionalChoice::Tournament;
        }
        if view.kind() == PlayerKind::FreeCities
            && let Some(skip) = free_city_worker_skip(view, &facts, allowed_unit_order)
        {
            return OptionalChoice::Forced(skip, true);
        }

        let units = tree
            .eligible_units()
            .map(|id| (id, view.owned_unit(id).unwrap()));
        let mut best = Best::default();
        rank_residual_base(
            view,
            units,
            &mut best,
            allowed_from,
            &score,
            allowed_unit_order,
            score_unit_order,
        );
        tree.merge_families(Family::Move, Family::Move, &mut best);
        best.extend(view.npc_environment_orders(), &allowed, &score);
        best.extend(view.npc_city_economy_orders(true), &allowed, &score);
        tree.merge_families(Family::Attack, Family::Conditional, &mut best);
        best.merge_ref(tree.leaf(Tournament::STRIKES));
        rank_residual_domains(view, &mut best, &allowed, &score);
        best.merge_ref(tree.leaf(Tournament::PRODUCTION));
        let mut last_city = None;
        view.npc_visit_purchases(|city, item, currency| {
            if let Some(stats) = stats.as_deref_mut() {
                stats.purchase_cities += usize::from(last_city != Some(city));
                stats.purchase_items += 1;
                last_city = Some(city);
            }
            if !current || !self.activation.used.iter().any(|command| {
                matches!(command, Command::Purchase { city: used_city, item: used_item, currency: used_currency }
                    if *used_city == city && used_item == &item && *used_currency == currency)
            }) {
                let score = match &item {
                    Production::Unit(order) if order.kind == crate::model::UnitKind::Settler => -10000,
                    _ => 0,
                };
                best.offer(score, Candidate::Purchase(city, item, currency));
            }
        });
        OptionalChoice::Ordered(best)
    }

    fn unused_unit_order(&self, order: UnitOrder) -> bool {
        !self
            .activation
            .used
            .iter()
            .any(|command| UnitOrder::from_command(command) == Some(order))
    }
}

// Free City Builders have no improvement planner. Homeland skips them.
fn free_city_worker_skip(
    view: &PlayerView<'_>,
    facts: &PolicyFacts<'_>,
    allowed: impl Fn(UnitOrder) -> bool,
) -> Option<Command> {
    view.owned_units()
        .filter(|&(id, unit)| {
            unit.hp > 0 && view.npc_free_city_worker(unit) && unit_ready(facts, id)
        })
        .filter_map(|(unit, _)| {
            view.npc_unit_order_options(unit, |order| {
                order.kind == UnitOrderKind::Skip && allowed(order)
            })
            .next()
        })
        .min_by_key(|order| order.unit)
        .map(UnitOrder::command)
}

fn city_ids(view: &PlayerView<'_>, select: impl Fn(CityId) -> bool) -> Vec<CityId> {
    let mut ids: Vec<_> = view
        .owned_cities()
        .map(|(id, _)| id)
        .filter(|&id| select(id))
        .collect();
    ids.sort_unstable();
    ids
}

fn is_direct_research(command: &Command) -> bool {
    matches!(
        command,
        Command::ChooseResearch { .. } | Command::ChooseCivic { .. }
    )
}

#[derive(Default)]
struct UsedMoves(Vec<(UnitId, PlotId)>);

impl UsedMoves {
    fn new(used: Option<&[Command]>) -> Self {
        let mut moves: Vec<_> = used
            .into_iter()
            .flatten()
            .filter_map(|command| match command {
                Command::MoveUnit { unit, to } => Some((*unit, *to)),
                _ => None,
            })
            .collect();
        moves.sort_unstable();
        Self(moves)
    }

    fn contains(&self, unit: UnitId, to: PlotId) -> bool {
        self.0.binary_search(&(unit, to)).is_ok()
    }
}

#[derive(Clone)]
pub(super) enum Candidate {
    Move(UnitId, PlotId),
    Attack(UnitId, AttackMode, AttackTarget),
    Production(CityId, Production),
    Purchase(CityId, Production, Currency),
    UnitOrder(UnitOrder),
    Order(Box<Command>),
}

impl From<Command> for Candidate {
    fn from(command: Command) -> Self {
        match UnitOrder::from_command(&command) {
            Some(order) => Self::UnitOrder(order),
            None => Self::Order(Box::new(command)),
        }
    }
}

impl Candidate {
    pub(super) fn command(&self) -> Command {
        match self {
            Self::Move(unit, to) => Command::MoveUnit {
                unit: *unit,
                to: *to,
            },
            Self::Attack(attacker, mode, target) => Command::Attack {
                attacker: *attacker,
                mode: *mode,
                target: *target,
            },
            Self::Production(city, item) => Command::SetProduction {
                city: *city,
                production: item.clone(),
            },
            Self::Purchase(city, item, currency) => Command::Purchase {
                city: *city,
                item: item.clone(),
                currency: *currency,
            },
            Self::UnitOrder(order) => order.command(),
            Self::Order(command) => command.as_ref().clone(),
        }
    }
}

pub(super) struct Best {
    score: i64,
    pub(super) winners: Vec<Candidate>,
}

impl Default for Best {
    fn default() -> Self {
        Self {
            score: i64::MIN,
            winners: Vec::new(),
        }
    }
}

impl Best {
    fn from_orders(
        orders: impl IntoIterator<Item = Command>,
        allowed: impl Fn(&Command) -> bool,
        score: impl Fn(&Command) -> i64,
    ) -> Self {
        let mut best = Self::default();
        best.extend(orders, allowed, score);
        best
    }

    fn extend(
        &mut self,
        orders: impl IntoIterator<Item = Command>,
        allowed: impl Fn(&Command) -> bool,
        score: impl Fn(&Command) -> i64,
    ) {
        for command in orders.into_iter().filter(allowed) {
            let score = score(&command);
            if score >= self.score {
                self.offer(score, command.into());
            }
        }
    }

    fn extend_unit_orders(
        &mut self,
        orders: impl Iterator<Item = UnitOrder>,
        score: impl Fn(UnitOrder) -> i64,
    ) {
        for order in orders {
            self.offer(score(order), Candidate::UnitOrder(order));
        }
    }

    pub(super) fn offer(&mut self, score: i64, candidate: Candidate) {
        if score > self.score {
            self.score = score;
            self.winners.clear();
        }
        if score == self.score {
            self.winners.push(candidate);
        }
    }

    pub(super) fn rank(&self) -> Rank {
        Rank {
            score: self.score,
            count: self.winners.len(),
        }
    }

    pub(super) fn merge_ref(&mut self, other: &Self) {
        if other.score > self.score {
            self.score = other.score;
            self.winners.clear();
        }
        if other.score == self.score {
            self.winners.extend(other.winners.iter().cloned());
        }
    }
}

impl NpcPolicy {
    fn rank_attacks(
        &self,
        view: &PlayerView<'_>,
        facts: &PolicyFacts<'_>,
        attacker: UnitId,
        unit: &Unit,
        current: bool,
    ) -> Best {
        let mut best = Best::default();
        if unit.attacks_remaining == 0 || !view.has_ordinary_attack_modes(unit) {
            return best;
        }
        let defends = matches!(facts.kind(), PlayerKind::CityState | PlayerKind::FreeCities);
        view.visit_npc_confirmed_attacks(attacker, |mode, target, defender| {
            if defends && defender.city {
                return;
            }
            if current && self.activation.used.iter().any(|command| {
                matches!(command, Command::Attack { attacker: id, mode: used_mode, target: used_target }
                    if *id == attacker && *used_mode == mode && *used_target == target)
            }) {
                return;
            }
            if !view.npc_disclosed_owner(defender.owner) {
                return;
            }
            let score = facts
                .attack_mission_score(attacker, || defender.city)
                .unwrap_or_else(|| 9000 - i64::from(defender.hp.unwrap_or(200)));
            best.offer(score, Candidate::Attack(attacker, mode, target));
        });
        best
    }
}

fn promotions<'a>(
    view: &'a PlayerView<'_>,
    unit: UnitId,
    state: &Unit,
) -> impl Iterator<Item = Command> + 'a {
    view.may_offer_promotion_options(unit, state)
        .then_some(())
        .into_iter()
        .flat_map(move |_| view.promotion_options(unit))
        .map(move |promotion| tactical(Tactical::Promote { unit, promotion }))
}

fn captures(view: &PlayerView<'_>, unit: UnitId, state: &Unit) -> impl Iterator<Item = Command> {
    let targets = if view.may_offer_civilian_captures(unit, state) {
        view.npc_capture_options(unit)
    } else {
        Vec::new()
    };
    targets.into_iter().filter_map(move |target| {
        (target.availability == TacticalAvailability::Conditional
            && view.npc_attack_unit_owner_disclosed(target.target))
        .then_some(tactical(Tactical::CaptureCivilian {
            unit,
            target: target.target,
        }))
    })
}

fn tactical(command: Tactical) -> Command {
    Command::System(SystemCommand::Tactics(command))
}

fn required_orders(view: &PlayerView<'_>) -> Vec<Command> {
    let obligations = view.obligations();
    let mut tracks: Vec<_> = ResearchKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let need = match kind {
                ResearchKind::Technology => Obligation::Research,
                ResearchKind::Civic => Obligation::Civic,
            };
            if !obligations.contains(&need) {
                return None;
            }
            let mut orders = view.research_options(kind);
            orders.retain(|command| need.resolves(command));
            Some(orders)
        })
        .collect();
    // A family's first direct choice sets its position in the primitive stream.
    tracks.sort_by_key(|orders| !orders.first().is_some_and(is_direct_research));
    let mut commands: Vec<_> = tracks.into_iter().flatten().collect();
    if !commands.is_empty() {
        return commands;
    }

    let needs_congress = obligations.contains(&Obligation::Congress);
    let mut rng = if needs_congress {
        representative_rng(view)
    } else {
        Rng::new(0)
    };
    let mut sample = |family: &ActionFamily| family.sample(&mut rng);
    commands.extend(representatives(view.dedication_options(), &mut sample));
    if needs_congress {
        commands.extend(representatives(
            view.required_congress_options(),
            &mut sample,
        ));
    }
    commands.extend(representatives(
        obligations.iter().filter_map(|need| match need {
            Obligation::Defection(city) => view.defection_options(*city),
            Obligation::GreatPerson(class) => view.reserved_great_person_options(*class),
            Obligation::ArtifactOrigin => view.artifact_origin_options(),
            _ => None,
        }),
        sample,
    ));
    // The observation advertises spy orders in owned unit ID order.
    let mut spies: Vec<_> = obligations
        .iter()
        .filter_map(|need| match need {
            Obligation::SpyEscape(spy) => Some(*spy),
            _ => None,
        })
        .collect();
    spies.sort_unstable();
    commands.extend(
        spies
            .into_iter()
            .flat_map(|spy| view.spy_escape_options(spy))
            .map(|order| Command::System(SystemCommand::Espionage(order))),
    );
    let cities = city_ids(view, |city| {
        obligations.contains(&Obligation::Production(city))
    });
    commands.extend(view.npc_production_orders(cities, true));
    commands.retain(|command| obligations.iter().any(|need| need.resolves(command)));
    commands
}

fn policy_loadout_representative(view: &PlayerView<'_>, rng: &mut Rng) -> Option<Command> {
    ActionFamily::PolicyLoadout(view.policy_loadout_options().ok().flatten()?).sample(rng)
}

fn representative_rng(view: &PlayerView<'_>) -> Rng {
    let mut rng = Rng::new(0);
    let _ = policy_loadout_representative(view, &mut rng);
    let mut units: Vec<_> = view.owned_units().map(|(id, _)| id).collect();
    units.sort_unstable();
    // Move To is excluded by NPC ranking, but its representative still
    // advances the temporary stream before later compound domains.
    for unit in units {
        let _ = rng.below(view.move_to_suggestions(unit).len() as u32);
    }
    rng
}

fn rank_residual_base<'a>(
    view: &PlayerView<'_>,
    units: impl Iterator<Item = (UnitId, &'a Unit)> + Clone,
    best: &mut Best,
    allowed_from: impl Fn(Option<UnitId>, &Command) -> bool,
    score: impl Fn(&Command) -> i64,
    allowed_unit_order: impl Fn(UnitOrder) -> bool + Copy,
    score_unit_order: impl Fn(UnitOrder) -> i64,
) {
    // An eligible research choice would have skipped this fallback.
    let allowed = |command: &Command| allowed_from(None, command);
    best.extend(view.government_orders(), allowed, &score);
    for (id, _) in units.clone() {
        best.extend_unit_orders(
            view.npc_unit_order_options(id, allowed_unit_order),
            &score_unit_order,
        );
    }
    best.extend(view.npc_city_economy_orders(false), allowed, &score);
    best.extend(view.end_turn_option(), allowed, &score);

    let mut harvest = Vec::new();
    for (id, unit) in units.clone() {
        if !view.may_offer_worker_options(id, unit) {
            continue;
        }
        for command in view.worker_options(id) {
            if !allowed_from(Some(id), &command) {
                continue;
            }
            if matches!(
                command,
                Command::HarvestResource { .. } | Command::RemoveImprovement { .. }
            ) {
                harvest.push(command);
            } else {
                best.offer(score(&command), command.into());
            }
        }
    }
    for (id, unit) in units {
        if view.may_offer_upgrade_option(unit) && view.upgrade_option(id).is_some() {
            best.extend(
                [Command::UpgradeUnit { unit: id }],
                |command| allowed_from(Some(id), command),
                &score,
            );
        }
    }
    best.extend(harvest, |_| true, &score);
    best.extend(
        policy_loadout_representative(view, &mut Rng::new(0)),
        allowed,
        score,
    );
}

fn rank_residual_domains(
    view: &PlayerView<'_>,
    best: &mut Best,
    allowed: impl Fn(&Command) -> bool,
    score: impl Fn(&Command) -> i64,
) {
    use crate::{
        air::Command as Air, culture::Command as Culture, espionage::Command as Spy,
        rock_bands::Command as Band,
    };

    // Only sampled families need the earlier draws from the public action space.
    let mut rng = None;
    let mut sample =
        |family: &ActionFamily| family.sample(rng.get_or_insert_with(|| representative_rng(view)));
    if let Some(choices) = view.civilization_choices() {
        let mut conditional = Vec::new();
        let civilization = |command| Command::System(SystemCommand::Civilization(command));
        // Civilization advertises all known orders before conditional ones.
        for unit in choices.optional_unit_ids() {
            let [known, uncertain] = choices.local_options(unit).into_buckets();
            best.extend(known.into_iter().map(civilization), &allowed, &score);
            conditional.extend(uncertain.into_iter().map(civilization));
        }
        best.extend(conditional, &allowed, &score);
    }
    best.extend(
        representatives(view.congress_options(), &mut sample),
        &allowed,
        &score,
    );

    let mut culture: Vec<_> = view
        .culture_scopes()
        .into_iter()
        .flat_map(|scope| view.culture_options(scope))
        .filter(|choice| !matches!(choice.availability, Availability::Unconfirmed { .. }))
        .collect();
    culture.sort_by_key(|choice| {
        let group = match choice.command {
            Culture::Pass { .. } | Culture::Recruit { .. } => 0,
            Culture::PurchaseNaturalist { .. } => 1,
            Culture::PlaceProduct { .. } => 2,
            Culture::MovePerson { .. }
            | Culture::SkipPerson { .. }
            | Culture::SleepPerson { .. }
            | Culture::WakePerson { .. }
            | Culture::DisbandPerson { .. }
            | Culture::TransferPerson { .. }
            | Culture::Activate { .. }
            | Culture::CreateCorporation { .. } => 3,
            Culture::MoveWork { .. } | Culture::SwapWorks { .. } => 4,
            Culture::Excavate { .. }
            | Culture::Dig { .. }
            | Culture::ChooseArtifactOrigin { .. }
            | Culture::FoundPark { .. }
            | Culture::BuildIndustry { .. } => 5,
        };
        (choice.availability != Availability::Known, group)
    });
    best.extend(
        culture
            .into_iter()
            .map(|choice| Command::System(SystemCommand::Culture(choice.command))),
        &allowed,
        &score,
    );
    let mut bands: Vec<_> = representatives(
        view.rock_band_scopes()
            .into_iter()
            .flat_map(|scope| view.rock_band_scope_options(scope)),
        &mut sample,
    )
    .collect();
    bands.sort_by_key(|command| match command {
        Command::System(SystemCommand::RockBand(Band::Purchase { .. })) => 0,
        Command::System(SystemCommand::RockBand(Band::Name { .. })) => 1,
        Command::System(SystemCommand::RockBand(Band::Promote { .. })) => 2,
        _ => 3,
    });
    best.extend(bands, &allowed, &score);

    let mut air: Vec<_> = representatives(
        view.air_scopes()
            .into_iter()
            .flat_map(|scope| view.air_scope_options(scope)),
        &mut sample,
    )
    .collect();
    air.sort_by_key(|command| match command {
        Command::System(SystemCommand::Air(Air::Strike { .. })) => 1,
        Command::System(SystemCommand::Air(Air::Launch { .. })) => 2,
        Command::System(SystemCommand::Air(Air::Pillage { .. })) => 3,
        Command::System(SystemCommand::Air(Air::Airlift { .. })) => 4,
        _ => 0,
    });
    best.extend(air, &allowed, &score);
    let mut religion = view.religion_scopes();
    religion.sort_by_key(|scope| match scope {
        crate::religion::DecisionScope::Pantheon => 0,
        crate::religion::DecisionScope::Unit(_) => 1,
        crate::religion::DecisionScope::City(_) => 2,
        crate::religion::DecisionScope::Founding(_) => 3,
    });
    best.extend(
        representatives(
            religion
                .into_iter()
                .flat_map(|scope| view.religion_scope_options(scope)),
            &mut sample,
        ),
        &allowed,
        &score,
    );
    best.extend(
        representatives(
            view.npc_diplomatic_scopes()
                .flat_map(|scope| view.diplomatic_scope_options(scope)),
            &mut sample,
        ),
        &allowed,
        &score,
    );
    let mut espionage: Vec<_> = representatives(
        view.espionage_spies()
            .flat_map(|spy| view.espionage_options(spy)),
        &mut sample,
    )
    .collect();
    espionage.sort_by_key(|command| {
        matches!(
            command,
            Command::System(SystemCommand::Espionage(Spy::Release { .. }))
        )
    });
    best.extend(espionage, &allowed, &score);
    best.extend(
        view.owned_units()
            .filter(|&(_, unit)| view.may_offer_trade_options(unit))
            .flat_map(|(id, _)| view.trade_options(id))
            .map(|order| Command::System(SystemCommand::Trade(order))),
        &allowed,
        &score,
    );
}

fn representatives(
    families: impl IntoIterator<Item = ActionOptions>,
    mut sample: impl FnMut(&ActionFamily) -> Option<Command>,
) -> impl Iterator<Item = Command> {
    families
        .into_iter()
        .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
        .flat_map(move |family| family.choices.representative_commands_with(&mut sample))
}
