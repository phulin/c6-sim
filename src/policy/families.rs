use super::RandomPolicy;
use crate::{
    action_space::{ActionFamily, ActionSpace, Availability, Family},
    diplomacy::DecisionScope as DiplomacyScope,
    engine::{Command, Currency, Error},
    fortifications::FortifiedSiteId,
    ids::{CityId, UnitId},
    player_view::{ConstructionCategory, ConstructionMethod, PlayerView},
    religion::DecisionScope as ReligionScope,
    rng::Rng,
    rock_bands::DecisionScope as RockBandScope,
    systems::SystemCommand,
    tactics::{Command as TacticalCommand, local_actions::TacticalAvailability},
};
use std::ops::ControlFlow;

enum OptionalKind {
    Navigation,
    UnitOrders,
    Purchase,
    Attack,
    Worker,
    CityEconomy,
    Trade,
    Promotion,
    Upgrade,
    DefensiveStrike,
    CivilianCapture,
    Espionage,
    Air,
    Religion,
    Diplomacy,
    Culture,
    RockBand,
    Government,
    Congress,
    UnitReward,
    Tactics,
    EndTurnOrCivilization,
}

struct OwnedUnit {
    id: UnitId,
    alive: bool,
    movable: bool,
    can_attack: bool,
    can_work: bool,
    can_trade: bool,
    can_promote: bool,
    can_upgrade: bool,
    can_capture: bool,
}

const PURCHASE_CATEGORIES: [ConstructionCategory; 3] = [
    ConstructionCategory::Units,
    ConstructionCategory::Buildings,
    ConstructionCategory::Districts,
];

impl RandomPolicy {
    pub(super) fn choose_stock_view(
        &mut self,
        view: &PlayerView<'_>,
    ) -> Result<Option<Command>, Error> {
        if let ControlFlow::Break(command) = self.choose_borrowed_priority(view)? {
            return Ok(command);
        }
        if !view.is_alive() {
            return Ok(None);
        }
        self.choose_optional(view)
    }

    fn choose_optional(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        let mut units: Vec<_> = view
            .owned_units()
            .map(|(id, unit)| OwnedUnit {
                id,
                alive: unit.hp > 0,
                movable: unit.hp > 0 && !unit.movement.is_empty(),
                can_attack: unit.hp > 0
                    && unit.attacks_remaining > 0
                    && view.has_ordinary_attack_modes(unit),
                can_work: view.may_offer_worker_options(id, unit),
                can_trade: view.may_offer_trade_options(unit),
                can_promote: view.may_offer_promotion_options(id, unit),
                can_upgrade: view.may_offer_upgrade_option(unit),
                can_capture: view.may_offer_civilian_captures(id, unit),
            })
            .collect();
        units.sort_unstable_by_key(|unit| unit.id);
        let has_city = view.owned_cities().next().is_some();
        let mut strike_sites = view.defensive_strike_sites().peekable();
        let mut spies = view.optional_espionage_spies().peekable();
        let air = view.air_scopes();
        let mut religion_scopes = view.religion_scopes();
        let mut diplomacy_scopes = view.diplomatic_scopes().peekable();
        let culture_scopes = view.culture_scopes();
        let mut rock_band_scopes = view.rock_band_scopes();
        let tactics = view.tactical_orders();
        let tactical_scopes = tactics
            .as_ref()
            .map_or_else(Vec::new, |orders| orders.scopes());
        let mut kinds = Vec::with_capacity(22);
        if units.iter().any(|unit| unit.movable) {
            kinds.push(OptionalKind::Navigation);
        }
        if units.iter().any(|unit| unit.alive) {
            kinds.push(OptionalKind::UnitOrders);
        }
        if has_city {
            kinds.push(OptionalKind::Purchase);
        }
        if units.iter().any(|unit| unit.can_attack) {
            kinds.push(OptionalKind::Attack);
        }
        if units.iter().any(|unit| unit.can_work) {
            kinds.push(OptionalKind::Worker);
        }
        if has_city {
            kinds.push(OptionalKind::CityEconomy);
        }
        if units.iter().any(|unit| unit.can_trade) {
            kinds.push(OptionalKind::Trade);
        }
        if units.iter().any(|unit| unit.can_promote) {
            kinds.push(OptionalKind::Promotion);
        }
        if units.iter().any(|unit| unit.can_upgrade) {
            kinds.push(OptionalKind::Upgrade);
        }
        if strike_sites.peek().is_some() && view.has_defensive_strike_contacts() {
            kinds.push(OptionalKind::DefensiveStrike);
        }
        if units.iter().any(|unit| unit.can_capture) && view.has_civilian_capture_contacts() {
            kinds.push(OptionalKind::CivilianCapture);
        }
        if spies.peek().is_some() {
            kinds.push(OptionalKind::Espionage);
        }
        if !air.is_empty() {
            kinds.push(OptionalKind::Air);
        }
        if !religion_scopes.is_empty() {
            kinds.push(OptionalKind::Religion);
        }
        if diplomacy_scopes.peek().is_some() {
            kinds.push(OptionalKind::Diplomacy);
        }
        if !culture_scopes.is_empty() {
            kinds.push(OptionalKind::Culture);
        }
        if !rock_band_scopes.is_empty() {
            kinds.push(OptionalKind::RockBand);
        }
        if view.may_offer_government_options() {
            kinds.push(OptionalKind::Government);
        }
        if view.has_optional_congress_options() {
            kinds.push(OptionalKind::Congress);
        }
        if view.has_unit_reward() {
            kinds.push(OptionalKind::UnitReward);
        }
        if !tactical_scopes.is_empty() {
            kinds.push(OptionalKind::Tactics);
        }
        kinds.push(OptionalKind::EndTurnOrCivilization);
        while let Some(kind) = draw(&mut self.rng, &mut kinds) {
            let command = match kind {
                OptionalKind::Navigation => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.movable.then_some(unit.id)),
                    |unit| {
                        view.move_unit_destinations(unit)
                            .into_iter()
                            .map(move |to| Command::MoveUnit { unit, to })
                    },
                ),
                OptionalKind::UnitOrders => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.alive.then_some(unit.id)),
                    |unit| view.unit_order_options(unit),
                ),
                OptionalKind::Purchase => {
                    let groups = owned_city_ids(view).into_iter().flat_map(|city| {
                        PURCHASE_CATEGORIES.into_iter().flat_map(move |category| {
                            [Currency::Gold, Currency::Faith]
                                .into_iter()
                                .map(move |currency| (city, category, currency))
                        })
                    });
                    self.choose_owned_order(groups, |group| purchase_orders(view, group))
                }
                OptionalKind::Attack => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.can_attack.then_some(unit.id)),
                    |unit| attack_orders(view, unit),
                ),
                OptionalKind::Worker => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.can_work.then_some(unit.id)),
                    |unit| view.worker_options(unit),
                ),
                OptionalKind::CityEconomy => self
                    .choose_owned_order(owned_city_ids(view).into_iter(), |city| {
                        view.city_economy_options(city)
                    }),
                OptionalKind::Trade => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.can_trade.then_some(unit.id)),
                    |trader| {
                        view.trade_options(trader)
                            .into_iter()
                            .map(|order| Command::System(SystemCommand::Trade(order)))
                    },
                ),
                OptionalKind::Promotion => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.can_promote.then_some(unit.id)),
                    |unit| {
                        view.promotion_options(unit).map(move |promotion| {
                            tactical_order(TacticalCommand::Promote {
                                unit,
                                promotion: promotion.into(),
                            })
                        })
                    },
                ),
                OptionalKind::Upgrade => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.can_upgrade.then_some(unit.id)),
                    |unit| {
                        view.upgrade_option(unit)
                            .map(|_| Command::UpgradeUnit { unit })
                    },
                ),
                OptionalKind::DefensiveStrike => {
                    let mut sites: Vec<_> = strike_sites.by_ref().collect();
                    sites.sort_unstable();
                    self.choose_owned_order(sites.into_iter(), |site| {
                        defensive_strike_orders(view, site)
                    })
                }
                OptionalKind::CivilianCapture => self.choose_owned_order(
                    units
                        .iter()
                        .filter_map(|unit| unit.can_capture.then_some(unit.id)),
                    |unit| {
                        view.civilian_capture_options(unit)
                            .into_iter()
                            .map(move |entry| {
                                tactical_order(TacticalCommand::CaptureCivilian {
                                    unit,
                                    target: entry.target,
                                })
                            })
                    },
                ),
                OptionalKind::Espionage => self.choose_owned_order(spies.by_ref(), |spy| {
                    view.espionage_options(spy)
                        .into_iter()
                        .filter_map(|family| match family.choices {
                            ActionFamily::Espionage(orders) => Some(orders),
                            _ => None,
                        })
                        .flatten()
                        .map(|order| Command::System(SystemCommand::Espionage(order)))
                }),
                OptionalKind::Air => self.choose_owned_order(air.iter().copied(), |scope| {
                    view.air_scope_options(scope)
                        .into_iter()
                        .filter_map(|family| match family.choices {
                            ActionFamily::Air(orders) => Some(orders),
                            _ => None,
                        })
                        .flatten()
                        .map(|order| Command::System(SystemCommand::Air(order)))
                }),
                OptionalKind::Religion => self.choose_religion(view, &mut religion_scopes),
                OptionalKind::Diplomacy => self.choose_diplomacy(view, diplomacy_scopes.by_ref()),
                OptionalKind::Culture => {
                    self.choose_owned_order(culture_scopes.iter().copied(), |scope| {
                        view.culture_options(scope)
                            .into_iter()
                            .filter(|choice| {
                                !matches!(choice.availability, Availability::Unconfirmed { .. })
                            })
                            .map(|choice| Command::System(SystemCommand::Culture(choice.command)))
                    })
                }
                OptionalKind::RockBand => self.choose_rock_band(view, &mut rock_band_scopes),
                OptionalKind::Government => self.choose_government(view)?,
                OptionalKind::Congress => {
                    self.choose_scoped_families(view.optional_congress_options().iter())
                }
                OptionalKind::UnitReward => {
                    self.choose_scoped_families(view.unit_reward_options().iter())
                }
                OptionalKind::Tactics => tactics.as_ref().and_then(|orders| {
                    self.choose_owned_order(tactical_scopes.iter().copied(), |unit| {
                        orders.options(unit).commands().map(tactical_order)
                    })
                }),
                OptionalKind::EndTurnOrCivilization => self.choose_end_turn_or_civilization(view),
            };
            if let Some(command) = command {
                self.activation.record(&command);
                return Ok(Some(command));
            }
        }
        Ok(view
            .end_turn_option()
            .filter(|command| self.activation.unused(command)))
    }

    fn choose_owned_order<Id, I: IntoIterator<Item = Command>>(
        &mut self,
        ids: impl Iterator<Item = Id>,
        options: impl Fn(Id) -> I,
    ) -> Option<Command> {
        let mut ids: Vec<_> = ids.collect();
        while let Some(id) = draw(&mut self.rng, &mut ids) {
            if let Some(command) = choose_commands(&mut self.rng, options(id), |command| {
                self.activation.can_choose_optional(command)
            }) {
                return Some(command);
            }
        }
        None
    }

    fn choose_religion(
        &mut self,
        view: &PlayerView<'_>,
        scopes: &mut Vec<ReligionScope>,
    ) -> Option<Command> {
        let allowed = |command: &Command| self.activation.can_choose_optional(command);
        while let Some(scope) = draw(&mut self.rng, scopes) {
            let families = view.religion_scope_options(scope);
            if let Some(command) =
                ActionSpace::sample_families(&mut self.rng, families.iter(), &[], |family, rng| {
                    if matches!(family, ActionFamily::FoundReligion(_)) {
                        (0..32).filter_map(|_| family.sample(rng)).find(allowed)
                    } else {
                        family.sample(rng).filter(allowed)
                    }
                })
            {
                return Some(command);
            }
        }
        None
    }

    fn choose_diplomacy(
        &mut self,
        view: &PlayerView<'_>,
        scopes: impl Iterator<Item = DiplomacyScope>,
    ) -> Option<Command> {
        let allowed = |command: &Command| self.activation.can_choose_optional(command);
        let mut scopes: Vec<_> = scopes.collect();
        while let Some(scope) = draw(&mut self.rng, &mut scopes) {
            let families = view.diplomatic_scope_options(scope);
            if let Some(command) =
                ActionSpace::sample_families(&mut self.rng, families.iter(), &[], |family, rng| {
                    if matches!(family, ActionFamily::NegotiatedDeal(_)) {
                        (0..32).filter_map(|_| family.sample(rng)).find(allowed)
                    } else {
                        family.sample(rng).filter(allowed)
                    }
                })
            {
                return Some(command);
            }
        }
        None
    }

    fn choose_rock_band(
        &mut self,
        view: &PlayerView<'_>,
        scopes: &mut Vec<RockBandScope>,
    ) -> Option<Command> {
        let allowed = |command: &Command| self.activation.can_choose_optional(command);
        while let Some(scope) = draw(&mut self.rng, scopes) {
            let families = view.rock_band_scope_options(scope);
            if let Some(command) =
                ActionSpace::sample_families(&mut self.rng, families.iter(), &[], |family, rng| {
                    let candidates = family.representative_commands(rng);
                    choose_commands(rng, candidates, allowed)
                })
            {
                return Some(command);
            }
        }
        None
    }

    fn choose_government(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        let commands: Vec<_> = view
            .government_options()
            .into_iter()
            .map(|(government, _)| Command::SetGovernment { government })
            .collect();
        let governments = (!commands.is_empty()).then_some(Family {
            choices: ActionFamily::Base(commands),
            availability: Availability::Known,
            resolves: vec![],
        });
        let policies = view
            .policy_loadout_options()?
            .map(|options| options.family(&[]));
        Ok(self.choose_scoped_families(governments.iter().chain(policies.iter())))
    }

    fn choose_scoped_families<'a>(
        &mut self,
        families: impl Iterator<Item = &'a Family> + Clone,
    ) -> Option<Command> {
        ActionSpace::sample_families(&mut self.rng, families, &[], |family, rng| {
            sample_optional_family(rng, family, |command| {
                self.activation.can_choose_optional(command)
            })
        })
    }
}

fn owned_city_ids(view: &PlayerView<'_>) -> Vec<CityId> {
    let mut cities: Vec<_> = view.owned_cities().map(|(id, _)| id).collect();
    cities.sort_unstable();
    cities
}

fn purchase_orders(
    view: &PlayerView<'_>,
    (city, category, currency): (CityId, ConstructionCategory, Currency),
) -> impl Iterator<Item = Command> + use<> {
    view.construction_candidates(city, category, ConstructionMethod::Purchase(currency))
        .into_iter()
        .flatten()
        .filter_map(move |(item, choice)| {
            (!matches!(choice.availability, Availability::Unconfirmed { .. })).then_some(
                Command::Purchase {
                    city,
                    item,
                    currency,
                },
            )
        })
}

fn attack_orders(view: &PlayerView<'_>, attacker: UnitId) -> impl Iterator<Item = Command> + use<> {
    view.attack_options(attacker)
        .into_iter()
        .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
        .filter_map(|family| match family.choices {
            ActionFamily::Attack(attack) => Some(attack),
            _ => None,
        })
        .flat_map(|attack| {
            attack
                .targets
                .into_iter()
                .map(move |target| Command::Attack {
                    mode: attack.mode,
                    attacker: attack.attacker,
                    target,
                })
        })
}

fn tactical_order(order: TacticalCommand) -> Command {
    Command::System(SystemCommand::Tactics(order))
}

fn defensive_strike_orders(
    view: &PlayerView<'_>,
    site: FortifiedSiteId,
) -> impl Iterator<Item = Command> + use<> {
    view.defensive_strike_options(site)
        .into_iter()
        .filter(|entry| entry.availability == TacticalAvailability::Conditional)
        .map(move |entry| {
            let target = entry.target;
            tactical_order(match site {
                FortifiedSiteId::City(city) => TacticalCommand::CityRangedAttack { city, target },
                FortifiedSiteId::District(district) => {
                    TacticalCommand::DistrictRangedAttack { district, target }
                }
            })
        })
}

fn sample_optional_family(
    rng: &mut Rng,
    family: &ActionFamily,
    allowed: impl Fn(&Command) -> bool,
) -> Option<Command> {
    match family {
        ActionFamily::Base(_) => family.sample_with_base_filter(rng, allowed),
        ActionFamily::PolicyLoadout(_) | ActionFamily::CongressAid(_) => {
            (0..32).filter_map(|_| family.sample(rng)).find(allowed)
        }
        _ => {
            let candidates = family.representative_commands(rng);
            choose_commands(rng, candidates, allowed)
        }
    }
}

fn choose_commands(
    rng: &mut Rng,
    commands: impl IntoIterator<Item = Command>,
    allowed: impl Fn(&Command) -> bool,
) -> Option<Command> {
    let mut candidates = commands.into_iter().filter(allowed).collect();
    draw(rng, &mut candidates)
}

fn draw<T>(rng: &mut Rng, candidates: &mut Vec<T>) -> Option<T> {
    let index = rng.below(u32::try_from(candidates.len()).ok()?)?;
    Some(candidates.swap_remove(index as usize))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::StockPolicy;
    use crate::{
        engine::Simulator,
        engine::workers,
        model::{Plot, Terrain, Unit},
        rules::Ruleset,
        setup::{GameConfig, new_game},
        unit_orders::policy as unit_orders,
    };
    use std::sync::Arc;

    fn optional_sim(extra_units: usize, found_city: bool) -> Simulator {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                seed: 37,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let mut sim = Simulator::new(rules, game).unwrap();
        let mut session = sim.decision_session();
        let mut policy = RandomPolicy::new(3);
        loop {
            let view = session.player_view().unwrap();
            if view.obligations().is_empty()
                && (!found_city || view.owned_cities().next().is_some())
            {
                break;
            }
            let command = policy.choose_stock_view(&view).unwrap().unwrap();
            session.execute(actor, command).unwrap();
        }
        drop(session);
        let player = sim.game.players.get_mut(actor).unwrap();
        if found_city {
            player.gold = 100_000;
        }
        let mut template = None;
        for id in &player.units {
            let unit = sim.game.units.get_mut(*id).unwrap();
            if sim.rules.units.get(unit.kind.as_str()).unwrap().can_found {
                unit.movement = Default::default();
            } else if template.is_none() {
                template = Some(unit.clone());
            }
        }
        let template = template.unwrap();
        for _ in 0..extra_units {
            player.units.push(sim.game.units.insert(template.clone()));
        }
        sim
    }

    fn seed_for_kind(kind: u32, count: u32) -> u64 {
        (0..)
            .find(|&seed| Rng::new(seed).below(count) == Some(kind))
            .unwrap()
    }

    fn seed_for_previous_kind(view: &PlayerView<'_>, kind: u32, count: u32) -> u64 {
        let tactics = u32::from(!view.tactical_scopes().is_empty());
        let final_kind = u32::from(kind == count - 1);
        seed_for_kind(kind + tactics * final_kind, count + tactics)
    }

    #[test]
    fn stock_optional_diplomacy_samples_a_received_offer_without_compatibility() {
        use crate::{
            diplomacy::{self, Command as Diplomatic, Terms},
            ids::PlayerId,
        };

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let sender = PlayerId(1);
        let proposer = sim.game.players.get_mut(sender).unwrap();
        proposer.met.insert(actor);
        proposer.gold = 1000;
        diplomacy::apply_checked(
            &sim.rules,
            &mut sim.game,
            sender,
            Diplomatic::Propose {
                target: actor,
                give: Terms {
                    gold: 100,
                    ..Default::default()
                },
                receive: Terms::default(),
                duration: 10,
            },
        )
        .unwrap();
        sim.game.players.get_mut(actor).unwrap().met.remove(&sender);
        let before = sim.game.rng.clone();
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let scopes = view.diplomatic_scopes().collect::<Vec<_>>();
        assert!(matches!(&scopes[..], [DiplomacyScope::Offer(0)]));

        let decline = Command::System(SystemCommand::Diplomacy(Diplomatic::Respond {
            offer: 0,
            accept: false,
        }));
        let full = session.decision_frame().unwrap();
        assert!(full.action_space().contains(&decline));
        let seed = seed_for_previous_kind(&view, 3, 5);
        let mut first = RandomPolicy::new(seed);
        let mut second = RandomPolicy::new(seed);
        let choose = |policy: &mut RandomPolicy| policy.choose_stock_view(&view).unwrap().unwrap();
        let order = choose(&mut first);
        assert!(matches!(
            &order,
            Command::System(SystemCommand::Diplomacy(Diplomatic::Respond {
                offer: 0,
                ..
            }))
        ));
        assert_eq!(order, choose(&mut second));
        assert!(view.allows(&order).unwrap());
        assert!(full.action_space().contains(&order));
        assert_eq!(first.rng, second.rng);
        assert_eq!(session.game().rng, before);
    }

    fn sample_optional_scope(
        view: &PlayerView<'_>,
        matches_scope: impl Fn(&Command) -> bool,
    ) -> Command {
        for seed in 0..96 {
            let mut first = RandomPolicy::new(seed);
            let selected = first.choose_stock_view(view).unwrap();
            if let Some(order) = selected
                && matches_scope(&order)
            {
                let mut second = RandomPolicy::new(seed);
                assert_eq!(second.choose_stock_view(view).unwrap(), Some(order.clone()));
                assert_eq!(first.rng, second.rng);
                return order;
            }
        }
        panic!("optional scope was never sampled");
    }

    #[test]
    fn stock_optional_samples_borrowed_government_and_congress() {
        use crate::congress::{self, Command as CongressCommand, EmergencyCommand};

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .civics
            .extend(["code_of_laws".into(), "political_philosophy".into()]);
        player.free_configuration = true;
        let policies = sim
            .player_view()
            .unwrap()
            .policy_loadout_options()
            .unwrap()
            .unwrap()
            .first_change()
            .unwrap();
        sim.execute(actor, Command::SetPolicies { policies })
            .unwrap();
        let player = sim.game.players.get_mut(actor).unwrap();
        player.free_configuration = true;
        player.diplomatic_favor = 1000;
        sim.game.systems.congress.last_session = 1;
        congress::disaster(&mut sim.game, actor);

        let before = sim.game.rng.clone();
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let government = sample_optional_scope(&view, |order| {
            matches!(order, Command::SetGovernment { .. })
        });
        let policies =
            sample_optional_scope(&view, |order| matches!(order, Command::SetPolicies { .. }));
        let proposal = Command::System(SystemCommand::Congress(CongressCommand::Emergency(
            EmergencyCommand::Propose { opportunity: 0 },
        )));
        assert_eq!(
            sample_optional_scope(&view, |order| order == &proposal),
            proposal
        );

        let full = view.action_space().unwrap();
        for order in [government, policies, proposal] {
            assert!(full.contains(&order));
            assert!(view.allows(&order).unwrap());
        }
        assert_eq!(session.game().rng, before);
    }

    #[test]
    fn stock_optional_samples_borrowed_reward_without_environment_projection() {
        use crate::environment::{AUTOMATON_WARFARE_REWARD, Command as EnvironmentCommand};

        let mut sim = optional_sim(0, true);
        let actor = sim.game.active_player;
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let capital = sim.game.cities.get(city).unwrap().plot;
        let turn = sim.game.turn;
        let environment = &mut sim.game.systems.environment;
        environment
            .pending_unit_rewards
            .insert(actor, vec![AUTOMATON_WARFARE_REWARD.into()]);
        let hazard = environment.hazards.entry(capital).or_default();
        hazard.drought_until = turn + 1;
        hazard.fallout_until = turn + 2;

        let before = sim.game.rng.clone();
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let claim = sample_optional_scope(&view, |order| {
            matches!(
                order,
                Command::System(SystemCommand::Environment(
                    EnvironmentCommand::ClaimUnitReward { .. }
                ))
            )
        });
        assert!(view.allows(&claim).unwrap());
        assert!(view.action_space().unwrap().contains(&claim));

        assert_eq!(session.game().rng, before);
    }

    #[test]
    fn stock_optional_espionage_samples_a_held_prisoner_without_compatibility() {
        use crate::{
            espionage::{self, MissionState},
            ids::PlayerId,
        };

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let prisoner = sim.game.units.insert(Unit {
            kind: "spy".into(),
            owner: rival,
            hp: 100,
            ..Unit::default()
        });
        sim.game
            .players
            .get_mut(rival)
            .unwrap()
            .units
            .push(prisoner);
        espionage::initialize(&mut sim.game, prisoner, rival);
        sim.game
            .systems
            .espionage
            .spies
            .get_mut(&prisoner)
            .unwrap()
            .status = MissionState::Captured { captor: actor };
        let release = Command::System(SystemCommand::Espionage(espionage::Command::Release {
            spy: prisoner,
        }));
        let before = sim.game.rng.clone();

        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        assert!(view.allows(&release).unwrap());
        assert_eq!(
            view.optional_espionage_spies().collect::<Vec<_>>(),
            [prisoner]
        );
        let full = session.decision_frame().unwrap();
        assert!(full.action_space().contains(&release));
        let seed = seed_for_previous_kind(&view, 3, 5);
        let mut first = RandomPolicy::new(seed);
        let mut second = RandomPolicy::new(seed);
        for policy in [&mut first, &mut second] {
            let chosen = policy.choose_stock_view(&view);
            assert_eq!(chosen.unwrap(), Some(release.clone()));
        }
        assert_eq!(first.rng, second.rng);
        assert_eq!(session.game().rng, before);
        drop(session);

        let agent = sim.game.systems.espionage.spies.get_mut(&prisoner).unwrap();
        agent.owner = actor;
        agent.status = MissionState::Captured { captor: rival };
        sim.game.units.get_mut(prisoner).unwrap().owner = actor;
        sim.game
            .players
            .get_mut(rival)
            .unwrap()
            .units
            .retain(|&id| id != prisoner);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .units
            .push(prisoner);
        let view = sim.player_view().unwrap();
        assert_eq!(view.espionage_spies().collect::<Vec<_>>(), [prisoner]);
        assert!(view.optional_espionage_spies().next().is_none());
    }

    #[test]
    fn stock_optional_samples_a_missile_silo_without_compatibility() {
        use crate::air::{Arsenal, Command as AirCommand, DecisionScope, Device, Launcher};

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let plot = sim
            .player_view()
            .unwrap()
            .owned_units()
            .next()
            .unwrap()
            .1
            .plot;
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.improvement = Some(crate::model::Improvement {
            kind: "missile_silo".into(),
            pillaged: false,
        });
        sim.game.systems.air.arsenals.insert(
            actor,
            Arsenal {
                nuclear: 1,
                ..Arsenal::default()
            },
        );
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let before = sim.game.rng.clone();

        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        assert_eq!(view.air_scopes(), [DecisionScope::MissileSilo(plot)]);
        let full = session.decision_frame().unwrap();
        let seed = seed_for_previous_kind(&view, 3, 5);
        let mut first = RandomPolicy::new(seed);
        let mut second = RandomPolicy::new(seed);
        let selected = first.choose_stock_view(&view).unwrap().unwrap();
        assert!(
            matches!(selected, Command::System(SystemCommand::Air(AirCommand::Launch {
            launcher: Launcher::MissileSilo(origin),
            device: Device::Nuclear,
            plot: target,
        })) if origin == plot && origin != target)
        );
        assert!(view.allows(&selected).unwrap());
        assert!(full.action_space().contains(&selected));
        assert_eq!(second.choose_stock_view(&view).unwrap(), Some(selected));
        assert_eq!(first.rng, second.rng);
        assert_eq!(session.game().rng, before);
    }

    #[test]
    fn stock_optional_borrowed_kinds_skip_compatibility_export() {
        let sim = optional_sim(0, false);
        let view = sim.player_view().unwrap();
        for kind in [0, 1] {
            let mut stock =
                StockPolicy::Random(RandomPolicy::new(seed_for_previous_kind(&view, kind, 4)));
            let command = stock
                .choose_view(&view, || panic!("borrowed kind requested compatibility"))
                .unwrap()
                .unwrap();
            if kind == 0 {
                assert!(matches!(command, Command::MoveUnit { .. }));
            } else {
                assert!(unit_orders::unit(&command).is_some());
            }
            assert!(view.allows(&command).unwrap());
            let StockPolicy::Random(policy) = &stock else {
                unreachable!()
            };
            assert_eq!(policy.activation.used, [command]);
        }
    }

    #[test]
    fn stock_optional_retries_when_a_borrowed_kind_has_no_unused_order() {
        let sim = optional_sim(0, false);
        let view = sim.player_view().unwrap();
        let mut policy = RandomPolicy::new(seed_for_previous_kind(&view, 1, 4));
        policy.activation.begin(view.turn(), view.player());
        policy.activation.used = view
            .owned_units()
            .flat_map(|(id, _)| view.unit_order_options(id))
            .collect();
        assert!(!policy.activation.used.is_empty());
        let command = policy.choose_stock_view(&view).unwrap().unwrap();
        assert!(matches!(
            command,
            Command::MoveUnit { .. }
                | Command::System(SystemCommand::Tactics(_))
                | Command::EndTurn
        ));
    }

    #[test]
    fn stock_optional_end_turn_keeps_a_ticket_with_a_large_roster() {
        let sim = optional_sim(128, false);
        let view = sim.player_view().unwrap();
        assert!(view.owned_units().count() > 128);
        let mut policy = RandomPolicy::new(seed_for_previous_kind(&view, 3, 4));
        policy.activation.begin(view.turn(), view.player());
        let order = policy.choose_stock_view(&view).unwrap();
        assert_eq!(order, Some(Command::EndTurn));
        assert!(view.action_space().unwrap().contains(&Command::EndTurn));
    }

    #[test]
    fn stock_civilization_and_end_turn_match_exported_family_order_and_rng() {
        use crate::{
            MovementPoints,
            civilization::complete::{Comandante, Command as Ability, General},
            model::Era,
        };

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let player = sim.game.players.get(actor).unwrap();
        let source = sim.game.units.get(player.units[0]).unwrap().plot;
        let hidden = sim.game.board.neighbors(source)[0];
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civilization = "inca".into();
        player.leader = "pachacuti".into();
        player.civics.insert("foreign_trade".into());
        player
            .policies
            .extend(["caravansaries".into(), "maritime_industries".into()]);
        player.visible.remove(&hidden);
        player.discovered.insert(hidden);
        player.known_plots.entry(hidden).or_default().terrain = Terrain::Mountain;

        for (kind, general) in [
            ("comandante_general", Some(Comandante::RafaelUrdaneta)),
            ("builder", None),
            ("comandante_general", Some(Comandante::MarianoMontilla)),
            ("builder", None),
        ] {
            let id = crate::lifecycle::insert_unit(
                &mut sim.game,
                Unit {
                    owner: actor,
                    kind: kind.into(),
                    plot: source,
                    hp: 100,
                    movement: MovementPoints::ONE,
                    charges: 3,
                    ..Default::default()
                },
            );
            if let Some(identity) = general {
                sim.game.systems.civilization.generals.insert(
                    id,
                    General {
                        identity,
                        era: Era::Classical,
                    },
                );
            }
        }
        sim.game.players.get_mut(actor).unwrap().units.reverse();
        let view = sim.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let full = view.action_space().unwrap();
        let civilization_orders = |availability| {
            full.families
                .iter()
                .filter_map(move |family| {
                    let ActionFamily::Civilization(commands) = &family.choices else {
                        return None;
                    };
                    (availability == matches!(family.availability, Availability::Known))
                        .then_some(commands)
                })
                .flatten()
                .cloned()
                .map(|order| Command::System(SystemCommand::Civilization(order)))
                .collect::<Vec<_>>()
        };
        let known = civilization_orders(true);
        let conditional = civilization_orders(false);
        assert_eq!(
            known
                .iter()
                .filter(|order| matches!(
                    order,
                    Command::System(SystemCommand::Civilization(Ability::RetireGeneral { .. }))
                ))
                .count(),
            2
        );
        assert_eq!(
            conditional
                .iter()
                .filter(
                    |order| matches!(order, Command::System(SystemCommand::Civilization(
                    Ability::CreateInfrastructure { plot, .. }
                )) if *plot == hidden)
                )
                .count(),
            2
        );
        let end_turn = [Command::EndTurn];
        let all_civilization: Vec<_> = known.iter().chain(&conditional).cloned().collect();
        let all: Vec<_> = all_civilization.iter().chain(&end_turn).cloned().collect();
        for used in [
            &[][..],
            &known[..1],
            &known[..],
            &conditional[..],
            &end_turn[..],
            &all_civilization[..],
            &all[..],
        ] {
            for seed in 0..64 {
                let mut borrowed = RandomPolicy::new(seed);
                borrowed.activation.used = used.to_vec();
                let allowed = |command: &Command| !used.contains(command);
                let families = full.families.iter().filter(|family| match &family.choices {
                    ActionFamily::Base(commands) => {
                        !used.contains(&Command::EndTurn) && commands.contains(&Command::EndTurn)
                    }
                    ActionFamily::Civilization(_) => true,
                    _ => false,
                });
                let mut rng = Rng::new(seed);
                let expected = ActionSpace::sample_families(
                    &mut rng,
                    families,
                    &full.obligations,
                    |family, rng| {
                        sample_optional_family(rng, family, |order| {
                            allowed(order)
                                && matches!(
                                    order,
                                    Command::EndTurn
                                        | Command::System(SystemCommand::Civilization(_))
                                )
                        })
                    },
                );
                assert_eq!(
                    borrowed.choose_end_turn_or_civilization(&view),
                    expected,
                    "seed {seed}, used {used:?}"
                );
                assert_eq!(borrowed.rng, rng, "seed {seed}, used {used:?}");
                if let Some(command) = expected {
                    assert!(view.allows(&command).unwrap());
                }
            }
        }
    }

    #[test]
    fn stock_end_turn_and_legacy_alias_admission_need_no_export() {
        use crate::ids::{PlayerId, PlotId};

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let aliases = [
            SystemCommand::EstablishTradeRoute {
                from: CityId(0),
                to: CityId(1),
            },
            SystemCommand::DeclareWar {
                target: PlayerId(1),
            },
            SystemCommand::ProposeDeal {
                target: PlayerId(1),
                gold: 100,
                open_borders: false,
                peace: false,
            },
            SystemCommand::RespondDeal {
                deal: 0,
                accept: false,
            },
            SystemCommand::SendEnvoy {
                city_state: PlayerId(1),
            },
            SystemCommand::FoundReligion {
                city: CityId(0),
                name: "Faith".into(),
            },
            SystemCommand::SpreadReligion {
                unit: UnitId(0),
                city: CityId(0),
            },
            SystemCommand::RecruitGreatPerson,
            SystemCommand::AppointGovernor { city: CityId(0) },
            SystemCommand::CongressVote {
                candidate: actor,
                votes: 1,
            },
        ]
        .map(Command::System);
        {
            let view = sim.player_view().unwrap();
            let full = view.action_space().unwrap();
            for command in &aliases {
                assert!(!full.contains(command));
            }
            assert!(view.allows(&Command::EndTurn).unwrap());
            let seed = seed_for_previous_kind(&view, 3, 4);
            let mut policy = StockPolicy::Random(RandomPolicy::new(seed));
            assert_eq!(
                policy
                    .choose_view(&view, || panic!("major policy requested an NPC projection"))
                    .unwrap(),
                Some(Command::EndTurn)
            );
        }

        sim.game.players.get_mut(actor).unwrap().government = "unknown government".into();
        let view = sim.player_view().unwrap();
        assert!(view.export().is_err());
        for command in &aliases {
            assert!(!view.allows(command).unwrap());
        }
        assert!(
            !view
                .allows(&Command::MoveUnit {
                    unit: UnitId(u32::MAX),
                    to: PlotId(0),
                })
                .unwrap()
        );
    }

    #[test]
    fn stock_optional_purchase_skips_compatibility_export() {
        let mut sim = optional_sim(0, true);
        let actor = sim.game.active_player;
        let player = sim.game.players.get(actor).unwrap();
        let city = player.cities[0];
        let plot = sim.game.cities.get(city).unwrap().plot;
        let outside = sim.game.board.neighbors(plot)[0];
        for &id in &player.units {
            let unit = sim.game.units.get_mut(id).unwrap();
            if unit.plot == plot {
                unit.plot = outside;
            }
        }
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        let unit_purchases: Vec<_> =
            purchase_orders(&view, (city, ConstructionCategory::Units, Currency::Gold)).collect();
        assert!(
            !unit_purchases.is_empty(),
            "no Gold unit purchase in {city:?}"
        );
        assert!(
            unit_purchases
                .iter()
                .all(|command| actions.contains(command))
        );
        let mut stock = StockPolicy::Random(RandomPolicy::new(seed_for_previous_kind(&view, 2, 6)));
        let command = stock
            .choose_view(&view, || panic!("purchase requested compatibility"))
            .unwrap()
            .unwrap();
        assert!(matches!(command, Command::Purchase { .. }), "{command:?}");
        assert!(view.allows(&command).unwrap());
        assert!(actions.contains(&command));
    }

    fn optional_worker_city_sim() -> (Simulator, UnitId, CityId) {
        let mut sim = optional_sim(0, true);
        let actor = sim.game.active_player;
        let city = sim.game.players.get(actor).unwrap().cities[0];
        let city_data = sim.game.cities.get(city).unwrap();
        let plot = city_data
            .territory
            .iter()
            .copied()
            .find(|&plot| plot != city_data.plot)
            .unwrap();
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            terrain: Terrain::Grassland,
            resource: Some("rice".into()),
            ..Plot::default()
        };
        let worker = sim.game.units.insert(Unit {
            owner: actor,
            plot,
            kind: "builder".into(),
            hp: 100,
            movement: crate::MovementPoints::ONE,
            charges: 2,
            ..Unit::default()
        });
        let player = sim.game.players.get_mut(actor).unwrap();
        player.units.push(worker);
        player.technologies.insert("pottery".into());
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        (sim, worker, city)
    }

    #[test]
    fn stock_optional_worker_descriptor_observes_capabilities_and_charges() {
        let (mut sim, worker, _) = optional_worker_city_sim();
        let plot = sim.game.units.get(worker).unwrap().plot;
        sim.game.board.get_mut(plot).unwrap().improvement = Some(crate::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let actor = sim.game.active_player;
        let warrior = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| sim.game.units.get(id).unwrap().kind == "warrior")
            .unwrap();
        let view = sim.player_view().unwrap();
        assert!(!view.may_offer_worker_options(warrior, view.owned_unit(warrior).unwrap()));
        assert!(view.may_offer_worker_options(worker, view.owned_unit(worker).unwrap()));

        let unit = sim.game.units.get_mut(worker).unwrap();
        unit.charges = 0;
        unit.kind = "warrior".into();
        unit.inherited_worker.remove_improvements = true;
        let view = sim.player_view().unwrap();
        assert!(view.may_offer_worker_options(worker, view.owned_unit(worker).unwrap()));
        assert_eq!(
            view.worker_options(worker),
            [Command::RemoveImprovement { builder: worker }]
        );

        let unit = sim.game.units.get_mut(worker).unwrap();
        unit.inherited_worker.survives_last_charge = true;
        let view = sim.player_view().unwrap();
        assert!(!view.may_offer_worker_options(worker, view.owned_unit(worker).unwrap()));
        assert!(view.worker_options(worker).is_empty());

        let unit = sim.game.units.get_mut(worker).unwrap();
        unit.kind = "builder".into();
        unit.charges = 2;
        unit.movement = crate::MovementPoints::ZERO;
        let view = sim.player_view().unwrap();
        assert!(!view.may_offer_worker_options(worker, view.owned_unit(worker).unwrap()));
        assert!(view.worker_options(worker).is_empty());
    }

    fn is_city_economy(command: &Command) -> bool {
        matches!(
            command,
            Command::SetCitizenFocus { .. }
                | Command::AssignCitizen { .. }
                | Command::System(SystemCommand::CityEconomy(_))
        )
    }

    #[test]
    fn stock_optional_worker_and_city_orders_skip_export_and_replay() {
        let (sim, worker, city) = optional_worker_city_sim();
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        let worker_options = view.worker_options(worker);
        assert!(
            worker_options
                .iter()
                .any(|command| matches!(command, Command::ImproveTile { .. }))
        );
        assert!(worker_options.contains(&Command::HarvestResource {
            builder: worker,
            city
        }));
        let city_options = view.city_economy_options(city);
        assert!(
            city_options
                .iter()
                .any(|command| matches!(command, Command::SetCitizenFocus { .. }))
        );
        assert!(
            city_options
                .iter()
                .any(|command| matches!(command, Command::AssignCitizen { .. }))
        );
        assert!(
            city_options
                .iter()
                .any(|command| matches!(command, Command::System(SystemCommand::CityEconomy(_))))
        );

        for command in actions.representative_commands() {
            if workers::builder(&command).is_some() {
                assert!(worker_options.contains(&command), "{command:?}");
            }
            if is_city_economy(&command) {
                assert!(city_options.contains(&command), "{command:?}");
            }
        }
        for command in worker_options.iter().chain(&city_options) {
            assert!(actions.contains(command), "{command:?}");
        }
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let replay = restored.player_view().unwrap();
        for (kind, options) in [(4, worker_options), (5, city_options)] {
            let make_policy =
                || StockPolicy::Random(RandomPolicy::new(seed_for_previous_kind(&view, kind, 7)));
            let draw = |policy: &mut StockPolicy, view: &PlayerView<'_>| {
                policy
                    .choose_view(view, || panic!("migrated kind requested compatibility"))
                    .unwrap()
                    .unwrap()
            };
            let command = draw(&mut make_policy(), &view);
            assert!(options.contains(&command), "{command:?}");
            assert!(view.allows(&command).unwrap());
            assert_eq!(command, draw(&mut make_policy(), &replay));
        }
    }

    fn adjacent_enemy(sim: &mut Simulator) -> (UnitId, UnitId) {
        let actor = sim.game.active_player;
        let (attacker, origin) = sim
            .game
            .units
            .iter()
            .find_map(|(id, unit)| {
                (unit.owner == actor && unit.kind == "warrior").then_some((id, unit.plot))
            })
            .unwrap();
        let (target, enemy) = sim
            .game
            .units
            .iter()
            .find_map(|(id, unit)| {
                (unit.owner != actor && unit.kind == "warrior").then_some((id, unit.owner))
            })
            .unwrap();
        let plot = sim
            .game
            .board
            .neighbors(origin)
            .into_iter()
            .find(|&plot| sim.game.units.iter().all(|(_, unit)| unit.plot != plot))
            .unwrap();
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = crate::model::Terrain::Grassland;
        tile.feature = None;
        sim.game.board.cliff_edges.clear();
        sim.game.units.get_mut(target).unwrap().plot = plot;
        sim.game.diplomacy.relation_mut(actor, enemy).at_war = true;
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        (attacker, target)
    }

    #[test]
    fn stock_optional_tactics_match_exported_repair_raid_and_plunder() {
        use crate::policy::DecisionInputMode;

        let (mut sim, worker, city) = optional_worker_city_sim();
        let (attacker, _) = adjacent_enemy(&mut sim);
        let work_plot = sim.game.units.get(worker).unwrap().plot;
        sim.game.board.get_mut(work_plot).unwrap().improvement = Some(crate::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        let actor = sim.game.active_player;
        let center = sim.game.cities.get(city).unwrap().plot;
        let vacant = |&plot: &crate::ids::PlotId| {
            plot != center && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        };
        let sea = sim
            .game
            .board
            .neighbors(center)
            .into_iter()
            .find(vacant)
            .unwrap();
        let village = sim
            .game
            .board
            .neighbors(sea)
            .into_iter()
            .find(vacant)
            .unwrap();
        let sea_tile = sim.game.board.get_mut(sea).unwrap();
        *sea_tile = Plot {
            owner: sea_tile.owner,
            terrain: Terrain::Coast,
            ..Default::default()
        };
        let village_tile = sim.game.board.get_mut(village).unwrap();
        *village_tile = Plot {
            owner: village_tile.owner,
            terrain: Terrain::Grassland,
            ..Default::default()
        };
        sim.game.systems.npc.villages.insert(village);
        let raider = sim.game.units.insert(Unit {
            owner: actor,
            plot: sea,
            kind: "privateer".into(),
            hp: 100,
            movement: crate::MovementPoints::ONE,
            ..Default::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(raider);
        let rival = crate::ids::PlayerId(1);
        let trader = sim.game.units.insert(Unit {
            owner: rival,
            plot: village,
            kind: "trader".into(),
            hp: 100,
            ..Default::default()
        });
        sim.game.players.get_mut(rival).unwrap().units.push(trader);
        // Plunder and the observation use the active Trader's current leg.
        let route = sim.game.trade_routes.insert(crate::trade::TradeRoute {
            owner: rival,
            origin: city,
            destination: city,
            trader,
            path: vec![village],
            path_domains: vec![crate::trade::RouteDomain::Land],
            path_index: 0,
            returning: false,
            elapsed_turns: 1,
        });
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let raid = Command::System(SystemCommand::Tactics(
            crate::tactics::Command::CoastalRaid {
                unit: raider,
                plot: village,
                target: crate::tactics::PillageTarget::TribalVillage,
            },
        ));
        let plunder = tactical_order(TacticalCommand::PlunderTradeRoute {
            unit: raider,
            route,
        });
        assert!(sim.validate(actor, &raid).is_ok());
        assert!(sim.validate(actor, &plunder).is_ok());
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let (_, full) = session
            .self_play_inputs(DecisionInputMode::Managed)
            .unwrap();
        assert!(full.families.iter().any(|family| matches!(&family.choices, ActionFamily::Attack(attack) if attack.attacker == attacker)));
        assert!(full.contains(&Command::RepairTile { builder: worker }));
        let retained_repair =
            Command::System(SystemCommand::Tactics(crate::tactics::Command::Repair {
                unit: worker,
                target: crate::tactics::PillageTarget::Improvement,
            }));
        assert!(full.contains(&retained_repair));
        assert!(full.contains(&raid));
        assert!(full.contains(&plunder));
        let allowed = [&retained_repair, &raid, &plunder];
        let sampled = sample_optional_scope(&view, |order| allowed.contains(&order));
        assert!(view.allows(&sampled).unwrap());
        assert!(full.contains(&sampled));
        assert_eq!(
            RandomPolicy::new(0).choose_end_turn_or_civilization(&view),
            Some(Command::EndTurn)
        );
    }

    #[test]
    fn borrowed_paradrop_from_allied_and_suzerain_territory_matches_export() {
        use crate::{
            diplomacy::{self, Alliance, AllianceKind},
            ids::PlayerId,
            model::{Diplomacy, PlayerKind},
            policy::DecisionInputMode,
        };

        for city_state in [false, true] {
            let mut sim = optional_sim(0, false);
            let actor = sim.game.active_player;
            let host = PlayerId(1);
            let (unit, origin) = sim
                .game
                .units
                .iter()
                .find_map(|(id, unit)| {
                    (unit.owner == actor && unit.kind == "warrior").then_some((id, unit.plot))
                })
                .unwrap();
            let destination = sim
                .game
                .board
                .neighbors(origin)
                .into_iter()
                .find(|&plot| sim.game.units.iter().all(|(_, unit)| unit.plot != plot))
                .unwrap();
            sim.game.units.get_mut(unit).unwrap().kind = "spec_ops".into();
            sim.game.players.get_mut(actor).unwrap().met.insert(host);
            if city_state {
                sim.game.players.get_mut(host).unwrap().kind = PlayerKind::CityState;
                diplomacy::ensure_city_states(&mut sim.game);
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .envoys
                    .insert(host, 3);
                assert_eq!(diplomacy::suzerain(&sim.game, host), Some(actor));
            } else {
                sim.game.diplomacy.relation_mut(actor, host).alliance = true;
                sim.game.systems.diplomacy.alliances.insert(
                    Diplomacy::key(actor, host),
                    Alliance {
                        a: actor,
                        b: host,
                        kind: AllianceKind::Military,
                        experience: 0,
                        until: sim.game.turn + 10,
                        boost_elapsed: 0,
                    },
                );
            }
            *sim.game.board.get_mut(origin).unwrap() = Plot {
                owner: Some(host),
                terrain: Terrain::Grassland,
                ..Default::default()
            };
            *sim.game.board.get_mut(destination).unwrap() = Plot {
                terrain: Terrain::Grassland,
                ..Default::default()
            };
            crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
            let order = tactical_order(TacticalCommand::Paradrop {
                unit,
                to: destination,
            });
            let session = sim.decision_session();
            let (_, full) = session
                .self_play_inputs(DecisionInputMode::Managed)
                .unwrap();
            assert!(full.contains(&order), "city-state = {city_state}");
            let view = session.player_view().unwrap();
            let borrowed = view.tactical_options(unit).into_iter().find_map(|family| {
                family
                    .choices
                    .contains(&order)
                    .then_some(family.availability)
            });
            assert_eq!(borrowed.as_ref(), full.availability(&order));
            assert!(view.allows(&order).unwrap());
        }
    }

    #[test]
    fn stock_optional_uses_borrowed_authored_pantheon_air_deployment() {
        use crate::policy::DecisionInputMode;

        let sim = optional_sim(0, true);
        let mut rules = (*sim.rules).clone();
        rules.units.get_mut("builder").unwrap().domain = crate::rules::Domain::Air;
        let mut sim = Simulator::new(Arc::new(rules), sim.game).unwrap();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.faith = 100_000;
        let city = player.cities[0];
        let city_data = sim.game.cities.get_mut(city).unwrap();
        let plot = city_data
            .territory
            .iter()
            .copied()
            .find(|&plot| plot != city_data.plot)
            .unwrap();
        let aerodrome = sim.game.districts.insert(crate::model::District {
            city,
            plot,
            kind: "aerodrome".into(),
            ..Default::default()
        });
        city_data.districts.push(aerodrome);
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            district: Some(aerodrome),
            terrain: Terrain::Grassland,
            ..Default::default()
        };
        let fighter = sim.game.units.insert(Unit {
            owner: actor,
            plot,
            kind: "fighter".into(),
            hp: 100,
            movement: crate::MovementPoints::ONE,
            ..Default::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(fighter);
        sim.game.systems.air.aircraft.insert(
            fighter,
            crate::air::Aircraft {
                base: crate::air::Base::Aerodrome(aerodrome),
                patrol: None,
            },
        );
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let order = Command::System(SystemCommand::Religion(
            crate::religion::Command::SelectPantheon {
                belief: "fertility_rites".into(),
            },
        ));
        let patrol = Command::System(SystemCommand::Air(crate::air::Command::Patrol {
            unit: fighter,
            plot,
        }));
        assert!(sim.validate(actor, &order).is_ok());
        assert!(sim.validate(actor, &patrol).is_ok());
        let session = sim.decision_session();
        let (full_facts, full) = session
            .self_play_inputs(DecisionInputMode::Managed)
            .unwrap();
        assert!(full.contains(&order));
        assert!(session.player_view().unwrap().allows(&order).unwrap());
        assert!(full.contains(&patrol));
        assert!(session.player_view().unwrap().allows(&patrol).unwrap());
        assert!(
            full_facts
                .units
                .iter()
                .any(|(id, unit)| *id == fighter && unit.grounded_at_airfield)
        );
        let full_city = &full_facts.construction.as_ref().unwrap().cities[&city];
        assert!(full_city.air_deployment_plots.contains(&plot));
    }

    #[test]
    fn stock_optional_culture_and_rock_band_sample_authored_deployment_without_compatibility() {
        use crate::{
            culture::{self, Class, DecisionScope},
            model::District,
            policy::DecisionInputMode,
            rock_bands,
            rules::Domain,
            visibility::refresh_visibility,
        };

        let sim = optional_sim(0, true);
        let mut rules = (*sim.rules).clone();
        for key in ["naturalist", "rock_band"] {
            rules.units.get_mut(key).unwrap().domain = Domain::Air;
        }
        let mut sim = Simulator::new(Arc::new(rules), sim.game).unwrap();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        let city = player.cities[0];
        player.faith = 100_000;
        player.pantheon = Some("fertility_rites".into());
        player
            .civics
            .extend(["conservation".into(), "cold_war".into()]);
        for id in std::mem::take(&mut player.units) {
            sim.game.units.remove(id);
        }
        let passed = Class::ALL
            .into_iter()
            .filter_map(|class| culture::candidate(&sim.game, class))
            .map(|definition| definition.id.clone())
            .collect();
        sim.game.systems.culture.passed.insert(actor, passed);

        let city_data = sim.game.cities.get_mut(city).unwrap();
        let plot = city_data
            .territory
            .iter()
            .copied()
            .find(|&plot| plot != city_data.plot)
            .unwrap();
        let aerodrome = sim.game.districts.insert(District {
            city,
            plot,
            kind: "aerodrome".into(),
            ..Default::default()
        });
        city_data.districts.push(aerodrome);
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            district: Some(aerodrome),
            terrain: Terrain::Grassland,
            ..Default::default()
        };
        refresh_visibility(&sim.rules, &mut sim.game);
        let loadout = sim
            .player_view()
            .unwrap()
            .policy_loadout_options()
            .unwrap()
            .unwrap();
        let policies = loadout.sample(&mut Rng::new(0)).unwrap();
        sim.execute(actor, Command::SetPolicies { policies })
            .unwrap();
        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold = 0;
        player.met.clear();

        let naturalist = Command::System(SystemCommand::Culture(
            culture::Command::PurchaseNaturalist { city },
        ));
        let purchase = |name: &str| {
            Command::System(SystemCommand::RockBand(rock_bands::Command::Purchase {
                city,
                name: name.into(),
            }))
        };
        let suggested = purchase("New Band");
        let custom = purchase("The Comets");
        let invalid = purchase("\n");
        for command in [&naturalist, &suggested, &custom] {
            sim.validate(actor, command)
                .unwrap_or_else(|error| panic!("{command:?}: {error}"));
        }
        assert!(sim.validate(actor, &invalid).is_err());

        let before = sim.game.rng.clone();
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        assert_eq!(view.culture_scopes(), [DecisionScope::City(city)]);
        assert!(matches!(
            &view.rock_band_scopes()[..],
            [RockBandScope::Purchase(id)] if *id == city
        ));
        assert!(view.religion_scopes().is_empty());
        assert!(view.air_scopes().is_empty());
        assert!(view.diplomatic_scopes().next().is_none());
        let (full_facts, full) = session.self_play_inputs(DecisionInputMode::Full).unwrap();
        let full_city = &full_facts.construction.unwrap().cities[&city];
        assert!(full_city.air_deployment_plots.contains(&plot));
        for command in [&naturalist, &suggested, &custom] {
            assert!(view.allows(command).unwrap(), "{command:?}");
            assert!(full.contains(command), "{command:?}");
        }
        assert!(!view.allows(&invalid).unwrap());
        assert!(!full.contains(&invalid));
        // The empty roster leaves Purchase, City Economy and the two Culture kinds before End Turn.
        for (kind, expected) in [(2, naturalist), (3, suggested)] {
            let seed = seed_for_previous_kind(&view, kind, 5);
            let mut first = RandomPolicy::new(seed);
            let mut second = RandomPolicy::new(seed);
            for policy in [&mut first, &mut second] {
                let command = policy.choose_stock_view(&view).unwrap().unwrap();
                assert_eq!(command, expected);
                assert_eq!(policy.activation.used, [command]);
            }
            assert_eq!(first.rng, second.rng);
        }
        assert_eq!(session.game().rng, before);
    }

    #[test]
    fn stock_optional_rock_band_retries_unused_choices_in_the_drawn_scope() {
        use crate::rock_bands::{Band, Command as BandCommand, Promotion};

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        let plot = sim.game.units.get(player.units[0]).unwrap().plot;
        for id in std::mem::take(&mut player.units) {
            sim.game.units.remove(id);
        }
        player.met.clear();
        let unit = sim.game.units.insert(Unit {
            owner: actor,
            kind: "rock_band".into(),
            plot,
            hp: 100,
            movement: crate::MovementPoints::ONE,
            ..Default::default()
        });
        player.units.push(unit);
        sim.game.systems.culture.rock_bands.bands.insert(
            unit,
            Band {
                owner: actor,
                name: "The Comets".into(),
                level: 1,
                album_sales: 0,
                promotions: Default::default(),
                offered: vec![Promotion::SpaceRock, Promotion::AlbumCoverArt],
                performed: Default::default(),
            },
        );

        let view = sim.player_view().unwrap();
        assert_eq!(view.rock_band_ids().collect::<Vec<_>>(), [unit]);
        let families = view.rock_band_options(unit);
        let [naming, promotions] = families.as_slice() else {
            panic!("expected naming and promotions");
        };
        assert!(matches!(&naming.choices, ActionFamily::RockBandName(_)));
        let promote = |promotion| BandCommand::Promote { unit, promotion };
        let album = promote(Promotion::AlbumCoverArt);
        let space = promote(Promotion::SpaceRock);
        assert!(matches!(
            &promotions.choices,
            ActionFamily::RockBand(offers) if offers.as_slice() == [&album, &space].map(Clone::clone)
        ));
        let rename = Command::System(SystemCommand::RockBand(BandCommand::Name {
            unit,
            name: "The Comets".into(),
        }));
        let used_promotion = Command::System(SystemCommand::RockBand(album));
        let remaining = Command::System(SystemCommand::RockBand(space));
        let full = view.action_space().unwrap();
        for order in [&rename, &used_promotion, &remaining] {
            assert!(view.allows(order).unwrap(), "{order:?}");
            assert!(full.contains(order), "{order:?}");
        }

        // Navigation and Unit Orders precede the Band draw with this roster.
        let mut policy = RandomPolicy::new(seed_for_previous_kind(&view, 2, 4));
        policy.activation.begin(view.turn(), view.player());
        policy.activation.record(&rename);
        policy.activation.record(&used_promotion);
        let selected = policy.choose_stock_view(&view).unwrap().unwrap();
        assert_eq!(selected, remaining);
        assert_eq!(policy.activation.used, [rename, used_promotion, remaining]);
    }

    #[test]
    fn stock_optional_pantheon_skips_compatibility_export() {
        use crate::religion;

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.faith = 100_000;
        for unit in std::mem::take(&mut player.units) {
            sim.game.units.remove(unit);
        }
        let before = sim.game.rng.clone();
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.obligations().is_empty());
        assert_eq!(view.religion_scopes().len(), 1);

        let seed = seed_for_previous_kind(&view, 0, 2);
        let mut first = RandomPolicy::new(seed);
        let mut second = RandomPolicy::new(seed);
        let choose = |policy: &mut RandomPolicy| policy.choose_stock_view(&view).unwrap().unwrap();
        let chosen = choose(&mut first);
        assert_eq!(chosen, choose(&mut second));
        assert_eq!(first.rng, second.rng);
        assert_eq!(session.game().rng, before);
        assert!(matches!(
            chosen,
            Command::System(SystemCommand::Religion(
                religion::Command::SelectPantheon { .. }
            ))
        ));
        assert!(view.allows(&chosen).unwrap());
        let full = view.action_space().unwrap();
        assert!(full.contains(&chosen));
    }

    #[test]
    fn stock_optional_attack_skips_compatibility_export() {
        let mut sim = optional_sim(0, false);
        let (attacker, target) = adjacent_enemy(&mut sim);

        let view = sim.player_view().unwrap();
        let mut stock = StockPolicy::Random(RandomPolicy::new(seed_for_previous_kind(&view, 2, 5)));
        let command = stock
            .choose_view(&view, || panic!("attack requested compatibility"))
            .unwrap()
            .unwrap();
        assert_eq!(
            command,
            Command::Attack {
                mode: crate::engine::AttackMode::Melee,
                attacker,
                target: crate::engine::AttackTarget::Unit(target),
            }
        );
        assert!(view.allows(&command).unwrap());
        assert!(view.action_space().unwrap().contains(&command));
    }

    fn optional_trade_and_tactics_sim() -> Simulator {
        use crate::{ids::PlayerId, model::City, visibility::refresh_visibility};

        let mut sim = optional_sim(0, true);
        let actor = sim.game.active_player;
        let city = sim.game.players.get(actor).unwrap().cities[0];
        let center = sim.game.cities.get(city).unwrap().plot;
        let [
            civilian_plot,
            military_plot,
            district_plot,
            second_unit_plot,
            second_city_plot,
            _,
        ] = <[_; 6]>::try_from(sim.game.board.neighbors(center)).unwrap();
        for id in sim.game.board.neighbors(center) {
            let plot = sim.game.board.get_mut(id).unwrap();
            plot.terrain = Terrain::Grassland;
            crate::vegetation::remove(plot);
        }
        sim.game.board.cliff_edges.clear();

        for kind in crate::research::ResearchKind::ALL {
            let player = sim.game.players.get(actor).unwrap();
            if kind.track(player).destination.is_some() {
                sim.execute(actor, Command::CancelResearchDestination { kind })
                    .unwrap();
            }
        }
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("foreign_trade".into());
        let loadout = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|order| matches!(order, Command::SetPolicies { .. }))
            .unwrap();
        sim.execute(actor, loadout).unwrap();
        let (alternate, _) = crate::lifecycle::insert_founded_city(
            &mut sim.game,
            City {
                owner: actor,
                founder: actor,
                plot: second_city_plot,
                name: "Second city".into(),
                population: 1,
                hp: 200,
                territory: [second_city_plot].into(),
                ..Default::default()
            },
        );
        let alternate_center = sim.game.insert_district(crate::model::District {
            city: alternate,
            kind: "city_center".into(),
            plot: second_city_plot,
            ..Default::default()
        });
        sim.game
            .cities
            .get_mut(alternate)
            .unwrap()
            .districts
            .push(alternate_center);
        let tile = sim.game.board.get_mut(second_city_plot).unwrap();
        tile.city = Some(alternate);
        tile.district = Some(alternate_center);
        sim.execute(
            actor,
            Command::SetProduction {
                city: alternate,
                production: crate::model::Production::Unit("warrior".into()),
            },
        )
        .unwrap();
        let district = sim.game.insert_district(crate::model::District {
            city,
            kind: "encampment".into(),
            plot: district_plot,
            fortification: Some(Default::default()),
            ..Default::default()
        });
        let city = sim.game.cities.get_mut(city).unwrap();
        city.districts.push(district);
        city.territory.extend([district_plot, second_unit_plot]);
        city.worked_plots.remove(&second_city_plot);
        let tile = sim.game.board.get_mut(district_plot).unwrap();
        tile.district = Some(district);
        tile.owner = Some(actor);
        sim.game.board.get_mut(second_unit_plot).unwrap().owner = Some(actor);

        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(["iron_working".into(), "steel".into()]);
        player.resources.insert("iron".into(), 50);
        let warrior = player
            .units
            .iter()
            .copied()
            .find(|&unit| sim.game.units.get(unit).unwrap().kind == "warrior")
            .unwrap();
        let first = sim.game.units.get_mut(warrior).unwrap();
        first.plot = center;
        first.promotion_ready = true;
        let second = Unit {
            plot: second_unit_plot,
            ..first.clone()
        };
        let trader = Unit {
            owner: actor,
            kind: "trader".into(),
            plot: center,
            hp: 100,
            movement: crate::MovementPoints::ONE,
            ..Default::default()
        };
        for unit in [second, trader] {
            player.units.push(sim.game.units.insert(unit));
        }
        let rival = PlayerId(1);
        let enemy_ids = sim.game.players.get(rival).unwrap().units.clone();
        for id in enemy_ids {
            let unit = sim.game.units.get_mut(id).unwrap();
            unit.plot = if unit.kind == "warrior" {
                military_plot
            } else {
                civilian_plot
            };
        }
        sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
        refresh_visibility(&sim.rules, &mut sim.game);
        sim
    }

    fn is_migrated_order(command: &Command) -> bool {
        matches!(
            command,
            Command::UpgradeUnit { .. }
                | Command::System(SystemCommand::Trade(_) | SystemCommand::Tactics(_))
        )
    }

    #[test]
    fn stock_optional_trade_and_tactics_match_named_export_and_replay() {
        let mut sim = optional_trade_and_tactics_sim();
        let view = sim.player_view().unwrap();
        assert!(view.obligations().is_empty(), "{:?}", view.obligations());
        let named = view.action_space().unwrap();
        let mut trade = Vec::new();
        let mut promotions = Vec::new();
        let mut upgrades = Vec::new();
        let mut captures = Vec::new();
        for (unit, _) in view.owned_units() {
            trade.extend(
                view.trade_options(unit)
                    .into_iter()
                    .map(|order| Command::System(SystemCommand::Trade(order))),
            );
            promotions.extend(view.promotion_options(unit).map(|promotion| {
                tactical_order(TacticalCommand::Promote {
                    unit,
                    promotion: promotion.into(),
                })
            }));
            if view.upgrade_option(unit).is_some() {
                upgrades.push(Command::UpgradeUnit { unit });
            }
            captures.extend(
                view.civilian_capture_options(unit)
                    .into_iter()
                    .map(|entry| {
                        tactical_order(TacticalCommand::CaptureCivilian {
                            unit,
                            target: entry.target,
                        })
                    }),
            );
        }
        let strikes: Vec<_> = view
            .defensive_strike_sites()
            .flat_map(|site| defensive_strike_orders(&view, site))
            .collect();
        assert!(strikes.iter().any(|order| matches!(
            order,
            Command::System(SystemCommand::Tactics(
                TacticalCommand::CityRangedAttack { .. }
            ))
        )));
        assert!(strikes.iter().any(|order| matches!(
            order,
            Command::System(SystemCommand::Tactics(
                TacticalCommand::DistrictRangedAttack { .. }
            ))
        )));
        assert_eq!(upgrades.len(), 2);

        let kinds = [trade, promotions, upgrades, strikes, captures];
        let tactics: Vec<_> = view
            .owned_units()
            .flat_map(|(id, _)| {
                view.tactical_orders()
                    .into_iter()
                    .flat_map(move |orders| orders.options(id).commands().map(tactical_order))
            })
            .collect();
        let candidates: Vec<_> = kinds.iter().flatten().chain(&tactics).collect();
        let exported: Vec<_> = named
            .representative_commands()
            .into_iter()
            .filter(is_migrated_order)
            .collect();
        assert_eq!(candidates.len(), exported.len());
        for order in &candidates {
            assert!(named.contains(order), "{order:?}");
            assert!(view.allows(order).unwrap(), "{order:?}");
        }
        let draw = |offset, view: &PlayerView<'_>| {
            let seed = seed_for_previous_kind(view, 5 + offset, 12);
            let mut stock = StockPolicy::Random(RandomPolicy::new(seed));
            stock
                .choose_view(view, || panic!("migrated kind requested compatibility"))
                .unwrap()
                .unwrap()
        };
        let original: Vec<_> = (0..5).map(|offset| draw(offset, &view)).collect();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.units.reverse();
        player.cities.reverse();
        let restored =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        let replay = restored.player_view().unwrap();
        for (offset, (orders, command)) in kinds.iter().zip(original).enumerate() {
            assert!(orders.contains(&command), "{offset}: {command:?}");
            assert_eq!(command, draw(u32::try_from(offset).unwrap(), &replay));
        }
    }

    #[test]
    fn stock_optional_exhausted_trade_draw_retries_end_turn() {
        let sim = optional_trade_and_tactics_sim();
        let view = sim.player_view().unwrap();
        let trade: Vec<_> = view
            .owned_units()
            .flat_map(|(id, _)| view.trade_options(id))
            .collect();
        assert!(!trade.is_empty());
        assert_eq!(
            view.owned_units()
                .filter(|(_, unit)| view.may_offer_trade_options(unit))
                .count(),
            1
        );
        let kinds = 12 + u32::from(!view.tactical_scopes().is_empty());
        let seed = (0..)
            .find(|&seed| {
                let mut rng = Rng::new(seed);
                rng.below(kinds) == Some(5)
                    && rng.below(1) == Some(0)
                    && rng.below(kinds - 1) == Some(5)
            })
            .unwrap();
        let mut policy = RandomPolicy::new(seed);
        policy.activation.begin(view.turn(), view.player());
        for order in trade {
            policy
                .activation
                .record(&Command::System(SystemCommand::Trade(order)));
        }
        let order = policy.choose_stock_view(&view).unwrap().unwrap();
        assert_eq!(order, Command::EndTurn);
        assert!(view.allows(&order).unwrap());
        let mut expected = Rng::new(seed);
        for bound in [kinds, 1, kinds - 1, 1, 1] {
            expected.below(bound);
        }
        assert_eq!(policy.rng, expected);
    }
}
