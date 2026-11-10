use super::{Knowledge, NameConstraint, pick};
use crate::{
    diplomacy::{AllianceKind, CasusBelli, Terms, WorkTransfer},
    ids::*,
    rng::Rng,
    rules::PolicySlot,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyOption {
    pub key: String,
    pub slot: PolicySlot,
}
/// All distinct subsets fitting the actual slots; no Cartesian products are stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyLoadoutOptions {
    /// Military, economic, diplomatic, wildcard after civilization effects.
    pub slots: [u32; 4],
    pub cards: Vec<PolicyOption>,
    pub current: BTreeSet<String>,
}
impl PolicyLoadoutOptions {
    pub fn contains(&self, policies: &[String]) -> bool {
        let unique: BTreeSet<_> = policies.iter().cloned().collect();
        if unique.len() != policies.len() || unique == self.current {
            return false;
        }
        self.fits(policies)
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<Vec<String>> {
        // Every permutation/subset has nonzero support, including a full six-card loadout.
        // A shuffled single pass needs O(cards + slots), independent of subset count.
        for _ in 0..16 {
            let mut order: Vec<_> = (0..self.cards.len()).collect();
            for i in (1..order.len()).rev() {
                let j = rng.below((i + 1) as u32)? as usize;
                order.swap(i, j);
            }
            let capacity = self
                .slots
                .iter()
                .copied()
                .fold(0u32, u32::saturating_add)
                .min(self.cards.len() as u32);
            let wanted = rng.below(capacity.saturating_add(1))? as usize;
            let mut selected = Vec::new();
            for i in order {
                if selected.len() >= wanted {
                    break;
                }
                selected.push(self.cards[i].key.clone());
                // Current set exclusion is applied after constructing the complete choice.
                if !self.fits(&selected) {
                    selected.pop();
                }
            }
            selected.sort();
            if self.contains(&selected) {
                return Some(selected);
            }
        }
        // Deterministic small fallback ensures a finite space never loses all samples.
        if !self.current.is_empty() {
            return Some(Vec::new());
        }
        self.cards.iter().find_map(|c| {
            let p = vec![c.key.clone()];
            self.contains(&p).then_some(p)
        })
    }
    fn fits(&self, policies: &[String]) -> bool {
        let mut counts = [0u32; 4];
        for key in policies {
            let Some(card) = self.cards.iter().find(|c| &c.key == key) else {
                return false;
            };
            counts[slot_index(card.slot)] += 1;
        }
        let overflow = counts[3].saturating_add(
            (0..3)
                .map(|i| counts[i].saturating_sub(self.slots[i]))
                .fold(0u32, u32::saturating_add),
        );
        overflow <= self.slots[3]
    }
}
fn slot_index(slot: PolicySlot) -> usize {
    match slot {
        PolicySlot::Military => 0,
        PolicySlot::Economic => 1,
        PolicySlot::Diplomatic => 2,
        PolicySlot::Wildcard => 3,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quantity {
    pub min: u32,
    pub max: u32,
}
impl Quantity {
    pub fn contains(&self, n: u32) -> bool {
        self.min <= n && n <= self.max
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<u32> {
        if self.min > self.max {
            return None;
        }
        if self.min == 0 && self.max == u32::MAX {
            return Some(rng.next_u64() as u32);
        }
        rng.below(self.max - self.min + 1).map(|n| self.min + n)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BallotOptions {
    pub agenda: usize,
    pub targets: Vec<crate::congress::Target>,
    pub votes: Quantity,
    pub favor: i32,
    pub abstain: bool,
}
impl BallotOptions {
    pub fn contains(&self, c: &crate::congress::Command) -> bool {
        match c {
            crate::congress::Command::Vote {
                agenda,
                target,
                votes,
                ..
            } => {
                *agenda == self.agenda
                    && self.targets.contains(target)
                    && self.votes.contains(*votes)
                    && *votes > 0
                    && crate::congress::vote_cost(*votes) <= i64::from(self.favor)
            }
            crate::congress::Command::Abstain { agenda } => self.abstain && *agenda == self.agenda,
            _ => false,
        }
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<crate::congress::Command> {
        if self.abstain && rng.below(4) == Some(0) {
            return Some(crate::congress::Command::Abstain {
                agenda: self.agenda,
            });
        }
        let c = crate::congress::Command::Vote {
            agenda: self.agenda,
            side: if rng.below(2)? == 0 {
                crate::congress::Side::A
            } else {
                crate::congress::Side::B
            },
            target: pick(rng, &self.targets)?,
            votes: self.votes.sample(rng)?,
        };
        self.contains(&c).then_some(c)
    }
}
/// Exact bounds when known, full nonnegative integer domain when hidden.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Amount {
    pub maximum: Knowledge<i32>,
}
impl Amount {
    pub fn contains(&self, n: i32) -> bool {
        n >= 0
            && match self.maximum {
                Knowledge::Known(max) => n <= max,
                Knowledge::Unknown => true,
            }
    }
    pub fn sample(&self, rng: &mut Rng) -> i32 {
        let max = match self.maximum {
            Knowledge::Known(n) => n.max(0),
            Knowledge::Unknown => i32::MAX,
        };
        rng.below(max as u32 + 1).unwrap_or(0) as i32
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointWarOption {
    pub target: PlayerId,
    pub casus: Vec<CasusBelli>,
}
/// Typed terms, including both sides of negotiated offers. Interdependent terms
/// remain conditional unless the domain adapter supplies their complete constraints.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TermsOptions {
    pub gold: Amount,
    pub gold_per_turn: Amount,
    pub diplomatic_favor: Amount,
    pub resources: BTreeMap<String, Amount>,
    pub luxuries: BTreeMap<String, Amount>,
    pub cities: Vec<CityId>,
    pub great_works: Vec<WorkTransfer>,
    pub prisoners: Vec<UnitId>,
    pub joint_wars: Vec<JointWarOption>,
    pub delegation: bool,
    pub embassy: bool,
    pub open_borders: bool,
    pub friendship: bool,
    pub alliances: Vec<AllianceKind>,
    pub peace: bool,
}
impl TermsOptions {
    pub fn contains(&self, t: &Terms) -> bool {
        let unique = |xs: &[CityId]| xs.iter().collect::<BTreeSet<_>>().len() == xs.len();
        self.gold.contains(t.gold)
            && self.gold_per_turn.contains(t.gold_per_turn)
            && self.diplomatic_favor.contains(t.diplomatic_favor)
            && t.resources
                .iter()
                .all(|(k, n)| *n > 0 && self.resources.get(k).is_some_and(|a| a.contains(*n)))
            && t.luxuries
                .iter()
                .all(|(k, n)| *n > 0 && self.luxuries.get(k).is_some_and(|a| a.contains(*n)))
            && unique(&t.cities)
            && t.cities.iter().all(|c| self.cities.contains(c))
            && t.great_works.iter().all(|w| self.great_works.contains(w))
            && t.great_works
                .iter()
                .map(|w| w.work)
                .collect::<BTreeSet<_>>()
                .len()
                == t.great_works.len()
            && t.prisoners.iter().collect::<BTreeSet<_>>().len() == t.prisoners.len()
            && t.prisoners.iter().all(|p| self.prisoners.contains(p))
            && t.joint_wars.iter().collect::<BTreeSet<_>>().len() == t.joint_wars.len()
            && t.joint_wars.iter().all(|p| {
                self.joint_wars.iter().any(|o| {
                    o.target == *p
                        && o.casus
                            .contains(t.joint_war_casus.get(p).unwrap_or(&CasusBelli::Formal))
                })
            })
            && t.joint_war_casus.keys().all(|p| t.joint_wars.contains(p))
            && (!t.delegation || self.delegation)
            && (!t.embassy || self.embassy)
            && (!t.open_borders || self.open_borders)
            && (!t.friendship || self.friendship)
            && t.alliance.is_none_or(|a| self.alliances.contains(&a))
            && (!t.peace || self.peace)
    }
    fn sample(&self, rng: &mut Rng) -> Terms {
        let subset = |rng: &mut Rng, n: usize| {
            (0..n)
                .filter(|_| rng.below(2) == Some(1))
                .collect::<Vec<_>>()
        };
        let mut t = Terms {
            gold: self.gold.sample(rng),
            gold_per_turn: self.gold_per_turn.sample(rng),
            diplomatic_favor: self.diplomatic_favor.sample(rng),
            ..Terms::default()
        };
        for (k, a) in &self.resources {
            let n = a.sample(rng);
            if n > 0 {
                t.resources.insert(k.clone(), n);
            }
        }
        for (k, a) in &self.luxuries {
            let n = a.sample(rng);
            if n > 0 {
                t.luxuries.insert(k.clone(), n);
            }
        }
        t.cities = subset(rng, self.cities.len())
            .into_iter()
            .map(|i| self.cities[i])
            .collect();
        // Work destination alternatives are chosen per work, not independently.
        let works: BTreeSet<_> = self.great_works.iter().map(|w| w.work).collect();
        for work in works {
            if rng.below(2) == Some(1) {
                let options: Vec<_> = self
                    .great_works
                    .iter()
                    .filter(|w| w.work == work)
                    .cloned()
                    .collect();
                if let Some(w) = pick(rng, &options) {
                    t.great_works.push(w);
                }
            }
        }
        t.prisoners = subset(rng, self.prisoners.len())
            .into_iter()
            .map(|i| self.prisoners[i])
            .collect();
        for o in &self.joint_wars {
            if rng.below(2) == Some(1)
                && let Some(casus) = pick(rng, &o.casus)
            {
                t.joint_wars.push(o.target);
                t.joint_war_casus.insert(o.target, casus);
            }
        }
        t.delegation = self.delegation && rng.below(2) == Some(1);
        t.embassy = self.embassy && rng.below(2) == Some(1);
        t.open_borders = self.open_borders && rng.below(2) == Some(1);
        t.friendship = self.friendship && rng.below(2) == Some(1);
        t.peace = self.peace && rng.below(2) == Some(1);
        t.alliance = if rng.below(2) == Some(1) {
            pick(rng, &self.alliances)
        } else {
            None
        };
        t
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DealOptions {
    pub target: PlayerId,
    pub give: TermsOptions,
    pub receive: TermsOptions,
    pub duration: Quantity,
}
impl DealOptions {
    pub fn contains(&self, c: &crate::diplomacy::Command) -> bool {
        match c {
            crate::diplomacy::Command::Propose {
                target,
                give,
                receive,
                duration,
            } => {
                *target == self.target
                    && self.duration.contains(*duration)
                    && self.give.contains(give)
                    && self.receive.contains(receive)
                    && (give != &Terms::default() || receive != &Terms::default())
            }
            _ => false,
        }
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<crate::diplomacy::Command> {
        let c = crate::diplomacy::Command::Propose {
            target: self.target,
            give: self.give.sample(rng),
            receive: self.receive.sample(rng),
            duration: self.duration.sample(rng)?,
        };
        self.contains(&c).then_some(c)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReligionFoundingOptions {
    pub prophet: UnitId,
    pub cities: Vec<CityId>,
    pub additional_beliefs: Vec<String>,
    pub followers: Vec<String>,
    pub name: NameConstraint,
    pub suggested_name: String,
}
impl ReligionFoundingOptions {
    pub fn contains(&self, c: &crate::religion::Command) -> bool {
        match c {
            crate::religion::Command::Found {
                prophet,
                city,
                name,
                additional_belief,
                follower,
            } => {
                *prophet == self.prophet
                    && self.cities.contains(city)
                    && self.name.contains(name)
                    && self.additional_beliefs.contains(additional_belief)
                    && self.followers.contains(follower)
            }
            _ => false,
        }
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<crate::religion::Command> {
        Some(crate::religion::Command::Found {
            prophet: self.prophet,
            city: pick(rng, &self.cities)?,
            name: self.suggested_name.clone(),
            additional_belief: pick(rng, &self.additional_beliefs)?,
            follower: pick(rng, &self.followers)?,
        })
    }
}
