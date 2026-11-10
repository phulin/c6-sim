//! Structured external-policy choices derived exclusively from an observation.
//! This is the approximate independent simulator, not native Civ VI rules.
mod compound;
mod domains;
mod observe;
use crate::{
    engine::{Command, Obligation},
    ids::*,
    rng::Rng,
};
pub use compound::*;
pub use observe::{distance, from_observation, neighbors};
use serde::{Deserialize, Serialize};

/// Unknown constraints stay unknown; callers must not interpret them as zero/false.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Knowledge<T> {
    Known(T),
    Unknown,
}
/// `Conditional` describes an order whose result depends on undiscovered facts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Availability {
    Known,
    Conditional { reason: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Family {
    pub availability: Availability,
    pub resolves: Vec<Obligation>,
    pub choices: ActionFamily,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ActionSpace {
    pub families: Vec<Family>,
    /// Pending semantic decisions; absence of a matching family remains explicit.
    pub obligations: Vec<Obligation>,
}
/// Finite domain choices contain complete typed commands, never mutable templates.
/// Compound families below represent their full parameter space without products.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ActionFamily {
    Navigation(NavigationOptions),
    FoundCity(FoundCityOptions),
    PolicyLoadout(PolicyLoadoutOptions),
    NegotiatedDeal(Box<DealOptions>),
    CongressBallot(BallotOptions),
    FoundReligion(ReligionFoundingOptions),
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
pub struct FoundCityOptions {
    pub settler: UnitId,
    pub name: NameConstraint,
    pub suggested_name: String,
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
    /// Family-first sampling consumes only the policy's explicitly supplied stream.
    pub fn sample(&self, rng: &mut Rng) -> Option<Command> {
        let priority = self
            .obligations
            .iter()
            .chain(self.families.iter().flat_map(|f| &f.resolves))
            .map(obligation_priority)
            .min();
        let choices: Vec<_> = self
            .families
            .iter()
            .filter(|f| {
                priority.is_none_or(|p| f.resolves.iter().any(|o| obligation_priority(o) == p))
            })
            .collect();
        let start = rng.below(u32::try_from(choices.len()).ok()?)? as usize;
        for offset in 0..choices.len() {
            if let Some(c) = choices[(start + offset) % choices.len()]
                .choices
                .sample(rng)
            {
                return Some(c);
            }
        }
        None
    }
    /// Observation-level membership, not an omniscient execution-success promise.
    pub fn contains(&self, command: &Command) -> bool {
        self.availability(command).is_some()
    }
    /// Eligibility advertised to the observer, with mandatory resolution barriers.
    pub fn availability(&self, command: &Command) -> Option<&Availability> {
        let barrier = self
            .obligations
            .iter()
            .map(obligation_priority)
            .min()
            .filter(|p| *p < 2);
        self.families
            .iter()
            .find(|f| {
                barrier.is_none_or(|p| f.resolves.iter().any(|o| obligation_priority(o) == p))
                    && f.choices.contains(command)
            })
            .map(|f| &f.availability)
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
                }),
                Availability::Known,
                vec![Obligation::Congress],
            );
        }
    }
    /// Compatibility samples: one command per family. Never a full enumeration.
    pub fn representative_commands(&self) -> Vec<Command> {
        let mut rng = Rng::new(0);
        self.families
            .iter()
            .filter_map(|f| f.choices.sample(&mut rng))
            .collect()
    }
    /// Extend using finite choices already derived by an owner-safe domain adapter.
    /// The caller owns provenance: passing omniscient truth-filtered choices leaks.
    pub fn extend_finite(
        &mut self,
        commands: impl IntoIterator<Item = Command>,
        obligations: &[Obligation],
    ) {
        for c in commands {
            let resolves = obligations
                .iter()
                .filter(|o| resolves(o, &c))
                .cloned()
                .collect();
            let choices = match c {
                Command::System(s) => {
                    use crate::systems::SystemCommand as S;
                    match s {
                        S::Trade(c) => ActionFamily::Trade(vec![c]),
                        S::Civilization(c) => ActionFamily::Civilization(vec![c]),
                        S::RockBand(c) => ActionFamily::RockBand(vec![c]),
                        S::Espionage(c) => ActionFamily::Espionage(vec![c]),
                        S::Congress(c) => ActionFamily::Congress(vec![c]),
                        S::Air(c) => ActionFamily::Air(vec![c]),
                        S::CityEconomy(c) => ActionFamily::CityEconomy(vec![c]),
                        S::Tactics(c) => ActionFamily::Tactics(vec![c]),
                        S::Religion(c) => ActionFamily::Religion(vec![c]),
                        S::Culture(c) => ActionFamily::Culture(vec![c]),
                        S::Diplomacy(c) => ActionFamily::Diplomacy(vec![c]),
                        S::Environment(c) => ActionFamily::Environment(vec![c]),
                        S::ResolveCapturedCity { city, disposition } => {
                            ActionFamily::CapturedCity {
                                city,
                                dispositions: vec![disposition],
                            }
                        }
                        c => ActionFamily::Base(vec![Command::System(c)]),
                    }
                }
                c => ActionFamily::Base(vec![c]),
            };
            if let Some(existing) = self.families.iter_mut().find(|f| {
                f.availability == Availability::Known
                    && f.resolves == resolves
                    && std::mem::discriminant(&f.choices) == std::mem::discriminant(&choices)
                    && !matches!(choices, ActionFamily::CapturedCity { .. })
            }) {
                existing.choices.append_finite(choices);
            } else {
                self.push(choices, Availability::Known, resolves);
            }
        }
    }
}
fn obligation_priority(need: &Obligation) -> u8 {
    match need {
        Obligation::CapturedCity(_) => 0,
        Obligation::Civilian(_) => 1,
        // Other mandatory commitments do not block one another in core preflight.
        _ => 2,
    }
}
pub fn resolves(need: &Obligation, command: &Command) -> bool {
    use crate::systems::SystemCommand as S;
    match (need, command) {
        (Obligation::Research, Command::ChooseResearch { .. })
        | (Obligation::Civic, Command::ChooseCivic { .. }) => true,
        (Obligation::Production(a), Command::SetProduction { city, .. }) => a == city,
        (Obligation::CapturedCity(a), Command::System(S::ResolveCapturedCity { city, .. })) => {
            a == city
        }
        (
            Obligation::Civilian(a),
            Command::System(S::Tactics(crate::tactics::Command::ResolveCivilian { unit, .. })),
        ) => a == unit,
        (
            Obligation::SpyEscape(a),
            Command::System(S::Espionage(crate::espionage::Command::Escape { spy, .. })),
        ) => a == spy,
        (Obligation::Congress, Command::System(S::Congress(c))) => crate::congress::is_required(c),
        (
            Obligation::Dedication,
            Command::System(S::Environment(crate::environment::Command::ChooseDedication {
                ..
            })),
        ) => true,
        _ => false,
    }
}
impl ActionFamily {
    fn append_finite(&mut self, other: Self) {
        macro_rules! append {
            ($($variant:ident),+ $(,)?) => {
                match (self, other) {
                    $((Self::$variant(left), Self::$variant(right)) => left.extend(right),)+
                    _ => unreachable!("finite family discriminant checked by caller"),
                }
            };
        }
        append!(
            Base,
            Trade,
            Civilization,
            RockBand,
            Espionage,
            Congress,
            Air,
            CityEconomy,
            Tactics,
            Religion,
            Culture,
            Diplomacy,
            Environment
        );
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<Command> {
        use crate::systems::SystemCommand as S;
        Some(match self {
            Self::Navigation(o) => Command::MoveUnit {
                unit: o.unit,
                to: pick(rng, &o.destinations)?,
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
            Self::FoundReligion(o) => Command::System(S::Religion(o.sample(rng)?)),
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
            (Self::FoundCity(o), Command::FoundCity { settler, name }) => {
                o.settler == *settler && o.name.contains(name)
            }
            (Self::PolicyLoadout(o), Command::SetPolicies { policies }) => o.contains(policies),
            (Self::NegotiatedDeal(o), Command::System(S::Diplomacy(c))) => o.contains(c),
            (Self::CongressBallot(o), Command::System(S::Congress(c))) => o.contains(c),
            (Self::FoundReligion(o), Command::System(S::Religion(c))) => o.contains(c),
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
            (Self::Culture(cs), Command::System(S::Culture(c))) => cs.contains(c),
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
