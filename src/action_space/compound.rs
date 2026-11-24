use super::{ActionFamily, Availability, Family, Knowledge, NameConstraint, pick};
use crate::{
    congress::VotePrice,
    diplomacy::{
        AllianceKind, CasusBelli, GOLD_PER_TURN_DURATION, Terms, WHOLE_GOLD, WorkTransfer,
        covers_immediate_gold,
    },
    engine::Obligation,
    ids::*,
    religion::{
        Command as ReligionCommand, CustomReligionSymbol, ReligionSymbol, ReligionSymbolChoice,
    },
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
/// All selectable maximum-feasible complete loadouts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyLoadoutOptions {
    /// Military, economic, diplomatic, wildcard after civilization effects.
    pub slots: [u32; 4],
    pub cards: Vec<PolicyOption>,
    pub current: BTreeSet<String>,
    pub maximum_cards: usize,
    pub quote: crate::government::ConfigurationQuote,
}
impl PolicyLoadoutOptions {
    pub(crate) fn selectable(self) -> Option<Self> {
        self.first_change().is_some().then_some(self)
    }

    pub(crate) fn family(self, obligations: &[Obligation]) -> Family {
        Family {
            choices: ActionFamily::PolicyLoadout(self),
            availability: Availability::Known,
            resolves: obligations
                .iter()
                .filter(|need| **need == Obligation::PolicyLoadout)
                .cloned()
                .collect(),
        }
    }

    pub fn contains(&self, policies: &[String]) -> bool {
        let unique: BTreeSet<_> = policies.iter().cloned().collect();
        if !self.quote.affordable
            || policies.len() != self.maximum_cards
            || unique.len() != policies.len()
            || (unique == self.current && !self.quote.repair_required)
        {
            return false;
        }
        self.fits(policies)
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<Vec<String>> {
        // Greedy bases of this four-bin matching matroid are maximum-cardinality.
        // Every valid complete set occurs for a permutation with its members first.
        for _ in 0..16 {
            let mut order: Vec<_> = (0..self.cards.len()).collect();
            for i in (1..order.len()).rev() {
                let j = rng.below((i + 1) as u32)? as usize;
                order.swap(i, j);
            }
            let selected = self.greedy(order);
            if self.contains(&selected) {
                return Some(selected);
            }
        }
        self.first_change()
    }
    fn greedy(&self, order: impl IntoIterator<Item = usize>) -> Vec<String> {
        let mut selected = Vec::new();
        for i in order {
            if selected.len() == self.maximum_cards {
                break;
            }
            selected.push(self.cards[i].key.clone());
            if !self.fits(&selected) {
                selected.pop();
            }
        }
        selected.sort();
        selected
    }
    /// If the first base is unchanged, try a base containing a card outside the current base.
    pub fn first_change(&self) -> Option<Vec<String>> {
        if !self.quote.affordable {
            return None;
        }
        let first = self.greedy(0..self.cards.len());
        if self.contains(&first) {
            return Some(first);
        }
        for (i, card) in self.cards.iter().enumerate() {
            if !self.current.contains(&card.key) {
                let selected = self
                    .greedy(std::iter::once(i).chain((0..self.cards.len()).filter(|j| *j != i)));
                if self.contains(&selected) {
                    return Some(selected);
                }
            }
        }
        None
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
    #[serde(default, skip_serializing_if = "VotePrice::is_standard")]
    pub price: VotePrice,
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
                    && self
                        .price
                        .affordable_cost(*votes, self.favor.max(0))
                        .is_some()
            }
            _ => false,
        }
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<crate::congress::Command> {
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
        self.sample_in_steps(rng, 1)
    }

    fn sample_in_steps(&self, rng: &mut Rng, step: i32) -> i32 {
        let max = match self.maximum {
            Knowledge::Known(n) => n.max(0),
            Knowledge::Unknown => i32::MAX,
        };
        (rng.below((max / step) as u32 + 1).unwrap_or(0) as i32) * step
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointWarOption {
    pub target: PlayerId,
    pub casus: Vec<CasusBelli>,
}
/// Signed installments: positive is outgoing, negative is incoming.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallmentCommitment {
    pub gold_per_turn: i32,
    pub until: u32,
}
/// Owned projected treasury constraints, matching the simulator's offer rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermsBudget {
    pub treasury: i32,
    pub net_income: i64,
    pub turn: u32,
    pub installments: Vec<InstallmentCommitment>,
    /// Stock offers are capped by current net income, in whole Gold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gold_per_turn_limit: Option<i32>,
}
impl TermsBudget {
    fn available_for_installments(&self, gold_cost: i64, duration: u32) -> i64 {
        let contracted = self.installments.iter().fold(0i64, |sum, c| {
            sum.saturating_add(
                i64::from(c.gold_per_turn)
                    .saturating_mul(i64::from(c.until.saturating_sub(self.turn).min(duration))),
            )
        });
        i64::from(self.treasury)
            .saturating_sub(gold_cost)
            .saturating_add(self.net_income.saturating_mul(i64::from(duration)))
            .saturating_sub(contracted)
    }
    fn installment_limit(&self, duration: u32, gold_cost: i64) -> i32 {
        if let Some(limit) = self.gold_per_turn_limit {
            return limit;
        }
        if duration == 0 {
            return 0;
        }
        (self.available_for_installments(gold_cost, duration) / i64::from(duration))
            .clamp(0, i64::from(i32::MAX)) as i32
    }

    pub(crate) fn covers_installments(
        &self,
        gold_per_turn: i32,
        duration: u32,
        gold_cost: i64,
    ) -> bool {
        gold_per_turn <= self.installment_limit(duration, gold_cost)
            && (self.gold_per_turn_limit.is_none() || gold_per_turn % WHOLE_GOLD == 0)
    }
    pub fn contains(&self, t: &Terms, duration: u32) -> bool {
        let gold_cost = t.immediate_gold_cost();
        let stock = self.gold_per_turn_limit.is_some();
        covers_immediate_gold(self.treasury, gold_cost, stock)
            && (!stock || t.gold % WHOLE_GOLD == 0)
            && self.covers_installments(t.gold_per_turn, duration, gold_cost)
    }
}
/// Factored work identities and receiving slots, each independently disclosed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkOptions {
    pub sources: Knowledge<Vec<u32>>,
    pub destinations: Knowledge<Vec<crate::culture::Slot>>,
}
impl WorkOptions {
    pub fn contains(&self, transfer: &WorkTransfer) -> bool {
        disclosed_contains(&self.sources, &transfer.work)
            && disclosed_contains(&self.destinations, &transfer.destination)
    }
}
/// Typed baskets with epistemic asset identity domains. Unknown is never an
/// empty inventory. Sampling only uses disclosed identities, not fabricated IDs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TermsOptions {
    pub gold: Amount,
    pub gold_per_turn: Amount,
    pub diplomatic_favor: Amount,
    pub resources: BTreeMap<String, Amount>,
    pub luxuries: BTreeMap<String, Amount>,
    pub cities: Knowledge<Vec<CityId>>,
    #[serde(default = "no_ceded_cities")]
    pub ceded_cities: Knowledge<Vec<CityId>>,
    pub great_works: Knowledge<Vec<WorkTransfer>>,
    pub work_options: Option<WorkOptions>,
    pub prisoners: Knowledge<Vec<UnitId>>,
    pub joint_wars: Vec<JointWarOption>,
    pub delegation: bool,
    pub embassy: bool,
    pub open_borders: bool,
    pub friendship: bool,
    pub alliances: Vec<AllianceKind>,
    pub peace: bool,
    pub budget: Knowledge<TermsBudget>,
}
impl Default for TermsOptions {
    fn default() -> Self {
        let zero = || Amount {
            maximum: Knowledge::Known(0),
        };
        Self {
            gold: zero(),
            gold_per_turn: zero(),
            diplomatic_favor: zero(),
            resources: BTreeMap::new(),
            luxuries: BTreeMap::new(),
            cities: Knowledge::Known(Vec::new()),
            ceded_cities: no_ceded_cities(),
            great_works: Knowledge::Known(Vec::new()),
            work_options: None,
            prisoners: Knowledge::Known(Vec::new()),
            joint_wars: Vec::new(),
            delegation: false,
            embassy: false,
            open_borders: false,
            friendship: false,
            alliances: Vec::new(),
            peace: false,
            budget: Knowledge::Unknown,
        }
    }
}
fn no_ceded_cities() -> Knowledge<Vec<CityId>> {
    Knowledge::Known(Vec::new())
}

fn disclosed_contains<T: PartialEq>(options: &Knowledge<Vec<T>>, value: &T) -> bool {
    match options {
        Knowledge::Known(xs) => xs.contains(value),
        Knowledge::Unknown => true,
    }
}
fn disclosed<T>(options: &Knowledge<Vec<T>>) -> &[T] {
    match options {
        Knowledge::Known(xs) => xs,
        Knowledge::Unknown => &[],
    }
}
impl TermsOptions {
    pub fn contains(&self, t: &Terms) -> bool {
        self.gold.contains(t.gold)
            && self.gold_per_turn.contains(t.gold_per_turn)
            && self.diplomatic_favor.contains(t.diplomatic_favor)
            && t.resources
                .iter()
                .all(|(k, n)| *n > 0 && self.resources.get(k).is_some_and(|a| a.contains(*n)))
            && t.luxuries
                .iter()
                .all(|(k, n)| *n > 0 && self.luxuries.get(k).is_some_and(|a| a.contains(*n)))
            && t.cities.iter().collect::<BTreeSet<_>>().len() == t.cities.len()
            && t.cities.iter().all(|c| disclosed_contains(&self.cities, c))
            && t.ceded_cities.iter().collect::<BTreeSet<_>>().len() == t.ceded_cities.len()
            && t.ceded_cities
                .iter()
                .all(|c| disclosed_contains(&self.ceded_cities, c))
            && t.great_works.iter().all(|w| match &self.great_works {
                Knowledge::Known(pairs) => {
                    pairs.contains(w)
                        || self
                            .work_options
                            .as_ref()
                            .is_some_and(|options| options.contains(w))
                }
                Knowledge::Unknown => self
                    .work_options
                    .as_ref()
                    .is_none_or(|options| options.contains(w)),
            })
            && t.great_works
                .iter()
                .map(|w| w.work)
                .collect::<BTreeSet<_>>()
                .len()
                == t.great_works.len()
            && t.great_works
                .iter()
                .map(|w| &w.destination)
                .collect::<BTreeSet<_>>()
                .len()
                == t.great_works.len()
            && t.prisoners.iter().collect::<BTreeSet<_>>().len() == t.prisoners.len()
            && t.prisoners
                .iter()
                .all(|p| disclosed_contains(&self.prisoners, p))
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
            && !(t.delegation && t.embassy)
            && (!t.open_borders || self.open_borders)
            && (!t.friendship || self.friendship)
            && t.alliance.is_none_or(|a| self.alliances.contains(&a))
            && (!t.peace || self.peace)
    }
    pub fn contains_at_duration(&self, t: &Terms, duration: u32) -> bool {
        self.contains(t)
            && match &self.budget {
                Knowledge::Known(b) => b.contains(t, duration),
                Knowledge::Unknown => true,
            }
    }
    fn sample(&self, rng: &mut Rng, duration: u32, stock: bool) -> Terms {
        let subset = |rng: &mut Rng, n: usize| {
            (0..n)
                .filter(|_| rng.below(2) == Some(1))
                .collect::<Vec<_>>()
        };
        let mut t = Terms {
            diplomatic_favor: self.diplomatic_favor.sample(rng),
            ..Terms::default()
        };
        t.embassy = self.embassy && rng.below(2) == Some(1);
        t.delegation = !t.embassy && self.delegation && rng.below(2) == Some(1);
        t.open_borders = self.open_borders && rng.below(2) == Some(1);
        let mut gold = self.gold.clone();
        if let Knowledge::Known(b) = &self.budget {
            let max =
                (i64::from(b.treasury) - t.mission_fee()).clamp(0, i64::from(i32::MAX)) as i32;
            gold.maximum = Knowledge::Known(match gold.maximum {
                Knowledge::Known(n) => n.min(max),
                Knowledge::Unknown => max,
            });
        }
        let gold_step = if stock { WHOLE_GOLD } else { 1 };
        t.gold = gold.sample_in_steps(rng, gold_step);
        let mut gpt = self.gold_per_turn.clone();
        if let Knowledge::Known(b) = &self.budget {
            let max = b.installment_limit(duration, t.immediate_gold_cost());
            gpt.maximum = Knowledge::Known(match gpt.maximum {
                Knowledge::Known(n) => n.min(max),
                Knowledge::Unknown => max,
            });
        }
        t.gold_per_turn = gpt.sample_in_steps(rng, gold_step);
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
        let cities = disclosed(&self.cities);
        t.cities = subset(rng, cities.len())
            .into_iter()
            .map(|i| cities[i])
            .collect();
        let ceded_cities = disclosed(&self.ceded_cities);
        t.ceded_cities = subset(rng, ceded_cities.len())
            .into_iter()
            .map(|i| ceded_cities[i])
            .collect();
        let works = disclosed(&self.great_works);
        let mut sources = works.iter().map(|w| w.work).collect::<BTreeSet<_>>();
        if let Some(options) = &self.work_options {
            sources.extend(disclosed(&options.sources));
        }
        for work in sources {
            if rng.below(2) == Some(1) {
                let mut options: Vec<_> = works
                    .iter()
                    .filter(|w| {
                        w.work == work
                            && !t
                                .great_works
                                .iter()
                                .any(|chosen| chosen.destination == w.destination)
                    })
                    .cloned()
                    .collect();
                if let Some(factored) = &self.work_options
                    && disclosed(&factored.sources).contains(&work)
                {
                    for destination in disclosed(&factored.destinations) {
                        let transfer = WorkTransfer {
                            work,
                            destination: destination.clone(),
                        };
                        if !options.contains(&transfer)
                            && !t
                                .great_works
                                .iter()
                                .any(|chosen| chosen.destination == *destination)
                        {
                            options.push(transfer);
                        }
                    }
                }
                if let Some(w) = pick(rng, &options) {
                    t.great_works.push(w);
                }
            }
        }
        let prisoners = disclosed(&self.prisoners);
        t.prisoners = subset(rng, prisoners.len())
            .into_iter()
            .map(|i| prisoners[i])
            .collect();
        t
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DealOptions {
    pub target: PlayerId,
    pub give: TermsOptions,
    pub receive: TermsOptions,
    /// Duration range for negotiated terms with a variable duration.
    pub duration: Quantity,
    /// Stock duration, city transfer, and whole Gold rules apply.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stock_ongoing_terms: bool,
    /// Public wartime relationship requires mutual peace in any submitted deal.
    pub peace_required: bool,
}
impl DealOptions {
    pub fn contains(&self, c: &crate::diplomacy::Command) -> bool {
        let crate::diplomacy::Command::Propose {
            target,
            give,
            receive,
            duration,
        } = c
        else {
            return false;
        };
        *target == self.target
            && (self.duration.contains(*duration)
                || *duration == GOLD_PER_TURN_DURATION
                    && give.has_fixed_trade_duration(receive, self.stock_ongoing_terms))
            && (!self.stock_ongoing_terms
                || give.gold % WHOLE_GOLD == 0
                    && receive.gold % WHOLE_GOLD == 0
                    && give.gold_per_turn % WHOLE_GOLD == 0
                    && receive.gold_per_turn % WHOLE_GOLD == 0
                    && give.unique_city_items(receive))
            && self.give.contains_at_duration(give, GOLD_PER_TURN_DURATION)
            && self
                .receive
                .contains_at_duration(receive, GOLD_PER_TURN_DURATION)
            && (give != &Terms::default() || receive != &Terms::default())
            && give.peace == self.peace_required
            && give.peace == receive.peace
            && give.friendship == receive.friendship
            && give.alliance == receive.alliance
            && !(give.friendship && (give.alliance.is_some() || give.peace))
            && !(give.alliance.is_some() && give.peace)
            && give.joint_wars.iter().copied().collect::<BTreeSet<_>>()
                == receive.joint_wars.iter().copied().collect::<BTreeSet<_>>()
            && give.joint_war_casus == receive.joint_war_casus
    }
    pub fn sample(&self, rng: &mut Rng) -> Option<crate::diplomacy::Command> {
        for _ in 0..16 {
            let mut duration = self.duration.sample(rng)?;
            let mut give = self
                .give
                .sample(rng, GOLD_PER_TURN_DURATION, self.stock_ongoing_terms);
            let mut receive =
                self.receive
                    .sample(rng, GOLD_PER_TURN_DURATION, self.stock_ongoing_terms);
            give.peace = self.peace_required;
            receive.peace = self.peace_required;
            if !self.peace_required {
                let alliances: Vec<_> = self
                    .give
                    .alliances
                    .iter()
                    .filter(|a| self.receive.alliances.contains(a))
                    .copied()
                    .collect();
                let choice = rng.below(3)?;
                if choice == 1 && self.give.friendship && self.receive.friendship {
                    give.friendship = true;
                    receive.friendship = true;
                } else if choice == 2 {
                    give.alliance = pick(rng, &alliances);
                    receive.alliance = give.alliance;
                }
            }
            for option in &self.give.joint_wars {
                if rng.below(2) == Some(1)
                    && let Some(other) = self
                        .receive
                        .joint_wars
                        .iter()
                        .find(|o| o.target == option.target)
                {
                    let casus: Vec<_> = option
                        .casus
                        .iter()
                        .filter(|c| other.casus.contains(c))
                        .copied()
                        .collect();
                    if let Some(c) = pick(rng, &casus) {
                        give.joint_wars.push(option.target);
                        receive.joint_wars.push(option.target);
                        give.joint_war_casus.insert(option.target, c);
                        receive.joint_war_casus.insert(option.target, c);
                    }
                }
            }
            if give.has_fixed_trade_duration(&receive, self.stock_ongoing_terms) {
                duration = GOLD_PER_TURN_DURATION;
            }
            let c = crate::diplomacy::Command::Propose {
                target: self.target,
                give,
                receive,
                duration,
            };
            if self.contains(&c) {
                return Some(c);
            }
        }
        None
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReligionFoundingOptions {
    pub prophet: UnitId,
    pub cities: Vec<CityId>,
    pub additional_beliefs: Vec<String>,
    pub followers: Vec<String>,
    /// Available stock symbols in founding catalog order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<ReligionSymbol>,
    /// Name constraint for the original free-form founding command.
    pub name: NameConstraint,
    pub suggested_name: String,
}
impl ReligionFoundingOptions {
    pub fn contains(&self, c: &ReligionCommand) -> bool {
        let (prophet, city, additional_belief, follower, name_allowed) = match c {
            ReligionCommand::Found {
                prophet,
                city,
                name,
                additional_belief,
                follower,
            } => (
                prophet,
                city,
                additional_belief,
                follower,
                self.name.contains(name),
            ),
            ReligionCommand::FoundWithSymbol {
                prophet,
                city,
                choice,
                additional_belief,
                follower,
            } => (
                prophet,
                city,
                additional_belief,
                follower,
                self.symbols.contains(&choice.symbol()) && choice.checked_display_name().is_some(),
            ),
            _ => return false,
        };
        *prophet == self.prophet
            && self.cities.contains(city)
            && name_allowed
            && self.additional_beliefs.contains(additional_belief)
            && self.followers.contains(follower)
    }

    pub fn sample(&self, rng: &mut Rng) -> Option<ReligionCommand> {
        let prophet = self.prophet;
        let city = pick(rng, &self.cities)?;
        let additional_belief = pick(rng, &self.additional_beliefs)?;
        let follower = pick(rng, &self.followers)?;
        Some(match self.suggested_symbol_choice() {
            Some(choice) => ReligionCommand::FoundWithSymbol {
                prophet,
                city,
                choice,
                additional_belief,
                follower,
            },
            None => ReligionCommand::Found {
                prophet,
                city,
                name: self.suggested_name.clone(),
                additional_belief,
                follower,
            },
        })
    }

    fn suggested_symbol_choice(&self) -> Option<ReligionSymbolChoice> {
        if CustomReligionSymbol::accepts_name(&self.suggested_name)
            && let Some(symbol) = self.symbols.iter().find_map(|symbol| match symbol {
                ReligionSymbol::Custom(symbol) => Some(*symbol),
                ReligionSymbol::Named(_) => None,
            })
        {
            return Some(ReligionSymbolChoice::Custom {
                symbol,
                name: self.suggested_name.clone(),
            });
        }
        self.symbols.iter().find_map(|symbol| match symbol {
            ReligionSymbol::Named(symbol) => Some(ReligionSymbolChoice::Named(*symbol)),
            ReligionSymbol::Custom(_) => None,
        })
    }
}
