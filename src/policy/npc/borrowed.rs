use super::{NpcPolicy, PolicyFacts, ScoutRoutes, selectable_defensive_strikes, unit_ready};
use crate::{
    action_space::{ActionFamily, Availability},
    engine::{AttackTarget, Command, Obligation},
    ids::{CityId, UnitId},
    model::{PlayerKind, Unit},
    player_view::{PlayerView, TacticalAvailability},
    research::ResearchKind,
    systems::SystemCommand,
    tactics::Command as Tactical,
};

#[derive(Default)]
pub(super) struct BorrowedChoices {
    pub(super) commands: Vec<Command>,
    pub(super) routes: ScoutRoutes,
}

impl NpcPolicy {
    pub(super) fn borrowed_choices(&self, view: &PlayerView<'_>) -> Option<BorrowedChoices> {
        let fixed = |commands| BorrowedChoices {
            commands,
            ..Default::default()
        };
        if !view.is_alive() {
            return Some(fixed(Vec::new()));
        }
        let obligations = view.obligations();
        if obligations.is_empty()
            && self.activation.current == Some((view.turn(), view.player()))
            && self.activation.count >= self.activation.budget
        {
            // Budgeted End Turn still enters the scoring and selection pass.
            return Some(fixed(view.end_turn_option().into_iter().collect()));
        }
        if let Some(commands) = view.captured_city_options() {
            return Some(fixed(commands));
        }
        if obligations.is_empty() {
            return self.borrowed_optional(view);
        }
        self.borrowed_required(view).map(fixed)
    }

    fn borrowed_required(&self, view: &PlayerView<'_>) -> Option<Vec<Command>> {
        let obligations = view.obligations();
        if obligations.iter().any(|need| {
            !matches!(
                need,
                Obligation::Research | Obligation::Civic | Obligation::Production(_)
            )
        }) {
            return None;
        }
        let mut research = Vec::new();
        for kind in ResearchKind::ALL {
            let need = match kind {
                ResearchKind::Technology => Obligation::Research,
                ResearchKind::Civic => Obligation::Civic,
            };
            if obligations.contains(&need) {
                let commands = view.research_options(kind);
                // The first direct selection creates this track's family
                // before destination choices are appended to it.
                if !commands.first().is_some_and(is_direct_research) {
                    return None;
                }
                research.extend(
                    commands
                        .into_iter()
                        .filter(|command| need.resolves(command)),
                );
            }
        }
        if !research.is_empty() {
            // A required research order outranks every way to start Production.
            return Some(research);
        }
        let cities = city_ids(view, |id| obligations.contains(&Obligation::Production(id)));
        let commands = view.npc_production_orders(cities, true);
        // The legacy ranking uses optional choices if none of the representatives
        // resolve a need.
        (!commands.is_empty()).then_some(commands)
    }

    fn borrowed_optional(&self, view: &PlayerView<'_>) -> Option<BorrowedChoices> {
        if view.kind() == PlayerKind::Major || !view.has_published_sightings() {
            return None;
        }
        view.entity_knowledge()?;
        let facts = view.npc_policy_facts();
        let current = self.activation.current == Some((view.turn(), view.player()));
        let allowed = |command: &Command| {
            self.optional_useful(&facts, command) && (!current || self.activation.unused(command))
        };
        let mut units: Vec<_> = view
            .owned_units()
            .filter(|&(id, unit)| unit.hp > 0 && unit_ready(&facts, id))
            .collect();
        units.sort_unstable_by_key(|(id, _)| *id);

        // Follow the representative order across Base, Navigation, Attack and
        // Tactics families. Production follows the domain families.
        let mut commands = positive_base_orders(view, &facts, &units);
        commands.extend(units.iter().flat_map(|&(unit, _)| {
            view.move_unit_destinations(unit)
                .into_iter()
                .map(move |to| Command::MoveUnit { unit, to })
        }));
        commands.extend(
            units
                .iter()
                .flat_map(|&(unit, state)| attack_orders(view, unit, state)),
        );
        let mut conditional = Vec::new();
        let has_captures = view.has_civilian_capture_contacts();
        for &(unit, state) in &units {
            commands.extend(promotions(view, unit, state));
            let options = view.residual_tactical_options(unit);
            commands.extend(options.known.into_iter().map(tactical));
            conditional.extend(options.before_capture.into_iter().map(tactical));
            if has_captures {
                conditional.extend(captures(view, unit, state));
            }
            conditional.extend(options.after_capture.into_iter().map(tactical));
        }
        commands.extend(conditional);
        if view.has_defensive_strike_contacts() {
            commands.extend(
                selectable_defensive_strikes(view).filter(|command| match command {
                    Command::System(SystemCommand::Tactics(
                        Tactical::DistrictRangedAttack { target, .. }
                        | Tactical::CityRangedAttack { target, .. },
                    )) => view.npc_attack_owner_disclosed(AttackTarget::Unit(*target)),
                    _ => false,
                }),
            );
        }
        commands.retain(allowed);
        let routes = ScoutRoutes::for_choices(&facts, commands.iter());
        let mut highest = max_score(&facts, &routes, &commands);

        // Production cannot change the result above the best possible Builder.
        if highest <= 7100 {
            let cities = city_ids(view, |id| facts.needs_production(id));
            if !cities.is_empty() {
                let mut production = view.npc_production_orders(cities, false);
                production.retain(allowed);
                highest = highest.max(max_score(&facts, &routes, &production));
                commands.extend(production);
            }
        }
        // Score-zero primitives and compound representatives can still win
        // after actions are exhausted. Keep their exact legacy candidate set.
        if highest <= unported_ceiling(view, &units) {
            return None;
        }
        commands.retain(|command| Self::score(&facts, command, &routes) == highest);
        Some(BorrowedChoices { commands, routes })
    }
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

fn positive_base_orders(
    view: &PlayerView<'_>,
    facts: &PolicyFacts<'_>,
    units: &[(UnitId, &Unit)],
) -> Vec<Command> {
    let tracks = ResearchKind::ALL.map(|kind| {
        if facts.needs_research(kind) {
            view.research_options(kind)
        } else {
            Vec::new()
        }
    });
    let mut commands: Vec<_> = tracks
        .iter()
        .flatten()
        .filter(|c| is_direct_research(c))
        .cloned()
        .collect();
    commands.extend(units.iter().flat_map(|&(unit, _)| {
        view.unit_order_options(unit).filter(|command| {
            matches!(
                command,
                Command::FortifyUnit { .. }
                    | Command::FortifyUntilHealed { .. }
                    | Command::RestAndRepair { .. }
                    | Command::AlertUnit { .. }
            )
        })
    }));
    commands.extend(
        tracks
            .into_iter()
            .flatten()
            .filter(|c| matches!(c, Command::ChooseResearchDestination { .. })),
    );
    commands.extend(
        units
            .iter()
            .filter(|&&(id, unit)| view.may_offer_worker_options(id, unit))
            .flat_map(|&(id, _)| view.worker_options(id))
            .filter(|command| {
                matches!(
                    command,
                    Command::ImproveTile { .. } | Command::RepairTile { .. }
                )
            }),
    );
    commands
}

fn attack_orders(
    view: &PlayerView<'_>,
    attacker: UnitId,
    unit: &Unit,
) -> impl Iterator<Item = Command> {
    let families = if unit.attacks_remaining > 0 && view.has_ordinary_attack_modes(unit) {
        view.attack_options(attacker)
    } else {
        Vec::new()
    };
    families
        .into_iter()
        .filter_map(|family| {
            if !matches!(family.availability, Availability::Unconfirmed { .. })
                && let ActionFamily::Attack(attack) = family.choices
            {
                Some(attack)
            } else {
                None
            }
        })
        .flat_map(move |attack| {
            attack
                .targets
                .into_iter()
                .filter(|&target| view.npc_attack_owner_disclosed(target))
                .map(move |target| Command::Attack {
                    attacker,
                    mode: attack.mode,
                    target,
                })
        })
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
        .map(move |promotion| {
            tactical(Tactical::Promote {
                unit,
                promotion: promotion.into(),
            })
        })
}

fn captures(view: &PlayerView<'_>, unit: UnitId, state: &Unit) -> impl Iterator<Item = Command> {
    let targets = if view.may_offer_civilian_captures(unit, state) {
        view.civilian_capture_options(unit)
    } else {
        Vec::new()
    };
    targets.into_iter().filter_map(move |target| {
        (target.availability == TacticalAvailability::Conditional
            && view.npc_attack_owner_disclosed(AttackTarget::Unit(target.target)))
        .then_some(tactical(Tactical::CaptureCivilian {
            unit,
            target: target.target,
        }))
    })
}

fn tactical(command: Tactical) -> Command {
    Command::System(SystemCommand::Tactics(command))
}

fn max_score(facts: &PolicyFacts<'_>, routes: &ScoutRoutes, commands: &[Command]) -> i64 {
    commands
        .iter()
        .map(|command| NpcPolicy::score(facts, command, routes))
        .max()
        .unwrap_or(i64::MIN)
}

fn unported_ceiling(view: &PlayerView<'_>, units: &[(UnitId, &Unit)]) -> i64 {
    if units.iter().any(|&(_, unit)| {
        unit.kind == "military_engineer" && !unit.embarked && !unit.movement.is_empty()
    }) {
        return 6000;
    }
    let geometry = view.npc_policy_facts().geometry();
    if units.iter().any(|&(id, unit)| {
        view.npc_may_form(id, unit)
            && units.iter().any(|&(other, peer)| {
                id != other
                    && unit.kind == peer.kind
                    && geometry
                        .and_then(|geometry| geometry.distance(unit.plot, peer.plot))
                        .is_some_and(|distance| distance <= 1)
            })
    }) {
        return 5500;
    }
    if units
        .iter()
        .any(|&(_, unit)| view.npc_may_jump_or_paradrop(unit))
    {
        return 4000;
    }
    if view.npc_may_issue_quests() {
        return 2000;
    }
    if units.iter().enumerate().any(|(i, &(_, unit))| {
        units[i + 1..]
            .iter()
            .any(|&(_, other)| unit.plot == other.plot)
    }) {
        return 1500;
    }
    0
}
