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
        let commands: Vec<_> = view.government_orders().collect();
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
    let construction = view.construction();
    let choices = construction
        .city(city)
        .map(|local| {
            let mut choices = local.candidates(category, ConstructionMethod::Purchase(currency));
            choices.retain(|(item, choice)| {
                !matches!(choice.availability, Availability::Unconfirmed { .. })
                    && !local.purchase_deployment_blocked(item)
            });
            choices
        })
        .unwrap_or_default();
    choices.into_iter().map(move |(item, _)| Command::Purchase {
        city,
        item,
        currency,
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
    use crate::model::DistrictKind;
    use crate::model::ImprovementKind;
    use crate::policy::StockPolicy;
    use crate::{
        engine::Simulator,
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
            player.gold.set_cents(100_000);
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
    fn stock_optional_diplomacy_samples_a_received_offer() {
        use crate::{
            diplomacy::{self, Command as Diplomatic, Terms},
            ids::PlayerId,
        };

        let mut sim = optional_sim(0, false);
        let actor = sim.game.active_player;
        let sender = PlayerId(1);
        let proposer = sim.game.players.get_mut(sender).unwrap();
        proposer.met.insert(actor);
        proposer.gold.set_cents(1000);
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
        let full = view.action_space().unwrap();
        assert!(full.contains(&decline));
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
        assert!(full.contains(&order));
        assert_eq!(first.rng, second.rng);
        assert_eq!(session.game().rng, before);
    }

    #[test]
    fn stock_optional_espionage_samples_a_held_prisoner() {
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
        espionage::initialize(&sim.rules, &mut sim.game, prisoner, rival);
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
        let full = view.action_space().unwrap();
        assert!(full.contains(&release));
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
    fn stock_optional_borrowed_kinds() {
        let sim = optional_sim(0, false);
        let view = sim.player_view().unwrap();
        for kind in [0, 1] {
            let mut stock =
                StockPolicy::Random(RandomPolicy::new(seed_for_previous_kind(&view, kind, 4)));
            let command = stock.choose_view(&view).unwrap().unwrap();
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
    fn stock_optional_uses_borrowed_authored_pantheon_air_deployment() {
        let sim = optional_sim(0, true);
        let mut rules = (*sim.rules).clone();
        rules.units.get_mut("builder").unwrap().domain = crate::rules::Domain::Air;
        let mut sim = Simulator::new(Arc::new(rules), sim.game).unwrap();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.faith = 100_000.into();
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
            kind: DistrictKind::Aerodrome,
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
                belief: crate::religion::BeliefId::FertilityRites,
            },
        ));
        let patrol = Command::System(SystemCommand::Air(crate::air::Command::Patrol {
            unit: fighter,
            plot,
        }));
        assert!(sim.validate(actor, &order).is_ok());
        assert!(sim.validate(actor, &patrol).is_ok());
        let rules = Arc::clone(&sim.rules);
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        let full = view.action_space().unwrap();
        assert!(full.contains(&order));
        assert!(view.allows(&order).unwrap());
        assert!(full.contains(&patrol));
        assert!(view.allows(&patrol).unwrap());
        assert!(view.movement_facts().units_at_with_publication(
            &rules,
            plot,
            false,
            |unit| unit.id == fighter && unit.grounded_at_airfield,
        ));
    }
}
