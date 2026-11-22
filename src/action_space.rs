//! Structured external-policy choices derived exclusively from an observation.
//! This is the approximate independent simulator, not native Civ VI rules.
mod compound;
mod domains;
mod economy;
mod observe;
mod trade;
use crate::{
    engine::{Command, Obligation, ObligationPriority},
    ids::*,
    rng::Rng,
};
pub use compound::*;
pub(crate) use observe::from_observation_with_indexes;
pub use observe::{distance, from_observation, neighbors};
use serde::{Deserialize, Serialize};

/// Unknown constraints stay unknown; callers must not interpret them as zero/false.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Knowledge<T> {
    Known(T),
    Unknown,
}
/// Whether the observation establishes an order or leaves a prerequisite unresolved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Availability {
    Known,
    Conditional {
        reason: String,
    },
    /// A prerequisite must be confirmed before the order can be issued.
    Unconfirmed {
        reason: String,
    },
}
impl Availability {
    fn selectable(&self) -> bool {
        !matches!(self, Self::Unconfirmed { .. })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Family {
    pub availability: Availability,
    pub resolves: Vec<Obligation>,
    pub choices: ActionFamily,
}
impl Family {
    fn resolves_priority(&self, priority: ObligationPriority) -> bool {
        self.resolves.iter().any(|need| need.priority() == priority)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionDomain {
    Primitive,
    CityEconomy,
    Navigation,
    Government,
    Trade,
    Religion,
    Tactics,
    Culture,
    Diplomacy,
    Environment,
    Espionage,
    Air,
    Civilization,
    Congress,
    RockBand,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnavailableDomain {
    pub domain: ActionDomain,
    pub reason: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ActionSpace {
    pub families: Vec<Family>,
    /// Pending semantic decisions; absence of a matching family remains explicit.
    pub obligations: Vec<Obligation>,
    /// Missing observation context is different from a known empty choice set.
    pub unavailable_domains: Vec<UnavailableDomain>,
}
/// Finite domain choices contain complete typed commands, never mutable templates.
/// Compound families below represent their full parameter space without products.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ActionFamily {
    Navigation(NavigationOptions),
    /// Nearby visible endpoints for persistent travel. Policies may query a
    /// longer route through remembered plots on demand.
    MoveTo(NavigationOptions),
    Attack(AttackOptions),
    FoundCity(FoundCityOptions),
    PolicyLoadout(PolicyLoadoutOptions),
    NegotiatedDeal(Box<DealOptions>),
    CongressBallot(BallotOptions),
    CongressAid(crate::congress::AidOptions),
    CongressInvitation(crate::congress::InvitationOptions),
    FoundReligion(ReligionFoundingOptions),
    RockBandName(RockBandNameOptions),
    RockBandPurchase(RockBandPurchaseOptions),
    Base(Vec<Command>),
    Trade(Vec<crate::trade::Command>),
    Civilization(Vec<crate::civilization::complete::Command>),
    RockBand(Vec<crate::rock_bands::Command>),
    Espionage(Vec<crate::espionage::Command>),
    Congress(Vec<crate::congress::Command>),
    Air(Vec<crate::air::Command>),
    CityEconomy(Vec<crate::city_economy::Command>),
    Tactics(Vec<crate::tactics::Command>),
    Religion(Vec<crate::religion::Command>),
    Culture(Vec<crate::culture::Command>),
    Diplomacy(Vec<crate::diplomacy::Command>),
    Environment(Vec<crate::environment::Command>),
    CapturedCity {
        city: CityId,
        dispositions: Vec<crate::systems::CaptureDisposition>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NavigationOptions {
    pub unit: UnitId,
    pub destinations: Vec<PlotId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AttackOptions {
    pub mode: crate::engine::AttackMode,
    pub attacker: UnitId,
    pub targets: Vec<crate::engine::AttackTarget>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FoundCityOptions {
    pub settler: UnitId,
    pub name: NameConstraint,
    pub suggested_name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RockBandNameOptions {
    pub unit: UnitId,
    pub name: BandNameConstraint,
    pub suggested_name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RockBandPurchaseOptions {
    pub city: CityId,
    pub name: BandNameConstraint,
    pub suggested_name: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BandNameConstraint {
    pub max_characters: usize,
}
impl BandNameConstraint {
    pub fn contains(&self, name: &str) -> bool {
        !name.trim().is_empty()
            && name.chars().count() <= self.max_characters
            && !name.chars().any(char::is_control)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameConstraint {
    pub max_bytes: usize,
    pub excluded: Vec<String>,
}
impl NameConstraint {
    pub fn contains(&self, name: &str) -> bool {
        !name.trim().is_empty()
            && name.len() <= self.max_bytes
            && !self.excluded.iter().any(|n| n == name)
    }
}
fn pick<T: Clone>(rng: &mut Rng, xs: &[T]) -> Option<T> {
    rng.below(u32::try_from(xs.len()).ok()?)
        .map(|i| xs[i as usize].clone())
}
impl ActionSpace {
    fn blocking_priority(&self) -> Option<ObligationPriority> {
        self.obligations
            .iter()
            .map(Obligation::priority)
            .max()
            .filter(|p| *p != ObligationPriority::BeforeEndTurn)
    }

    /// Family-first sampling consumes only the policy's explicitly supplied stream.
    pub fn sample(&self, rng: &mut Rng) -> Option<Command> {
        Self::sample_families(
            rng,
            self.families.iter(),
            &self.obligations,
            ActionFamily::sample,
        )
    }

    pub(crate) fn sample_families<'a>(
        rng: &mut Rng,
        families: impl Iterator<Item = &'a Family> + Clone,
        obligations: &[Obligation],
        sample: impl Fn(&ActionFamily, &mut Rng) -> Option<Command>,
    ) -> Option<Command> {
        let families = families.filter(|f| f.availability.selectable());
        let priority = obligations
            .iter()
            .chain(families.clone().flat_map(|f| &f.resolves))
            .map(Obligation::priority)
            .max();
        let choices: Vec<_> = families
            .filter(|f| priority.is_none_or(|p| f.resolves_priority(p)))
            .collect();
        let start = rng.below(u32::try_from(choices.len()).ok()?)? as usize;
        for offset in 0..choices.len() {
            if let Some(c) = sample(&choices[(start + offset) % choices.len()].choices, rng) {
                return Some(c);
            }
        }
        None
    }
    /// Membership among selectable orders, subject to mandatory resolution barriers.
    pub fn contains(&self, command: &Command) -> bool {
        self.availability(command)
            .is_some_and(Availability::selectable)
    }
    /// The strongest availability advertised for this order, including unconfirmed placement.
    pub fn availability(&self, command: &Command) -> Option<&Availability> {
        let barrier = self.blocking_priority();
        if let Some(priority) = barrier
            && !self
                .obligations
                .iter()
                .any(|need| priority.resolved_by(need, command))
        {
            return None;
        }
        let mut fallback = None;
        for f in self.families.iter().filter(|f| {
            barrier.is_none_or(|p| f.resolves_priority(p)) && f.choices.contains(command)
        }) {
            match &f.availability {
                Availability::Known => return Some(&f.availability),
                Availability::Conditional { .. } => {
                    if !fallback.is_some_and(Availability::selectable) {
                        fallback = Some(&f.availability);
                    }
                }
                Availability::Unconfirmed { .. } => {
                    fallback.get_or_insert(&f.availability);
                }
            }
        }
        fallback
    }
    pub fn push(
        &mut self,
        choices: ActionFamily,
        availability: Availability,
        resolves: Vec<Obligation>,
    ) {
        self.families.push(Family {
            choices,
            availability,
            resolves,
        });
    }
    /// Attach a complete public ballot domain without enumerating vote counts.
    pub fn extend_ballots(&mut self, ballots: &[crate::congress::BallotOptions], favor: i32) {
        for ballot in ballots {
            self.push(
                ActionFamily::CongressBallot(BallotOptions {
                    agenda: ballot.agenda,
                    targets: ballot.targets.clone(),
                    votes: Quantity {
                        min: 1,
                        max: ballot.max_votes,
                    },
                    favor,
                    abstain: true,
                    price: ballot.price,
                }),
                Availability::Known,
                vec![Obligation::Congress],
            );
        }
    }
    /// All finite choices and one deterministic member of each compound family.
    /// Parameter ranges and products are never materialized by this compatibility API.
    pub fn representative_commands(&self) -> Vec<Command> {
        let mut rng = Rng::new(0);
        let barrier = self.blocking_priority();
        self.families
            .iter()
            .filter(|f| {
                f.availability.selectable() && barrier.is_none_or(|p| f.resolves_priority(p))
            })
            .flat_map(|f| f.choices.representative_commands(&mut rng))
            .collect()
    }
    /// Extend using finite choices already derived by an owner-safe domain adapter.
    /// The caller owns provenance: passing omniscient truth-filtered choices leaks.
    pub fn extend_finite(
        &mut self,
        commands: impl IntoIterator<Item = Command>,
        obligations: &[Obligation],
    ) {
        use crate::systems::SystemCommand as S;

        macro_rules! push_finite {
            ($variant:ident, $command:expr, $resolves:expr) => {{
                let existing =
                    self.families
                        .iter_mut()
                        .find_map(|family| match &mut family.choices {
                            ActionFamily::$variant(commands)
                                if family.availability == Availability::Known
                                    && family.resolves == $resolves =>
                            {
                                Some(commands)
                            }
                            _ => None,
                        });
                if let Some(commands) = existing {
                    commands.push($command);
                } else {
                    self.push(
                        ActionFamily::$variant(vec![$command]),
                        Availability::Known,
                        $resolves,
                    );
                }
            }};
        }

        for command in commands {
            let resolves: Vec<_> = obligations
                .iter()
                .filter(|o| resolves(o, &command))
                .cloned()
                .collect();
            match command {
                Command::System(S::Trade(c)) => push_finite!(Trade, c, resolves),
                Command::System(S::Civilization(c)) => push_finite!(Civilization, c, resolves),
                Command::System(S::RockBand(c)) => push_finite!(RockBand, c, resolves),
                Command::System(S::Espionage(c)) => push_finite!(Espionage, c, resolves),
                Command::System(S::Congress(c)) => push_finite!(Congress, c, resolves),
                Command::System(S::Air(c)) => push_finite!(Air, c, resolves),
                Command::System(S::CityEconomy(c)) => push_finite!(CityEconomy, c, resolves),
                Command::System(S::Tactics(c)) => push_finite!(Tactics, c, resolves),
                Command::System(S::Religion(c)) => push_finite!(Religion, c, resolves),
                Command::System(S::Culture(c)) => push_finite!(Culture, c, resolves),
                Command::System(S::Diplomacy(c)) => push_finite!(Diplomacy, c, resolves),
                Command::System(S::Environment(c)) => push_finite!(Environment, c, resolves),
                Command::System(S::ResolveCapturedCity { city, disposition }) => self.push(
                    ActionFamily::CapturedCity {
                        city,
                        dispositions: vec![disposition],
                    },
                    Availability::Known,
                    resolves,
                ),
                c => push_finite!(Base, c, resolves),
            }
        }
    }
}
pub fn resolves(need: &Obligation, command: &Command) -> bool {
    need.resolves(command)
}
impl ActionFamily {
    pub(crate) fn sample_with_base_filter(
        &self,
        rng: &mut Rng,
        allowed: impl Fn(&Command) -> bool,
    ) -> Option<Command> {
        let Self::Base(commands) = self else {
            return self.sample(rng);
        };
        let eligible: Vec<_> = commands.iter().filter(|c| allowed(c)).collect();
        pick(rng, &eligible).cloned()
    }

    pub(crate) fn representative_commands(&self, rng: &mut Rng) -> Vec<Command> {
        use crate::systems::SystemCommand as S;
        match self {
            Self::Navigation(o) => o
                .destinations
                .iter()
                .map(|to| Command::MoveUnit {
                    unit: o.unit,
                    to: *to,
                })
                .collect(),
            Self::Attack(o) => o
                .targets
                .iter()
                .cloned()
                .map(|target| Command::Attack {
                    mode: o.mode,
                    attacker: o.attacker,
                    target,
                })
                .collect(),
            Self::Base(cs) => cs.clone(),
            Self::Trade(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Trade(c)))
                .collect(),
            Self::Civilization(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Civilization(c)))
                .collect(),
            Self::RockBand(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::RockBand(c)))
                .collect(),
            Self::Espionage(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Espionage(c)))
                .collect(),
            Self::Congress(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Congress(c)))
                .collect(),
            Self::Air(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Air(c)))
                .collect(),
            Self::CityEconomy(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::CityEconomy(c)))
                .collect(),
            Self::Tactics(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Tactics(c)))
                .collect(),
            Self::Religion(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Religion(c)))
                .collect(),
            Self::Culture(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Culture(c)))
                .collect(),
            Self::Diplomacy(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Diplomacy(c)))
                .collect(),
            Self::Environment(cs) => cs
                .iter()
                .cloned()
                .map(|c| Command::System(S::Environment(c)))
                .collect(),
            Self::CapturedCity { city, dispositions } => dispositions
                .iter()
                .map(|disposition| {
                    Command::System(S::ResolveCapturedCity {
                        city: *city,
                        disposition: *disposition,
                    })
                })
                .collect(),
            _ => self.sample(rng).into_iter().collect(),
        }
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<Command> {
        use crate::systems::SystemCommand as S;
        Some(match self {
            Self::Navigation(o) => Command::MoveUnit {
                unit: o.unit,
                to: pick(rng, &o.destinations)?,
            },
            Self::MoveTo(o) => Command::MoveTo {
                unit: o.unit,
                destination: pick(rng, &o.destinations)?,
            },
            Self::Attack(o) => Command::Attack {
                mode: o.mode,
                attacker: o.attacker,
                target: pick(rng, &o.targets)?,
            },
            Self::FoundCity(o) => Command::FoundCity {
                settler: o.settler,
                name: o.suggested_name.clone(),
            },
            Self::PolicyLoadout(o) => Command::SetPolicies {
                policies: o.sample(rng)?,
            },
            Self::NegotiatedDeal(o) => Command::System(S::Diplomacy(o.sample(rng)?)),
            Self::CongressBallot(o) => Command::System(S::Congress(o.sample(rng)?)),
            Self::CongressAid(o) => Command::System(S::Congress(
                crate::congress::Command::Emergency(crate::congress::EmergencyCommand::SendAid {
                    competition: o.competition,
                    gold: Quantity {
                        min: u32::try_from(o.min_gold).ok()?,
                        max: u32::try_from(o.max_gold).ok()?,
                    }
                    .sample(rng)? as i32,
                }),
            )),
            Self::CongressInvitation(o) => Command::System(S::Congress(
                crate::congress::Command::Emergency(crate::congress::EmergencyCommand::Vote {
                    competition: o.competition,
                    approve: rng.below(2)? == 1,
                    votes: Quantity {
                        min: 1,
                        max: o.max_votes,
                    }
                    .sample(rng)?,
                }),
            )),
            Self::FoundReligion(o) => Command::System(S::Religion(o.sample(rng)?)),
            Self::RockBandName(o) => {
                if !o.name.contains(&o.suggested_name) {
                    return None;
                }
                Command::System(S::RockBand(crate::rock_bands::Command::Name {
                    unit: o.unit,
                    name: o.suggested_name.clone(),
                }))
            }
            Self::RockBandPurchase(o) => {
                if !o.name.contains(&o.suggested_name) {
                    return None;
                }
                Command::System(S::RockBand(crate::rock_bands::Command::Purchase {
                    city: o.city,
                    name: o.suggested_name.clone(),
                }))
            }
            Self::Base(c) => pick(rng, c)?,
            Self::Trade(c) => Command::System(S::Trade(pick(rng, c)?)),
            Self::Civilization(c) => Command::System(S::Civilization(pick(rng, c)?)),
            Self::RockBand(c) => Command::System(S::RockBand(pick(rng, c)?)),
            Self::Espionage(c) => Command::System(S::Espionage(pick(rng, c)?)),
            Self::Congress(c) => Command::System(S::Congress(pick(rng, c)?)),
            Self::Air(c) => Command::System(S::Air(pick(rng, c)?)),
            Self::CityEconomy(c) => Command::System(S::CityEconomy(pick(rng, c)?)),
            Self::Tactics(c) => Command::System(S::Tactics(pick(rng, c)?)),
            Self::Religion(c) => Command::System(S::Religion(pick(rng, c)?)),
            Self::Culture(c) => Command::System(S::Culture(pick(rng, c)?)),
            Self::Diplomacy(c) => Command::System(S::Diplomacy(pick(rng, c)?)),
            Self::Environment(c) => Command::System(S::Environment(pick(rng, c)?)),
            Self::CapturedCity { city, dispositions } => Command::System(S::ResolveCapturedCity {
                city: *city,
                disposition: pick(rng, dispositions)?,
            }),
        })
    }
    pub fn contains(&self, command: &Command) -> bool {
        use crate::systems::SystemCommand as S;
        match (self, command) {
            (Self::Navigation(o), Command::MoveUnit { unit, to }) => {
                o.unit == *unit && o.destinations.contains(to)
            }
            (Self::MoveTo(o), Command::MoveTo { unit, destination }) => {
                o.unit == *unit && o.destinations.contains(destination)
            }
            (
                Self::Attack(o),
                Command::Attack {
                    attacker,
                    target,
                    mode,
                },
            ) => o.mode == *mode && o.attacker == *attacker && o.targets.contains(target),
            (Self::FoundCity(o), Command::FoundCity { settler, name }) => {
                o.settler == *settler && o.name.contains(name)
            }
            (Self::PolicyLoadout(o), Command::SetPolicies { policies }) => o.contains(policies),
            (Self::NegotiatedDeal(o), Command::System(S::Diplomacy(c))) => o.contains(c),
            (Self::CongressBallot(o), Command::System(S::Congress(c))) => o.contains(c),
            (
                Self::CongressAid(o),
                Command::System(S::Congress(crate::congress::Command::Emergency(
                    crate::congress::EmergencyCommand::SendAid { competition, gold },
                ))),
            ) => {
                *competition == o.competition
                    && *gold > 0
                    && *gold >= o.min_gold
                    && *gold <= o.max_gold
            }
            (
                Self::CongressInvitation(o),
                Command::System(S::Congress(crate::congress::Command::Emergency(
                    crate::congress::EmergencyCommand::Vote {
                        competition, votes, ..
                    },
                ))),
            ) => *competition == o.competition && *votes > 0 && *votes <= o.max_votes,
            (Self::FoundReligion(o), Command::System(S::Religion(c))) => o.contains(c),
            (
                Self::RockBandName(o),
                Command::System(S::RockBand(crate::rock_bands::Command::Name { unit, name })),
            ) => *unit == o.unit && o.name.contains(name),
            (
                Self::RockBandPurchase(o),
                Command::System(S::RockBand(crate::rock_bands::Command::Purchase { city, name })),
            ) => *city == o.city && o.name.contains(name),
            (Self::Base(cs), c) => cs.contains(c),
            (Self::Trade(cs), Command::System(S::Trade(c))) => cs.contains(c),
            (Self::Civilization(cs), Command::System(S::Civilization(c))) => cs.contains(c),
            (Self::RockBand(cs), Command::System(S::RockBand(c))) => cs.contains(c),
            (Self::Espionage(cs), Command::System(S::Espionage(c))) => cs.contains(c),
            (Self::Congress(cs), Command::System(S::Congress(c))) => cs.contains(c),
            (Self::Air(cs), Command::System(S::Air(c))) => cs.contains(c),
            (Self::CityEconomy(cs), Command::System(S::CityEconomy(c))) => cs.contains(c),
            (Self::Tactics(cs), Command::System(S::Tactics(c))) => cs.contains(c),
            (Self::Religion(cs), Command::System(S::Religion(c))) => cs.contains(c),
            (Self::Culture(cs), Command::System(S::Culture(c))) => {
                cs.iter().any(|candidate| culture_equivalent(candidate, c))
            }
            (Self::Diplomacy(cs), Command::System(S::Diplomacy(c))) => cs.contains(c),
            (Self::Environment(cs), Command::System(S::Environment(c))) => cs.contains(c),
            (
                Self::CapturedCity { city, dispositions },
                Command::System(S::ResolveCapturedCity {
                    city: c,
                    disposition,
                }),
            ) => city == c && dispositions.contains(disposition),
            _ => false,
        }
    }
}

fn culture_equivalent(a: &crate::culture::Command, b: &crate::culture::Command) -> bool {
    use crate::culture::Command as C;
    match (a, b) {
        (
            C::SwapWorks {
                first: a,
                second: b,
            },
            C::SwapWorks {
                first: c,
                second: d,
            },
        ) => (a == c && b == d) || (a == d && b == c),
        (
            C::FoundPark {
                unit: a,
                city: b,
                plots: c,
            },
            C::FoundPark {
                unit: d,
                city: e,
                plots: f,
            },
        ) => {
            a == d
                && b == e
                && c.iter().collect::<std::collections::BTreeSet<_>>()
                    == f.iter().collect::<std::collections::BTreeSet<_>>()
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_extension_uses_first_compatible_public_family() {
        use crate::{systems::SystemCommand as S, trade};

        let trade = trade::Command::ChangeOrigin {
            trader: UnitId(1),
            city: CityId(2),
        };
        let next_trade = trade::Command::Establish {
            trader: UnitId(1),
            destination: CityId(3),
        };
        let legacy_system = Command::System(S::SendEnvoy {
            city_state: PlayerId(3),
        });
        let mut space = ActionSpace::default();
        space.push(
            ActionFamily::Trade(vec![trade.clone()]),
            Availability::Conditional {
                reason: "known after movement".into(),
            },
            vec![],
        );
        space.push(ActionFamily::Trade(vec![]), Availability::Known, vec![]);
        space.push(
            ActionFamily::Trade(vec![trade.clone()]),
            Availability::Known,
            vec![],
        );
        space.extend_finite(
            [
                Command::EndTurn,
                Command::System(S::Trade(trade.clone())),
                legacy_system.clone(),
                Command::System(S::Trade(next_trade.clone())),
                Command::System(S::Trade(trade.clone())),
            ],
            &[],
        );
        space.extend_finite([Command::EndTurn], &[]);

        assert_eq!(space.families.len(), 4);
        assert!(matches!(
            &space.families[0],
            Family {
                choices: ActionFamily::Trade(commands),
                availability: Availability::Conditional { reason },
                ..
            } if commands.as_slice() == std::slice::from_ref(&trade) && reason == "known after movement"
        ));
        assert!(matches!(
            &space.families[1].choices,
            ActionFamily::Trade(commands) if commands.as_slice() == [trade.clone(), next_trade, trade.clone()]
        ));
        assert!(matches!(
            &space.families[2].choices,
            ActionFamily::Trade(commands) if commands.as_slice() == std::slice::from_ref(&trade)
        ));
        assert!(matches!(
            &space.families[3].choices,
            ActionFamily::Base(commands) if commands.as_slice() == [Command::EndTurn, legacy_system, Command::EndTurn]
        ));
    }

    #[test]
    fn finite_extension_groups_exact_obligations_and_keeps_captures_separate() {
        use crate::systems::{CaptureDisposition, SystemCommand as S};

        let city = CityId(1);
        let research = Command::ChooseResearch {
            technology: "pottery".into(),
        };
        let obligation = Obligation::CapturedCity(city);
        let obligations = [
            Obligation::Research,
            obligation.clone(),
            Obligation::Research,
        ];
        let mut space = ActionSpace {
            obligations: obligations.to_vec(),
            ..ActionSpace::default()
        };
        space.push(
            ActionFamily::Base(vec![research.clone()]),
            Availability::Known,
            vec![Obligation::Research],
        );
        space.push(
            ActionFamily::CapturedCity {
                city,
                dispositions: vec![CaptureDisposition::Liberate],
            },
            Availability::Known,
            vec![obligation.clone()],
        );
        let capture = |disposition| Command::System(S::ResolveCapturedCity { city, disposition });
        space.extend_finite(
            [
                research.clone(),
                capture(CaptureDisposition::Keep),
                research.clone(),
                capture(CaptureDisposition::Raze),
            ],
            &obligations,
        );

        assert_eq!(space.families.len(), 5);
        assert_eq!(space.families[0].resolves, [Obligation::Research]);
        assert!(matches!(
            &space.families[0].choices,
            ActionFamily::Base(commands) if commands.as_slice() == std::slice::from_ref(&research)
        ));
        assert_eq!(
            space.families[2].resolves,
            [Obligation::Research, Obligation::Research]
        );
        assert!(matches!(
            &space.families[2].choices,
            ActionFamily::Base(commands) if commands.as_slice() == [research.clone(), research.clone()]
        ));
        for (index, disposition) in [
            (1, CaptureDisposition::Liberate),
            (3, CaptureDisposition::Keep),
            (4, CaptureDisposition::Raze),
        ] {
            assert_eq!(
                space.families[index].resolves.as_slice(),
                std::slice::from_ref(&obligation)
            );
            assert!(matches!(
                &space.families[index].choices,
                ActionFamily::CapturedCity { city: captured, dispositions }
                    if *captured == city && dispositions.as_slice() == [disposition]
            ));
        }
        assert_eq!(
            space.representative_commands(),
            [
                capture(CaptureDisposition::Liberate),
                capture(CaptureDisposition::Keep),
                capture(CaptureDisposition::Raze),
            ]
        );
        assert!(!space.contains(&research));
    }

    #[test]
    fn borrowed_filter_preserves_draws_when_it_empties_a_family() {
        let research = Command::ChooseResearch {
            technology: "pottery".into(),
        };
        let mut space = ActionSpace::default();
        space.push(
            ActionFamily::Base(vec![research.clone()]),
            Availability::Known,
            vec![],
        );
        space.push(
            ActionFamily::Base(vec![
                Command::EndTurn,
                research,
                Command::FortifyUnit { unit: UnitId(1) },
            ]),
            Availability::Known,
            vec![],
        );

        let allowed = |c: &Command| !matches!(c, Command::ChooseResearch { .. });
        let mut materialized = space.clone();
        for family in &mut materialized.families {
            if let ActionFamily::Base(commands) = &mut family.choices {
                commands.retain(allowed);
            }
        }
        let mut borrowed_rng = Rng::new(19);
        let mut materialized_rng = borrowed_rng.clone();
        for _ in 0..16 {
            assert_eq!(
                ActionSpace::sample_families(
                    &mut borrowed_rng,
                    space.families.iter(),
                    &space.obligations,
                    |family, rng| family.sample_with_base_filter(rng, allowed),
                ),
                materialized.sample(&mut materialized_rng),
            );
            assert_eq!(borrowed_rng, materialized_rng);
        }
    }
}
