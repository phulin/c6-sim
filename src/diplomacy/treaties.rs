use super::*;
use crate::{
    action_space::{InstallmentCommitment, Quantity, TermsBudget},
    resources::{BalanceKey, ResourceTypeId},
};
use std::{collections::BTreeSet, sync::Arc};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CasusBelli {
    Surprise,
    Formal,
    HolyWar,
    Liberation,
    Reconquest,
    Protectorate,
    Colonial,
    TerritorialExpansion,
    GoldenAge,
    Retribution,
    Ideological,
}

impl CasusBelli {
    pub(super) fn civic(self) -> Option<&'static str> {
        match self {
            Self::Surprise | Self::Formal | Self::GoldenAge => None,
            Self::HolyWar | Self::Liberation => Some("diplomatic_service"),
            Self::Reconquest | Self::Protectorate => Some("defensive_tactics"),
            Self::Colonial => Some("nationalism"),
            Self::TerritorialExpansion => Some("mobilization"),
            Self::Retribution => Some("early_empire"),
            Self::Ideological => Some("ideology"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllianceKind {
    Research,
    Cultural,
    Economic,
    Religious,
    Military,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Terms {
    pub diplomatic_favor: i32,
    /// Luxury copies loaned as ongoing terms. Strategic resources use resources.
    pub luxuries: BTreeMap<String, i32>,
    pub cities: Vec<CityId>,
    /// Cities held by the other party that the former owner agrees to cede.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ceded_cities: Vec<CityId>,
    pub great_works: Vec<WorkTransfer>,
    pub prisoners: Vec<UnitId>,
    pub joint_wars: Vec<PlayerId>,
    /// Explicit GS joint casus; omitted targets retain the Formal compatibility default.
    pub joint_war_casus: BTreeMap<PlayerId, CasusBelli>,
    pub delegation: bool,
    pub embassy: bool,
    /// Gold is in hundredths. Stock lump sums must be whole Gold.
    pub gold: i32,
    /// Negotiated installments run for 30 turns at every Game Speed.
    pub gold_per_turn: i32,
    /// One-time strategic stock transfers.
    pub resources: BTreeMap<String, i32>,
    /// Grants the receiving player access to the giver's territory only.
    pub open_borders: bool,
    pub friendship: bool,
    pub alliance: Option<AllianceKind>,
    pub peace: bool,
}
impl Terms {
    pub(crate) fn has_continuing_non_gold_terms(&self) -> bool {
        !self.luxuries.is_empty()
            || self.open_borders
            || self.friendship
            || self.alliance.is_some()
            || self.peace
    }

    fn has_non_trade_timed_terms(&self) -> bool {
        self.friendship || self.alliance.is_some()
    }

    pub(crate) fn has_fixed_trade_duration(&self, other: &Self, stock: bool) -> bool {
        if stock {
            (self.gold_per_turn > 0
                || other.gold_per_turn > 0
                || !self.luxuries.is_empty()
                || !other.luxuries.is_empty())
                && !self.open_borders
                && !other.open_borders
                && !self.has_non_trade_timed_terms()
                && !other.has_non_trade_timed_terms()
        } else {
            (self.gold_per_turn > 0 || other.gold_per_turn > 0)
                && !self.has_continuing_non_gold_terms()
                && !other.has_continuing_non_gold_terms()
        }
    }

    pub(crate) fn immediate_gold_cost(&self) -> i64 {
        i64::from(self.gold) + self.mission_fee()
    }

    pub(crate) fn mission_fee(&self) -> i64 {
        if self.embassy {
            5000
        } else if self.delegation {
            2500
        } else {
            0
        }
    }

    fn is_empty(&self) -> bool {
        self.diplomatic_favor == 0
            && self.luxuries.is_empty()
            && self.cities.is_empty()
            && self.ceded_cities.is_empty()
            && self.great_works.is_empty()
            && self.prisoners.is_empty()
            && self.joint_wars.is_empty()
            && self.joint_war_casus.is_empty()
            && !self.delegation
            && !self.embassy
            && self.gold == 0
            && self.gold_per_turn == 0
            && self.resources.is_empty()
            && !self.open_borders
            && !self.friendship
            && self.alliance.is_none()
            && !self.peace
    }

    pub(crate) fn unique_city_items(&self, other: &Self) -> bool {
        let mut seen = BTreeSet::new();
        self.cities
            .iter()
            .chain(&self.ceded_cities)
            .chain(&other.cities)
            .chain(&other.ceded_cities)
            .all(|&city| seen.insert(city))
    }
}

pub(super) fn negotiated_deal_duration(speed_percent: u32) -> Quantity {
    let scale = |rounds: u64| (rounds * u64::from(speed_percent) / 100).max(1) as u32;
    Quantity {
        min: scale(10),
        max: scale(30),
    }
}

pub const GOLD_PER_TURN_DURATION: u32 = 30;
pub(crate) const WHOLE_GOLD: i32 = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkTransfer {
    pub work: u32,
    pub destination: crate::culture::Slot,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OfferOutcome {
    Accepted,
    Declined,
    Withdrawn,
    Expired,
    Unavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub proposer: PlayerId,
    pub target: PlayerId,
    pub give: Terms,
    pub receive: Terms,
    /// The type of Alliance named by a dedicated Renew Alliance request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alliance_renewal: Option<AllianceKind>,
    pub duration: u32,
    pub expires: u32,
    pub resolved: bool,
    #[serde(default)]
    pub outcome: Option<OfferOutcome>,
}

impl Offer {
    pub(super) fn pending_for(&self, actor: PlayerId, turn: u32) -> bool {
        self.target == actor && !self.resolved && self.expires > turn
    }

    pub(super) fn withdrawable(&self, actor: PlayerId, turn: u32, kind: PlayerKind) -> bool {
        kind == PlayerKind::Major && self.proposer == actor && !self.resolved && self.expires > turn
    }

    pub(super) fn has_valid_renewal_shape(&self, game: &Game) -> bool {
        self.alliance_renewal.is_some()
            && has_permanent_alliance(game, self.proposer, self.target)
            && [self.proposer, self.target].into_iter().all(|id| {
                game.players
                    .get(id)
                    .is_some_and(|player| player.kind == PlayerKind::Major)
            })
            && self.duration == 0
            && self.give.is_empty()
            && self.receive.is_empty()
            && self
                .expires
                .checked_sub(OFFER_RESPONSE_TURNS)
                .is_some_and(|turn| turn <= game.turn)
            && self.resolved == self.outcome.is_some()
    }

    pub(super) fn has_valid_stored_duration(&self, game: &Game) -> bool {
        if self.alliance_renewal.is_some() {
            return self.duration == 0;
        }
        // Older Game state used the Standard range at every speed.
        negotiated_deal_duration(crate::environment::speed_percent(game)).contains(self.duration)
            || negotiated_deal_duration(100).contains(self.duration)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Treaty {
    /// Stable accepted offer index; both directional baskets share this identity.
    pub agreement: u32,
    pub from: PlayerId,
    pub to: PlayerId,
    pub terms: Terms,
    /// Generic negotiated end. Stock Alliance and registered trade clauses have their own clocks.
    pub until: u32,
}

/// Accepted Gold per Turn clauses share the same enactment and expiration turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldInstallments {
    pub enacted: u32,
    /// The installment can still count in tax before post-tax deal upkeep.
    pub registered: bool,
}

impl GoldInstallments {
    pub fn until(self) -> u32 {
        self.enacted.saturating_add(GOLD_PER_TURN_DURATION)
    }
}

/// Registration of ongoing deal terms, which can outlast other items in a deal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OngoingDealTerms {
    pub enacted: u32,
    /// Whether either directional Gold per Turn item is still registered.
    pub registered: bool,
    /// A missing value denotes an older save with no separate luxury registration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) luxuries_registered: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) open_borders_registered: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) non_trade_severed: Option<u32>,
}

fn stock_deals(game: &Game) -> bool {
    game.ruleset_id == crate::content::STOCK_RULESET_ID
}

pub(crate) fn covers_immediate_gold(treasury: i32, gold_cost: i64, stock: bool) -> bool {
    gold_cost <= i64::from(treasury) || stock && gold_cost == 0
}

fn stock_treaty_until(state: &State, treaty: &Treaty) -> u32 {
    if treaty.terms.alliance.is_some() {
        let key = Diplomacy::key(treaty.from, treaty.to);
        if let Some(declaration) = state.stock_alliance_declarations.get(&key) {
            return if treaty.agreement == declaration.agreement {
                declaration
                    .renewal
                    .map_or(state.alliances[&key].until, |renewal| renewal.initial_until)
            } else {
                treaty.until.min(declaration.turn)
            };
        }
    }
    treaty.until
}

impl OngoingDealTerms {
    fn new(turn: u32, offer: &Offer, stock: bool) -> Option<Self> {
        let gold = offer.give.gold_per_turn > 0 || offer.receive.gold_per_turn > 0;
        let luxuries = !offer.give.luxuries.is_empty() || !offer.receive.luxuries.is_empty();
        let open_borders = offer.give.open_borders || offer.receive.open_borders;
        (gold || stock && (luxuries || open_borders)).then_some(Self {
            enacted: turn,
            registered: gold,
            luxuries_registered: stock.then_some(luxuries),
            open_borders_registered: stock.then_some(open_borders),
            non_trade_severed: None,
        })
    }

    pub(crate) fn gold_schedule(self) -> GoldInstallments {
        GoldInstallments {
            enacted: self.enacted,
            registered: self.registered,
        }
    }

    pub fn until(self) -> u32 {
        self.gold_schedule().until()
    }

    fn has_registered_trade(self) -> bool {
        self.registered || self.luxuries_registered == Some(true)
    }

    fn has_registered_items(self) -> bool {
        self.has_registered_trade() || self.open_borders_registered == Some(true)
    }

    pub(super) fn open_borders_until(self, game: &Game) -> u32 {
        // Open Borders uses the stock Agreements duration with half scaling.
        let rounds = match crate::environment::speed_percent(game) {
            50 => 20,
            67 => 25,
            150 => 40,
            300 => 60,
            _ => 30,
        };
        self.enacted.saturating_add(rounds)
    }
}

/// Read old registrations and reconstruct the enactment turn of an older luxury-only deal.
fn stock_deal_terms(game: &Game, treaty: &Treaty) -> Option<OngoingDealTerms> {
    let state = &game.systems.diplomacy;
    let offer = state.offers.get(treaty.agreement as usize)?;
    if let Some(stored) = state.gold_installments.get(&treaty.agreement) {
        let mut terms = *stored;
        terms.luxuries_registered.get_or_insert_with(|| {
            !offer.give.luxuries.is_empty() || !offer.receive.luxuries.is_empty()
        });
        terms
            .open_borders_registered
            .get_or_insert_with(|| offer.give.open_borders || offer.receive.open_borders);
        Some(terms)
    } else {
        OngoingDealTerms::new(treaty.until.saturating_sub(offer.duration), offer, true)
    }
}

/// The stock inventory changes when the Deal Manager registers or removes the item.
pub(crate) fn registered_luxury_deals(game: &Game) -> impl Iterator<Item = &Treaty> {
    game.systems.diplomacy.treaties.iter().filter(|treaty| {
        !treaty.terms.luxuries.is_empty()
            && stock_deal_terms(game, treaty)
                .is_some_and(|terms| terms.luxuries_registered == Some(true))
    })
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Denouncement {
    pub by: PlayerId,
    pub since: u32,
    pub until: u32,
}

impl Denouncement {
    pub(super) fn is_active(&self, turn: u32) -> bool {
        turn < self.until
    }

    pub(super) fn supports_casus(&self, turn: u32, casus: CasusBelli) -> bool {
        self.is_active(turn)
            && (casus == CasusBelli::GoldenAge || turn.saturating_sub(self.since) >= 5)
    }
}

pub(super) fn has_active_denouncement(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    [directed_key(a, b), directed_key(b, a)]
        .into_iter()
        .any(|key| {
            game.systems
                .diplomacy
                .denouncements
                .get(&key)
                .is_some_and(|d| d.is_active(game.turn))
        })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WarKind {
    #[default]
    CasusBelli,
    Joint,
    DefensivePact,
    Suzerain,
    Emergency,
    Nuclear,
    Obligation,
}

impl WarKind {
    fn uses_casus_belli(&self) -> bool {
        *self == Self::CasusBelli
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct War {
    pub aggressor: PlayerId,
    pub started: u32,
    pub casus_belli: CasusBelli,
    /// Distinguishes starts that have their own War Weariness percentage.
    #[serde(default, skip_serializing_if = "WarKind::uses_casus_belli")]
    pub kind: WarKind,
}

fn stock_peace_wait(game: &Game) -> u32 {
    match crate::environment::speed_percent(game) {
        50 => 8,
        67 => 9,
        150 => 15,
        300 => 25,
        _ => 10,
    }
}

pub(super) fn pending_peace_deal_wait(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
) -> Option<u32> {
    let stock = stock_deals(game);
    let wait = if stock { stock_peace_wait(game) } else { 10 };
    game.systems
        .diplomacy
        .wars
        .get(&Diplomacy::key(actor, target))
        .filter(|war| {
            (!stock || war.kind != WarKind::Suzerain)
                && game.turn.saturating_sub(war.started) < wait
        })
        .map(|_| wait)
}

fn validate_stock_city_state_peace(
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<(), String> {
    if !is_at_war(game, actor, city_state) {
        return Err("must be at war with the City-State to make peace".into());
    }
    if suzerain(game, city_state).is_some_and(|suzerain| is_at_war(game, actor, suzerain)) {
        return Err("city-state cannot conclude peace against its suzerain's war alignment".into());
    }
    let wait = stock_peace_wait(game);
    if game
        .systems
        .diplomacy
        .wars
        .get(&Diplomacy::key(actor, city_state))
        .is_some_and(|war| {
            war.kind != WarKind::Suzerain && game.turn.saturating_sub(war.started) < wait
        })
    {
        return Err(format!("war must last {wait} turns before peace"));
    }
    Ok(())
}

pub(crate) struct CityStatePeacePlan {
    actor: PlayerId,
    city_state: PlayerId,
}

impl CityStatePeacePlan {
    pub(crate) fn prepare(
        game: &Game,
        actor: PlayerId,
        city_state: PlayerId,
    ) -> Result<Self, String> {
        if !stock_deals(game) {
            return Err("direct Make Peace requires the stock rules".into());
        }
        require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, false)?;
        if !contact(game, actor, city_state) || !is_living_city_state(game, city_state) {
            return Err("Make Peace requires a known living City-State".into());
        }
        validate_stock_city_state_peace(game, actor, city_state)?;
        Ok(Self { actor, city_state })
    }

    fn settle(self, rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
        let Self { actor, city_state } = self;
        settle_stock_city_state_peace(rules, game, actor, city_state, events);
        let followers: Vec<_> = game
            .players
            .iter()
            .filter(|&(other, player)| {
                other != city_state && player.alive && player.kind == PlayerKind::CityState
            })
            .map(|(other, _)| other)
            .filter(|&other| {
                suzerain(game, other) == Some(actor)
                    && validate_stock_city_state_peace(game, city_state, other).is_ok()
            })
            .collect();
        for other in followers {
            settle_stock_city_state_peace(rules, game, city_state, other, events);
        }
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let mut events = Vec::new();
        self.settle(rules, game, &mut events);
        let ended_wars = super::finish_action(rules, game, &mut events);
        super::border_expulsion::relocate(
            rules,
            game,
            super::border_expulsion::AccessLoss::EndedWars(&ended_wars),
            &mut events,
        );
        events
    }
}

fn settle_stock_city_state_peace(
    rules: &Ruleset,
    game: &mut Game,
    first: PlayerId,
    second: PlayerId,
    events: &mut Vec<String>,
) {
    let key = Diplomacy::key(first, second);
    game.systems.diplomacy.wars.remove(&key);
    game.systems.diplomacy.aligned_wars.remove(&key);
    settle_stock_peace_pair(rules, game, first, second, events);
}

fn affordable(rules: &Ruleset, game: &Game, who: PlayerId, t: &Terms, gold_cost: i64) -> bool {
    let p = game.players.get(who).unwrap();
    t.gold >= 0
        && t.gold_per_turn >= 0
        && covers_immediate_gold(p.gold.spendable_cents(), gold_cost, stock_deals(game))
        && t.diplomatic_favor >= 0
        && p.diplomatic_favor >= t.diplomatic_favor
        && crate::resources::can_export_luxuries(rules, game, who, &t.luxuries)
}
fn strategic_offer_funded(rules: &Ruleset, game: &Game, seller: PlayerId, terms: &Terms) -> bool {
    if terms.resources.is_empty() {
        return true;
    }
    let player = game.players.get(seller).unwrap();
    let cap = crate::ordinary_content::resource_stockpile_capacity(rules, game, seller);
    terms.resources.iter().all(|(key, &amount)| {
        amount <= crate::unit_economy::strategic_offer_limit(player, key, cap)
    })
}

// Each ordinal belongs to the catalog of the balance it will mutate.
struct StrategicTransfer {
    debit: Option<ResourceTypeId>,
    credit: Option<ResourceTypeId>,
}

impl StrategicTransfer {
    fn resolve_basket(seller: &Player, buyer: &Player, terms: &Terms) -> Vec<Self> {
        let seller_names = seller.resources.names();
        let buyer_names = buyer.resources.names();
        let shared_catalog = seller_names
            .zip(buyer_names)
            .is_some_and(|(seller, buyer)| Arc::ptr_eq(seller, buyer));
        terms
            .resources
            .keys()
            .map(|key| {
                let debit = seller_names.and_then(|names| names.resolve(key));
                let credit = if shared_catalog {
                    debit
                } else {
                    buyer_names.and_then(|names| names.resolve(key))
                };
                Self { debit, credit }
            })
            .collect()
    }

    fn debit<'a>(&self, name: &'a str) -> BalanceKey<'a> {
        self.debit
            .map_or(BalanceKey::Named(name), BalanceKey::Installed)
    }

    fn credit<'a>(&self, name: &'a str) -> BalanceKey<'a> {
        self.credit
            .map_or(BalanceKey::Named(name), BalanceKey::Installed)
    }
}

fn strategic_receipt_open(
    rules: &Ruleset,
    game: &Game,
    buyer: PlayerId,
    terms: &Terms,
    transfers: &[StrategicTransfer],
) -> bool {
    if terms.resources.is_empty() {
        return true;
    }
    let player = game.players.get(buyer).unwrap();
    let cap = crate::ordinary_content::resource_stockpile_capacity(rules, game, buyer);
    terms
        .resources
        .keys()
        .zip(transfers)
        .all(|(name, transfer)| {
            let stock = player.resources.get_resolved(transfer.credit(name));
            let reserved = match transfer.credit {
                Some(id) => player
                    .reserved_resources
                    .get_installed(player.resources.names().unwrap(), id),
                None => player.reserved_resources.get(name),
            };
            stock
                .copied()
                .unwrap_or(0)
                .saturating_sub(reserved.copied().unwrap_or(0))
                < cap
        })
}

struct OfferAssessment {
    gold_costs: [i64; 2],
    // Each vector follows the same lexical order as its Terms::resources map.
    strategic_transfers: [Vec<StrategicTransfer>; 2],
}

pub(super) fn validate_proposal(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    give: &Terms,
    receive: &Terms,
    duration: u32,
) -> Result<(), String> {
    if stock_deals(game) && is_living_city_state(game, target) && contact(game, actor, target) {
        return Err(
            "City-States use Make Peace and cannot negotiate deals under the stock rules".into(),
        );
    }
    let durations = negotiated_deal_duration(crate::environment::speed_percent(game));
    if !(durations.contains(duration)
        || duration == GOLD_PER_TURN_DURATION
            && give.has_fixed_trade_duration(receive, stock_deals(game)))
    {
        return Err("invalid diplomatic offer duration".into());
    }
    assess_offer(rules, game, actor, target, (give, receive), true).map(|_| ())
}
fn assess_offer(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    baskets: (&Terms, &Terms),
    proposal: bool,
) -> Result<OfferAssessment, String> {
    let (give, receive) = baskets;
    validate_terms_shape(rules, give)?;
    validate_terms_shape(rules, receive)?;
    let stock = stock_deals(game);
    if stock {
        if !give.unique_city_items(receive) {
            return Err("duplicate city deal item".into());
        }
        if give.gold % WHOLE_GOLD != 0 || receive.gold % WHOLE_GOLD != 0 {
            return Err("Lump-sum Gold must be offered in whole Gold".into());
        }
        if give.gold_per_turn % WHOLE_GOLD != 0 || receive.gold_per_turn % WHOLE_GOLD != 0 {
            return Err("Gold per Turn must be offered in whole Gold".into());
        }
    }
    let gold_costs = [give.immediate_gold_cost(), receive.immediate_gold_cost()];
    if !contact(game, actor, target)
        || !matches!(
            game.players.get(target).unwrap().kind,
            PlayerKind::Major | PlayerKind::CityState
        )
        || give.is_empty() && receive.is_empty()
        || !affordable(rules, game, actor, give, gold_costs[0])
        || proposal && !strategic_offer_funded(rules, game, actor, give)
        || !proposal && !affordable(rules, game, target, receive, gold_costs[1])
    {
        return Err("invalid or unaffordable diplomatic terms".into());
    }
    let strategic_transfers = if proposal {
        Default::default()
    } else {
        let proposer = game.players.get(actor).unwrap();
        let recipient = game.players.get(target).unwrap();
        [
            StrategicTransfer::resolve_basket(proposer, recipient, give),
            StrategicTransfer::resolve_basket(recipient, proposer, receive),
        ]
    };
    if !proposal
        && (!strategic_receipt_open(rules, game, target, give, &strategic_transfers[0])
            || !strategic_receipt_open(rules, game, actor, receive, &strategic_transfers[1]))
    {
        return Err("invalid or unaffordable diplomatic terms".into());
    }
    let vacating: std::collections::BTreeSet<_> = give
        .great_works
        .iter()
        .chain(&receive.great_works)
        .map(|w| w.work)
        .collect();
    validate_extended_terms(rules, game, actor, target, give, &vacating, proposal)?;
    if proposal
        && receive
            .ceded_cities
            .iter()
            .any(|&city| !city_cedable(game, target, actor, city))
    {
        return Err("Cede City requires a matching former owner and current owner, and an original capital must still be occupied".into());
    }
    if !proposal {
        validate_extended_terms(rules, game, target, actor, receive, &vacating, false)?;
    }
    for (((from, to, t), gold_cost), transfers) in [(actor, target, give), (target, actor, receive)]
        .into_iter()
        .zip(gold_costs)
        .zip(&strategic_transfers)
    {
        if !proposal || from == actor {
            validate_installments(rules, game, from, t.gold_per_turn, gold_cost)?;
        }
        if proposal && to != actor {
            continue;
        }
        let recipient = game.players.get(to).unwrap();
        let gold_overflow = !stock && !recipient.gold.can_add_cents(t.gold);
        if gold_overflow
            || recipient
                .diplomatic_favor
                .checked_add(t.diplomatic_favor)
                .is_none()
            || t.resources
                .iter()
                .enumerate()
                .any(|(index, (name, &amount))| {
                    let balance = if proposal {
                        recipient.resources.get(name)
                    } else {
                        recipient
                            .resources
                            .get_resolved(transfers[index].credit(name))
                    };
                    balance.copied().unwrap_or(0).checked_add(amount).is_none()
                })
        {
            return Err("deal overflows recipient storage".into());
        }
    }
    let citystate = game.players.get(target).unwrap().kind == PlayerKind::CityState
        || game.players.get(actor).unwrap().kind == PlayerKind::CityState;
    if citystate
        && (!give.peace
            || !receive.peace
            || give.friendship
            || receive.friendship
            || give.alliance.is_some()
            || receive.alliance.is_some()
            || give.open_borders
            || receive.open_borders
            || give.gold_per_turn != 0
            || receive.gold_per_turn != 0
            || !give.resources.is_empty()
            || !receive.resources.is_empty()
            || !give.luxuries.is_empty()
            || !receive.luxuries.is_empty()
            || !give.cities.is_empty()
            || !receive.cities.is_empty()
            || !give.ceded_cities.is_empty()
            || !receive.ceded_cities.is_empty()
            || !give.great_works.is_empty()
            || !receive.great_works.is_empty()
            || !give.prisoners.is_empty()
            || !receive.prisoners.is_empty()
            || !give.joint_wars.is_empty()
            || !receive.joint_wars.is_empty()
            || give.diplomatic_favor > 0
            || receive.diplomatic_favor > 0
            || give.delegation
            || receive.delegation
            || give.embassy
            || receive.embassy)
    {
        return Err("city-state agreements only support peace and immediate reparations".into());
    }
    if citystate {
        let (cs, major) = if game.players.get(target).unwrap().kind == PlayerKind::CityState {
            (target, actor)
        } else {
            (actor, target)
        };
        if stock {
            validate_stock_city_state_peace(game, major, cs)?;
        } else if suzerain(game, cs).is_some_and(|s| crate::systems::is_at_war(game, s, major)) {
            return Err(
                "city-state cannot conclude peace against its suzerain's war alignment".into(),
            );
        }
    }
    let war = crate::systems::is_at_war(game, actor, target);
    if give
        .joint_wars
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        != receive
            .joint_wars
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
    {
        return Err("joint wars require matching commitments from both partners".into());
    }
    if give.joint_war_casus != receive.joint_war_casus {
        return Err("joint war casus must match".into());
    }
    for &enemy in give.joint_wars.iter().filter(|_| !proposal) {
        let casus = joint_casus(game, give, actor, target, enemy);
        let ongoing = [actor, target].iter().any(|&p| {
            crate::systems::is_at_war(game, p, enemy)
                && game
                    .systems
                    .diplomacy
                    .wars
                    .get(&Diplomacy::key(p, enemy))
                    .is_some_and(|w| w.casus_belli == casus)
        });
        let justified = [actor, target]
            .iter()
            .any(|&p| validate_casus_belli(game, p, enemy, casus).is_ok());
        if casus == CasusBelli::Surprise && !ongoing || !ongoing && !justified {
            return Err("at least one joint war partner needs the selected casus or an ongoing war under it".into());
        }
    }
    if give.peace != receive.peace
        || give.friendship != receive.friendship
        || give.alliance != receive.alliance
    {
        return Err("mutual treaty terms must match".into());
    }
    if war != give.peace {
        return Err("wartime deals must mutually conclude peace".into());
    }
    if give.peace && crate::congress::emergency_war_locked(game, actor, target) {
        return Err("active emergency requires war with its target".into());
    }
    if give.peace
        && !(stock && citystate)
        && let Some(wait) = pending_peace_deal_wait(game, actor, target)
    {
        return Err(if stock {
            format!("war must last {wait} turns before peace")
        } else {
            "war must last ten turns before peace".into()
        });
    }
    let relation = game.diplomacy.relation(actor, target);
    let typed_alliance = relation.is_some_and(|r| r.alliance);
    let declared_friends =
        has_permanent_alliance(game, actor, target) || relation.is_some_and(|r| r.friendship);
    if give.friendship && has_active_denouncement(game, actor, target) {
        return Err("friendship unavailable while either denouncement is active".into());
    }
    if give.friendship
        && (declared_friends || typed_alliance || give.alliance.is_some() || give.peace)
    {
        return Err("friendship already active or conflicts with terms".into());
    }
    if give.alliance.is_some()
        && [actor, target].iter().any(|&p| {
            (!proposal || p == actor)
                && game
                    .players
                    .get(p)
                    .is_none_or(|p| !p.civics.contains("civil_service"))
        })
    {
        return Err("both partners require Civil Service".into());
    }
    if give.alliance.is_some() && stock && typed_alliance {
        return Err("an Alliance is already active".into());
    }
    if give.alliance.is_some() && (!declared_friends || typed_alliance || give.peace) {
        return Err("an alliance requires an existing friendship".into());
    }
    if let Some(kind) = give.alliance
        && game.systems.diplomacy.alliances.values().any(|a| {
            a.until > game.turn
                && a.kind == kind
                && (a.partner(actor).is_some() || !proposal && a.partner(target).is_some())
        })
    {
        return Err("each alliance type may be active with only one partner".into());
    }
    for (from, to, terms) in [(actor, target, give), (target, actor, receive)] {
        if terms.open_borders
            && ([from, to].iter().any(|&id| {
                (!proposal || id == actor)
                    && game
                        .players
                        .get(id)
                        .is_none_or(|p| !p.civics.contains("early_empire"))
            }) || has_active_denouncement(game, from, to))
        {
            return Err(
                "open borders require Early Empire in both parties and no active denouncement"
                    .into(),
            );
        }
        if terms.open_borders && has_open_borders(rules, game, from, to) {
            return Err("open borders already granted".into());
        }
    }
    Ok(OfferAssessment {
        gold_costs,
        strategic_transfers,
    })
}
pub fn has_open_borders(rules: &Ruleset, game: &Game, owner: PlayerId, visitor: PlayerId) -> bool {
    has_open_borders_with_enforcement(rules, game, owner, visitor, false)
}

pub(crate) fn has_open_borders_for_unit_placement(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    visitor: PlayerId,
) -> bool {
    has_open_borders_with_enforcement(rules, game, owner, visitor, true)
}

fn has_open_borders_with_enforcement(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    visitor: PlayerId,
    enforce_by_landowner: bool,
) -> bool {
    if owner == visitor {
        return true;
    }
    if crate::systems::is_at_war(game, owner, visitor) {
        return false;
    }
    if crate::congress::emergency_peace_locked(game, owner, visitor) {
        return true;
    }
    if game.players.get(owner).is_some_and(|p| {
        (enforce_by_landowner || p.kind == PlayerKind::Major) && !p.civics.contains("early_empire")
    }) {
        return true;
    }
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
        && (!enforce_by_landowner
            && game
                .players
                .get(visitor)
                .is_some_and(|p| !p.civics.contains("early_empire"))
            || crate::ordinary_content::active_policy_effects(rules, game, visitor)
                .any(|effect| effect == &crate::ordinary_content::PolicyEffect::OpenCityStates)
            || suzerain(game, owner) == Some(visitor)
            || crate::civilization::complete::city_state_open_borders(game, visitor))
    {
        return true;
    }
    has_actual_open_borders(game, owner, visitor)
}

pub(crate) fn has_permanent_alliance(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    stock_deals(game)
        && a != b
        && game
            .players
            .get(a)
            .zip(game.players.get(b))
            .is_some_and(|(a, b)| a.team.is_some() && a.team == b.team)
}

/// A directional Open Borders grant or the corresponding access from an Alliance.
pub(crate) fn has_actual_open_borders(game: &Game, owner: PlayerId, visitor: PlayerId) -> bool {
    has_permanent_alliance(game, owner, visitor)
        || game
            .diplomacy
            .relation(owner, visitor)
            .is_some_and(|r| r.alliance)
        || has_explicit_open_borders(game, owner, visitor)
}

pub(crate) fn has_explicit_open_borders(game: &Game, owner: PlayerId, visitor: PlayerId) -> bool {
    let stock = stock_deals(game);
    if stock && is_at_war(game, owner, visitor) {
        return false;
    }
    game.systems.diplomacy.treaties.iter().any(|treaty| {
        treaty.from == owner
            && treaty.to == visitor
            && treaty.terms.open_borders
            && if stock && let Some(terms) = stock_deal_terms(game, treaty) {
                terms.open_borders_registered == Some(true)
            } else {
                treaty.until > game.turn
            }
    })
}
pub(super) struct AcceptedOffer {
    offer: Offer,
    gold_costs: [i32; 2],
    strategic_transfers: [Vec<StrategicTransfer>; 2],
    declaration_exemptions: BTreeMap<(PlayerId, PlayerId), bool>,
    new_alliance: bool,
    until: u32,
}

pub(super) fn prepare_acceptance(
    rules: &Ruleset,
    game: &Game,
    offer: &Offer,
) -> Result<AcceptedOffer, String> {
    if !offer.has_valid_stored_duration(game) {
        return Err("invalid diplomatic offer duration".into());
    }
    let OfferAssessment {
        gold_costs,
        strategic_transfers,
    } = assess_offer(
        rules,
        game,
        offer.proposer,
        offer.target,
        (&offer.give, &offer.receive),
        false,
    )?;
    let gold_costs =
        gold_costs.map(|cost| i32::try_from(cost).expect("affordable immediate Gold cost"));
    // Accepted joint-war terms are one transaction: assess against the common
    // pre-transaction war/alliance state, not whichever partner executes first.
    let mut declaration_exemptions = BTreeMap::new();
    for (from, terms) in [
        (offer.proposer, &offer.give),
        (offer.target, &offer.receive),
    ] {
        for &target in &terms.joint_wars {
            declaration_exemptions.insert(
                (from, target),
                crate::civilization::enkidu::declaration_exempt(rules, game, from, target),
            );
        }
    }
    let new_alliance = (offer.give.alliance.is_some() || offer.receive.alliance.is_some())
        && game
            .diplomacy
            .relation(offer.proposer, offer.target)
            .is_none_or(|r| !r.alliance);
    Ok(AcceptedOffer {
        offer: offer.clone(),
        gold_costs,
        strategic_transfers,
        declaration_exemptions,
        new_alliance,
        until: game.turn.saturating_add(offer.duration),
    })
}

fn stock_team_peace_pairs(game: &Game, [from, to]: [PlayerId; 2]) -> Vec<(PlayerId, PlayerId)> {
    let major_team = |id| {
        game.players
            .get(id)
            .filter(|player| player.kind == PlayerKind::Major)
            .and_then(|player| player.team)
    };
    let (Some(from_team), Some(to_team)) = (major_team(from), major_team(to)) else {
        return Vec::new();
    };
    let members = |team| {
        game.players.iter().filter_map(move |(id, player)| {
            (player.alive && player.team == Some(team)).then_some(id)
        })
    };
    members(from_team)
        .flat_map(|source| {
            members(to_team)
                .filter(move |&target| source != target)
                .map(move |target| (source, target))
        })
        .collect()
}

fn settle_stock_peace_pair(
    rules: &Ruleset,
    game: &mut Game,
    from: PlayerId,
    to: PlayerId,
    events: &mut Vec<String>,
) {
    use super::border_expulsion::{AccessLoss, StockBorderCause, relocate};

    let peace_until = game.turn.saturating_add(stock_peace_wait(game));
    let relation = game.diplomacy.relation_mut(from, to);
    relation.at_war = false;
    relation.peace_until = peace_until;
    crate::npc::city_state_assault::cancel_at_peace(game, from, to);
    for (visitor, territory_owner) in [(from, to), (to, from)] {
        relocate(
            rules,
            game,
            AccessLoss::StockDirectionalBorder {
                territory_owner,
                visitor,
                cause: StockBorderCause::PeaceTreaty,
            },
            events,
        );
    }
    settle_stock_peace_occupations(game, from, to);
    reduce_war_weariness(game, from, to, 2000);
    reduce_war_weariness(game, to, from, 2000);
    for (from, to) in [(from, to), (to, from)] {
        record_gossip(game, from, GossipKind::Peace { target: to }, 0);
    }
}

pub(super) fn accept_offer(
    rules: &Ruleset,
    game: &mut Game,
    agreement: u32,
    plan: AcceptedOffer,
) -> Vec<String> {
    let AcceptedOffer {
        offer,
        gold_costs,
        strategic_transfers,
        declaration_exemptions,
        new_alliance,
        until,
    } = plan;
    let partners = [offer.proposer, offer.target];
    if let Some(&target) = offer.give.joint_wars.last() {
        game.systems
            .diplomacy
            .joint_war_targets
            .insert(Diplomacy::key(offer.proposer, offer.target), target);
    }
    let transferred_plots = offer
        .give
        .cities
        .iter()
        .chain(&offer.receive.cities)
        .flat_map(|&city| &game.cities.get(city).unwrap().territory)
        .copied()
        .collect::<BTreeSet<_>>();
    let stock = stock_deals(game);
    let concludes_peace = offer.give.peace;
    let peace_until = game.turn.saturating_add(10);
    let city_state_peace = concludes_peace && stock && is_living_city_state(game, offer.target);
    let authored_peace = concludes_peace && !stock;
    let mut events = Vec::new();
    // The stock Peace Treaty item runs before the other terms of the deal.
    if city_state_peace {
        CityStatePeacePlan {
            actor: offer.proposer,
            city_state: offer.target,
        }
        .settle(rules, game, &mut events);
    } else if stock && concludes_peace {
        let mut pairs = stock_team_peace_pairs(game, partners);
        if pairs.is_empty() {
            pairs.push((offer.proposer, offer.target));
        }
        for (from, to) in pairs {
            if is_living_city_state(game, to)
                && suzerain(game, to).is_some_and(|suzerain| is_at_war(game, from, suzerain))
            {
                continue;
            }
            settle_stock_peace_pair(rules, game, from, to, &mut events);
        }
    } else if authored_peace {
        settle_occupations(game, &offer);
    }
    let alliance_until = if stock && offer.give.alliance.is_some() {
        game.systems.diplomacy.stock_alliance_declarations.insert(
            Diplomacy::key(offer.proposer, offer.target),
            super::alliances::StockAllianceDeclaration {
                turn: game.turn,
                agreement,
                renewal: None,
            },
        );
        super::alliances::stock_alliance_until(game, game.turn)
    } else {
        until
    };
    let keep_deal = !stock
        || offer.give.has_non_trade_timed_terms()
        || offer.receive.has_non_trade_timed_terms();
    let registration = OngoingDealTerms::new(game.turn, &offer, stock);
    if let Some(terms) = registration {
        game.systems
            .diplomacy
            .gold_installments
            .insert(agreement, terms);
    }
    let mut declared_wars = BTreeSet::new();
    for (((from, to, terms), gold_cost), transfers) in [
        (offer.proposer, offer.target, offer.give),
        (offer.target, offer.proposer, offer.receive),
    ]
    .into_iter()
    .zip(gold_costs)
    .zip(strategic_transfers)
    {
        debug_assert_eq!(terms.resources.len(), transfers.len());
        let p = game.players.get_mut(from).unwrap();
        p.gold.spend_cents(gold_cost);
        p.diplomatic_favor -= terms.diplomatic_favor;
        for ((name, &amount), transfer) in terms.resources.iter().zip(&transfers) {
            p.resources.deduct_resolved(transfer.debit(name), amount);
        }
        crate::congress::add_favor(game, to, terms.diplomatic_favor);
        let p = game.players.get_mut(to).unwrap();
        p.gold.add_cents(i64::from(terms.gold));
        for ((name, &amount), transfer) in terms.resources.iter().zip(&transfers) {
            let balance = p.resources.entry_resolved(transfer.credit(name));
            *balance = balance.saturating_add(amount);
        }
        if authored_peace {
            record_gossip(game, from, GossipKind::Peace { target: to }, 0);
            reduce_war_weariness(game, from, to, 2000);
        }
        declared_wars.extend(apply_extended_terms(
            rules,
            &declaration_exemptions,
            game,
            from,
            to,
            &terms,
            alliance_until,
        ));
        let r = game.diplomacy.relation_mut(from, to);
        if authored_peace {
            r.at_war = false;
            r.peace_until = peace_until;
        }
        if terms.friendship {
            r.friendship = true;
        }
        if terms.alliance.is_some() {
            r.alliance = true;
        }
        let resources_changed = !terms.luxuries.is_empty() || !terms.resources.is_empty();
        if keep_deal || registration.is_some() {
            game.systems.diplomacy.treaties.push(Treaty {
                agreement,
                from,
                to,
                terms,
                until,
            });
        }
        if resources_changed {
            crate::resources::note_resource_owner_change(game, from);
            crate::resources::note_resource_owner_change(game, to);
        }
    }
    if new_alliance {
        if stock {
            crate::espionage::stock_alliance_type_changed(rules, game, partners[0], partners[1]);
        }
        for partner in partners {
            crate::research_boosts::record(
                game,
                partner,
                crate::research_boosts::Event::Occurred(
                    crate::research_boosts::Historical::AllianceFormed,
                ),
            );
        }
    }
    // Authored rules can lose border permissions with the domestic source.
    if !stock && !transferred_plots.is_empty() {
        events.extend(reconcile_luxury_leases(rules, game));
    }
    if stock {
        settle_stock_deals(rules, game, None, &mut events);
    }
    let mut ended_wars = super::finish_action(rules, game, &mut events);
    // Place both partners' units against the completed deal. A unit cannot
    // land inside a different border it must also leave under this offer.
    super::border_expulsion::relocate(
        rules,
        game,
        super::border_expulsion::AccessLoss::DeclaredWars(&declared_wars),
        &mut events,
    );
    super::border_expulsion::relocate(
        rules,
        game,
        super::border_expulsion::AccessLoss::CityTransfer(&transferred_plots),
        &mut events,
    );
    if concludes_peace {
        let [a, b] = partners;
        // The treaty also grants relief for each City-State that follows its
        // suzerain into peace. An alignment change outside the deal does not.
        for &(major, city_state) in &ended_wars {
            if !city_state_peace
                && partners.contains(&major)
                && is_living_city_state(game, city_state)
                && suzerain(game, city_state)
                    .is_some_and(|suzerain| suzerain != major && partners.contains(&suzerain))
                && !is_at_war(game, major, city_state)
            {
                reduce_war_weariness(game, major, city_state, 2000);
                reduce_war_weariness(game, city_state, major, 2000);
            }
        }
        if authored_peace {
            ended_wars.extend([(a, b), (b, a)]);
        }
        // Alignment can restart a war, and access can survive in either direction.
        super::border_expulsion::relocate(
            rules,
            game,
            super::border_expulsion::AccessLoss::EndedWars(&ended_wars),
            &mut events,
        );
    }
    events
}

fn stock_war_teams(game: &Game, actor: PlayerId, target: PlayerId) -> Option<(u32, u32)> {
    Some((
        game.players.get(actor)?.team?,
        game.players.get(target)?.team?,
    ))
}

fn stock_team_war_members(game: &Game, team: u32) -> impl Iterator<Item = PlayerId> {
    // The player store retains allocation order across saves.
    game.players
        .iter()
        .filter_map(move |(id, player)| (player.alive && player.team == Some(team)).then_some(id))
}

fn stock_team_war_pairs(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
) -> Option<Vec<(PlayerId, PlayerId)>> {
    let (source_team, target_team) = stock_war_teams(game, actor, target)?;
    if source_team == target_team {
        return None;
    }
    let targets: Vec<_> = stock_team_war_members(game, target_team).collect();
    Some(
        stock_team_war_members(game, source_team)
            .flat_map(|source| targets.iter().map(move |&target| (source, target)))
            .collect(),
    )
}

pub(crate) fn stock_team_war_has_relationship(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
) -> bool {
    if !stock_deals(game) {
        return false;
    }
    let Some((source_team, target_team)) = stock_war_teams(game, actor, target) else {
        return false;
    };
    source_team != target_team
        && stock_team_war_members(game, source_team).any(|actor| {
            stock_team_war_members(game, target_team).any(|target| {
                alliance(game, actor, target).is_some()
                    || game
                        .diplomacy
                        .relation(actor, target)
                        .is_some_and(|relation| relation.friendship || relation.alliance)
            })
        })
}

pub(crate) struct WarDeclarationPlan {
    actor: PlayerId,
    target: PlayerId,
    casus_belli: CasusBelli,
    enkidu_exempt: bool,
}

impl WarDeclarationPlan {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        target: PlayerId,
        casus_belli: CasusBelli,
    ) -> Result<Self, String> {
        require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, false)?;
        if crate::congress::emergency_peace_locked(game, actor, target)
            || !contact(game, actor, target)
            || crate::systems::is_at_war(game, actor, target)
            || game
                .diplomacy
                .relation(actor, target)
                .is_some_and(|r| r.friendship || r.alliance || r.peace_until > game.turn)
            || game.players.get(target).is_some_and(|p| {
                p.kind == PlayerKind::CityState && suzerain(game, target) == Some(actor)
            })
        {
            return Err("war declaration blocked by contact or treaty".into());
        }
        if has_permanent_alliance(game, actor, target) {
            return Err("cannot declare war on a teammate".into());
        }
        if stock_team_war_has_relationship(game, actor, target) {
            return Err("a Declared Friendship or Alliance blocks this war".into());
        }
        crate::civilization::complete::war_allowed(game, actor, target, casus_belli)?;
        validate_casus_belli(game, actor, target, casus_belli)?;
        Ok(Self {
            actor,
            target,
            casus_belli,
            enkidu_exempt: crate::civilization::enkidu::declaration_exempt(
                rules, game, actor, target,
            ),
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        use super::border_expulsion::{AccessLoss, relocate};

        let mut events = Vec::new();
        if rules.id == crate::content::STOCK_RULESET_ID
            && let Some(pairs) = stock_team_war_pairs(game, self.actor, self.target)
        {
            for (actor, target) in pairs {
                let enkidu_exempt =
                    crate::civilization::enkidu::declaration_exempt(rules, game, actor, target);
                start_war(
                    game,
                    actor,
                    target,
                    WarDeclaration::Offensive {
                        casus_belli: self.casus_belli,
                        kind: WarKind::CasusBelli,
                        enkidu_exempt,
                    },
                    Some((rules, &mut events)),
                );
            }
            super::finish_action(rules, game, &mut events);
            return events;
        }
        let declared_wars = start_offensive_war(
            game,
            self.actor,
            self.target,
            self.casus_belli,
            WarKind::CasusBelli,
            self.enkidu_exempt,
        )
        .into_iter()
        .collect();
        super::finish_action(rules, game, &mut events);
        if rules.id == crate::content::STOCK_RULESET_ID {
            relocate_stock_war_pair(rules, game, self.actor, self.target, &mut events);
        } else {
            relocate(
                rules,
                game,
                AccessLoss::DeclaredWars(&declared_wars),
                &mut events,
            );
        }
        events
    }
}

fn relocate_stock_war_pair(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
    events: &mut Vec<String>,
) {
    use super::border_expulsion::{AccessLoss, StockBorderCause, relocate};

    for (territory_owner, visitor) in [(target, actor), (actor, target)] {
        relocate(
            rules,
            game,
            AccessLoss::StockDirectionalBorder {
                territory_owner,
                visitor,
                cause: StockBorderCause::WarDeclaration,
            },
            events,
        );
    }
}

/// Return the territorial owner and visitor for a newly hostile major border.
fn start_offensive_war(
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
    casus_belli: CasusBelli,
    kind: WarKind,
    enkidu_exempt: bool,
) -> Option<(PlayerId, PlayerId)> {
    let expels_units = game
        .players
        .get(actor)
        .is_some_and(|player| player.kind == PlayerKind::Major)
        && game.players.get(target).is_some_and(|player| {
            player.kind == PlayerKind::Major && player.civics.contains("early_empire")
        });
    start_war(
        game,
        actor,
        target,
        WarDeclaration::Offensive {
            casus_belli,
            kind,
            enkidu_exempt,
        },
        None,
    );
    expels_units.then_some((target, actor))
}

#[derive(Clone, Copy)]
enum WarDeclaration<'a> {
    Offensive {
        casus_belli: CasusBelli,
        kind: WarKind,
        enkidu_exempt: bool,
    },
    Nuclear {
        direct_victims: &'a BTreeSet<PlayerId>,
    },
    Obligation(WarKind),
}

fn begin_war(game: &mut Game, actor: PlayerId, target: PlayerId, declaration: WarDeclaration<'_>) {
    if !crate::systems::is_at_war(game, actor, target) {
        start_war(game, actor, target, declaration, None);
    }
}

fn start_war(
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
    declaration: WarDeclaration<'_>,
    mut stock_team_pair: Option<(&Ruleset, &mut Vec<String>)>,
) {
    let offensive = !matches!(declaration, WarDeclaration::Obligation(_));
    let (casus_belli, kind) = match declaration {
        WarDeclaration::Offensive {
            casus_belli, kind, ..
        } => (casus_belli, kind),
        // Retain the Casus Belli used by historical records and conquest penalties.
        WarDeclaration::Nuclear { .. } => (CasusBelli::Formal, WarKind::Nuclear),
        WarDeclaration::Obligation(kind) => (CasusBelli::Formal, kind),
    };
    let defenders: Vec<_> = if offensive {
        game.systems
            .diplomacy
            .alliances
            .values()
            .filter(|a| a.until > game.turn)
            .filter_map(|a| a.partner(target))
            .filter(|&p| {
                p != actor
                    && !crate::systems::is_at_war(game, actor, p)
                    && game
                        .diplomacy
                        .relation(actor, p)
                        .is_none_or(|r| !r.friendship && !r.alliance)
            })
            .filter(|&p| match declaration {
                WarDeclaration::Nuclear { direct_victims } => {
                    !direct_victims.contains(&p)
                        && game.players.get(p).is_some_and(|player| player.alive)
                        && !nuclear_war_protected(game, actor, p)
                }
                _ => true,
            })
            .collect()
    } else {
        vec![]
    };
    let previous_alliance_level = game
        .systems
        .diplomacy
        .alliances
        .get(&Diplomacy::key(actor, target))
        .map_or(0, |a| u32::from(a.level_at(game)));
    let stock_team_war = stock_team_pair.is_some();
    if !stock_team_war {
        suspend_war_quests(game, actor, target);
    }
    let actor_met_target = game.players.get_mut(actor).unwrap().met.insert(target);
    let target_met_actor = game.players.get_mut(target).unwrap().met.insert(actor);
    let first_contact = actor_met_target || target_met_actor;
    for (observer, subject, contact_added) in [
        (actor, target, actor_met_target),
        (target, actor, target_met_actor),
    ] {
        if contact_added {
            if let Some((rules, _)) = &stock_team_pair {
                super::on_players_met(rules, game, observer, subject);
            } else {
                super::record_contact(game, observer, subject);
            }
            crate::research_boosts::mark(game, observer, crate::research_boosts::Source::Contacts);
        }
        // Meeting sets both contact flags before notifying either participant.
        // Each listener can enter the full declaration while this pair is pending.
        if first_contact && let Some((rules, events)) = &mut stock_team_pair {
            follow_stock_war_on_meeting(rules, game, observer, subject, events);
        }
    }
    if first_contact
        && [actor, target].iter().all(|&id| {
            game.players
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
    {
        crate::culture::settle_authored_dominance(game);
    }
    if !stock_team_war {
        sever_treaties(game, actor, target);
    }
    let turn = game.turn;
    let r = game.diplomacy.relation_mut(actor, target);
    r.at_war = true;
    game.systems.diplomacy.wars.insert(
        Diplomacy::key(actor, target),
        War {
            aggressor: actor,
            started: turn,
            casus_belli,
            kind,
        },
    );
    if let Some((rules, events)) = &mut stock_team_pair {
        relocate_stock_war_pair(rules, game, actor, target, events);
        suspend_war_quests(game, actor, target);
        sever_treaties(game, actor, target);
    }
    if let WarDeclaration::Offensive { enkidu_exempt, .. } = declaration {
        let penalties =
            crate::civilization::complete::effective_war_penalties(game, actor, casus_belli);
        add_grievances(
            game,
            target,
            actor,
            if enkidu_exempt {
                0
            } else {
                war_declaration_grievances(penalties)
            },
            "war declaration",
        );
    }
    let target_is_city_state = game
        .players
        .get(target)
        .is_some_and(|p| p.kind == PlayerKind::CityState);
    if matches!(
        declaration,
        WarDeclaration::Offensive {
            enkidu_exempt: false,
            ..
        }
    ) && target_is_city_state
    {
        let suz = suzerain(game, target);
        let friends: Vec<_> = game
            .players
            .iter()
            .filter(|(id, p)| {
                *id != actor
                    && p.kind == PlayerKind::Major
                    && p.envoys.get(&target).copied().unwrap_or(0) > 0
            })
            .map(|(id, _)| id)
            .collect();
        for observer in friends {
            add_grievances(
                game,
                observer,
                actor,
                if suz == Some(observer) { 100 } else { 50 },
                "war against tributary city-state",
            );
        }
    }
    // Attribute grievances before forfeiture can break a tie for suzerainty.
    if offensive && target_is_city_state {
        let attacker = game.players.get_mut(actor).unwrap();
        if attacker.kind == PlayerKind::Major {
            clear_city_state_envoys(&mut game.systems.diplomacy, actor, attacker, target);
        }
    }
    if stock_team_war {
        clear_war_assignments(game, actor, target);
    }
    if matches!(declaration, WarDeclaration::Offensive { .. }) {
        crate::congress::war_declared(game, target, actor, previous_alliance_level);
    }
    if let Some((rules, events)) = stock_team_pair {
        follow_stock_team_war(rules, game, actor, target, events);
    }
    record_gossip(game, actor, GossipKind::WarDeclared { target }, 0);
    crate::npc::city_state_assault_war_score::on_war_declared(game, actor, target);
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::WarDeclared { actor, target },
    );
    if !matches!(declaration, WarDeclaration::Nuclear { .. }) {
        crate::civilization::complete::casus_declared(game, actor, casus_belli);
    }
    crate::research_boosts::record(
        game,
        target,
        crate::research_boosts::Event::Occurred(
            crate::research_boosts::Historical::DeclarationOfWarReceived,
        ),
    );
    // Nationalism refers to a chosen Casus Belli, using its identity before any discounts.
    if matches!(declaration, WarDeclaration::Offensive { .. })
        && !matches!(casus_belli, CasusBelli::Surprise | CasusBelli::Formal)
    {
        crate::research_boosts::record(
            game,
            actor,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::WarDeclaredWithCasusBelli,
            ),
        );
    }
    if !stock_team_war {
        clear_war_assignments(game, actor, target);
    }
    for ally in defenders {
        begin_war(
            game,
            ally,
            actor,
            WarDeclaration::Obligation(WarKind::DefensivePact),
        );
    }
}

fn follow_stock_war_on_meeting(
    rules: &Ruleset,
    game: &mut Game,
    observer: PlayerId,
    subject: PlayerId,
    events: &mut Vec<String>,
) {
    let living_kind = |id| game.players.get(id).filter(|p| p.alive).map(|p| p.kind);
    let (city_state, major) = match (living_kind(observer), living_kind(subject)) {
        (Some(PlayerKind::CityState), Some(PlayerKind::Major)) => (observer, subject),
        (Some(PlayerKind::Major), Some(PlayerKind::CityState)) => (subject, observer),
        _ => return,
    };
    if let Some(suzerain) = suzerain(game, city_state)
        && is_at_war(game, major, suzerain)
    {
        declare_stock_suzerain_war(rules, game, city_state, major, suzerain, events);
    }
}

fn follow_stock_team_war(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
    events: &mut Vec<String>,
) {
    // Only a major can be a Suzerain, so a war between City-States ends the chain.
    if [actor, target].into_iter().all(|id| {
        game.players
            .get(id)
            .is_none_or(|player| player.kind != PlayerKind::Major)
    }) {
        return;
    }
    let city_states: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, player)| {
            (player.alive && player.kind == PlayerKind::CityState).then_some(id)
        })
        .collect();
    for city_state in city_states {
        let (suzerain, enemy) = match suzerain(game, city_state) {
            Some(suzerain) if suzerain == actor => (actor, target),
            Some(suzerain) if suzerain == target => (target, actor),
            _ => continue,
        };
        declare_stock_suzerain_war(rules, game, city_state, enemy, suzerain, events);
    }
}

fn declare_stock_suzerain_war(
    rules: &Ruleset,
    game: &mut Game,
    city_state: PlayerId,
    enemy: PlayerId,
    suzerain: PlayerId,
    events: &mut Vec<String>,
) {
    // Stock assigns individual City-State teams. Snapshots with shared City-State
    // teams use the aggregate alignment at action completion.
    if city_state == enemy
        || game
            .players
            .get(city_state)
            .and_then(|player| player.team)
            .is_some_and(|team| stock_team_war_members(game, team).any(|id| id != city_state))
    {
        return;
    }
    // Suzerain War repeats existing relations and includes the enemy's teammates
    // before the Suzerain reaches them in its own declaration.
    let pairs =
        stock_team_war_pairs(game, city_state, enemy).unwrap_or_else(|| vec![(city_state, enemy)]);
    for (issuer, target) in pairs {
        start_war(
            game,
            issuer,
            target,
            WarDeclaration::Obligation(WarKind::Suzerain),
            Some((rules, events)),
        );
        game.systems
            .diplomacy
            .aligned_wars
            .insert(Diplomacy::key(issuer, target), suzerain);
    }
}

fn clear_war_assignments(game: &mut Game, actor: PlayerId, target: PlayerId) {
    let routes: Vec<_> = game
        .trade_routes
        .iter()
        .filter(|(_, r)| {
            (r.owner == actor
                && game
                    .cities
                    .get(r.destination)
                    .is_some_and(|c| c.owner == target))
                || (r.owner == target
                    && game
                        .cities
                        .get(r.destination)
                        .is_some_and(|c| c.owner == actor))
        })
        .map(|(id, _)| id)
        .collect();
    for id in routes {
        crate::trade::cancel(game, id);
    }
    // Amani is expelled from a hostile city-state immediately.
    for from in [actor, target] {
        let other = if from == actor { target } else { actor };
        let assigned: Vec<_> = game
            .players
            .get(from)
            .unwrap()
            .governors
            .iter()
            .filter(|g| {
                g.city
                    .and_then(|id| game.cities.get(id))
                    .is_some_and(|c| c.owner == other)
            })
            .filter_map(|g| g.kind.known())
            .filter(|kind| matches!(kind, GovernorKind::Amani | GovernorKind::Ibrahim))
            .collect();
        for kind in assigned {
            recall_governor(game, from, kind);
        }
    }
}

pub(crate) fn nuclear_war_protected(game: &Game, actor: PlayerId, target: PlayerId) -> bool {
    crate::congress::emergency_peace_locked(game, actor, target)
        || game
            .diplomacy
            .relation(actor, target)
            .is_some_and(|r| r.friendship || r.alliance || r.peace_until > game.turn)
}

/// The checked launch has already cleared all direct diplomatic protections.
pub(crate) fn enact_nuclear_wars(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    victims: &BTreeSet<PlayerId>,
    grievance: i32,
) {
    let diplomatic = |game: &Game, id| {
        game.players
            .get(id)
            .is_some_and(|p| p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
    };
    if !diplomatic(game, actor) {
        return;
    }
    let mut declared = false;
    for &target in victims {
        if target == actor || !diplomatic(game, target) {
            continue;
        }
        add_grievances(game, target, actor, grievance, "nuclear launch");
        if !crate::systems::is_at_war(game, actor, target) {
            begin_war(
                game,
                actor,
                target,
                WarDeclaration::Nuclear {
                    direct_victims: victims,
                },
            );
            declared = true;
        }
    }
    if declared {
        if stock_deals(game) {
            super::settle_stock_suzerainty_change(rules, game, &BTreeSet::new(), &mut Vec::new());
        } else {
            align_city_state_wars(game);
            advance_levies(rules, game);
        }
    }
}

fn sever_treaties(game: &mut Game, a: PlayerId, b: PlayerId) {
    let key = Diplomacy::key(a, b);
    let stock = stock_deals(game);
    let stock_registrations: BTreeMap<_, _> = if stock {
        game.systems
            .diplomacy
            .treaties
            .iter()
            .filter(|treaty| Diplomacy::key(treaty.from, treaty.to) == key)
            .filter_map(|treaty| Some((treaty.agreement, stock_deal_terms(game, treaty)?)))
            .collect()
    } else {
        BTreeMap::new()
    };
    let state = &mut game.systems.diplomacy;
    let mut revoked_luxury = false;
    state.treaties.retain_mut(|treaty| {
        if Diplomacy::key(treaty.from, treaty.to) != key {
            return true;
        }
        if let Some(mut terms) = stock_registrations.get(&treaty.agreement).copied()
            && terms.has_registered_items()
        {
            terms.non_trade_severed.get_or_insert(game.turn);
            treaty.until = treaty.until.min(game.turn);
            state.gold_installments.insert(treaty.agreement, terms);
            return true;
        }
        revoked_luxury |= !stock && !treaty.terms.luxuries.is_empty();
        state.gold_installments.remove(&treaty.agreement);
        false
    });
    if revoked_luxury {
        crate::resources::note_resource_owner_change(game, a);
        crate::resources::note_resource_owner_change(game, b);
    }
    game.systems.diplomacy.missions.remove(&directed_key(a, b));
    game.systems.diplomacy.missions.remove(&directed_key(b, a));
    if let Some(alliance) = game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(a, b))
    {
        alliance.until = game.turn;
    }
    for o in &mut game.systems.diplomacy.offers {
        if !o.resolved && Diplomacy::key(o.proposer, o.target) == Diplomacy::key(a, b) {
            o.resolved = true;
            o.outcome = Some(OfferOutcome::Unavailable);
        }
    }
    let r = game.diplomacy.relation_mut(a, b);
    r.open_borders = false;
    r.friendship = false;
    r.alliance = false;
}

pub(super) fn end_stock_alliance_friendship(game: &mut Game, key: u64) {
    let ends = |t: &Treaty| {
        t.terms.friendship && Diplomacy::key(t.from, t.to) == key && t.until > game.turn
    };
    let registrations: BTreeMap<_, _> = game
        .systems
        .diplomacy
        .treaties
        .iter()
        .filter(|treaty| ends(treaty))
        .filter_map(|treaty| {
            let mut terms = stock_deal_terms(game, treaty)?;
            terms.non_trade_severed.get_or_insert(game.turn);
            Some((treaty.agreement, terms))
        })
        .collect();
    let state = &mut game.systems.diplomacy;
    for treaty in state.treaties.iter_mut().filter(|treaty| ends(treaty)) {
        treaty.until = game.turn;
    }
    state.gold_installments.extend(registrations);
}

pub(super) fn expire_relations(rules: &Ruleset, game: &mut Game) {
    game.systems
        .diplomacy
        .denouncements
        .retain(|_, d| d.is_active(game.turn));
    let stock = stock_deals(game);
    let state = &game.systems.diplomacy;
    let permanent_typed_alliances: BTreeMap<_, _> = state
        .alliances
        .iter()
        .filter(|(_, alliance)| has_permanent_alliance(game, alliance.a, alliance.b))
        .map(|(&key, alliance)| (key, alliance.active(game)))
        .collect();
    let mut expired_alliances = Vec::new();
    for (&key, relation) in &mut game.diplomacy.relations {
        let active = || {
            state.treaties.iter().filter(|t| {
                let until = if stock {
                    stock_treaty_until(state, t)
                } else {
                    t.until
                };
                until > game.turn
                    && Diplomacy::key(t.from, t.to) == key
                    && [t.from, t.to]
                        .into_iter()
                        .all(|party| game.players.get(party).is_some_and(|p| p.alive))
            })
        };
        let typed_alliance = permanent_typed_alliances
            .get(&key)
            .copied()
            .unwrap_or_else(|| active().any(|t| t.terms.alliance.is_some()));
        if stock
            && relation.alliance
            && !typed_alliance
            && let Some(alliance) = state.alliances.get(&key)
            && alliance.until <= game.turn
        {
            expired_alliances.push((alliance.a, alliance.b));
        }
        relation.alliance = typed_alliance;
        relation.friendship = (stock && relation.alliance) || active().any(|t| t.terms.friendship);
        // Grievances are recorded in the diplomacy system.
        relation.grievances = 0;
    }
    for (a, b) in expired_alliances {
        crate::espionage::stock_alliance_type_changed(rules, game, a, b);
    }
}

pub(crate) fn expire_agreements(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    let mut expired_access = BTreeSet::new();
    let stock = stock_deals(game);
    let treaties = std::mem::take(&mut game.systems.diplomacy.treaties);
    // Registered installments can outlast the other terms and still count
    // at the start of their expiration turn, before deal upkeep.
    let registered_agreements: BTreeSet<_> = treaties
        .iter()
        .filter(|t| {
            if stock {
                stock_deal_terms(game, t).is_some_and(OngoingDealTerms::has_registered_items)
            } else {
                t.terms.gold_per_turn > 0
                    && registered_gold_until(&game.systems.diplomacy, t)
                        .is_some_and(|until| until >= game.turn)
            }
        })
        .map(|t| t.agreement)
        .collect();
    for treaty in treaties {
        let living_parties = game.players.get(treaty.from).is_some_and(|p| p.alive)
            && game.players.get(treaty.to).is_some_and(|p| p.alive);
        let until = if stock {
            stock_treaty_until(&game.systems.diplomacy, &treaty)
        } else {
            treaty.until
        };
        let due_for_access_cleanup = until == game.turn
            || until < game.turn
                && !game
                    .systems
                    .diplomacy
                    .gold_installments
                    .contains_key(&treaty.agreement);
        if living_parties && due_for_access_cleanup {
            if !stock && treaty.terms.open_borders || treaty.terms.alliance.is_some() {
                expired_access.insert((treaty.from, treaty.to));
            }
            if treaty.terms.alliance.is_some() {
                expired_access.insert((treaty.to, treaty.from));
            }
        }
        if !stock
            && !treaty.terms.luxuries.is_empty()
            && (!living_parties || due_for_access_cleanup)
        {
            crate::resources::note_resource_owner_change(game, treaty.from);
            crate::resources::note_resource_owner_change(game, treaty.to);
        }
        let registered = registered_agreements.contains(&treaty.agreement);
        if living_parties && until > game.turn || registered && (stock || living_parties) {
            game.systems.diplomacy.treaties.push(treaty);
        } else {
            game.systems
                .diplomacy
                .gold_installments
                .remove(&treaty.agreement);
            events.push("Diplomatic agreement expired".into());
        }
    }
    super::border_expulsion::relocate(
        rules,
        game,
        super::border_expulsion::AccessLoss::ExpiredAgreements(&expired_access),
        &mut events,
    );
    events
}

pub(crate) fn finish_installments(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    events: &mut Vec<String>,
) {
    if stock_deals(game) {
        settle_stock_deals(rules, game, Some(actor), events);
        return;
    }
    let state = &mut game.systems.diplomacy;
    let mut expired = BTreeSet::new();
    state.gold_installments.retain(|&agreement, gold| {
        if gold.registered && gold.until() > game.turn {
            return true;
        }
        let offer = &state.offers[agreement as usize];
        let live_non_gold = gold.enacted.saturating_add(offer.duration) > game.turn
            && (offer.give.has_continuing_non_gold_terms()
                || offer.receive.has_continuing_non_gold_terms());
        // Owner upkeep removes a wholly expired deal. If other terms
        // remain, the first participant's upkeep removes its installments.
        if !live_non_gold {
            expired.insert(agreement);
            return false;
        }
        if offer.proposer == actor || offer.target == actor {
            gold.registered = false;
        }
        true
    });
    let mut luxury_owners = BTreeSet::new();
    state.treaties.retain(|t| {
        if !expired.contains(&t.agreement)
            && (t.until > game.turn || state.gold_installments.contains_key(&t.agreement))
        {
            return true;
        }
        if !t.terms.luxuries.is_empty() && t.until >= game.turn {
            luxury_owners.extend([t.from, t.to]);
        }
        events.push("Diplomatic agreement expired".into());
        false
    });
    for owner in luxury_owners {
        crate::resources::note_resource_owner_change(game, owner);
    }
}
/// An owner's post-tax visit may remove expired items from a mixed deal. Every
/// visit, and each successful enactment, also sweeps wholly expired deals.
fn settle_stock_deals(
    rules: &Ruleset,
    game: &mut Game,
    actor: Option<PlayerId>,
    events: &mut Vec<String>,
) {
    let state = &game.systems.diplomacy;
    let mut remove = BTreeSet::new();
    let mut unregister = BTreeMap::new();
    let mut expired_access = BTreeSet::new();
    let mut expiring_major_borders = Vec::new();
    let mut luxury_changes = BTreeSet::new();
    for treaty in &state.treaties {
        let Some(offer) = state.offers.get(treaty.agreement as usize) else {
            continue;
        };
        if treaty.from != offer.proposer {
            continue;
        }
        let living_parties = [treaty.from, treaty.to]
            .into_iter()
            .all(|party| game.players.get(party).is_some_and(|player| player.alive));
        let war = is_at_war(game, treaty.from, treaty.to);
        let other_terms_remain = stock_treaty_until(state, treaty) > game.turn
            && living_parties
            && !war
            && (offer.give.has_non_trade_timed_terms()
                || offer.receive.has_non_trade_timed_terms());
        let Some(mut terms) = stock_deal_terms(game, treaty) else {
            if !other_terms_remain {
                remove.insert(treaty.agreement);
            }
            continue;
        };
        let trade_expires = terms.has_registered_trade() && (game.turn >= terms.until() || war);
        let borders_expire = terms.open_borders_registered == Some(true)
            && (game.turn >= terms.open_borders_until(game) || war);
        let trade_remains = terms.has_registered_trade() && !trade_expires;
        let borders_remain = terms.open_borders_registered == Some(true) && !borders_expire;
        let fully_expired = !other_terms_remain && !trade_remains && !borders_remain;
        let participant = actor.is_some_and(|actor| actor == treaty.from || actor == treaty.to);
        if fully_expired || participant {
            if trade_expires && terms.luxuries_registered == Some(true) {
                luxury_changes.extend([treaty.from, treaty.to]);
            }
            if borders_expire && living_parties {
                let major_parties = [treaty.from, treaty.to].into_iter().all(|party| {
                    game.players
                        .get(party)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
                });
                if major_parties {
                    if !war {
                        expiring_major_borders.push((participant, treaty.agreement, terms));
                    }
                } else {
                    if offer.give.open_borders {
                        expired_access.insert((treaty.from, treaty.to));
                    }
                    if offer.receive.open_borders {
                        expired_access.insert((treaty.to, treaty.from));
                    }
                }
            }
            if fully_expired {
                remove.insert(treaty.agreement);
            } else if trade_expires || borders_expire {
                if trade_expires {
                    terms.registered = false;
                    terms.luxuries_registered = Some(false);
                }
                if borders_expire {
                    terms.open_borders_registered = Some(false);
                }
                unregister.insert(treaty.agreement, terms);
            }
        }
    }
    // Owner Deal Manager upkeep precedes the global sweep. Both visit deals
    // in enactment order and remove access before processing the next deal.
    expiring_major_borders.sort_by_key(|&(participant, _, _)| !participant);
    let mut expulsion_events = Vec::new();
    for (_, agreement, terms) in expiring_major_borders {
        expire_stock_major_open_borders(
            rules,
            game,
            agreement,
            terms,
            actor,
            &mut expulsion_events,
        );
    }
    let state = &mut game.systems.diplomacy;
    state
        .gold_installments
        .retain(|agreement, _| !remove.contains(agreement));
    state.gold_installments.extend(unregister);
    state.treaties.retain(|treaty| {
        if remove.contains(&treaty.agreement) {
            events.push("Diplomatic agreement expired".into());
            false
        } else {
            true
        }
    });
    events.extend(expulsion_events);
    super::border_expulsion::relocate(
        rules,
        game,
        super::border_expulsion::AccessLoss::ExpiredAgreements(&expired_access),
        events,
    );
    for owner in luxury_changes {
        crate::resources::note_resource_owner_change(game, owner);
    }
}

fn expire_stock_major_open_borders(
    rules: &Ruleset,
    game: &mut Game,
    agreement: u32,
    mut terms: OngoingDealTerms,
    actor: Option<PlayerId>,
    events: &mut Vec<String>,
) {
    use super::border_expulsion::{self, AccessLoss, StockBorderCause};

    let state = &mut game.systems.diplomacy;
    let offer = &state.offers[agreement as usize];
    let (proposer, target) = (offer.proposer, offer.target);
    let mut directions = [
        (offer.give.open_borders, proposer, target),
        (offer.receive.open_borders, target, proposer),
    ];
    if actor == Some(target) {
        directions.reverse();
    }
    terms.open_borders_registered = Some(false);
    state.gold_installments.insert(agreement, terms);
    for (granted, territory_owner, visitor) in directions {
        if granted && !has_actual_open_borders(game, territory_owner, visitor) {
            border_expulsion::relocate(
                rules,
                game,
                AccessLoss::StockDirectionalBorder {
                    territory_owner,
                    visitor,
                    cause: StockBorderCause::OpenBordersExpired,
                },
                events,
            );
        }
    }
}

pub(super) fn align_city_state_wars(game: &mut Game) -> BTreeSet<(PlayerId, PlayerId)> {
    let mut ended = clear_stale_city_state_wars(game);
    inherit_city_state_wars(game, &mut ended);
    ended
}

pub(super) fn clear_stale_city_state_wars(game: &mut Game) -> BTreeSet<(PlayerId, PlayerId)> {
    let stale: Vec<_> = game
        .systems
        .diplomacy
        .aligned_wars
        .iter()
        .filter(|(key, suz)| {
            let a = PlayerId((**key >> 32) as u32);
            let b = PlayerId(**key as u32);
            // Either City-State can be the issuer. A later Suzerain War can
            // rewrite the existing pair in the opposite direction.
            let followed_from_b = is_living_city_state(game, a)
                && is_living_city_state(game, b)
                && game
                    .systems
                    .diplomacy
                    .wars
                    .get(*key)
                    .is_some_and(|war| war.kind == WarKind::Suzerain && war.aggressor == b);
            let (cs, enemy) = if !followed_from_b
                && game
                    .players
                    .get(a)
                    .is_some_and(|player| player.kind == PlayerKind::CityState)
            {
                (a, b)
            } else {
                (b, a)
            };
            suzerain(game, cs) != Some(**suz) || !crate::systems::is_at_war(game, **suz, enemy)
        })
        .map(|(&key, _)| key)
        .collect();
    let mut ended = BTreeSet::new();
    for key in stale {
        end_aligned_war(game, key, &mut ended);
    }
    ended
}

pub(super) fn inherit_city_state_wars(game: &mut Game, ended: &mut BTreeSet<(PlayerId, PlayerId)>) {
    let states: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::CityState && p.alive)
        .map(|(id, _)| id)
        .collect();
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major && p.alive)
        .map(|(id, _)| id)
        .collect();
    for cs in states {
        if let Some(suz) = suzerain(game, cs) {
            historic_moment(
                game,
                suz,
                HistoricMoment::CityStateFirstSuzerain { city_state: cs },
            );
            for &major in &majors {
                if major == suz {
                    continue;
                }
                let war = crate::systems::is_at_war(game, suz, major);
                let old = crate::systems::is_at_war(game, cs, major);
                let key = Diplomacy::key(cs, major);
                if war && !old {
                    begin_war(
                        game,
                        cs,
                        major,
                        WarDeclaration::Obligation(WarKind::Suzerain),
                    );
                    game.systems.diplomacy.aligned_wars.insert(key, suz);
                } else if !war && old {
                    end_aligned_war(game, key, ended);
                }
            }
        }
    }
}

fn end_aligned_war(game: &mut Game, key: u64, ended: &mut BTreeSet<(PlayerId, PlayerId)>) {
    if game.systems.diplomacy.aligned_wars.remove(&key).is_some()
        && game
            .diplomacy
            .relations
            .get_mut(&key)
            .is_some_and(|relation| std::mem::take(&mut relation.at_war))
    {
        let a = PlayerId((key >> 32) as u32);
        let b = PlayerId(key as u32);
        if game.ruleset_id == crate::content::STOCK_RULESET_ID {
            crate::npc::city_state_assault::cancel_at_peace(game, a, b);
        }
        ended.extend([(a, b), (b, a)]);
    }
}
fn unique<T: Ord + Copy>(items: &[T]) -> bool {
    items
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        == items.len()
}
pub(super) fn owned_city_transferable(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    city: CityId,
) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.owner == owner
            && !game.systems.pending_captures.contains_key(&city)
            && c.hp >= 200
            && !crate::capital::is_protected(game, city)
            && game
                .players
                .get(owner)
                .is_none_or(|p| p.capital != Some(city))
            && crate::fortifications::city_remaining(rules, game, city)
                >= c.districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .flat_map(|d| d.buildings.unpillaged())
                    .filter_map(|k| rules.buildings.get(k))
                    .map(|b| b.defense)
                    .sum::<i32>()
    })
}

pub(super) fn city_cedable(game: &Game, from: PlayerId, to: PlayerId, city: CityId) -> bool {
    stock_deals(game)
        && [from, to].iter().all(|&id| {
            game.players
                .get(id)
                .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        })
        && game.cities.get(city).is_some_and(|state| {
            let original_major_capital = crate::capital::is_protected(game, city)
                && game
                    .players
                    .get(state.founder)
                    .is_some_and(|founder| founder.kind == PlayerKind::Major);
            state.owner == to
                && state.owner_before_occupation == Some(from)
                && (state.occupied || !original_major_capital)
        })
}

fn validate_extended_terms(
    rules: &Ruleset,
    game: &Game,
    from: PlayerId,
    to: PlayerId,
    t: &Terms,
    vacating: &std::collections::BTreeSet<u32>,
    defer_destination: bool,
) -> Result<(), String> {
    if t.joint_war_casus
        .keys()
        .any(|target| !t.joint_wars.contains(target))
    {
        return Err("joint casus references a missing joint-war commitment".into());
    }
    if t.delegation && t.embassy {
        return Err("choose delegation or embassy".into());
    }
    if t.delegation || t.embassy {
        validate_mission(game, from, to, t.embassy)?;
    }
    if !t.joint_wars.is_empty() && has_active_denouncement(game, from, to) {
        return Err("denounced partners cannot negotiate joint war".into());
    }
    if !unique(&t.cities) || !unique(&t.prisoners) || !unique(&t.joint_wars) {
        return Err("duplicate deal item".into());
    }
    for &city in &t.ceded_cities {
        if !city_cedable(game, from, to, city) {
            return Err("Cede City requires a matching former owner and current owner, and an original capital must still be occupied".into());
        }
    }
    for city in &t.cities {
        if !owned_city_transferable(rules, game, from, *city) {
            return Err("only owned non-capital cities may be transferred".into());
        }
        crate::captured_infrastructure::prepare(rules, game, *city, to)?;
    }
    let mut works = std::collections::BTreeSet::new();
    let mut slots = std::collections::BTreeSet::new();
    for transfer in &t.great_works {
        if game
            .systems
            .culture
            .destroyed_works
            .contains(&transfer.work)
        {
            return Err("Great Work was destroyed".into());
        }
        let work = game
            .systems
            .culture
            .works
            .get(transfer.work as usize)
            .ok_or("unknown Great Work")?;
        if !crate::culture::work_move_allowed(game, transfer.work)
            || !works.insert(transfer.work)
            || !slots.insert(transfer.destination.clone())
            || work.location.owner(game) != Some(from)
            || !defer_destination
                && !crate::culture::can_place_work(game, to, &transfer.destination, work.kind)
            || !defer_destination
                && game
                    .systems
                    .culture
                    .works
                    .iter()
                    .enumerate()
                    .any(|(id, w)| {
                        !vacating.contains(&(id as u32))
                            && !game.systems.culture.destroyed_works.contains(&(id as u32))
                            && w.location == transfer.destination
                    })
        {
            return Err("Great Work ownership, destination or duplicate invalid".into());
        }
    }
    for spy in &t.prisoners {
        if game.systems.espionage.spies.get(spy).is_none_or(|s| {
            s.owner != to || s.status != crate::espionage::MissionState::Captured { captor: from }
        }) {
            return Err("spy must be held by giver and owned by recipient".into());
        }
    }
    for &target in &t.joint_wars {
        if target == to {
            return Err("joint war requires a third party".into());
        }
        validate_joint_war_commitment(game, from, target, joint_casus(game, t, from, to, target))?;
    }
    Ok(())
}
/// Participant-owned eligibility for one directional joint-war commitment.
/// A proposal assesses its proposer only; the recipient is assessed at consent.
/// Casus justification is coupled across the partners and checked separately.
pub(super) fn validate_joint_war_commitment(
    game: &Game,
    participant: PlayerId,
    target: PlayerId,
    casus: CasusBelli,
) -> Result<(), String> {
    if target == participant
        || crate::congress::emergency_peace_locked(game, participant, target)
        || !game
            .players
            .get(participant)
            .is_some_and(|p| p.civics.contains("foreign_trade"))
    {
        return Err(
            "joint war requires Foreign Trade and a third party without an emergency peace lock"
                .into(),
        );
    }
    if !crate::systems::is_at_war(game, participant, target) {
        if !contact(game, participant, target)
            || game.players.get(target).is_some_and(|p| {
                p.kind == PlayerKind::CityState && suzerain(game, target) == Some(participant)
            })
            || game
                .diplomacy
                .relation(participant, target)
                .is_some_and(|r| r.friendship || r.alliance || r.peace_until > game.turn)
        {
            return Err("joint war blocked by contact or treaty".into());
        }
        crate::civilization::complete::war_allowed(game, participant, target, casus)?;
    }
    Ok(())
}
fn apply_extended_terms(
    rules: &Ruleset,
    declaration_exemptions: &BTreeMap<(PlayerId, PlayerId), bool>,
    game: &mut Game,
    from: PlayerId,
    to: PlayerId,
    t: &Terms,
    until: u32,
) -> Vec<(PlayerId, PlayerId)> {
    if t.embassy || t.delegation {
        if let Some(plot) = game
            .players
            .get(to)
            .and_then(|p| p.capital)
            .and_then(|id| game.cities.get(id))
            .map(|c| c.plot)
            && let Some(tile) = game.board.get(plot).cloned()
        {
            let p = game.players.get_mut(from).unwrap();
            p.discovered.insert(plot);
            p.known_plots.insert(plot, tile);
        }
        game.systems.diplomacy.missions.insert(
            directed_key(from, to),
            DiplomaticMission {
                from,
                to,
                embassy: t.embassy,
            },
        );
    }
    for &city in &t.cities {
        let penalties = if stock_deals(game) {
            stock_city_transfer_penalties(game, city)
        } else {
            Vec::new()
        };
        crate::engine::transfer_city(rules, game, city, to).expect("validated city transfer");
        game.cities.get_mut(city).unwrap().occupied = false;
        for (observer, raw) in penalties {
            if game.players.get(observer).unwrap().met.contains(&from) {
                refund_stock_city_grievance(game, observer, from, raw);
            }
        }
    }
    for &city in &t.ceded_cities {
        cede_stock_city(game, city);
    }
    for work in &t.great_works {
        game.systems.culture.works[work.work as usize].location = work.destination.clone().into();
        game.systems
            .culture
            .work_created_turn
            .insert(work.work, game.turn);
    }
    for spy in &t.prisoners {
        crate::espionage::release_prisoner(game, *spy);
    }
    let declared_wars = t
        .joint_wars
        .iter()
        .filter_map(|&target| {
            if crate::systems::is_at_war(game, from, target) {
                return None;
            }
            let casus = joint_casus(game, t, from, to, target);
            let kind = if t.joint_war_casus.contains_key(&target) {
                WarKind::CasusBelli
            } else {
                WarKind::Joint
            };
            let exempt = declaration_exemptions[&(from, target)];
            start_offensive_war(game, from, target, casus, kind, exempt)
        })
        .collect();
    if let Some(kind) = t.alliance {
        record_gossip(game, from, GossipKind::Alliance { target: to, kind }, 0);
        let stock = stock_deals(game);
        let a = game
            .systems
            .diplomacy
            .alliances
            .entry(Diplomacy::key(from, to))
            .or_insert(Alliance {
                a: from,
                b: to,
                kind,
                experience: 0,
                until,
                boost_elapsed: 0,
            });
        a.kind = kind;
        a.until = until;
        if stock {
            a.boost_elapsed = 0;
        }
    }
    declared_wars
}
/// Cancel both ongoing baskets when a promised domestic luxury source is lost.
/// Completed immediate payments are retained; unrelated agreements remain active.
pub fn reconcile_luxury_leases(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    if stock_deals(game) {
        return vec![];
    }
    let interrupted = crate::resources::interrupted_luxury_agreements(rules, game);
    if interrupted.is_empty() {
        return vec![];
    }
    let affected: std::collections::BTreeSet<_> = game
        .systems
        .diplomacy
        .treaties
        .iter()
        .filter(|t| interrupted.contains(&t.agreement))
        .map(|t| Diplomacy::key(t.from, t.to))
        .collect();
    let luxury_owners: BTreeSet<_> = game
        .systems
        .diplomacy
        .treaties
        .iter()
        .filter(|t| interrupted.contains(&t.agreement) && !t.terms.luxuries.is_empty())
        .flat_map(|t| [t.from, t.to])
        .collect();
    game.systems
        .diplomacy
        .treaties
        .retain(|t| !interrupted.contains(&t.agreement));
    game.systems
        .diplomacy
        .gold_installments
        .retain(|agreement, _| !interrupted.contains(agreement));
    for (&key, r) in &mut game.diplomacy.relations {
        if !affected.contains(&key) {
            continue;
        }
        let active: Vec<_> = game
            .systems
            .diplomacy
            .treaties
            .iter()
            .filter(|t| t.until > game.turn && Diplomacy::key(t.from, t.to) == key)
            .collect();
        r.friendship = active.iter().any(|t| t.terms.friendship);
        r.alliance = active.iter().any(|t| t.terms.alliance.is_some());
        if !r.alliance
            && let Some(alliance) = game.systems.diplomacy.alliances.get_mut(&key)
        {
            alliance.until = alliance.until.min(game.turn);
        }
    }
    for owner in luxury_owners {
        crate::resources::note_resource_owner_change(game, owner);
    }
    vec!["Diplomatic agreement cancelled: luxury source unavailable".into()]
}
pub fn war_declaration_grievances(casus: CasusBelli) -> i32 {
    match casus {
        CasusBelli::Surprise => 150,
        CasusBelli::Formal => 100,
        CasusBelli::HolyWar
        | CasusBelli::Colonial
        | CasusBelli::Retribution
        | CasusBelli::Ideological => 50,
        CasusBelli::TerritorialExpansion => 75,
        CasusBelli::GoldenAge => 25,
        CasusBelli::Liberation | CasusBelli::Reconquest | CasusBelli::Protectorate => 0,
    }
}
fn validate_casus_belli(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    casus: CasusBelli,
) -> Result<(), String> {
    if casus == CasusBelli::Surprise {
        return Ok(());
    }
    let denunciation = [(actor, target), (target, actor)]
        .iter()
        .any(|&(from, to)| {
            game.systems
                .diplomacy
                .denouncements
                .get(&directed_key(from, to))
                .is_some_and(|d| d.by == from && d.supports_casus(game.turn, casus))
        });
    let promise_justification = casus == CasusBelli::Formal
        && game.systems.diplomacy.promises.iter().any(|p| {
            p.by == target
                && p.to == actor
                && p.broken.is_some_and(|t| game.turn.saturating_sub(t) <= 30)
        });
    if !denunciation && !promise_justification {
        return Err("casus belli requires a diplomatic incident or a matured denouncement in either direction".into());
    }
    let p = game.players.get(actor).unwrap();
    let q = game.players.get(target).unwrap();
    let civic = crate::civilization::complete::early_casus(game, actor, casus).or(casus.civic());
    if civic.is_some_and(|c| !p.civics.contains(c)) {
        return Err("casus belli civic not researched".into());
    }
    let eligible = match casus {
        CasusBelli::Surprise | CasusBelli::Formal => true,
        CasusBelli::HolyWar => {
            p.religion.is_some()
                && q.religion.is_some()
                && p.religion != q.religion
                && game
                    .systems
                    .diplomacy
                    .conversions
                    .iter()
                    .any(|c| c.by == target && c.victim == actor)
        }
        CasusBelli::Reconquest if stock_deals(game) => has_stock_occupation(game, target, actor),
        CasusBelli::Reconquest => game.systems.diplomacy.conquests.iter().any(|c| {
            c.founder == actor
                && game
                    .cities
                    .get(c.city)
                    .is_some_and(|city| city.owner == target)
        }),
        CasusBelli::Liberation => game.systems.diplomacy.conquests.iter().any(|c| {
            game.cities
                .get(c.city)
                .is_some_and(|city| city.owner == target && c.victim != target)
                && game
                    .diplomacy
                    .relation(actor, c.victim)
                    .is_some_and(|r| r.friendship || r.alliance)
        }),
        CasusBelli::Protectorate => game.players.iter().any(|(cs, p)| {
            p.kind == PlayerKind::CityState
                && suzerain(game, cs) == Some(actor)
                && crate::systems::is_at_war(game, target, cs)
        }),
        CasusBelli::Colonial => (p.era as i32) - (q.era as i32) >= 2,
        CasusBelli::TerritorialExpansion => {
            let near = |a: PlayerId, b: PlayerId| {
                game.cities
                    .iter()
                    .filter(|(_, c)| {
                        c.owner == a
                            && game.cities.iter().any(|(_, d)| {
                                d.owner == b
                                    && game.board.distance(c.plot, d.plot).is_some_and(|n| n <= 10)
                            })
                    })
                    .count()
            };
            near(actor, target) >= 2 && near(target, actor) >= 2
        }
        CasusBelli::GoldenAge => crate::environment::golden_war_available(game, actor),
        CasusBelli::Retribution => game.systems.diplomacy.promises.iter().any(|p| {
            p.by == target
                && p.to == actor
                && p.broken.is_some_and(|t| game.turn.saturating_sub(t) <= 30)
        }),
        CasusBelli::Ideological => {
            ["democracy", "communism", "fascism"].contains(&p.government.as_str())
                && ["democracy", "communism", "fascism"].contains(&q.government.as_str())
                && p.government != q.government
        }
    };
    if eligible {
        Ok(())
    } else {
        Err("casus belli conditions unmet".into())
    }
}
/// Record the military capture after ownership changes and before visibility refresh.
pub fn record_city_capture(game: &mut Game, attacker: PlayerId, city: CityId, previous: PlayerId) {
    let Some(state) = game
        .cities
        .get(city)
        .filter(|state| state.owner == attacker)
    else {
        return;
    };
    let founder = state.founder;
    let Some(victim) = game.players.get(previous) else {
        return;
    };
    let city_state_observers: BTreeSet<_> =
        if victim.kind == PlayerKind::CityState && victim.cities.is_empty() {
            game.players
                .iter()
                .filter(|(id, player)| {
                    *id != attacker
                        && player.alive
                        && player.kind == PlayerKind::Major
                        && player.met.contains(&previous)
                })
                .map(|(id, _)| id)
                .collect()
        } else {
            BTreeSet::new()
        };
    game.systems.diplomacy.conquests.push(Conquest {
        city,
        conqueror: attacker,
        victim: previous,
        founder,
        turn: game.turn,
        city_state_observers,
        grievances_at_disposition: true,
    });
}

fn legacy_final_capture(
    game: &Game,
    attacker: PlayerId,
    city: CityId,
    captured_from: PlayerId,
) -> Option<&Conquest> {
    let defeated = game.players.get(captured_from).is_some_and(|player| {
        player.cities.is_empty() && matches!(player.kind, PlayerKind::Major | PlayerKind::CityState)
    });
    if !defeated {
        return None;
    }
    legacy_city_capture(game, attacker, city, captured_from)
        .filter(|conquest| conquest.turn == game.turn)
}

fn legacy_city_capture(
    game: &Game,
    attacker: PlayerId,
    city: CityId,
    captured_from: PlayerId,
) -> Option<&Conquest> {
    game.systems
        .diplomacy
        .conquests
        .iter()
        .rev()
        .find(|conquest| conquest.city == city)
        .filter(|conquest| {
            conquest.conqueror == attacker
                && conquest.victim == captured_from
                && !conquest.grievances_at_disposition
        })
}

pub(crate) fn owner_before_occupation(game: &Game, city: CityId, fallback: PlayerId) -> PlayerId {
    let state = game.cities.get(city).unwrap();
    state
        .owner_before_occupation
        .or_else(|| {
            // Older saves retain the former owner in the occupation record.
            game.systems
                .diplomacy
                .occupations
                .get(&city)
                .filter(|occupation| occupation.occupier == state.owner)
                .map(|occupation| occupation.victim)
        })
        .unwrap_or(fallback)
}

pub(crate) fn record_city_occupation(
    game: &mut Game,
    attacker: PlayerId,
    city: CityId,
    captured_from: PlayerId,
) {
    let previous = owner_before_occupation(game, city, captured_from);
    let Some(victim) = game.players.get(previous) else {
        return;
    };
    let legacy = legacy_final_capture(game, attacker, city, captured_from).is_some();
    let eligible_previous_owner = victim.alive && victim.kind != PlayerKind::FreeCities;
    // Non-major conquerors keep automatically before the attack finishes
    // removing the defeated immediate owner's remaining units.
    let last_city = !eligible_previous_owner
        || victim.cities.is_empty()
            && (victim.kind == PlayerKind::CityState
                || victim.kind == PlayerKind::Major && previous == captured_from);
    let occupied = (legacy || !last_city) && is_at_war(game, attacker, previous);
    let state = game.cities.get_mut(city).unwrap();
    state.occupied = occupied;
    state.owner_before_occupation = Some(previous);
    if eligible_previous_owner {
        set_stock_grievance_occupation(game, attacker, previous, true);
    }
    // Pending captures from older saves can already carry their occupation charge.
    let occupations = &mut game.systems.diplomacy.occupations;
    let previously_charged = occupations
        .get(&city)
        .is_some_and(|old| old.occupier == attacker && old.victim == previous);
    if !occupied {
        occupations.remove(&city);
    }
    if previously_charged {
        return;
    }
    let major_conqueror = game
        .players
        .get(attacker)
        .is_some_and(|player| player.kind == PlayerKind::Major);
    let stock_capture = !legacy && stock_deals(game) && major_conqueror;
    if stock_capture {
        game.cities
            .get_mut(city)
            .unwrap()
            .capture_grievance_penalties
            .get_or_insert_with(BTreeMap::new);
    }
    if last_city && !legacy {
        // Stock non-major conquest bypasses the Keep callback.
        if major_conqueror {
            record_last_city_occupation(game, attacker, city, previous);
        }
        return;
    }
    let amount = city_disposition_grievances(game, attacker, city, previous, false, legacy);
    if occupied {
        game.systems.diplomacy.occupations.insert(
            city,
            Occupation {
                occupier: attacker,
                victim: previous,
                grievances: amount,
            },
        );
    }
    if legacy && last_city {
        add_legacy_disposition_grievances(game, previous, attacker, amount, "city occupied");
    } else if major_conqueror {
        add_grievances_from_city_disposition(
            game,
            previous,
            attacker,
            amount,
            "city occupied",
            legacy,
            stock_capture.then_some(city),
        );
    }
}

fn record_last_city_occupation(
    game: &mut Game,
    attacker: PlayerId,
    city: CityId,
    victim: PlayerId,
) {
    let kind = game.players.get(victim).unwrap().kind;
    let stock = stock_deals(game);
    let (amount, reason) = match kind {
        PlayerKind::CityState => (50, "city-state conquered"),
        PlayerKind::Major => (
            2 * scale_city_grievances(game, city, 75),
            "civilization eliminated",
        ),
        PlayerKind::FreeCities if stock => (0, "city occupied"),
        _ => return,
    };
    let joint_partner = if kind == PlayerKind::Major || stock && kind == PlayerKind::FreeCities {
        first_joint_war_partner(game, attacker, victim)
    } else {
        None
    };
    let recipients: Vec<_> = game
        .players
        .iter()
        .filter(|(id, player)| {
            *id != attacker
                && Some(*id) != joint_partner
                && player.kind == PlayerKind::Major
                && player.met.contains(&attacker)
                && (kind != PlayerKind::CityState || player.met.contains(&victim))
        })
        .map(|(id, _)| {
            let points = if stock && kind == PlayerKind::Major && is_at_war(game, id, victim) {
                amount - amount * 40 / 100
            } else if kind == PlayerKind::Major && has_active_denouncement(game, id, victim) {
                amount - amount * 20 / 100
            } else {
                amount
            };
            (id, points)
        })
        .collect();
    for (recipient, points) in recipients {
        if stock {
            apply_stock_city_grievance(game, recipient, attacker, points, reason);
            if kind != PlayerKind::CityState {
                cache_stock_city_grievance(game, city, recipient, points);
            }
        } else {
            add_direct_grievances(game, recipient, attacker, points, reason);
        }
    }
}

fn first_joint_war_partner(game: &Game, attacker: PlayerId, target: PlayerId) -> Option<PlayerId> {
    game.players
        .iter()
        .find(|(id, player)| {
            *id != attacker
                && player.alive
                && game
                    .systems
                    .diplomacy
                    .joint_war_targets
                    .get(&Diplomacy::key(attacker, *id))
                    == Some(&target)
        })
        .map(|(id, _)| id)
}

pub(crate) fn record_city_raze(
    game: &mut Game,
    attacker: PlayerId,
    city: CityId,
    captured_from: PlayerId,
) {
    let previous = owner_before_occupation(game, city, captured_from);
    let credit = game
        .systems
        .diplomacy
        .occupations
        .remove(&city)
        .filter(|occupation| occupation.occupier == attacker && occupation.victim == previous)
        .map_or(0, |occupation| occupation.grievances);
    let Some(victim) = game.players.get(previous) else {
        return;
    };
    if let Some(conquest) = legacy_final_capture(game, attacker, city, captured_from) {
        let observers =
            (conquest.victim == previous).then(|| conquest.city_state_observers.clone());
        let amount = city_disposition_grievances(game, attacker, city, previous, true, true);
        add_legacy_disposition_grievances(
            game,
            previous,
            attacker,
            (amount - credit).max(0),
            "city razed",
        );
        for observer in observers.into_iter().flatten() {
            add_direct_grievances(game, observer, attacker, 50, "city-state razed");
        }
        return;
    }
    // An earlier capture can have booked a partial charge before the decision.
    if stock_deals(game)
        && (credit <= 0 || legacy_city_capture(game, attacker, city, captured_from).is_none())
    {
        record_stock_city_raze(game, attacker, city, previous);
        return;
    }
    let kind = victim.kind;
    let (amount, reason) = match kind {
        PlayerKind::CityState => (100, "city-state razed"),
        PlayerKind::Major if !victim.alive => {
            (scale_city_grievances(game, city, 225), "city razed")
        }
        PlayerKind::Major => {
            let amount = city_disposition_grievances(game, attacker, city, previous, true, false);
            add_grievances_from_city_disposition(
                game,
                previous,
                attacker,
                (amount - credit).max(0),
                "city razed",
                false,
                None,
            );
            return;
        }
        _ => return,
    };
    let recipients: Vec<_> = game
        .players
        .iter()
        .filter(|(id, player)| {
            *id != attacker
                && player.met.contains(&attacker)
                && (kind == PlayerKind::CityState || player.kind == PlayerKind::Major)
        })
        .map(|(id, _)| id)
        .collect();
    for recipient in recipients {
        add_direct_grievances(game, recipient, attacker, amount, reason);
    }
}

fn record_stock_city_raze(game: &mut Game, attacker: PlayerId, city: CityId, previous: PlayerId) {
    if game.players.get(attacker).unwrap().kind != PlayerKind::Major {
        return;
    }
    let victim = game.players.get(previous).unwrap();
    let kind = victim.kind;
    let defeated = !victim.alive;
    let (amount, reason) = match kind {
        PlayerKind::CityState => (100, "city-state razed"),
        PlayerKind::Major => {
            let percentage = stock_raze_percentage(game, attacker, city, previous);
            (
                scale_city_grievances(game, city, 50 * percentage / 100),
                "city razed",
            )
        }
        _ => return,
    };
    let recipients: Vec<_> = game
        .players
        .iter()
        .filter(|(id, player)| {
            *id != attacker
                && player.met.contains(&attacker)
                && (kind == PlayerKind::CityState || player.kind == PlayerKind::Major)
        })
        .map(|(id, _)| id)
        .collect();
    // A full award to the previous owner can change the balance read by later observers.
    for recipient in recipients {
        let raw = if kind == PlayerKind::CityState || recipient == previous || defeated {
            amount
        } else {
            city_disposition_sympathy_grievances(game, recipient, previous, attacker, amount)
        };
        apply_stock_city_grievance(game, recipient, attacker, raw, reason);
    }
}

fn stock_raze_percentage(game: &Game, attacker: PlayerId, city: CityId, previous: PlayerId) -> i32 {
    let war = game
        .systems
        .diplomacy
        .wars
        .get(&Diplomacy::key(attacker, previous))
        .filter(|_| is_at_war(game, attacker, previous));
    let Some(war) = war else {
        return 450;
    };
    if !war.kind.uses_casus_belli() {
        return 300;
    }
    match war.casus_belli {
        CasusBelli::Surprise => 450,
        CasusBelli::HolyWar => 50,
        CasusBelli::TerritorialExpansion | CasusBelli::Ideological => 150,
        CasusBelli::Retribution => 200,
        CasusBelli::Reconquest
            if game
                .cities
                .get(city)
                .is_some_and(|state| state.owner == attacker && state.founder == attacker) =>
        {
            0
        }
        _ => 300,
    }
}

fn add_legacy_disposition_grievances(
    game: &mut Game,
    victim: PlayerId,
    attacker: PlayerId,
    amount: i32,
    reason: &str,
) {
    if game
        .players
        .get(victim)
        .is_some_and(|player| player.kind == PlayerKind::CityState)
    {
        add_direct_grievances(game, victim, attacker, amount, reason);
    } else {
        add_grievances(game, victim, attacker, amount, reason);
    }
}

fn scale_city_grievances(game: &Game, city: CityId, amount: i32) -> i32 {
    let (total, count) = game
        .cities
        .iter()
        .filter(|(_, city)| {
            game.players
                .get(city.owner)
                .is_some_and(|owner| owner.alive && owner.kind == PlayerKind::Major)
        })
        .fold((0_u64, 0_u64), |(total, count), (_, city)| {
            (total + u64::from(city.population), count + 1)
        });
    let average = total.checked_div(count).unwrap_or(0);
    let population = u64::from(game.cities.get(city).unwrap().population);
    if population >= average {
        amount
    } else {
        amount - (amount as u64 * (average - population) / average) as i32
    }
}

fn city_disposition_grievances(
    game: &Game,
    attacker: PlayerId,
    city: CityId,
    previous: PlayerId,
    razed: bool,
    legacy: bool,
) -> i32 {
    let state = game.cities.get(city).unwrap();
    let victim_kind = game.players.get(previous).map(|player| player.kind);
    let major_victim = victim_kind == Some(PlayerKind::Major);
    let stock_keep = !razed && !legacy && stock_deals(game);
    let at_war = is_at_war(game, attacker, previous);
    let war = game
        .systems
        .diplomacy
        .wars
        .get(&Diplomacy::key(attacker, previous));
    if stock_keep && victim_kind == Some(PlayerKind::CityState) && (!at_war || war.is_none()) {
        return 50;
    }
    let fallback = if stock_keep && major_victim {
        CasusBelli::Surprise
    } else {
        CasusBelli::Formal
    };
    // Peace can leave a war record in the saved game.
    let casus = if !at_war && major_victim {
        CasusBelli::Surprise
    } else {
        war.map_or(fallback, |war| war.casus_belli)
    };
    let casus = if legacy {
        crate::civilization::complete::effective_war_penalties(game, attacker, casus)
    } else {
        casus
    };
    let percentage = if razed {
        match casus {
            CasusBelli::Surprise => 450,
            CasusBelli::HolyWar if !legacy => 50,
            CasusBelli::HolyWar | CasusBelli::Ideological | CasusBelli::TerritorialExpansion => 150,
            CasusBelli::Colonial if legacy => 100,
            CasusBelli::Liberation if legacy => 600,
            CasusBelli::Retribution => 200,
            CasusBelli::Reconquest if state.founder == attacker => 0,
            _ => 300,
        }
    } else {
        match casus {
            CasusBelli::Surprise => 150,
            CasusBelli::HolyWar
            | CasusBelli::Colonial
            | CasusBelli::Retribution
            | CasusBelli::Ideological => 50,
            CasusBelli::TerritorialExpansion => 75,
            CasusBelli::GoldenAge => 25,
            CasusBelli::Reconquest if state.founder == attacker => 0,
            _ => 100,
        }
    };
    if legacy {
        state.population.min(10) as i32 * 5 * percentage / 100
    } else {
        scale_city_grievances(game, city, 50 * percentage / 100)
    }
}
pub fn record_city_liberation(game: &mut Game, liberator: PlayerId, city: CityId) {
    if game
        .cities
        .get(city)
        .is_some_and(|city| city.owner == city.founder && city.owner != liberator)
    {
        crate::congress::add_favor(game, liberator, 100);
    }
    game.systems.diplomacy.occupations.remove(&city);
    let reduction = game
        .cities
        .get(city)
        .map_or(0, |c| (c.population as i32 * 5).min(50));
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        let victims: Vec<_> = game.players.ids().filter(|&id| id != liberator).collect();
        for victim in victims {
            reduce_stock_grievances(game, victim, liberator, reduction);
        }
    } else {
        for g in &mut game.systems.diplomacy.grievances {
            if g.offender == liberator {
                g.remaining = (g.remaining - reduction).max(0);
            }
        }
    }
}
fn registered_gold_until(state: &State, treaty: &Treaty) -> Option<u32> {
    match state.gold_installments.get(&treaty.agreement) {
        Some(gold) if gold.registered => Some(gold.until()),
        Some(_) => None,
        None => Some(treaty.until),
    }
}

fn installment_commitments(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = InstallmentCommitment> + '_ {
    game.systems.diplomacy.treaties.iter().filter_map(move |t| {
        if t.terms.gold_per_turn <= 0 || t.from != actor && t.to != actor {
            return None;
        }
        let stock = stock_deals(game);
        let until = if stock {
            let terms = stock_deal_terms(game, t)?;
            let until = terms.registered.then_some(terms.until())?;
            if is_at_war(game, t.from, t.to) {
                until.min(game.turn)
            } else {
                until
            }
        } else {
            registered_gold_until(&game.systems.diplomacy, t)?
        };
        (stock
            || until >= game.turn
                && [t.from, t.to]
                    .into_iter()
                    .all(|party| game.players.get(party).is_some_and(|p| p.alive)))
        .then_some(InstallmentCommitment {
            gold_per_turn: if t.from == actor {
                t.terms.gold_per_turn
            } else {
                -t.terms.gold_per_turn
            },
            until,
        })
    })
}

/// Each participant includes the full installment in their own income or maintenance.
pub(crate) fn installment_gold(game: &Game, actor: PlayerId) -> (i64, i64) {
    installment_commitments(game, actor).fold((0i64, 0i64), |(income, maintenance), installment| {
        let gold = i64::from(installment.gold_per_turn);
        if gold < 0 {
            (income.saturating_sub(gold), maintenance)
        } else {
            (income, maintenance.saturating_add(gold))
        }
    })
}

pub(crate) fn recurring_treasury_gold(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    domestic_income: i64,
    (deal_income, deal_maintenance): (i64, i64),
) -> i64 {
    let percent = crate::setup::game_difficulty::modifiers(game, actor).production_gold;
    crate::setup::game_difficulty::recurring_income(
        domestic_income.saturating_add(deal_income),
        percent,
    )
    .saturating_sub(treasury_maintenance_cents(rules, game, actor))
    .saturating_sub(deal_maintenance)
}

fn treasury_maintenance_cents(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    i64::from(crate::query::owner_gold_maintenance(rules, game, actor))
        .saturating_add(crate::air::arsenal_gold_maintenance(rules, game, actor))
}

pub(crate) struct StockTreasuryRate {
    city_gold_q8: i32,
    founder_gold_q8: i64,
    national_gold_q8: i64,
    maintenance_whole: i64,
    in_anarchy: bool,
    settles_treasury: bool,
}

impl StockTreasuryRate {
    pub(crate) fn new(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        city_gold_q8: i32,
        policy_gold: i32,
        founder_gold: i32,
    ) -> Self {
        use crate::model::stock_q8_from_cents;
        let player = game.players.get(actor).expect("treasury owner exists");
        Self {
            city_gold_q8,
            founder_gold_q8: if player.kind == PlayerKind::Major {
                stock_q8_from_cents(i64::from(founder_gold))
            } else {
                0
            },
            national_gold_q8: stock_q8_from_cents(i64::from(policy_gold)),
            maintenance_whole: treasury_maintenance_cents(rules, game, actor)
                .div_euclid(i64::from(WHOLE_GOLD)),
            in_anarchy: player.in_anarchy(),
            settles_treasury: player.kind.uses_gold_budget_in(&rules.id),
        }
    }

    pub(crate) fn net_q8(
        &self,
        (income_cents, outgoing_cents): (i64, i64),
        siphoned_whole: i64,
    ) -> i32 {
        if !self.settles_treasury {
            return 0;
        }
        let scale = i64::from(crate::model::GOLD_Q8_SCALE);
        let raw_whole = |whole: i64| whole.saturating_mul(scale);
        let clamp = |raw: i64| raw.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let income_whole = income_cents.div_euclid(i64::from(WHOLE_GOLD));
        let gross = if self.in_anarchy {
            0
        } else {
            clamp(
                i64::from(self.city_gold_q8)
                    .saturating_add(self.founder_gold_q8)
                    .saturating_add(raw_whole(income_whole))
                    .saturating_add(self.national_gold_q8),
            )
        };
        let upkeep = self
            .maintenance_whole
            .saturating_add(outgoing_cents.div_euclid(i64::from(WHOLE_GOLD)));
        gross
            .wrapping_sub(raw_whole(siphoned_whole) as i32)
            .wrapping_sub(raw_whole(upkeep) as i32)
    }
}

pub(crate) fn project_terms_budget(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Option<TermsBudget> {
    let p = game.players.get(actor)?;
    let policy_gold = crate::ordinary_content::policy_recurring_yields(rules, game, actor).gold;
    let city_yields = crate::query::owner_city_yield_facts(rules, game, actor, &p.cities);
    let (net_income, gold_per_turn_limit) = if stock_deals(game) {
        let city_gold_q8 = city_yields.fold(0i32, |sum, (_, facts)| {
            sum.saturating_add(facts.stock_gold_q8)
        });
        let founder_gold = crate::religion::founder_recurring_yields(rules, game, actor).gold;
        let rate =
            StockTreasuryRate::new(rules, game, actor, city_gold_q8, policy_gold, founder_gold);
        let current = rate.net_q8(installment_gold(game, actor), 0);
        let limit = current.max(0) / crate::model::GOLD_Q8_SCALE * WHOLE_GOLD;
        (
            i64::from(crate::model::stock_q8_to_cents(rate.net_q8((0, 0), 0))),
            Some(limit),
        )
    } else {
        let city_gold = city_yields
            .map(|(_, facts)| i64::from(facts.yields.gold))
            .sum::<i64>();
        let domestic_income = city_gold.saturating_add(i64::from(policy_gold));
        (
            recurring_treasury_gold(rules, game, actor, domestic_income, (0, 0)),
            None,
        )
    };
    Some(TermsBudget {
        treasury: p.gold.spendable_cents(),
        net_income,
        turn: game.turn,
        installments: installment_commitments(game, actor)
            .filter(|installment| installment.until > game.turn)
            .collect(),
        gold_per_turn_limit,
    })
}

fn validate_installments(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    gold_per_turn: i32,
    gold_cost: i64,
) -> Result<(), String> {
    if gold_per_turn == 0
        || project_terms_budget(rules, game, actor)
            .unwrap()
            .covers_installments(gold_per_turn, GOLD_PER_TURN_DURATION, gold_cost)
    {
        Ok(())
    } else {
        let reason = if stock_deals(game) {
            "Gold per Turn exceeds current net Gold income"
        } else {
            "gold installments exceed projected treasury and income"
        };
        Err(reason.into())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Occupation {
    pub occupier: PlayerId,
    pub victim: PlayerId,
    pub grievances: i32,
}

fn stock_city_transfer_penalties(game: &Game, city: CityId) -> Vec<(PlayerId, i32)> {
    let state = game.cities.get(city).expect("validated city transfer");
    if game.players.get(state.owner).unwrap().kind != PlayerKind::Major {
        return Vec::new();
    }
    state
        .capture_grievance_penalties
        .iter()
        .flatten()
        .filter(|&(observer, raw)| {
            *raw != 0
                && game
                    .players
                    .get(*observer)
                    .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        })
        .map(|(&observer, &raw)| (observer, raw))
        .collect()
}

fn clear_stock_city_occupation(game: &mut Game, city: CityId) {
    preserve_stock_grievance_occupations(game);
    game.cities.get_mut(city).unwrap().occupied = false;
    game.systems.diplomacy.occupations.remove(&city);
}

pub(crate) fn cede_stock_city(game: &mut Game, city: CityId) {
    let state = game.cities.get(city).expect("validated city cession");
    let owner = state.owner;
    let penalties: Vec<_> = state
        .capture_grievance_penalties
        .iter()
        .flatten()
        .map(|(&observer, &raw)| (observer, raw))
        .collect();
    clear_stock_city_occupation(game, city);
    if game.players.get(owner).unwrap().kind != PlayerKind::Major {
        return;
    }
    for (observer, raw) in penalties {
        if raw != 0
            && game.players.get(observer).is_some_and(|player| {
                player.kind == PlayerKind::Major && player.met.contains(&owner)
            })
        {
            apply_stock_city_grievance(game, observer, owner, raw, "city ceded");
        }
    }
}

fn settle_stock_peace_occupations(game: &mut Game, a: PlayerId, b: PlayerId) {
    let occupied: Vec<_> = game
        .cities
        .iter()
        .filter_map(|(id, state)| {
            (state.occupied
                && (state.owner == a || state.owner == b)
                && Diplomacy::key(
                    state.owner,
                    owner_before_occupation(game, id, state.founder),
                ) == Diplomacy::key(a, b))
            .then_some(id)
        })
        .collect();
    for city in occupied {
        clear_stock_city_occupation(game, city);
    }
}

fn settle_occupations(game: &mut Game, offer: &Offer) {
    let affected: Vec<_> = game
        .systems
        .diplomacy
        .occupations
        .iter()
        .filter(|(_, o)| {
            Diplomacy::key(o.occupier, o.victim) == Diplomacy::key(offer.proposer, offer.target)
        })
        .map(|(&id, o)| (id, o.clone()))
        .collect();
    for (city, occupation) in affected {
        let returned = if occupation.occupier == offer.proposer {
            offer.give.cities.contains(&city)
        } else {
            offer.receive.cities.contains(&city)
        };
        if returned {
            let mut reduction = occupation.grievances;
            for g in &mut game.systems.diplomacy.grievances {
                if g.victim == occupation.victim && g.offender == occupation.occupier {
                    let n = reduction.min(g.remaining);
                    g.remaining -= n;
                    reduction -= n;
                }
            }
        } else {
            add_grievances(
                game,
                occupation.victim,
                occupation.occupier,
                occupation.grievances,
                "city ceded at peace",
            );
        }
        if let Some(c) = game.cities.get_mut(city) {
            c.occupied = false;
        }
        game.systems.diplomacy.occupations.remove(&city);
    }
}
/// Executes a war obligation already accepted through a treaty or emergency.
/// This is a rules transition, not an alternate external declaration command.
pub fn enact_war_obligation(
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
) -> Result<(), String> {
    if actor == target
        || crate::congress::emergency_peace_locked(game, actor, target)
        || [actor, target]
            .iter()
            .any(|&p| game.players.get(p).is_none_or(|p| !p.alive))
    {
        return Err("war obligation references invalid participants".into());
    }
    if crate::systems::is_at_war(game, actor, target) {
        return Ok(());
    }
    if game
        .diplomacy
        .relation(actor, target)
        .is_some_and(|r| r.friendship || r.alliance || r.peace_until > game.turn)
    {
        return Err("war obligation conflicts with existing friendship or peace lock".into());
    }
    begin_war(
        game,
        actor,
        target,
        WarDeclaration::Obligation(WarKind::Obligation),
    );
    align_city_state_wars(game);
    Ok(())
}
/// Rules-mandated war following an externally approved emergency ballot.
/// Reuses normal treaty/route cancellation and semantic war callbacks without
/// asking an NPC policy or triggering unrelated defensive-alliance enrollment.
pub fn enact_emergency_war(game: &mut Game, actor: PlayerId, target: PlayerId) {
    if actor == target
        || [actor, target]
            .iter()
            .any(|id| game.players.get(*id).is_none_or(|p| !p.alive))
    {
        return;
    }
    if !crate::systems::is_at_war(game, actor, target) {
        begin_war(
            game,
            actor,
            target,
            WarDeclaration::Obligation(WarKind::Emergency),
        );
    } else {
        sever_treaties(game, actor, target);
    }
    game.diplomacy.relation_mut(actor, target).peace_until = 0;
}
/// Liberation is an explicit disposition decision; its resulting peace is mandatory.
pub fn peace_after_liberation(game: &mut Game, liberator: PlayerId, recipient: PlayerId) {
    let key = Diplomacy::key(liberator, recipient);
    let was_war = crate::systems::is_at_war(game, liberator, recipient);
    let r = game.diplomacy.relation_mut(liberator, recipient);
    r.at_war = false;
    r.peace_until = game.turn.saturating_add(10);
    game.systems.diplomacy.aligned_wars.remove(&key);
    if was_war {
        if game.ruleset_id == crate::content::STOCK_RULESET_ID
            && !crate::systems::is_at_war(game, liberator, recipient)
        {
            crate::npc::city_state_assault::cancel_at_peace(game, liberator, recipient);
        }
        reduce_war_weariness(game, liberator, recipient, 2000);
        reduce_war_weariness(game, recipient, liberator, 2000);
        record_gossip(game, liberator, GossipKind::Peace { target: recipient }, 0);
    }
    align_city_state_wars(game);
}
fn joint_casus(
    game: &Game,
    terms: &Terms,
    a: PlayerId,
    b: PlayerId,
    target: PlayerId,
) -> CasusBelli {
    terms
        .joint_war_casus
        .get(&target)
        .copied()
        .or_else(|| {
            [a, b]
                .iter()
                .filter(|&&p| crate::systems::is_at_war(game, p, target))
                .find_map(|&p| {
                    game.systems
                        .diplomacy
                        .wars
                        .get(&Diplomacy::key(p, target))
                        .map(|w| w.casus_belli)
                })
        })
        .unwrap_or(CasusBelli::Formal)
}
/// Immutable historical capture fact; current founder/owner alone cannot distinguish a gift.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conquest {
    pub city: CityId,
    pub conqueror: PlayerId,
    pub victim: PlayerId,
    pub founder: PlayerId,
    pub turn: u32,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) city_state_observers: BTreeSet<PlayerId>,
    /// Earlier snapshots could book final-city Grievances during acquisition.
    #[serde(default)]
    pub(super) grievances_at_disposition: bool,
}
fn validate_terms_shape(rules: &Ruleset, t: &Terms) -> Result<(), String> {
    if rules.id != crate::content::STOCK_RULESET_ID && !t.ceded_cities.is_empty() {
        return Err("Cede City requires the stock Gathering Storm rules".into());
    }
    if t.gold < 0
        || t.gold_per_turn < 0
        || t.diplomatic_favor < 0
        || t.delegation && t.embassy
        || !unique(&t.cities)
        || !unique(&t.prisoners)
        || !unique(&t.joint_wars)
        || t.joint_war_casus
            .keys()
            .any(|id| !t.joint_wars.contains(id))
    {
        return Err("invalid diplomatic basket syntax".into());
    }
    for (items, class) in [
        (&t.resources, crate::rules::ResourceClass::Strategic),
        (&t.luxuries, crate::rules::ResourceClass::Luxury),
    ] {
        if items
            .iter()
            .any(|(k, n)| *n <= 0 || rules.resources.get(k).is_none_or(|r| r.class != class))
        {
            return Err("invalid diplomatic resource kind or quantity".into());
        }
    }
    if t.great_works
        .iter()
        .map(|w| w.work)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != t.great_works.len()
        || t.great_works
            .iter()
            .map(|w| &w.destination)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != t.great_works.len()
    {
        return Err("duplicate diplomatic work or destination".into());
    }
    Ok(())
}
