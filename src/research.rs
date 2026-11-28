//! Technology and Civic investment, overflow, and completion.
pub mod layout;
pub mod membership;
pub mod planning;
pub(crate) mod policy;
mod stock;
mod track;

pub(crate) use stock::Graphs as StockGraphs;
use track::TrackDomain;
pub use track::{ResearchInvestments, ResearchKey};

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use planning::Compiled;
use serde::{Deserialize, Serialize};

use crate::{
    ids::PlayerId,
    model::{Era, Game, Key, Player, PlayerKind},
    rules::{ResearchDef, Ruleset},
};

pub(crate) fn initialize_graphs(rules: &Ruleset, game: &mut Game) {
    game.systems.research_graphs = Some(StockGraphs::shared(rules, game));
}

pub(crate) fn restore_legacy_queues(rules: &Ruleset, game: &mut Game) {
    let mut restored = Vec::new();
    for (actor, player) in game.players.iter() {
        for kind in ResearchKind::ALL {
            let track = kind.track(player);
            if track.queue.is_some() {
                continue;
            }
            let Some(destination) = track.destination.as_deref() else {
                continue;
            };
            if planning::is_stock_destination(rules, game, kind, destination)
                && let Some(items) = planning::legacy_items(rules, game, player, kind, destination)
            {
                restored.push((actor, kind, items.into_iter().skip(1).collect()));
            }
        }
    }
    for (actor, kind, tail) in restored {
        kind.track_mut(game.players.get_mut(actor).unwrap()).queue = Some(tail);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResearchKind {
    Technology,
    Civic,
}

impl ResearchKind {
    pub const ALL: [Self; 2] = [Self::Technology, Self::Civic];

    pub const fn from_civic(civic: bool) -> Self {
        if civic { Self::Civic } else { Self::Technology }
    }

    pub const fn is_civic(self) -> bool {
        matches!(self, Self::Civic)
    }

    pub fn definitions(self, rules: &Ruleset) -> &BTreeMap<Key, ResearchDef> {
        match self {
            Self::Technology => &rules.technologies,
            Self::Civic => &rules.civics,
        }
    }

    pub fn track(self, player: &Player) -> &ResearchTrack {
        match self {
            Self::Technology => &player.research,
            Self::Civic => &player.civic_research,
        }
    }

    pub(crate) fn track_mut(self, player: &mut Player) -> &mut ResearchTrack {
        match self {
            Self::Technology => &mut player.research,
            Self::Civic => &mut player.civic_research,
        }
    }

    pub fn completed(self, player: &Player, key: &str) -> bool {
        match self {
            Self::Technology => player.technologies.contains(key),
            Self::Civic => player.civics.contains(key),
        }
    }

    pub(crate) fn insert_completion(self, player: &mut Player, key: &str) -> bool {
        match self {
            Self::Technology => player.technologies.insert_key(key),
            Self::Civic => player.civics.insert_key(key),
        }
    }

    pub fn boosted(self, player: &Player, key: &str) -> bool {
        match self {
            Self::Technology => player.boosted_techs.contains(key),
            Self::Civic => player.boosted_civics.contains(key),
        }
    }

    pub(crate) fn insert_boost(self, player: &mut Player, key: &str) {
        match self {
            Self::Technology => player.boosted_techs.insert_key(key),
            Self::Civic => player.boosted_civics.insert_key(key),
        };
    }

    pub const fn repeatable_key(self) -> &'static str {
        match self {
            Self::Technology => "future_tech",
            Self::Civic => "future_civic",
        }
    }

    /// Count all completions of this track's repeatable item, including the first.
    pub fn repeatable_completions(self, player: &Player) -> u64 {
        u64::from(self.completed(player, self.repeatable_key()))
            + u64::from(self.track(player).additional_completions)
    }

    /// Eligibility for a one-time credit on a key already checked against the rules.
    pub fn can_receive_boost(self, player: &Player, key: &str) -> bool {
        key != self.repeatable_key() && !self.completed(player, key) && !self.boosted(player, key)
    }

    fn can_invest(self, player: &Player, key: &str) -> bool {
        !self.completed(player, key)
            || (key == self.repeatable_key()
                && self.track(player).additional_completions < u32::MAX)
    }

    pub fn available(self, rules: &Ruleset, game: &Game, player: &Player, key: &str) -> bool {
        self.can_invest(player, key)
            && layout::resolve(rules, game, self, key)
                .is_some_and(|node| node.prerequisites.iter().all(|p| self.completed(player, p)))
    }
}

/// Exact research work in units of 1/6400 Science or Culture. Both stock Q8
/// work and authored hundredths lie on this lattice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResearchWork(i64);

impl ResearchWork {
    pub const ZERO: Self = Self(0);
    pub(crate) const UNITS_PER_HUNDREDTH: i64 = 64;
    const UNITS_PER_Q8: i64 = 25;
    const MIN: i64 = i32::MIN as i64 * Self::UNITS_PER_HUNDREDTH;
    const MAX: i64 = i32::MAX as i64 * Self::UNITS_PER_HUNDREDTH;

    pub const fn from_hundredths(amount: i32) -> Self {
        Self(amount as i64 * Self::UNITS_PER_HUNDREDTH)
    }

    pub const fn from_raw_q8(raw: i32) -> Self {
        Self(raw as i64 * Self::UNITS_PER_Q8)
    }

    pub const fn hundredths(self) -> i32 {
        (self.0 / Self::UNITS_PER_HUNDREDTH) as i32
    }

    pub const fn raw_q8(self) -> i64 {
        self.0 / Self::UNITS_PER_Q8
    }

    pub(crate) const fn lattice_units(self) -> i64 {
        self.0
    }

    fn add(self, amount: Self) -> Self {
        Self(self.0 + amount.0)
    }

    fn sub(self, amount: Self) -> Self {
        Self(self.0 - amount.0)
    }

    fn capped(self) -> Self {
        Self(self.0.clamp(Self::MIN, Self::MAX))
    }

    fn wrapping_stock_add(self, amount: Self) -> Self {
        Self(wrap_stock_research(i128::from(self.0 + amount.0)) as i64)
    }
}

pub(crate) fn wrap_stock_research(units: i128) -> i128 {
    let min = i128::from(i32::MIN) * i128::from(ResearchWork::UNITS_PER_Q8);
    let period = (1i128 << 32) * i128::from(ResearchWork::UNITS_PER_Q8);
    (units - min).rem_euclid(period) + min
}

impl From<i32> for ResearchWork {
    fn from(amount: i32) -> Self {
        Self::from_hundredths(amount)
    }
}

impl PartialEq<i32> for ResearchWork {
    fn eq(&self, amount: &i32) -> bool {
        *self == Self::from_hundredths(*amount)
    }
}

impl Serialize for ResearchWork {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 % Self::UNITS_PER_HUNDREDTH == 0 {
            return serializer.serialize_i32(self.hundredths());
        }
        #[derive(Serialize)]
        struct SavedWork {
            units: i64,
        }
        SavedWork { units: self.0 }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ResearchWork {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedWork {
            Exact { units: i64 },
            LegacyHundredths(i32),
        }
        match SavedWork::deserialize(deserializer)? {
            SavedWork::LegacyHundredths(amount) => Ok(Self::from_hundredths(amount)),
            SavedWork::Exact { units } if (Self::MIN..=Self::MAX).contains(&units) => {
                Ok(Self(units))
            }
            SavedWork::Exact { .. } => Err(serde::de::Error::custom("research work out of range")),
        }
    }
}

/// Selection directs future income. Previously invested work stays with its item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchTrack {
    pub selected: Option<ResearchKey>,
    /// The endpoint of the current destination order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<ResearchKey>,
    /// Scheduled tasks after `selected`. Absent for a direct selection or an authored route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<Vec<ResearchKey>>,
    pub investments: ResearchInvestments,
    pub overflow: ResearchWork,
    /// Completions after the first discovery of this track's repeatable item.
    pub additional_completions: u32,
}

impl ResearchTrack {
    pub fn scheduled(&self) -> impl Iterator<Item = &ResearchKey> {
        self.selected.iter().chain(self.queue.iter().flatten())
    }

    pub fn invested(&self, key: &str) -> i32 {
        self.invested_work(key).hundredths()
    }

    pub fn invested_work(&self, key: &str) -> ResearchWork {
        self.investments.get(key).copied().unwrap_or_default()
    }

    fn key(&self, key: &str) -> ResearchKey {
        self.investments.resolve(key)
    }

    pub(crate) fn replace_direct_selection(&mut self, key: Option<&str>) {
        self.selected = key.map(|key| self.key(key));
        self.destination = None;
        self.queue = None;
    }

    fn bind(&mut self, domain: &TrackDomain) {
        for key in [&mut self.selected, &mut self.destination]
            .into_iter()
            .flatten()
            .chain(self.queue.iter_mut().flatten())
        {
            key.bind(domain);
        }
        self.investments.bind(domain);
    }

    fn unbind(&mut self) {
        for key in [&mut self.selected, &mut self.destination]
            .into_iter()
            .flatten()
            .chain(self.queue.iter_mut().flatten())
        {
            key.unbind();
        }
        self.investments.unbind();
    }

    pub(crate) fn is_new_destination(&self, destination: &str) -> bool {
        self.destination.as_deref() != Some(destination)
    }

    pub(crate) fn clear_completed(&mut self, key: &str) {
        self.investments.remove(key);
        if self.selected.as_deref() == Some(key) {
            self.selected = None;
        }
    }
}

fn unpaid(price: ResearchWork, invested: ResearchWork) -> ResearchWork {
    price.sub(invested).capped().max(ResearchWork::ZERO)
}

/// Full world-era and game-speed price before considering investment or banked overflow.
pub fn full_cost(rules: &Ruleset, game: &Game, kind: ResearchKind, key: &str) -> Option<i32> {
    let definition = kind.definitions(rules).get(key)?;
    let node = layout::resolve_definition(rules, game, kind, key, definition)?;
    Some(price_from_base(rules, game, definition.era, node.cost))
}

fn price_from_base(rules: &Ruleset, game: &Game, era: Era, base_cost: i32) -> i32 {
    let era_percent = match era.cmp(&game.world.era) {
        Ordering::Less => 80,
        Ordering::Equal => 100,
        Ordering::Greater => 120,
    };
    let speed_percent = i64::from(crate::environment::speed_percent(game));
    if rules.id == crate::content::STOCK_RULESET_ID {
        let base_q8 = i64::from(base_cost) * 256 / 100;
        let era_q8 = base_q8 * era_percent / 100;
        let speed_q8 = era_q8.saturating_mul(speed_percent) / 100;
        return (speed_q8 / 256 * 100).clamp(100, i64::from(i32::MAX)) as i32;
    }
    let scaled = (i64::from(base_cost) * era_percent).saturating_mul(speed_percent) / 10_000;
    scaled.clamp(1, i64::from(i32::MAX)) as i32
}

/// Update unfinished research after its discovery spreads among major civilizations.
pub(crate) fn catch_up_minor_research(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    key: &str,
) {
    if !game
        .players
        .get(actor)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        return;
    }
    let mut major_count = 0usize;
    let mut completed_count = 0;
    for (_, major) in game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    {
        major_count += 1;
        completed_count += usize::from(kind.completed(major, key));
    }
    if completed_count < major_count.div_ceil(2).max(1) {
        return;
    }
    let Some(price) = full_cost(rules, game, kind, key) else {
        return;
    };
    // Research uses hundredths, so leave one whole point of ordinary work unpaid.
    let progress = ResearchWork::from_hundredths((price - 100).max(0));
    let mut culture_credits = Vec::new();
    for (recipient, player) in game.players.iter_mut().filter(|(_, p)| {
        !matches!(p.kind, PlayerKind::Major | PlayerKind::Barbarian) && !kind.completed(p, key)
    }) {
        let investments = &mut kind.track_mut(player).investments;
        let previous = if progress > ResearchWork::ZERO {
            investments.insert_key(key, progress)
        } else {
            investments.remove(key)
        }
        .unwrap_or_default();
        if kind.is_civic() && progress > previous {
            culture_credits.push((recipient, progress.sub(previous)));
        }
    }
    for (recipient, credit) in culture_credits {
        crate::culture::record_culture_work(game, recipient, credit);
    }
}

/// Current full price minus investment already committed to this item.
pub fn remaining_cost(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: ResearchKind,
    key: &str,
) -> Option<i32> {
    let price = full_cost(rules, game, kind, key)?;
    let player = game.players.get(actor)?;
    Some(remaining_at_price(player, kind, key, price))
}

pub(crate) fn remaining_at_price(
    player: &Player,
    kind: ResearchKind,
    key: &str,
    price: i32,
) -> i32 {
    remaining_work_at_price(player, kind, key, price).hundredths()
}

pub(crate) fn remaining_work_at_price(
    player: &Player,
    kind: ResearchKind,
    key: &str,
    price: i32,
) -> ResearchWork {
    if kind.can_invest(player, key) {
        unpaid(price.into(), kind.track(player).invested_work(key))
    } else {
        ResearchWork::ZERO
    }
}

/// Choose the destination of future income and apply any banked ordinary income.
pub fn select(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    key: Key,
) -> Result<(), String> {
    let player = game.players.get(actor).ok_or("unknown player")?;
    SelectionPlan::direct(rules, game, player, kind, &key)
        .ok_or("research unavailable")?
        .apply(rules, game, actor, None)
}

/// A checked change to a research track, applied immediately to the same game.
pub(crate) struct SelectionPlan {
    kind: ResearchKind,
    change: SelectionChange,
}

enum SelectionChange {
    Select {
        key: ResearchKey,
        destination: Option<ResearchKey>,
        queue: Option<Vec<ResearchKey>>,
        start: bool,
    },
    CancelDestination,
}

impl SelectionPlan {
    fn can_select_direct(
        rules: &Ruleset,
        game: &Game,
        player: &Player,
        kind: ResearchKind,
        key: &str,
    ) -> bool {
        let track = kind.track(player);
        (track.selected.as_deref() != Some(key)
            || track.queue.as_ref().is_some_and(|tail| !tail.is_empty()))
            && kind.available(rules, game, player, key)
    }

    pub(crate) fn direct(
        rules: &Ruleset,
        game: &Game,
        player: &Player,
        kind: ResearchKind,
        key: &str,
    ) -> Option<Self> {
        Self::can_select_direct(rules, game, player, kind, key).then(|| Self {
            kind,
            change: SelectionChange::Select {
                key: kind.track(player).key(key),
                destination: None,
                queue: None,
                start: kind.track(player).selected.as_deref() != Some(key),
            },
        })
    }

    pub(crate) fn destination(
        rules: &Ruleset,
        game: &Game,
        player: &Player,
        kind: ResearchKind,
        destination: &str,
        compiled: Option<&Compiled>,
    ) -> Option<Self> {
        let track = kind.track(player);
        let planning::Schedule { mut items, stock } =
            planning::selection_items(rules, game, player, kind, destination, compiled)?;
        if if stock && track.queue.is_some() {
            track.scheduled().eq(&items)
        } else {
            !track.is_new_destination(destination)
        } {
            return None;
        }
        let key = items.remove(0);
        Some(Self {
            kind,
            change: SelectionChange::Select {
                start: !stock || track.selected.as_ref() != Some(&key),
                key,
                destination: Some(track.key(destination)),
                queue: stock.then_some(items),
            },
        })
    }

    pub(crate) fn append(
        rules: &Ruleset,
        game: &Game,
        player: &Player,
        kind: ResearchKind,
        destination: &str,
        compiled: Option<&Compiled>,
    ) -> Option<Self> {
        let track = kind.track(player);
        let addition = planning::selection_items(rules, game, player, kind, destination, compiled)?;
        let mut items = scheduled_items(rules, game, player, kind);
        let previous_len = items.len();
        for key in addition.items {
            if !items.contains(&key) {
                items.push(key);
            }
        }
        if items.len() == previous_len {
            return None;
        }
        let destination = items.last()?.clone();
        let key = items.remove(0);
        Some(Self {
            kind,
            change: SelectionChange::Select {
                start: track.selected.is_none(),
                key,
                destination: Some(destination),
                queue: Some(items),
            },
        })
    }

    pub(crate) fn append_quote(
        rules: &Ruleset,
        game: &Game,
        player: &Player,
        kind: ResearchKind,
        destination: &str,
        compiled: Option<&Compiled>,
    ) -> Option<planning::Plan> {
        let plan = Self::append(rules, game, player, kind, destination, compiled)?;
        let SelectionChange::Select { key, queue, .. } = &plan.change else {
            unreachable!("append always prepares selection");
        };
        Some(planning::quote_items(
            rules,
            game,
            player,
            kind,
            std::iter::once(key)
                .chain(queue.iter().flatten())
                .filter(|key| layout::revealed(rules, game, kind, player, key))
                .map(|key| &**key),
        ))
    }

    pub(crate) fn cancel_destination(player: &Player, kind: ResearchKind) -> Option<Self> {
        kind.track(player).destination.as_ref().map(|_| Self {
            kind,
            change: SelectionChange::CancelDestination,
        })
    }

    pub(crate) fn apply(
        self,
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        compiled: Option<&Compiled>,
    ) -> Result<(), String> {
        let track = self.kind.track_mut(game.players.get_mut(actor).unwrap());
        match self.change {
            SelectionChange::Select {
                key,
                destination,
                queue,
                start,
            } => {
                let available = track.overflow;
                track.destination = destination;
                track.selected = Some(key.clone());
                track.queue = queue;
                if !start {
                    return Ok(());
                }
                if self.kind.is_civic()
                    && crate::congress::on_civic_selected_with_planning(
                        rules, game, actor, compiled,
                    )
                {
                    return Ok(());
                }
                if rules.id == crate::content::STOCK_RULESET_ID {
                    return Ok(());
                }
                spend_income(rules, game, actor, self.kind, &key, available, compiled)
            }
            SelectionChange::CancelDestination => {
                track.destination = None;
                track.queue = None;
                Ok(())
            }
        }
    }
}

pub(crate) fn scheduled_items(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
) -> Vec<ResearchKey> {
    let track = kind.track(player);
    if track.queue.is_none()
        && let Some(destination) = track.destination.as_deref()
        && let Some(items) = planning::legacy_items(rules, game, player, kind, destination)
    {
        return items;
    }
    track.scheduled().cloned().collect()
}

fn next_destination(
    rules: &Ruleset,
    game: &Game,
    player: &Player,
    kind: ResearchKind,
    destination: &ResearchKey,
    compiled: Option<&Compiled>,
) -> Option<ResearchKey> {
    match compiled {
        Some(graph) => graph.destination_step(player, kind, destination),
        None => planning::next_item(rules, game, player, kind, destination)
            .map(|key| kind.track(player).key(key)),
    }
}

/// Update the selection after any completion. Successors spend overflow during
/// the next ordinary allocation, after effects from this completion can settle.
pub(crate) fn advance_destination(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    compiled: Option<&Compiled>,
) {
    let player = game.players.get(actor).unwrap();
    let track = kind.track(player);
    if let Some(queue) = &track.queue {
        if track.selected.is_some() {
            return;
        }
        let next = queue.iter().position(|key| !kind.completed(player, key));
        let track = kind.track_mut(game.players.get_mut(actor).unwrap());
        if let Some(next) = next {
            let queue = track.queue.as_mut().expect("scheduled research");
            track.selected = queue.drain(..=next).next_back();
        } else {
            track.queue = None;
            track.destination = None;
        }
        return;
    }
    let Some(destination) = track.destination.as_ref() else {
        return;
    };
    let next = next_destination(rules, game, player, kind, destination, compiled);
    let track = kind.track_mut(game.players.get_mut(actor).unwrap());
    track.selected = next;
    if track.selected.is_none() {
        track.destination = None;
    }
}

/// Credit ordinary income and complete the selection when its price is paid.
pub fn credit_income(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    amount: i32,
) -> Result<(), String> {
    credit_income_with_planning(rules, game, actor, kind, amount, None)
}

pub(crate) fn credit_income_with_planning(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    amount: i32,
    compiled: Option<&Compiled>,
) -> Result<(), String> {
    if amount < 0 {
        return Err("negative research income".into());
    }
    credit_work_with_planning(rules, game, actor, kind, amount.into(), compiled)
}

pub(crate) fn credit_work_with_planning(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    amount: ResearchWork,
    compiled: Option<&Compiled>,
) -> Result<(), String> {
    let player = game.players.get(actor).ok_or("unknown player")?;
    let amount = if player.in_anarchy() {
        ResearchWork::ZERO
    } else {
        amount
    };
    credit_investment(rules, game, actor, kind, amount, compiled)
}

fn credit_investment(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    amount: ResearchWork,
    compiled: Option<&Compiled>,
) -> Result<(), String> {
    let player = game.players.get(actor).ok_or("unknown player")?;
    let track = kind.track(player);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let available = if stock {
        track.overflow.wrapping_stock_add(amount)
    } else {
        track.overflow.add(amount)
    };
    let Some(key) = track.selected.clone() else {
        kind.track_mut(game.players.get_mut(actor).unwrap())
            .overflow = available.capped();
        return Ok(());
    };
    if !kind.available(rules, game, player, &key) {
        return Err("selected research unavailable".into());
    }
    if kind.is_civic()
        && track.destination.is_some()
        && crate::congress::on_civic_selected_with_planning(rules, game, actor, compiled)
    {
        kind.track_mut(game.players.get_mut(actor).unwrap())
            .overflow = available.capped();
        return Ok(());
    }
    spend_income(rules, game, actor, kind, &key, available, compiled)
}

fn spend_income(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: ResearchKind,
    key: &ResearchKey,
    available: ResearchWork,
    compiled: Option<&Compiled>,
) -> Result<(), String> {
    let price =
        ResearchWork::from_hundredths(full_cost(rules, game, kind, key).expect("known research"));
    let track = kind.track_mut(game.players.get_mut(actor).unwrap());
    let old = track.investments.invested_item(key);
    let (invested, credit) = if rules.id == crate::content::STOCK_RULESET_ID {
        let proposed = old.wrapping_stock_add(available);
        let invested = proposed.min(price);
        track.overflow = proposed.sub(invested);
        (
            invested,
            invested.wrapping_stock_add(ResearchWork::ZERO.sub(old)),
        )
    } else {
        let spent = available.min(unpaid(price, old));
        track.overflow = available.sub(spent).capped();
        (old.add(spent), spent)
    };
    if invested != old {
        if invested == ResearchWork::ZERO {
            track.investments.remove(key);
        } else {
            track.investments.set_item(key, invested);
        }
    }
    if kind.is_civic() && credit > ResearchWork::ZERO {
        crate::culture::record_culture_work(game, actor, credit);
    }
    if invested >= price {
        crate::engine::grant_research_with_planning(
            rules,
            game,
            actor,
            key,
            kind.is_civic(),
            compiled,
        )?;
    }
    Ok(())
}

pub(crate) fn credit_yields(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    science: i32,
    culture: i32,
) {
    credit_income(rules, game, actor, ResearchKind::Technology, science.max(0))
        .expect("valid technology track");
    credit_income(rules, game, actor, ResearchKind::Civic, culture.max(0))
        .expect("valid civic track");
}

/// Credit an immediate award in hundredths, including during Anarchy.
pub(crate) fn credit_direct_yields(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    science: i32,
    culture: i32,
) {
    for (kind, amount) in [
        (ResearchKind::Technology, science),
        (ResearchKind::Civic, culture),
    ] {
        if amount > 0 {
            credit_investment(rules, game, actor, kind, amount.into(), None)
                .expect("valid research track");
        }
    }
}

/// Share from the research publisher before it queues the donor's completion.
/// A teammate can finish the same item and publish their completion here.
pub(crate) fn share_completion_boost(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    kind: ResearchKind,
    compiled: Option<&Compiled>,
) {
    let Some(team) = game.players.get(actor).and_then(|p| p.team) else {
        return;
    };
    let Some(price) = full_cost(rules, game, kind, key) else {
        return;
    };
    let row_percent = crate::research_boosts::catalog::stock_boost_percent(kind, key);
    let teammates: Vec<_> = game
        .players
        .iter()
        .filter(|&(id, p)| {
            id != actor && p.alive && p.kind == PlayerKind::Major && p.team == Some(team)
        })
        .map(|(id, _)| id)
        .collect();
    for teammate in teammates {
        grant_boost_at_price(
            rules,
            game,
            teammate,
            key,
            kind,
            price,
            BoostSource::Team(row_percent, compiled),
        );
    }
}

#[derive(Clone, Copy)]
enum BoostSource<'a> {
    Explicit {
        percent: Option<i32>,
        fallback: bool,
    },
    Team(Option<i32>, Option<&'a Compiled>),
}

/// Credit an item's one-time Eureka or Inspiration. Credit is capped by the
/// current remaining price and can never transfer to another item.
pub fn grant_boost(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    kind: ResearchKind,
) -> Result<bool, String> {
    grant_explicit_boost(rules, game, actor, key, kind, true)
}

pub(crate) fn grant_stock_alliance_eureka(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
) -> Result<bool, String> {
    grant_explicit_boost(rules, game, actor, key, ResearchKind::Technology, false)
}

fn grant_explicit_boost(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    kind: ResearchKind,
    fallback: bool,
) -> Result<bool, String> {
    let price = full_cost(rules, game, kind, key).ok_or("unknown research")?;
    game.players.get(actor).ok_or("unknown player")?;
    let row_percent = crate::research_boosts::catalog::stock_boost_percent(kind, key);
    Ok(grant_boost_at_price(
        rules,
        game,
        actor,
        key,
        kind,
        price,
        BoostSource::Explicit {
            percent: row_percent,
            fallback,
        },
    ))
}

fn grant_boost_at_price(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    kind: ResearchKind,
    price: i32,
    source: BoostSource<'_>,
) -> bool {
    let player = game.players.get(actor).unwrap();
    let eligible = match source {
        BoostSource::Explicit { .. } => kind.can_receive_boost(player, key),
        BoostSource::Team(..) => !kind.completed(player, key) && !kind.boosted(player, key),
    };
    if !eligible {
        return false;
    }
    let civic = kind.is_civic();
    let remaining = remaining_work_at_price(player, kind, key, price);
    // Stock Boost rows can finish an active item before its prerequisites are complete.
    // The price lookup already established that the item is in the current tree.
    let can_complete = match source {
        BoostSource::Team(..) => true,
        BoostSource::Explicit {
            percent: Some(_), ..
        } if rules.id == crate::content::STOCK_RULESET_ID => true,
        BoostSource::Explicit { .. } => kind.available(rules, game, player, key),
    };
    let babylon = !civic
        && crate::civilization::traits::has(
            rules,
            player,
            crate::civilization::traits::Trait::EnumaAnuEnlil,
        );
    let bonus = crate::civilization::research_boost_percent(rules, player, civic) - 40
        + crate::environment::research_boost_bonus(game, actor, civic);
    let player = game.players.get_mut(actor).unwrap();
    kind.insert_boost(player, key);
    let credit = ResearchWork::from_hundredths(match source {
        BoostSource::Explicit {
            percent: Some(percent),
            ..
        }
        | BoostSource::Team(Some(percent), _) => stock_boost_credit(price, percent, bonus),
        // Explicit scenario and custom grants can target items without a stock row.
        BoostSource::Explicit {
            percent: None,
            fallback: true,
        } => {
            let percent = (40 + bonus).clamp(0, 100);
            (i64::from(price) * i64::from(percent) / 100) as i32
        }
        // The trigger is recorded even when the research has no Boost row.
        BoostSource::Explicit {
            percent: None,
            fallback: false,
        }
        | BoostSource::Team(None, _) => {
            return true;
        }
    })
    .min(remaining);
    crate::diplomacy::on_quest_research_boosted(rules, game, actor, key, civic);
    let player = game.players.get_mut(actor).unwrap();
    if credit > ResearchWork::ZERO && !babylon {
        kind.track_mut(player).investments.increase(key, credit);
        if civic {
            crate::culture::record_culture_work(game, actor, credit);
        }
    }
    crate::environment::research_boosted(game, actor, key, civic);
    if babylon || (can_complete && credit == remaining) {
        let compiled = match source {
            BoostSource::Explicit { .. } => None,
            BoostSource::Team(_, compiled) => compiled,
        };
        crate::engine::grant_research_with_planning(rules, game, actor, key, civic, compiled)
            .expect("boost completes a known, unfinished item");
    }
    true
}

fn stock_boost_credit(price: i32, percent: i32, bonus: i32) -> i32 {
    let whole_price = i64::from(price / 100);
    if whole_price == 0 {
        return 0;
    }
    let base_grant = whole_price * i64::from(percent) / 100;
    // Native converts the base grant back into a fraction with eight fractional bits.
    let fraction = 256 * base_grant / whole_price;
    let whole_credit = whole_price * (100 * fraction + 256 * i64::from(bonus)) / (256 * 100);
    (whole_credit * 100).clamp(0, i64::from(price)) as i32
}

pub(crate) fn validate_player(rules: &Ruleset, game: &Game, player: &Player) -> Result<(), String> {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    for kind in ResearchKind::ALL {
        let track = kind.track(player);
        if !stock && track.overflow < ResearchWork::ZERO {
            return Err("negative research overflow".into());
        }
        if track.additional_completions > 0 && !kind.completed(player, kind.repeatable_key()) {
            return Err("repeat completions require a first discovery".into());
        }
        if let Some(key) = &track.selected
            && !kind.available(rules, game, player, key)
        {
            return Err(format!("invalid selected research: {key}"));
        }
        if let Some(queue) = &track.queue {
            let endpoint = queue.last().or(track.selected.as_ref());
            if track.selected.is_none() || endpoint != track.destination.as_ref() {
                return Err("invalid research queue endpoint".into());
            }
            let mut scheduled = BTreeSet::new();
            for key in track.scheduled() {
                let node = layout::resolve(rules, game, kind, key)
                    .ok_or_else(|| format!("unknown queued research: {key}"))?;
                if !kind.completed(player, key)
                    && (!layout::revealed(rules, game, kind, player, key)
                        || !node.prerequisites.iter().all(|parent| {
                            kind.completed(player, parent) || scheduled.contains(parent.as_str())
                        }))
                {
                    return Err(format!("unavailable queued research: {key}"));
                }
                if !scheduled.insert(&**key) {
                    return Err(format!("duplicate queued research: {key}"));
                }
            }
        } else if let Some(destination) = &track.destination {
            let next = planning::next_item(rules, game, player, kind, destination);
            if next.is_none() || next != track.selected.as_deref() {
                return Err(format!("invalid research destination: {destination}"));
            }
        }
        for (key, amount) in track.investments.iter() {
            if *amount == ResearchWork::ZERO
                || (!stock && *amount < ResearchWork::ZERO)
                || !kind.definitions(rules).contains_key(key)
                || !kind.can_invest(player, key)
            {
                return Err(format!("invalid research investment: {key}"));
            }
        }
    }
    Ok(())
}
