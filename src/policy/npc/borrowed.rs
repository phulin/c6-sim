use super::{
    MovementScorePlots, NpcPolicy, PolicyFacts, ScoutRoutes, npc_unit_ready,
    selectable_defensive_strikes, unit_ready,
};
use crate::{
    action_space::{ActionFamily, Availability, Family},
    engine::{AttackTarget, Command, Error, Obligation},
    ids::{CityId, UnitId},
    model::{PlayerKind, Unit},
    player_view::{PlayerView, TacticalAvailability},
    research::ResearchKind,
    rng::Rng,
    systems::SystemCommand,
    tactics::Command as Tactical,
};

#[derive(Default)]
pub(super) struct BorrowedChoices {
    pub(super) commands: Vec<Command>,
    pub(super) ranked: bool,
}

impl NpcPolicy {
    pub(super) fn borrowed_choices(&self, view: &PlayerView<'_>) -> Result<BorrowedChoices, Error> {
        let fixed = |commands| BorrowedChoices {
            commands,
            ..Default::default()
        };
        if !view.is_alive() {
            return Ok(BorrowedChoices::default());
        }
        let obligations = view.obligations();
        if let Some(commands) = view.captured_city_options() {
            return Ok(fixed(commands));
        }
        if obligations.contains(&Obligation::PolicyLoadout) {
            let loadout = view.policy_loadout_options()?;
            let mut commands: Vec<_> = view.government_orders().collect();
            commands.extend(
                loadout.and_then(|options| {
                    ActionFamily::PolicyLoadout(options).sample(&mut Rng::new(0))
                }),
            );
            return Ok(fixed(commands));
        }
        if !obligations.is_empty() {
            let mut commands = required_orders(view);
            if self.activation.current == Some((view.turn(), view.player())) {
                commands.retain(|command| self.activation.can_attempt_production(command));
            }
            if !commands.is_empty() {
                return Ok(fixed(commands));
            }
        }
        if self.activation.current == Some((view.turn(), view.player()))
            && self.activation.count >= self.activation.budget
        {
            if let Some(wander) = view
                .npc_wander_near_camp_orders()
                .find(|order| self.activation.unused(order))
            {
                return Ok(fixed(vec![wander]));
            }
            if view.kind() == PlayerKind::FreeCities
                && let Some(skip) =
                    free_city_worker_skip(view, &view.npc_policy_facts(), |command| {
                        self.activation.unused(command)
                    })
            {
                return Ok(fixed(vec![skip]));
            }
            return Ok(fixed(view.end_turn_option().into_iter().collect()));
        }
        Ok(self.borrowed_optional(view))
    }

    fn borrowed_optional(&self, view: &PlayerView<'_>) -> BorrowedChoices {
        let facts = view.npc_policy_facts();
        let current = self.activation.current == Some((view.turn(), view.player()));
        let mut units: Vec<_> = view
            .owned_units()
            .filter(|&(id, unit)| {
                unit.hp > 0
                    && unit_ready(&facts, id)
                    && !view.npc_assigned_builder(id)
                    && !view.npc_spent_free_city_defender(id)
                    && !view.npc_assigned_city_defender(id)
            })
            .collect();
        units.sort_unstable_by_key(|(id, _)| *id);
        units.retain(|&(_, unit)| !view.npc_free_city_worker(unit));
        let ready = |id| {
            units.binary_search_by_key(&id, |&(unit, _)| unit).is_ok() || unit_ready(&facts, id)
        };
        let allowed = |command: &Command| {
            Self::optional_useful(&facts, command)
                && npc_unit_ready(command, &ready)
                && (!current || self.activation.unused(command))
        };
        let eligible_orders = |orders: Vec<_>| orders.into_iter().filter(&allowed);

        // Follow the representative order across Base, Navigation, Attack and
        // Tactics families. Screen each group as it is added so both route
        // planning and ranking can reuse the eligible commands.
        let work = worker_orders(view, &units);
        let mut commands = positive_base_orders(view, &facts, &units, &work);
        commands.retain(&allowed);
        let base_len = commands.len();
        let founders = view.eligible_founders();
        let mut used_moves = Vec::new();
        if current {
            used_moves.extend(
                self.activation
                    .used
                    .iter()
                    .filter_map(|command| match command {
                        Command::MoveUnit { unit, to } => Some((*unit, *to)),
                        _ => None,
                    }),
            );
            used_moves.sort_unstable();
        }
        for &(unit, _) in &units {
            // The roster filter already checked NPC readiness for this unit.
            commands.extend(
                view.move_unit_destinations_where(unit, |to| {
                    used_moves.binary_search(&(unit, to)).is_err()
                })
                .into_iter()
                .map(|to| Command::MoveUnit { unit, to }),
            );
            if founders.binary_search(&unit).is_ok() {
                let found = Command::FoundCity {
                    settler: unit,
                    name: view.founding_option(unit).suggested_name,
                };
                if allowed(&found) {
                    commands.push(found);
                }
            }
        }
        let navigation_len = commands.len();
        commands.extend(
            units
                .iter()
                .flat_map(|&(unit, state)| attack_orders(view, unit, state))
                .filter(&allowed),
        );
        let mut paradrops = Vec::new();
        let mut conditional = Vec::new();
        let Some(tactics) = view.tactical_orders() else {
            return BorrowedChoices::default();
        };
        let has_captures = view.npc_has_civilian_capture_contacts();
        for &(unit, state) in &units {
            commands.extend(promotions(view, unit, state).filter(&allowed));
            let options = tactics.options(unit);
            commands.extend(options.known.into_iter().map(tactical).filter(&allowed));
            paradrops.extend(options.paradrop.into_iter().map(tactical));
            conditional.extend(options.before_capture.into_iter().map(tactical));
            if has_captures {
                conditional.extend(captures(view, unit, state));
            }
            conditional.extend(options.after_capture.into_iter().map(tactical));
        }
        commands.extend(eligible_orders(paradrops));
        commands.extend(eligible_orders(conditional));
        if view.npc_has_defensive_strike_contacts() {
            commands.extend(
                selectable_defensive_strikes(view)
                    .filter(|command| match command {
                        Command::System(SystemCommand::Tactics(
                            Tactical::DistrictRangedAttack { target, .. }
                            | Tactical::CityRangedAttack { target, .. },
                        )) => view.npc_attack_owner_disclosed(None, AttackTarget::Unit(*target)),
                        _ => false,
                    })
                    .filter(&allowed),
            );
        }
        let routes = ScoutRoutes::for_choices(&facts, commands.iter());
        let movement_plots = MovementScorePlots::default();
        let score = |command: &Command| Self::score(&facts, command, &routes, &movement_plots);
        let mut highest = max_score(&commands, &score);

        // Production cannot change the result above the best possible Builder.
        let mut production = if highest <= 7100 {
            view.npc_production_orders(city_ids(view, |id| facts.needs_production(id)), false)
        } else {
            Vec::new()
        };
        production.retain(|command| {
            allowed(command) && (!current || self.activation.can_attempt_production(command))
        });
        highest = highest.max(max_score(&production, &score));
        if highest <= 2000 && view.kind() == crate::model::PlayerKind::CityState {
            let mut quests = view.npc_quest_orders();
            quests.retain(&allowed);
            highest = highest.max(max_score(&quests, &score));
            if highest > 0 {
                commands.extend(quests);
            }
        }
        if highest <= 600
            && let Some(wander) = view.npc_wander_near_camp_orders().find(&allowed)
        {
            return BorrowedChoices {
                commands: vec![wander],
                ranked: true,
            };
        }
        if highest <= 0 {
            if view.kind() == PlayerKind::FreeCities
                && let Some(skip) = free_city_worker_skip(view, &facts, &allowed)
            {
                return BorrowedChoices {
                    commands: vec![skip],
                    ranked: true,
                };
            }
            // Primitive and domain choices at zero can tie even when all
            // positive orders have already been used during this activation.
            let mut ordered = residual_base_orders(view, &units, work);
            ordered.retain(&allowed);
            ordered.extend(commands.drain(base_len..navigation_len));
            ordered.extend(eligible_orders(view.npc_environment_orders()));
            ordered.extend(eligible_orders(view.npc_city_economy_orders(true)));
            ordered.extend(commands.drain(base_len..));
            ordered.extend(eligible_orders(residual_domain_orders(view)));
            ordered.extend(production);
            ordered.extend(eligible_orders(view.npc_construction_orders()));
            commands = ordered;
            highest = max_score(&commands, &score);
        } else {
            commands.extend(production);
        }
        commands.retain(|command| score(command) == highest);
        BorrowedChoices {
            commands,
            ranked: true,
        }
    }
}

// Free City Builders have no improvement planner. Homeland skips them.
fn free_city_worker_skip(
    view: &PlayerView<'_>,
    facts: &PolicyFacts<'_>,
    allowed: impl Fn(&Command) -> bool,
) -> Option<Command> {
    view.owned_units()
        .filter(|&(id, unit)| {
            unit.hp > 0 && view.npc_free_city_worker(unit) && unit_ready(facts, id)
        })
        .filter_map(|(unit, _)| {
            let skip = Command::SkipUnit { unit };
            (allowed(&skip) && view.npc_unit_order_options(unit).any(|order| order == skip))
                .then_some((unit, skip))
        })
        .min_by_key(|&(unit, _)| unit)
        .map(|(_, skip)| skip)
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
    work: &[Command],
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
        work.iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::ImproveTile { .. } | Command::RepairTile { .. }
                )
            })
            .cloned(),
    );
    commands
}

fn worker_orders(view: &PlayerView<'_>, units: &[(UnitId, &Unit)]) -> Vec<Command> {
    units
        .iter()
        .filter(|&&(id, unit)| view.may_offer_worker_options(id, unit))
        .flat_map(|&(id, _)| view.worker_options(id))
        .collect()
}

fn attack_orders(
    view: &PlayerView<'_>,
    attacker: UnitId,
    unit: &Unit,
) -> impl Iterator<Item = Command> {
    let families = if unit.attacks_remaining > 0 && view.has_ordinary_attack_modes(unit) {
        view.npc_attack_options(attacker)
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
                .filter(move |&target| {
                    view.npc_attack_owner_disclosed(Some((attacker, attack.mode)), target)
                })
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
            && view.npc_attack_owner_disclosed(None, AttackTarget::Unit(target.target)))
        .then_some(tactical(Tactical::CaptureCivilian {
            unit,
            target: target.target,
        }))
    })
}

fn tactical(command: Tactical) -> Command {
    Command::System(SystemCommand::Tactics(command))
}

fn max_score(commands: &[Command], score: impl FnMut(&Command) -> i64) -> i64 {
    commands.iter().map(score).max().unwrap_or(i64::MIN)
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

fn residual_base_orders(
    view: &PlayerView<'_>,
    units: &[(UnitId, &Unit)],
    work: Vec<Command>,
) -> Vec<Command> {
    // Direct choices and destinations already competed at 7,500 in the positive pass.
    // An eligible research choice would have skipped this fallback.
    let mut commands: Vec<_> = view.government_orders().collect();
    commands.extend(
        units
            .iter()
            .flat_map(|&(unit, _)| view.npc_unit_order_options(unit)),
    );
    commands.extend(view.npc_city_economy_orders(false));
    commands.extend(view.end_turn_option());
    let (work, harvest): (Vec<_>, Vec<_>) = work.into_iter().partition(|command| {
        !matches!(
            command,
            Command::HarvestResource { .. } | Command::RemoveImprovement { .. }
        )
    });
    commands.extend(work);
    commands.extend(
        units
            .iter()
            .filter(|&&(_, unit)| view.may_offer_upgrade_option(unit))
            .filter_map(|&(unit, _)| {
                view.upgrade_option(unit)
                    .map(|_| Command::UpgradeUnit { unit })
            }),
    );
    commands.extend(harvest);
    commands.extend(policy_loadout_representative(view, &mut Rng::new(0)));
    commands
}

fn residual_domain_orders(view: &PlayerView<'_>) -> Vec<Command> {
    use crate::{
        air::Command as Air, culture::Command as Culture, espionage::Command as Spy,
        rock_bands::Command as Band,
    };

    // Only sampled families need the earlier draws from the public action space.
    let mut rng = None;
    let mut sample =
        |family: &ActionFamily| family.sample(rng.get_or_insert_with(|| representative_rng(view)));
    let mut units: Vec<_> = view.owned_units().map(|(id, _)| id).collect();
    units.sort_unstable();
    let mut civilization = Vec::new();
    let mut conditional = Vec::new();
    for family in units
        .into_iter()
        .flat_map(|unit| view.civilization_unit_options(unit))
    {
        if !matches!(family.availability, Availability::Unconfirmed { .. }) {
            let into = if family.availability == Availability::Known {
                &mut civilization
            } else {
                &mut conditional
            };
            into.extend(family.choices.representative_commands_with(&mut sample));
        }
    }
    let mut commands = civilization;
    commands.extend(conditional);
    commands.extend(representatives(view.congress_options(), &mut sample));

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
    commands.extend(
        culture
            .into_iter()
            .map(|choice| Command::System(SystemCommand::Culture(choice.command))),
    );
    let mut bands = representatives(
        view.rock_band_scopes()
            .into_iter()
            .flat_map(|scope| view.rock_band_scope_options(scope)),
        &mut sample,
    );
    bands.sort_by_key(|command| match command {
        Command::System(SystemCommand::RockBand(Band::Purchase { .. })) => 0,
        Command::System(SystemCommand::RockBand(Band::Name { .. })) => 1,
        Command::System(SystemCommand::RockBand(Band::Promote { .. })) => 2,
        _ => 3,
    });
    commands.extend(bands);

    let mut air = representatives(
        view.air_scopes()
            .into_iter()
            .flat_map(|scope| view.air_scope_options(scope)),
        &mut sample,
    );
    air.sort_by_key(|command| match command {
        Command::System(SystemCommand::Air(Air::Strike { .. })) => 1,
        Command::System(SystemCommand::Air(Air::Launch { .. })) => 2,
        Command::System(SystemCommand::Air(Air::Pillage { .. })) => 3,
        Command::System(SystemCommand::Air(Air::Airlift { .. })) => 4,
        _ => 0,
    });
    commands.extend(air);
    let mut religion = view.religion_scopes();
    religion.sort_by_key(|scope| match scope {
        crate::religion::DecisionScope::Pantheon => 0,
        crate::religion::DecisionScope::Unit(_) => 1,
        crate::religion::DecisionScope::City(_) => 2,
        crate::religion::DecisionScope::Founding(_) => 3,
    });
    commands.extend(representatives(
        religion
            .into_iter()
            .flat_map(|scope| view.religion_scope_options(scope)),
        &mut sample,
    ));
    commands.extend(representatives(
        view.npc_diplomatic_scopes()
            .flat_map(|scope| view.diplomatic_scope_options(scope)),
        &mut sample,
    ));
    let mut espionage = representatives(
        view.espionage_spies()
            .flat_map(|spy| view.espionage_options(spy)),
        &mut sample,
    );
    espionage.sort_by_key(|command| {
        matches!(
            command,
            Command::System(SystemCommand::Espionage(Spy::Release { .. }))
        )
    });
    commands.extend(espionage);
    commands.extend(
        view.owned_units()
            .filter(|&(_, unit)| view.may_offer_trade_options(unit))
            .flat_map(|(id, _)| view.trade_options(id))
            .map(|order| Command::System(SystemCommand::Trade(order))),
    );
    commands
}

fn representatives(
    families: impl IntoIterator<Item = Family>,
    mut sample: impl FnMut(&ActionFamily) -> Option<Command>,
) -> Vec<Command> {
    families
        .into_iter()
        .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
        .flat_map(|family| family.choices.representative_commands_with(&mut sample))
        .collect()
}
