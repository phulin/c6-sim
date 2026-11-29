//! Religion founding, beliefs, and conversion. See `docs/culture.md#religion`.
use crate::model::BuildingKind;
use crate::model::DistrictKind;
mod apostle_decisions;
mod beliefs;
mod choices;
mod effects;
mod faith;
mod founding;
mod identity;
mod promotions;
mod purchase;
mod symbols;
use crate::lifecycle::remove_unit;
use crate::tactics::PromotionId;
use crate::{
    culture::{CombatResultDamage, record_stock_combat},
    ids::*,
    model::*,
    rules::Ruleset,
    yields::Yields,
};
use apostle_decisions::ApostleDecisionPlan;
pub(crate) use beliefs::{
    add_follower_trade_yields, great_person_points, housing_sources, represented_religions,
};
pub use beliefs::{install_rules, unsupported_beliefs};
pub(crate) use beliefs::{is_worship_building, pantheon_adjacency_modifiers};
pub(crate) use choices::Choices;
pub use choices::Scope as DecisionScope;
pub use effects::*;
pub use faith::FaithBalance;
use founding::{FoundReligionPlan, PantheonPlan};
pub use identity::{Belief, BeliefId, BeliefSet, Category, beliefs};
pub(crate) use promotions::unacquired_promotion_choices;
use promotions::{
    APOSTLE_PROMOTIONS, ApostlePromotionPlan, CondemnPlan, HeathenConversionPlan, prepare_condemn,
};
pub use promotions::{apostle_promotions, promotion_choices};
use purchase::{PurchaseKind, PurchasePlan, apply_purchase, prepare_purchase};
pub use purchase::{purchase_allowed, purchase_cost};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use symbols::{
    CustomReligionSymbol, NamedReligionSymbol, ReligionSymbol, ReligionSymbolChoice,
    religion_symbol,
};
/// Public-rule source facts used by conversion rewards and diplomatic consequences.
/// Passive includes population/founding and anonymous pressure imports: no invented actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversionSource {
    Passive,
    Spread,
    RemoveHeresy,
    TheologicalCombat,
    Condemn,
    Ability,
    MilitaryCapture { during_war: bool },
}
impl ConversionSource {
    /// Independent profile: attributable religious/ability conversions qualify;
    /// anonymous pressure and military condemnation do not earn Fez rewards.
    pub(crate) fn qualifies_for_fez(self, _rules: &Ruleset) -> bool {
        !matches!(self, Self::Passive | Self::Condemn)
            && !(matches!(self, Self::Spread | Self::RemoveHeresy))
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub inquisitions: BTreeSet<ReligionId>,
    pub converted: BTreeSet<(ReligionId, CityId)>,
    #[serde(default)]
    pub dar_e_mehr_since: BTreeMap<CityId, Era>,
    #[serde(default)]
    pub surviving_dar_e_mehr: BTreeSet<CityId>,
    #[serde(default)]
    pub promotion_choices: BTreeMap<UnitId, Vec<PromotionId>>,
    #[serde(default)]
    pub promotion_cycle: BTreeMap<PlayerId, BTreeSet<PromotionId>>,
    #[serde(default)]
    pub purchase_counts: BTreeMap<PlayerId, BTreeMap<UnitKind, u32>>,
    #[serde(default)]
    pub indulgence_cities: BTreeSet<(UnitId, CityId)>,
    #[serde(default)]
    pub secular_pressure: BTreeMap<CityId, i32>,
    #[serde(default)]
    pub population: BTreeMap<CityId, u32>,
    /// The last majority religion persists while a city has no majority.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_majority: BTreeMap<CityId, ReligionId>,
    /// Pending hundredths for authored pressure and snapshots predating stock Q8 pressure.
    #[serde(default)]
    pub fractional_pressure: BTreeMap<CityId, BTreeMap<ReligionId, i32>>,
    /// Remainders below one hundredth of pressure, with Game Speed as denominator.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub city_pressure_remainder: BTreeMap<CityId, BTreeMap<ReligionId, u32>>,
    #[serde(default)]
    pub extra_promotions: BTreeMap<UnitId, u32>,
    #[serde(default)]
    pub initialized_units: BTreeSet<UnitId>,
    #[serde(default)]
    pub wonder_rewards: BTreeSet<crate::model::WonderKind>,
    #[serde(default)]
    pub pending_unit_grants: Vec<PendingReligiousUnit>,
    /// Stock symbols chosen by founded religions, including defeated founders.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub religion_symbols: BTreeMap<ReligionId, ReligionSymbol>,
}

pub(crate) fn unit_removed(game: &mut Game, unit: UnitId) {
    let state = &mut game.systems.religion;
    state.promotion_choices.remove(&unit);
    state.extra_promotions.remove(&unit);
    state.initialized_units.remove(&unit);
    state.indulgence_cities.retain(|(id, _)| *id != unit);
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Promote {
        apostle: UnitId,
        promotion: PromotionId,
    },
    ConvertBarbarians {
        apostle: UnitId,
    },
    Condemn {
        military: UnitId,
        religious: UnitId,
    },
    SelectPantheon {
        belief: BeliefId,
    },
    Found {
        prophet: UnitId,
        city: CityId,
        name: String,
        /// Additional founding belief: founder, worship, or enhancer category.
        #[serde(alias = "founder")]
        additional_belief: BeliefId,
        follower: BeliefId,
    },
    FoundWithSymbol {
        prophet: UnitId,
        city: CityId,
        choice: ReligionSymbolChoice,
        additional_belief: BeliefId,
        follower: BeliefId,
    },
    Evangelize {
        apostle: UnitId,
        belief: BeliefId,
    },
    LaunchInquisition {
        apostle: UnitId,
    },
    Spread {
        unit: UnitId,
        city: CityId,
    },
    RemoveHeresy {
        unit: UnitId,
        city: CityId,
    },
    Heal {
        guru: UnitId,
    },
    TheologicalCombat {
        attacker: UnitId,
        defender: UnitId,
    },
    Purchase {
        city: CityId,
        kind: UnitKind,
    },
}
/// Canonical worship building selected by the religion's original founder.
/// Ownership of a city or the founder's current empire majority does not alter it.
pub fn founded_worship_building(
    rules: &Ruleset,
    game: &Game,
    founder: PlayerId,
) -> Option<BuildingKind> {
    game.world
        .religions
        .iter()
        .find(|(_, religion)| religion.founder == founder)?
        .1
        .beliefs
        .iter()
        .filter_map(beliefs::worship_building)
        .find(|&kind| rules.buildings.contains_key(kind))
}
fn has(game: &Game, religion: ReligionId, belief: BeliefId) -> bool {
    game.world
        .religions
        .get(religion)
        .is_some_and(|r| r.beliefs.contains(belief))
}

/// Pantheon founding cost in hundredths of Faith for a resolved Game Speed percentage.
pub fn pantheon_faith_cost(speed_percent: u32) -> i32 {
    let whole_faith = (25 * i64::from(speed_percent) / 100).clamp(1, i64::from(i32::MAX / 100));
    whole_faith as i32 * 100
}

fn available(rules: &Ruleset, game: &Game, belief: BeliefId, category: Category) -> bool {
    belief.category() == category
        && rules.beliefs.contains_key(belief)
        && !game
            .world
            .religions
            .iter()
            .any(|(_, r)| r.beliefs.contains(belief))
        && !game.players.iter().any(|(_, p)| p.pantheon == Some(belief))
}
pub fn majority(city: &City) -> Option<ReligionId> {
    majority_at_population(city, city.population)
}

fn majority_at_population(city: &City, population: u32) -> Option<ReligionId> {
    if let Some(status) = &city.religion_status {
        return status.majority;
    }
    city.religion_followers
        .iter()
        .find_map(|(&id, &n)| (n > population / 2).then_some(id))
}

fn empire_cities(game: &Game, actor: PlayerId) -> impl Iterator<Item = (CityId, &City)> {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(|&id| game.cities.get(id).map(|city| (id, city)))
        .filter(move |(_, city)| city.owner == actor)
}

/// Faith followed by strictly more than half of the player's currently owned cities.
/// Separate from founded faith and from an individual religious unit's faith.
pub fn empire_majority(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    empire_majority_with_secular_city(game, actor, None)
}

pub(crate) fn empire_majority_with_secular_city(
    game: &Game,
    actor: PlayerId,
    secular_city: Option<CityId>,
) -> Option<ReligionId> {
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for (id, city) in empire_cities(game, actor) {
        total += 1;
        if secular_city != Some(id)
            && let Some(religion) = majority(city)
        {
            *counts.entry(religion).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .find_map(|(religion, n)| (n > total / 2).then_some(religion))
}

fn near(game: &Game, a: PlotId, b: PlotId, radius: u32) -> bool {
    game.board.distance(a, b).is_some_and(|n| n <= radius)
}
fn city_center_in_reach(actor: PlayerId, city_owner: PlayerId, distance: Option<u32>) -> bool {
    distance == Some(1) || (distance == Some(0) && city_owner == actor)
}
fn district_is(rules: &Ruleset, key: DistrictKind, base: DistrictKind) -> bool {
    crate::civilization::is_district(rules, key, base)
}
fn building(rules: &Ruleset, game: &Game, city: CityId, key: BuildingKind) -> bool {
    game.cities.get(city).is_some_and(|c| {
        c.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|d| {
                crate::production::district_operational(d)
                    && d.operating_buildings()
                        .any(|actual| crate::civilization::is_building(rules, actual, key))
            })
        })
    })
}

fn has_completed_holy_site(rules: &Ruleset, game: &Game, city: &City) -> bool {
    city.districts.iter().any(|id| {
        game.districts.get(*id).is_some_and(|district| {
            district_is(rules, district.kind, DistrictKind::HolySite)
                && crate::production::district_completed(district)
        })
    })
}

fn has_prophet_founding_wonder(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    include_pillaged: bool,
) -> bool {
    game.world.wonders.iter().any(|(key, &owner_city)| {
        owner_city == city
            && (include_pillaged || !game.world.pillaged_wonders.contains(key))
            && is_prophet_founding_wonder(rules, *key)
    })
}

fn is_prophet_founding_wonder(rules: &Ruleset, key: WonderKind) -> bool {
    rules.wonders.get(key).is_some_and(|wonder| {
        wonder
            .effects
            .contains(&crate::ordinary_content::WonderEffect::ProphetFoundingSite)
    })
}

pub(crate) fn religious_kind(kind: UnitKind) -> bool {
    matches!(
        kind,
        UnitKind::Apostle | UnitKind::Missionary | UnitKind::Inquisitor | UnitKind::Guru
    )
}

fn theological_attacker_ready(unit: &Unit) -> bool {
    matches!(unit.kind, UnitKind::Apostle | UnitKind::Inquisitor)
        && unit.hp > 0
        && unit.attacks_remaining > 0
        && !unit.movement.is_empty()
        && unit.religion.is_some()
}

fn theological_engagement(
    attacker: &Unit,
    defender_owner: PlayerId,
    defender_kind: UnitKind,
    defender_hp: i32,
    defender_embarked: bool,
    edge_price: impl FnOnce() -> Option<crate::MovementPoints>,
) -> bool {
    attacker.owner != defender_owner
        && religious_kind(defender_kind)
        && defender_hp > 0
        && !(attacker.embarked && defender_embarked)
        && edge_price().is_some_and(|price| price <= attacker.movement)
}

fn theological_sanctuary(rules: &Ruleset, game: &Game, actor: PlayerId, tile: &Plot) -> bool {
    tile.city
        .and_then(|id| game.cities.get(id))
        .is_some_and(|c| c.owner != actor)
        || tile
            .district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|d| {
                district_is(rules, d.kind, DistrictKind::Encampment)
                    && game.cities.get(d.city).is_some_and(|c| c.owner != actor)
            })
}

fn unit<'a>(
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
    kind: Option<UnitKind>,
) -> Result<&'a Unit, String> {
    game.units
        .get(id)
        .filter(|u| u.owner == actor && u.hp > 0 && kind.is_none_or(|k| u.kind == k))
        .ok_or_else(|| "owned living religious unit required".into())
}

fn living_major(game: &Game, actor: PlayerId) -> Result<&Player, &'static str> {
    game.players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .ok_or("living major player required")
}

#[derive(Clone, Copy)]
enum SpreadKind {
    Spread,
    RemoveHeresy,
}

fn charged_religious_unit(unit: &Unit) -> bool {
    unit.religion.is_some() && unit.charges > 0 && !unit.movement.is_empty()
}

impl SpreadKind {
    fn ready(self, unit: &Unit) -> bool {
        let allowed = match self {
            Self::Spread => matches!(unit.kind, UnitKind::Missionary | UnitKind::Apostle),
            Self::RemoveHeresy => unit.kind == UnitKind::Inquisitor,
        };
        allowed && charged_religious_unit(unit)
    }

    fn permits(
        self,
        unit: &Unit,
        actor: PlayerId,
        city_owner: PlayerId,
        distance: Option<u32>,
    ) -> bool {
        self.ready(unit)
            && (matches!(self, Self::Spread) || city_owner == actor)
            && city_center_in_reach(actor, city_owner, distance)
    }

    fn stock_target(
        self,
        unit: &Unit,
        plots: &[Option<PlotId>; 7],
        cities: impl Iterator<Item = (CityId, PlayerId, PlotId)>,
    ) -> Option<(usize, CityId)> {
        if !self.ready(unit) {
            return None;
        }
        cities
            .filter_map(|(id, owner, plot)| {
                let rank = plots
                    .iter()
                    .position(|&candidate| candidate == Some(plot))?;
                (owner == unit.owner || rank != 0 && matches!(self, Self::Spread))
                    .then_some((rank, id))
            })
            .min()
    }
}

fn stock_spread_plots(board: &crate::hex::Board, plot: PlotId) -> Option<[Option<PlotId>; 7]> {
    let origin = board.hex(plot)?;
    let [ne, e, se, sw, w, nw] =
        [5, 0, 1, 2, 3, 4].map(|direction| board.id_at(origin.neighbor(direction)));
    Some([Some(plot), ne, e, se, sw, w, nw])
}

pub(crate) struct SpreadPlan {
    unit: UnitId,
    city: CityId,
    religion: ReligionId,
    kind: SpreadKind,
}

fn prepare_spread(
    _rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit_id: UnitId,
    city: CityId,
    kind: SpreadKind,
) -> Result<SpreadPlan, String> {
    let p = living_major(game, actor)?;
    let u = unit(game, actor, unit_id, None)?;
    let c = game.cities.get(city).ok_or("unknown city")?;
    let requirements = "visible city in reach and religious charge required";
    if !p.visible.contains(&c.plot)
        || !kind.permits(u, actor, c.owner, game.board.distance(u.plot, c.plot))
    {
        return Err(requirements.into());
    }
    {
        let plots = stock_spread_plots(&game.board, u.plot).ok_or(requirements)?;
        let cities = game.cities.iter().map(|(id, c)| (id, c.owner, c.plot));
        if kind.stock_target(u, &plots, cities).map(|(_, id)| id) != Some(city) {
            return Err("religious order targets a different city from this plot".into());
        }
    }
    Ok(SpreadPlan {
        unit: unit_id,
        city,
        religion: u.religion.unwrap(),
        kind,
    })
}

pub(crate) struct HealPlan {
    guru: UnitId,
    targets: Vec<UnitId>,
}

fn prepare_heal(game: &Game, actor: PlayerId, guru: UnitId) -> Result<HealPlan, String> {
    living_major(game, actor)?;
    let unit = unit(game, actor, guru, Some(UnitKind::Guru))?;
    let requirements = "guru requires charge and nearby damaged unit of same religion";
    let faith = unit
        .religion
        .filter(|_| charged_religious_unit(unit))
        .ok_or(requirements)?;
    let mut targets = Vec::new();
    let mut damaged = false;
    for (id, target) in game.units.iter() {
        if target.religion == Some(faith)
            && friendly_religious(game, actor, target.owner, target.kind)
            && near(game, unit.plot, target.plot, 1)
        {
            damaged |= target.hp < 100;
            targets.push(id);
        }
    }
    if !damaged {
        return Err(requirements.into());
    }
    Ok(HealPlan { guru, targets })
}

impl HealPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        for id in self.targets {
            let target = game.units.get_mut(id).unwrap();
            target.hp = (target.hp + 40).min(100);
        }
        charge(rules, game, self.guru);
        vec!["religion command completed".into()]
    }
}

struct TheologicalCombatant {
    unit: UnitId,
    owner: PlayerId,
    plot: PlotId,
    religion: ReligionId,
    martyr: bool,
}

impl TheologicalCombatant {
    fn strength(
        &self,
        rules: &Ruleset,
        game: &Game,
        opponent: &Self,
        role: TheologyRole,
    ) -> crate::tactics::CombatStrength {
        let unit = game.units.get(self.unit).unwrap();
        let debater = i32::from(unit.promotions.contains_id(PromotionId::Debater)) * 20;
        let civilization = crate::civilization::complete::religious_strength_bonus(
            rules,
            game,
            unit,
            Some(opponent.owner),
        );
        let aura = crate::unit_auras::strength_bonus(
            rules,
            game,
            self.unit,
            crate::unit_auras::Strength::Religious,
        );
        let alliance =
            crate::diplomacy::alliance_religious_combat_bonus(game, self.owner, opponent.religion);
        let sources = [
            debater,
            civilization,
            aura,
            alliance,
            strength_bonus(rules, game, unit),
            tactical_strength(rules, game, self.unit, opponent.unit, role),
        ];
        let strength = crate::tactics::CombatStrength::from(unit.religious_strength)
            .with_modifiers(sources.into_iter().map(i64::from).sum());
        let wounds = 100 - unit.hp;
        if crate::tactics::ignores_wounded_penalty(game, self.unit) {
            strength
        } else {
            strength.with_injury(
                wounds,
                crate::query::injury_reduction_percent(rules, game, self.owner),
            )
        }
    }
}

pub(crate) struct TheologicalCombatPlan {
    attacker: TheologicalCombatant,
    defender: TheologicalCombatant,
    attack_price: crate::MovementPoints,
}

fn prepare_theological_combat(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
    defender: UnitId,
) -> Result<TheologicalCombatPlan, String> {
    let p = living_major(game, actor)?;
    let a = unit(game, actor, attacker, None)?;
    let b = game.units.get(defender).ok_or("unknown defender")?;
    let attack_price = crate::query::movement::direct_terrain_price(rules, game, attacker, b.plot);
    if !theological_attacker_ready(a)
        || !p.visible.contains(&b.plot)
        || b.religion.is_none()
        || a.religion == b.religion
        || crate::diplomacy::alliance_no_religious_pressure(game, a.owner, b.owner)
        || game
            .board
            .get(b.plot)
            .is_some_and(|tile| theological_sanctuary(rules, game, actor, tile))
        || !theological_engagement(a, b.owner, b.kind, b.hp, b.embarked, || attack_price)
    {
        return Err(
            "reachable visible opposing religious unit and ready apostle or inquisitor required"
                .into(),
        );
    }
    let combatant = |unit, state: &Unit| TheologicalCombatant {
        unit,
        owner: state.owner,
        plot: state.plot,
        religion: state.religion.unwrap(),
        martyr: state.promotions.contains_id(PromotionId::Martyr),
    };
    Ok(TheologicalCombatPlan {
        attacker: combatant(attacker, a),
        defender: combatant(defender, b),
        attack_price: attack_price.unwrap(),
    })
}

pub(crate) enum Plan {
    Promote(ApostlePromotionPlan),
    ConvertBarbarians(HeathenConversionPlan),
    Condemn(CondemnPlan),
    SelectPantheon(PantheonPlan),
    Found(FoundReligionPlan),
    ApostleDecision(ApostleDecisionPlan),
    Spread(SpreadPlan),
    Heal(HealPlan),
    TheologicalCombat(TheologicalCombatPlan),
    Purchase(PurchasePlan),
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan, String> {
    match cmd {
        Command::Promote { apostle, promotion } => {
            ApostlePromotionPlan::prepare(game, actor, *apostle, *promotion).map(Plan::Promote)
        }
        Command::ConvertBarbarians { apostle } => {
            HeathenConversionPlan::prepare(rules, game, actor, *apostle)
                .map(Plan::ConvertBarbarians)
        }
        Command::Condemn {
            military,
            religious,
        } => prepare_condemn(rules, game, actor, *military, *religious).map(Plan::Condemn),
        Command::SelectPantheon { belief } => {
            PantheonPlan::prepare(rules, game, actor, *belief).map(Plan::SelectPantheon)
        }
        Command::Found { .. } | Command::FoundWithSymbol { .. } => {
            FoundReligionPlan::prepare(rules, game, actor, cmd).map(Plan::Found)
        }
        Command::Evangelize { .. } | Command::LaunchInquisition { .. } => {
            ApostleDecisionPlan::prepare(rules, game, actor, cmd).map(Plan::ApostleDecision)
        }
        Command::Spread { unit, city } => {
            prepare_spread(rules, game, actor, *unit, *city, SpreadKind::Spread).map(Plan::Spread)
        }
        Command::RemoveHeresy { unit, city } => {
            prepare_spread(rules, game, actor, *unit, *city, SpreadKind::RemoveHeresy)
                .map(Plan::Spread)
        }
        Command::Heal { guru } => prepare_heal(game, actor, *guru).map(Plan::Heal),
        Command::TheologicalCombat { attacker, defender } => {
            prepare_theological_combat(rules, game, actor, *attacker, *defender)
                .map(Plan::TheologicalCombat)
        }
        Command::Purchase { city, kind } => {
            prepare_purchase(rules, game, actor, *city, *kind).map(Plan::Purchase)
        }
    }
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
        match self {
            Self::Promote(plan) => plan.apply(rules, game),
            Self::ConvertBarbarians(plan) => plan.apply(rules, game),
            Self::Condemn(plan) => plan.apply(rules, game),
            Self::SelectPantheon(plan) => plan.apply(rules, game),
            Self::Found(plan) => plan.apply(rules, game),
            Self::ApostleDecision(plan) => plan.apply(rules, game),
            Self::Spread(plan) => plan.apply(rules, game, actor),
            Self::Heal(plan) => plan.apply(rules, game),
            Self::TheologicalCombat(plan) => plan.apply(rules, game),
            Self::Purchase(plan) => apply_purchase(rules, game, actor, plan),
        }
    }
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    prepare(rules, game, actor, cmd).map(|_| ())
}

fn charge(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
    if u.charges == 0 {
        remove_unit(rules, game, id);
    }
}
/// Largest-remainder proportional followers with a persistent unaffiliated bucket.
pub fn recompute_followers(city: &mut City) {
    recompute_with_secular(city, population_secular_pressure(city.population));
}

fn population_secular_pressure(population: u32) -> i32 {
    i32::try_from(population)
        .unwrap_or(i32::MAX)
        .saturating_mul(50)
}

fn recompute_city_followers(
    game: &mut Game,
    city: CityId,
    secular: i32,
    before: Option<ReligionId>,
) -> Option<ReligionId> {
    let population = game.cities.get(city).unwrap().population;
    recompute_city_followers_from_population(game, city, secular, before, population)
}

fn recompute_city_followers_from_population(
    game: &mut Game,
    city: CityId,
    secular: i32,
    before: Option<ReligionId>,
    previous_population: u32,
) -> Option<ReligionId> {
    initialize_city_religion_status(game, city, before);
    let state = game.cities.get_mut(city).unwrap();
    let previous = majority_signal(state, before, previous_population);
    let previous_followers = std::mem::take(&mut state.religion_followers);
    if recompute_with_secular(state, secular) {
        game.systems.religion.secular_pressure.insert(city, 50);
    }
    crate::research_boosts::religion_city_followers_changed(
        game,
        city,
        previous_population,
        &previous_followers,
    );
    record_majority_transition(game, city, before);
    let state = game.cities.get(city).unwrap();
    state.religion_status.as_ref()?;
    let changed = previous != majority_signal(state, majority(state), state.population);
    if changed {
        crate::systems::retest_after_city_religion_changed(game, state.owner);
    }
    let status = game
        .cities
        .get_mut(city)
        .unwrap()
        .religion_status
        .as_mut()
        .unwrap();
    status
        .majority
        .filter(|&religion| changed && status.initiated.insert(religion))
}

fn majority_signal(
    city: &City,
    majority: Option<ReligionId>,
    population: u32,
) -> (Option<ReligionId>, u32) {
    let followers = if let Some(religion) = majority {
        city.religion_followers.get(&religion).copied().unwrap_or(0)
    } else {
        city.religion_status
            .as_ref()
            .and_then(|status| status.secular_followers)
            .unwrap_or_else(|| {
                // Legacy snapshots omit followers with no religion.
                city.religion_followers
                    .values()
                    .fold(population, |remaining, &n| remaining.saturating_sub(n))
            })
    };
    (majority, followers)
}

fn initialize_city_religion_status(game: &mut Game, city: CityId, majority: Option<ReligionId>) {
    let state = game.cities.get(city).unwrap();
    if state.religion_status.is_some() {
        return;
    }
    let initiated = state
        .religious_pressure
        .keys()
        .copied()
        .filter(|&religion| {
            pressure_raw(state, religion) > 0
                && (majority == Some(religion)
                    || game.systems.religion.converted.contains(&(religion, city)))
        })
        .collect();
    game.cities.get_mut(city).unwrap().religion_status = Some(CityReligionStatus {
        majority,
        initiated,
        ..CityReligionStatus::default()
    });
}

fn record_majority_transition(game: &mut Game, city: CityId, before: Option<ReligionId>) {
    let state = game.cities.get(city).unwrap();
    let real = |religion| game.world.religions.contains(religion);
    let before = before
        .filter(|religion| real(*religion))
        .or_else(|| game.systems.religion.last_majority.get(&city).copied());
    let current = majority(state).filter(|religion| real(*religion));
    if let Some(last) = current.or(before) {
        game.systems.religion.last_majority.insert(city, last);
    }
    if let Some((before, current)) = before.zip(current).filter(|(a, b)| a != b) {
        crate::congress::holy_city_converted(game, city, before, current);
    }
}

fn sync_pressure_buckets(city: &mut City) {
    // Legacy saves have only the map. Its stable ID order is the reconstruction.
    let known: BTreeSet<_> = city.religious_pressure_order.iter().copied().collect();
    city.religious_pressure_order.extend(
        city.religious_pressure
            .keys()
            .filter(|religion| !known.contains(religion))
            .copied(),
    );
}

fn record_pressure_bucket(city: &mut City, religion: ReligionId) {
    sync_pressure_buckets(city);
    if !city.religious_pressure_order.contains(&religion) {
        city.religious_pressure_order.push(religion);
    }
}

const PRESSURE_SCALE: i64 = 256;

fn secular_pressure_raw(city: &City, whole: i32) -> i64 {
    i64::from(whole.max(0)) * PRESSURE_SCALE
        + i64::from(
            city.religion_status
                .as_ref()
                .map_or(0, |status| status.secular_pressure_subunits),
        )
}

fn set_secular_pressure_raw(city: &mut City, raw: i64) -> i32 {
    let raw = raw.clamp(0, i64::from(i32::MAX) * PRESSURE_SCALE + PRESSURE_SCALE - 1);
    city.religion_status
        .as_mut()
        .unwrap()
        .secular_pressure_subunits = (raw % PRESSURE_SCALE) as u8;
    (raw / PRESSURE_SCALE) as i32
}

fn pressure_needed_for_majority(city: &City, religion: Option<ReligionId>, secular: i32) -> i128 {
    let secular = secular_pressure_raw(city, secular);
    let total = i128::from(secular)
        + city
            .religious_pressure
            .keys()
            .map(|&faith| i128::from(pressure_raw(city, faith)))
            .sum::<i128>();
    let population = i128::from(city.population.max(1));
    let even_population = (population + 1) & !1;
    let own = religion.map_or(secular, |faith| pressure_raw(city, faith));
    (total * even_population / population + i128::from(PRESSURE_SCALE) - i128::from(own)).max(0)
}

fn pressure_raw(city: &City, religion: ReligionId) -> i64 {
    let whole = city.religious_pressure.get(&religion).copied().unwrap_or(0);
    let subunits = city
        .religious_pressure_subunits
        .get(&religion)
        .copied()
        .unwrap_or(0);
    i64::from(whole) * PRESSURE_SCALE + i64::from(subunits)
}

fn set_pressure_raw(city: &mut City, religion: ReligionId, raw: i64) {
    if raw > 0 || city.religion_status.is_some() {
        record_pressure_bucket(city, religion);
        let max_subunits = if city.religion_status.is_some() {
            PRESSURE_SCALE - 1
        } else {
            0
        };
        let raw = raw.clamp(0, i64::from(i32::MAX) * PRESSURE_SCALE + max_subunits);
        city.religious_pressure
            .insert(religion, (raw / PRESSURE_SCALE) as i32);
        let subunits = (raw % PRESSURE_SCALE) as u8;
        if subunits > 0 {
            city.religious_pressure_subunits.insert(religion, subunits);
            return;
        }
    } else {
        city.religious_pressure.remove(&religion);
    }
    city.religious_pressure_subunits.remove(&religion);
}

fn subtract_pressure(city: &mut City, religion: ReligionId, whole: i32) {
    let raw = pressure_raw(city, religion);
    if raw > 0 {
        set_pressure_raw(city, religion, raw - i64::from(whole) * PRESSURE_SCALE);
    }
}

fn remove_pressure_bucket(city: &mut City, religion: ReligionId) {
    city.religious_pressure.remove(&religion);
    city.religious_pressure_subunits.remove(&religion);
    if let Some(status) = &mut city.religion_status {
        status.initiated.remove(&religion);
        city.religious_pressure_order.retain(|&id| id != religion);
    }
}

fn evict_competing_pressure(city: &mut City, religion: ReligionId, percent: i32, precise: bool) {
    if percent <= 0 {
        return;
    }
    sync_pressure_buckets(city);
    let competitors: Vec<_> = city
        .religious_pressure
        .keys()
        .copied()
        .filter(|&id| id != religion)
        .collect();
    for id in competitors {
        if percent >= 100 {
            remove_pressure_bucket(city, id);
        } else {
            let raw = pressure_raw(city, id);
            let retained_percent = i64::from(100 - percent);
            let retained = if precise || city.religious_pressure_subunits.contains_key(&id) {
                raw * retained_percent / 100
            } else {
                raw / PRESSURE_SCALE * retained_percent / 100 * PRESSURE_SCALE
            };
            set_pressure_raw(city, id, retained);
        }
    }
}

fn recompute_with_secular(city: &mut City, secular: i32) -> bool {
    sync_pressure_buckets(city);
    if city.religion_status.is_some() {
        return recompute_stock_followers(city, secular);
    }
    city.religious_pressure.retain(|religion, pressure| {
        *pressure > 0 || city.religious_pressure_subunits.contains_key(religion)
    });
    let buckets = std::iter::once((None, i64::from(secular.max(0)) * PRESSURE_SCALE)).chain(
        city.religious_pressure_order.iter().filter_map(|id| {
            let raw = pressure_raw(city, *id);
            (raw > 0).then_some((Some(*id), raw))
        }),
    );
    let total: u128 = buckets.clone().map(|(_, pressure)| pressure as u128).sum();
    if total == 0 {
        city.religion_followers.clear();
        return false;
    }
    let population = u128::from(city.population);
    let mut pieces: Vec<_> = buckets
        .enumerate()
        .map(|(position, (religion, pressure))| {
            let share = population * pressure as u128;
            (religion, share / total, share % total, position)
        })
        .collect();
    let unassigned = population - pieces.iter().map(|piece| piece.1).sum::<u128>();
    pieces.sort_unstable_by_key(|piece| std::cmp::Reverse((piece.2, piece.3)));
    for piece in pieces.iter_mut().take(unassigned as usize) {
        piece.1 += 1;
    }
    city.religion_followers = pieces
        .into_iter()
        .filter_map(|(religion, followers, _, _)| religion.map(|id| (id, followers as u32)))
        .collect();
    false
}

struct PressureFollowers {
    religion: Option<ReligionId>,
    raw: u128,
    followers: u128,
    remainder: u128,
}

fn recompute_stock_followers(city: &mut City, secular: i32) -> bool {
    let mut buckets: Vec<_> = std::iter::once((None, secular_pressure_raw(city, secular)))
        .chain(city.religious_pressure_order.iter().filter_map(|&id| {
            city.religious_pressure
                .contains_key(&id)
                .then(|| (Some(id), pressure_raw(city, id)))
        }))
        .map(|(religion, raw)| PressureFollowers {
            religion,
            raw: raw.max(0) as u128,
            followers: 0,
            remainder: 0,
        })
        .collect();
    let total: u128 = buckets.iter().map(|bucket| bucket.raw).sum();
    let status = city.religion_status.as_mut().unwrap();
    status
        .initiated
        .retain(|id| city.religious_pressure.contains_key(id));
    if total == 0 {
        city.religion_followers.clear();
        city.religious_pressure.clear();
        city.religious_pressure_subunits.clear();
        city.religious_pressure_order.clear();
        status.majority = None;
        status.secular_followers = Some(0);
        status.secular_pressure_subunits = 0;
        status.initiated.clear();
        return true;
    }
    let population = u128::from(city.population);
    let per_follower = total / population.max(1);
    if population > 0 {
        for bucket in &mut buckets {
            // Exact ratios avoid a zero divisor if a synthetic city has less than
            // one pressure subunit per resident.
            let (numerator, denominator) = if per_follower == 0 {
                (bucket.raw * population, total)
            } else {
                (bucket.raw, per_follower)
            };
            bucket.followers = numerator / denominator;
            bucket.remainder = numerator % denominator;
        }
    }
    let assigned: u128 = buckets.iter().map(|bucket| bucket.followers).sum();
    let mut extras: Vec<_> = buckets
        .iter()
        .enumerate()
        .filter_map(|(position, bucket)| {
            (bucket.remainder > 0).then_some((bucket.remainder, position))
        })
        .collect();
    extras.sort_unstable_by(|a, b| b.cmp(a));
    for (_, position) in extras
        .into_iter()
        .take(population.saturating_sub(assigned) as usize)
    {
        buckets[position].followers += 1;
    }
    let assigned: u128 = buckets.iter().map(|bucket| bucket.followers).sum();
    let incumbent = buckets
        .iter()
        .reduce(|incumbent, candidate| {
            if candidate.followers >= incumbent.followers && candidate.raw >= incumbent.raw {
                candidate
            } else {
                incumbent
            }
        })
        .unwrap();
    status.majority = (assigned > 0 && incumbent.followers * 2 >= assigned)
        .then_some(incumbent.religion)
        .flatten();
    status.secular_followers = Some(u32::try_from(buckets[0].followers).unwrap_or(u32::MAX));
    city.religion_followers = buckets
        .into_iter()
        .filter_map(|bucket| {
            bucket
                .religion
                .map(|id| (id, u32::try_from(bucket.followers).unwrap_or(u32::MAX)))
        })
        .collect();
    false
}

fn pressure(game: &mut Game, city: CityId, religion: ReligionId, amount: i32, remove_percent: i32) {
    pressure_by(
        game,
        city,
        religion,
        amount,
        remove_percent,
        None,
        ConversionSource::Passive,
    );
}
fn pressure_by(
    game: &mut Game,
    city: CityId,
    religion: ReligionId,
    amount: i32,
    remove_percent: i32,
    converter: Option<PlayerId>,
    source: ConversionSource,
) -> Option<ReligionId> {
    let before = game.cities.get(city).and_then(majority);
    let initiated = apply_pressure(game, city, religion, amount, remove_percent);
    notify_majority_changed_by(game, city, before, converter, source);
    initiated
}
fn apply_pressure(
    game: &mut Game,
    city: CityId,
    religion: ReligionId,
    amount: i32,
    remove_percent: i32,
) -> Option<ReligionId> {
    effects::initialize_population(game, city);
    let secular = game.systems.religion.secular_pressure[&city];
    let before = game.cities.get(city).and_then(majority);
    let c = game.cities.get_mut(city).unwrap();
    evict_competing_pressure(c, religion, remove_percent, false);
    if amount > 0 {
        let raw = pressure_raw(c, religion);
        set_pressure_raw(c, religion, raw + i64::from(amount) * PRESSURE_SCALE);
    }
    recompute_city_followers(game, city, secular, before)
}
fn notify_majority_changed(game: &mut Game, city: CityId, before: Option<ReligionId>) {
    notify_majority_changed_by(game, city, before, None, ConversionSource::Passive);
}
fn notify_majority_changed_by(
    game: &mut Game,
    city: CityId,
    before: Option<ReligionId>,
    converter: Option<PlayerId>,
    source: ConversionSource,
) {
    let Some(state) = game.cities.get(city) else {
        return;
    };
    let Some(religion) = majority(state) else {
        return;
    };
    // Unchanged-majority calls are not conversions and must not consume histories.
    if before == Some(religion) {
        return;
    }
    let city_owner = state.owner;
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::ReligionConverted {
            actor: converter,
            source,
            city,
            city_owner,
            religion,
        },
    );
    if game.cities.get(city).and_then(majority) == Some(religion)
        && game.systems.religion.converted.insert((religion, city))
        && let Some(founder) = game.world.religions.get(religion).map(|r| r.founder)
    {
        // Exodus belongs to the founded faith's existing first-conversion hook.
        // Semantic converter attribution (e.g. Fez) above does not transfer it.
        crate::environment::religion_converted(game, founder, city);
        if has(game, religion, BeliefId::ReligiousUnity) {
            let owner = game.cities.get(city).unwrap().owner;
            if game
                .players
                .get(owner)
                .is_some_and(|p| p.kind == PlayerKind::CityState)
            {
                *game
                    .players
                    .get_mut(founder)
                    .unwrap()
                    .envoys
                    .entry(owner)
                    .or_default() += 1;
            }
        }
    }
    if let Some(actor) = converter {
        if source == ConversionSource::Spread {
            crate::diplomacy::record_conversion(game, actor, city);
        }
        if game
            .players
            .get(actor)
            .is_some_and(|p| p.religion == Some(religion))
        {
            let holy = game
                .world
                .religions
                .iter()
                .any(|(id, r)| id != religion && r.holy_city == Some(city));
            let war = match source {
                ConversionSource::MilitaryCapture { during_war } => during_war,
                _ => game
                    .cities
                    .get(city)
                    .is_some_and(|c| crate::systems::is_at_war(game, actor, c.owner)),
            };
            crate::environment::conversion_moment_after_dedication(game, actor, city, holy, war);
        }
    }
}
fn wonder_founding_site(rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .and_then(|p| p.wonder.as_ref())
        .is_some_and(|key| {
            game.world.operational_wonder(*key) == Some(city)
                && is_prophet_founding_wonder(rules, *key)
        })
}

impl SpreadPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
        {
            self.apply_stock(rules, game, actor);
        }
        vec!["religion command completed".into()]
    }

    fn apply_stock(self, rules: &Ruleset, game: &mut Game, actor: PlayerId) {
        let Self {
            unit,
            city,
            religion,
            kind,
        } = self;
        let u = game.units.get(unit).unwrap();
        let c = game.cities.get(city).unwrap();
        let multiplier = if c.owner != actor && u.promotions.contains_id(PromotionId::Translator) {
            3
        } else {
            1
        };
        let amount = (i64::from(u.religious_strength) * 2 - (100 - i64::from(u.hp)))
            .max(0)
            .saturating_mul(multiplier)
            .min(i64::from(i32::MAX)) as i32;
        let indulgence = u.promotions.contains_id(PromotionId::IndulgenceVendor);
        let proselytizer = u.promotions.contains_id(PromotionId::Proselytizer);
        let (percent, source) = match kind {
            SpreadKind::Spread => {
                let base = if u.kind == UnitKind::Apostle { 25 } else { 10 };
                (
                    base + i32::from(proselytizer) * 50,
                    ConversionSource::Spread,
                )
            }
            SpreadKind::RemoveHeresy => {
                let el_escorial = game.players.get(actor).is_some_and(|p| {
                    crate::civilization::traits::has(
                        rules,
                        p,
                        crate::civilization::traits::Trait::ElEscorial,
                    )
                });
                (
                    75 + i32::from(el_escorial) * 25,
                    ConversionSource::RemoveHeresy,
                )
            }
        };
        initialize_population(game, city);
        evict_competing_pressure(game.cities.get_mut(city).unwrap(), religion, percent, true);
        if percent >= 100 {
            clear_competing_pressure_carry(game, city, religion);
        }
        let initiated = pressure_by(game, city, religion, amount, 0, Some(actor), source);
        if matches!(kind, SpreadKind::Spread) && initiated == Some(religion) {
            if indulgence {
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .add_generated_gold_saturating(10000);
            }
            if crate::diplomacy::has_suzerain_ability(
                game,
                actor,
                crate::diplomacy::SuzerainAbility::Fez,
            ) {
                let population = i64::from(game.cities.get(city).unwrap().population);
                let speed = i64::from(crate::environment::speed_percent(game));
                let science = (population * 20 * speed / 100 * 100).min(i64::from(i32::MAX)) as i32;
                crate::research::credit_yields(rules, game, actor, science, 0);
            }
        }
        charge(rules, game, unit);
    }
}

fn clear_competing_pressure_carry(game: &mut Game, city: CityId, religion: ReligionId) {
    let state = &mut game.systems.religion;
    if let Some(carry) = state.fractional_pressure.get_mut(&city) {
        carry.retain(|id, _| *id == religion);
    }
    if let Some(carry) = state.city_pressure_remainder.get_mut(&city) {
        carry.retain(|id, _| *id == religion);
    }
}

struct TheologicalDamage {
    attacker: i32,
    defender: i32,
}

impl TheologicalDamage {
    fn roll(
        rules: &Ruleset,
        game: &mut Game,
        attacker: &TheologicalCombatant,
        defender: &TheologicalCombatant,
    ) -> Self {
        use crate::tactics::{CombatDamageRoll, roll_damage_base};

        let attack_strength = attacker.strength(rules, game, defender, TheologyRole::Attacker);
        let defense_strength = defender.strength(rules, game, attacker, TheologyRole::Defender);
        let attack_roll = roll_damage_base(&mut game.rng.gameplay);
        let defense_roll = roll_damage_base(&mut game.rng.gameplay);
        {
            Self {
                attacker: CombatDamageRoll::from_fixed_strengths(
                    defense_strength,
                    attack_strength,
                    defense_roll,
                )
                .against_unit(),
                defender: CombatDamageRoll::from_fixed_strengths(
                    attack_strength,
                    defense_strength,
                    attack_roll,
                )
                .against_unit(),
            }
            .resolve_mutual_defeat(
                game.units.get(attacker.unit).unwrap().hp,
                game.units.get(defender.unit).unwrap().hp,
            )
        }
    }

    fn resolve_mutual_defeat(mut self, attacker_hp: i32, defender_hp: i32) -> Self {
        let attacker_overkill = self.attacker - attacker_hp;
        let defender_overkill = self.defender - defender_hp;
        if attacker_overkill >= 0 && defender_overkill >= 0 {
            if attacker_overkill <= defender_overkill {
                self.attacker = attacker_hp - 1;
            } else {
                self.defender = defender_hp - 1;
            }
        }
        self
    }
}

impl TheologicalCombatPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            attacker: a,
            defender: b,
            attack_price,
        } = self;

        let attacker = a.unit;
        let defender = b.unit;
        let mut events = Vec::new();
        let stock_may_advance = Self::fewer_than_two_combatants(rules, game, b.plot);
        let damage = TheologicalDamage::roll(rules, game, &a, &b);
        let result = [
            CombatResultDamage::unit(game.units.get(attacker).unwrap().hp, damage.attacker),
            CombatResultDamage::unit(game.units.get(defender).unwrap().hp, damage.defender),
        ];
        let moves_after_attack = crate::tactics::moves_after_attacking(game, attacker);
        game.units.get_mut(defender).unwrap().hp -= damage.defender;
        let unit = game.units.get_mut(attacker).unwrap();
        unit.hp -= damage.attacker;
        unit.attacks_remaining -= 1;
        unit.mark_attack();
        let attacker_defeated = unit.hp <= 0;
        let remaining = if !attacker_defeated && (unit.attacks_remaining > 0 || moves_after_attack)
        {
            let budget = unit.movement;
            let price = if crate::query::movement::theological_zone_of_control(
                rules, game, attacker, b.plot,
            ) {
                let maximum = crate::query::unit_stats(rules, game, attacker)
                    .unwrap()
                    .movement;
                attack_price.max(maximum)
            } else {
                attack_price
            };
            budget.spend(price)
        } else {
            crate::MovementPoints::ZERO
        };
        game.units.get_mut(attacker).unwrap().movement = remaining;
        let defender_defeated = game.units.get(defender).unwrap().hp <= 0;
        {
            let defeat = if attacker_defeated {
                Some((&a, &b))
            } else if defender_defeated {
                Some((&b, &a))
            } else {
                None
            };
            if let Some((loser, _)) = defeat {
                if loser.martyr {
                    crate::culture::create_martyr_relic(game, loser.owner, loser.plot);
                }
                remove_unit(rules, game, loser.unit);
            }
            if !attacker_defeated
                && stock_may_advance
                && !Self::advance_blocked(rules, game, &a, b.plot)
            {
                Self::advance(rules, game, &a, b.plot);
                events.extend(crate::tactics::on_unit_enter_without_capture(
                    rules, game, attacker,
                ));
                crate::geography::unit_moved(rules, game, attacker);
                promotions::visit_pilgrim_waypoint(game, attacker, b.plot);
                crate::engine::emit_game_event(
                    game,
                    crate::engine::GameEvent::UnitMoved {
                        actor: a.owner,
                        unit: attacker,
                        from: a.plot,
                        to: b.plot,
                    },
                );
            }
            if let Some((loser, winner)) = defeat {
                let winner_plot = game.units.get(winner.unit).unwrap().plot;
                theological_defeat_pressure(game, winner_plot, winner, loser);
            }
        }
        record_stock_combat(game, b.plot, [a.owner, b.owner], result);
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::TheologicalCombat {
                actor: a.owner,
                attacker,
                defender,
                defender_owner: b.owner,
                defender_killed: !game.units.contains(defender),
                plot: b.plot,
            },
        );
        events.push("religion command completed".into());
        events
    }

    fn advance(rules: &Ruleset, game: &mut Game, attacker: &TheologicalCombatant, to: PlotId) {
        let unit = game.units.get(attacker.unit).unwrap();
        let embarked = crate::bridges::embarked_after(rules, game, unit, to);
        let unit = game.units.relocate(attacker.unit, to).unwrap();
        unit.mark_activity();
        unit.embarked = embarked;
    }

    fn fewer_than_two_combatants(rules: &Ruleset, game: &Game, to: PlotId) -> bool {
        game.units
            .iter()
            .filter(|(_, unit)| {
                unit.plot == to
                    && unit.hp > 0
                    && (unit.religious_strength > 0
                        || rules
                            .units
                            .get(unit.kind)
                            .is_some_and(|def| !def.attack_modes.is_empty()))
            })
            .nth(1)
            .is_none()
    }

    fn advance_blocked(
        rules: &Ruleset,
        game: &Game,
        attacker: &TheologicalCombatant,
        to: PlotId,
    ) -> bool {
        let at_war = |owner| crate::systems::is_at_war(game, attacker.owner, owner);
        if crate::query::movement::enemy_defensible_district(rules, game, attacker.owner, to) {
            return true;
        }

        let unit = game.units.get(attacker.unit).unwrap();
        let layer = crate::query::OccupancyLayer::for_unit(rules, unit.kind, unit.embarked);
        let team = game.players.get(attacker.owner).unwrap().team;
        game.units.iter().any(|(id, other)| {
            other.plot == to
                && other.hp > 0
                && other.owner != attacker.owner
                && crate::query::OccupancyLayer::for_unit(rules, other.kind, other.embarked)
                    == layer
                && (at_war(other.owner)
                    || unit.religious_strength > 0
                        && other.religious_strength > 0
                        && other
                            .religion
                            .is_some_and(|religion| religion != attacker.religion)
                        && !(team.is_some()
                            && game
                                .players
                                .get(other.owner)
                                .is_some_and(|p| p.team == team)))
                && crate::visibility::unit_visible(rules, game, attacker.owner, id)
        })
    }
}

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match prepare(rules, game, actor, &cmd) {
        Ok(plan) => plan.apply(rules, game, actor),
        Err(error) => vec![format!("rejected religion command: {error}")],
    }
}

pub(crate) fn restore_legacy_stock_passive_pressure(game: &mut Game) {
    let state = &game.systems.religion;
    if state.fractional_pressure.is_empty() && state.city_pressure_remainder.is_empty() {
        return;
    }
    let speed = i64::from(crate::environment::speed_percent(game));
    let state = &mut game.systems.religion;
    let mut carried: BTreeMap<_, BTreeMap<_, _>> = std::mem::take(&mut state.fractional_pressure)
        .into_iter()
        .map(|(city, pressures)| {
            let numerators = pressures
                .into_iter()
                .map(|(religion, hundredths)| (religion, i64::from(hundredths) * speed))
                .collect();
            (city, numerators)
        })
        .collect();
    for (city, remainders) in std::mem::take(&mut state.city_pressure_remainder) {
        let pressures = carried.entry(city).or_default();
        for (religion, remainder) in remainders {
            *pressures.entry(religion).or_default() += i64::from(remainder);
        }
    }
    for (city, pressures) in carried {
        let mut additions = pressures
            .into_iter()
            .map(|(religion, numerator)| (religion, numerator * PRESSURE_SCALE / (100 * speed)))
            .filter(|(_, raw)| *raw > 0)
            .peekable();
        if additions.peek().is_none() || !game.cities.contains(city) {
            continue;
        }
        effects::initialize_population(game, city);
        let secular = game.systems.religion.secular_pressure[&city];
        let state = game.cities.get_mut(city).unwrap();
        let before = majority(state);
        for (religion, raw) in additions {
            set_pressure_raw(state, religion, pressure_raw(state, religion) + raw);
        }
        // Reconstruct saved followers without publishing a new conversion.
        let population = state.population;
        let previous_followers = std::mem::take(&mut state.religion_followers);
        recompute_with_secular(state, secular);
        let current = majority(state);
        if let Some(religion) = current {
            state
                .religion_status
                .as_mut()
                .unwrap()
                .initiated
                .insert(religion);
        }
        if let Some(religion) = current.or(before) {
            game.systems.religion.last_majority.insert(city, religion);
        }
        crate::research_boosts::religion_city_followers_changed(
            game,
            city,
            population,
            &previous_followers,
        );
    }
}

fn settle_stock_passive_pressure(game: &mut Game, city: CityId, religion: ReligionId, raw: i64) {
    effects::initialize_population(game, city);
    let secular = game.systems.religion.secular_pressure[&city];
    let state = game.cities.get_mut(city).unwrap();
    let before = majority(state);
    set_pressure_raw(state, religion, pressure_raw(state, religion) + raw);
    recompute_city_followers(game, city, secular, before);
    notify_majority_changed(game, city, before);
}

/// Spread only the active founder's religion. Each city's current majority is
/// read when that source is reached, including in cities owned by other players.
pub(crate) fn settle_passive_spread(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> bool {
    use crate::civilization::traits::{Trait, has as has_trait};

    {
        restore_legacy_stock_passive_pressure(game);
    }
    let Some(religion) = game
        .players
        .get(actor)
        .filter(|player| player.alive)
        .and_then(|player| player.religion)
    else {
        return false;
    };
    let Some(faith) = game
        .world
        .religions
        .get(religion)
        .filter(|r| r.founder == actor)
    else {
        return false;
    };
    let range = if faith.beliefs.contains(BeliefId::ItinerantPreachers) {
        13
    } else {
        10
    };
    let holy_city = faith.holy_city;
    let geometry = game.board.geometry();
    let cities: Vec<_> = game
        .players
        .iter()
        .flat_map(|(_, player)| player.cities.iter().copied())
        .map(|id| {
            let center = game
                .cities
                .get(id)
                .filter(|city| city.plot.index() < game.board.plots.len())
                .and_then(|city| geometry.distance_point(city.plot));
            (id, center)
        })
        .collect();
    let mut trade_pressure: BTreeMap<(CityId, CityId), i64> = BTreeMap::new();
    let mut operating_edges = BTreeSet::new();
    let route_base = { PRESSURE_SCALE };
    for (_, route) in game.trade_routes.iter() {
        if !route.is_operating(game) || (!operating_edges.insert((route.origin, route.destination)))
        {
            continue;
        }
        let modifier = if game
            .players
            .get(route.owner)
            .is_some_and(|p| has_trait(rules, p, Trait::Dharma))
        {
            100
        } else {
            0
        };
        *trade_pressure
            .entry((route.origin, route.destination))
            .or_default() += route_base + route_base * modifier / 100;
        let reverse_base = route_base / 2;
        *trade_pressure
            .entry((route.destination, route.origin))
            .or_default() += reverse_base + reverse_base * modifier / 100;
    }

    // A trade neighbor may appear more than once in the rosters. Keep each
    // occurrence so that pressure is applied in the original roster order.
    let mut trade_roster = Vec::new();
    if !trade_pressure.is_empty() {
        trade_roster.extend(
            cities
                .iter()
                .enumerate()
                .map(|(index, &(id, _))| (id, index)),
        );
        trade_roster.sort_unstable();
    }

    let speed = i64::from(crate::environment::speed_percent(game));
    let mut changed = false;
    let mut recipients = Vec::new();
    for &(source, source_center) in &cities {
        let Some(city) = game
            .cities
            .get(source)
            .filter(|city| majority(city) == Some(religion))
        else {
            continue;
        };
        let source_owner = city.owner;
        let source_player = game.players.get(source_owner).unwrap();
        let scripture_bonus = if source_player
            .religion
            .is_some_and(|faith| has(game, faith, BeliefId::Scripture))
        {
            if source_player
                .technologies
                .contains(&crate::research::membership::TechnologyId::Printing)
            {
                50
            } else {
                25
            }
        } else {
            0
        };
        let has_district = has_completed_holy_site(rules, game, city);
        let has_site = has_district || has_prophet_founding_wonder(rules, game, source, true);
        let jerusalem = (has_district || (has_site))
            && crate::diplomacy::has_suzerain_ability(
                game,
                source_owner,
                crate::diplomacy::SuzerainAbility::Jerusalem,
            );
        let base = if holy_city == Some(source) || jerusalem {
            4
        } else if has_site {
            2
        } else {
            1
        };
        let prayers_bonus = match city.production.as_ref() {
            Some(Production::Project(ProjectKind::HolySitePrayers)) => 100,
            _ => 0,
        };
        let percent = crate::diplomacy::religious_pressure_percent(game, source)
            + scripture_bonus
            + prayers_bonus;
        let amount = {
            let modified = base * PRESSURE_SCALE * i64::from(percent) / 100;
            (modified * 100 / speed).clamp(0, i64::from(i32::MAX))
        };
        recipients.clear();
        if let Some(source_center) = source_center.filter(|_| amount > 0) {
            for (index, &(destination, center)) in cities.iter().enumerate() {
                if destination != source
                    && center.is_some_and(|center| {
                        geometry.distance_between_points(source_center, center) <= range
                    })
                {
                    recipients.push((index, amount));
                }
            }
        }
        for (&(_, destination), &trade) in
            trade_pressure.range((source, CityId(0))..=(source, CityId(u32::MAX)))
        {
            if destination == source {
                continue;
            }
            let first = trade_roster.partition_point(|&(id, _)| id < destination);
            for &(_, index) in trade_roster[first..]
                .iter()
                .take_while(|&&(id, _)| id == destination)
            {
                match recipients.binary_search_by_key(&index, |&(index, _)| index) {
                    Ok(position) => recipients[position].1 += trade,
                    Err(position) => recipients.insert(position, (index, trade)),
                }
            }
        }

        // Finish this source before reading any later city's majority.
        for &(index, pressure) in &recipients {
            let destination = cities[index].0;
            if !crate::diplomacy::ignores_foreign_religious_pressure(game, destination, religion)
                && !crate::diplomacy::alliance_blocks_religious_pressure(
                    game,
                    destination,
                    religion,
                )
            {
                settle_stock_passive_pressure(game, destination, religion, pressure);
                changed = true;
            }
        }
    }
    changed
}

#[cfg(test)]
mod passive_spread_tests {
    use super::*;

    #[test]
    fn trade_pressure_preserves_roster_occurrences_and_direction() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(
            &rules,
            crate::setup::GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let founder = PlayerId(0);
        let neighbor = PlayerId(1);
        for owner in [founder, neighbor] {
            let player = game.players.get_mut(owner).unwrap();
            player.civilization = None;
            player.leader = None;
        }
        game.board.wrap_x = true;
        let mut add_city = |owner, plot| {
            game.cities.insert(City {
                owner,
                plot,
                population: 4,
                ..Default::default()
            })
        };
        let source = add_city(founder, PlotId(0));
        let nearby = add_city(neighbor, PlotId(game.board.width - 1));
        let far = add_city(neighbor, PlotId(game.board.width / 2));
        let invalid_center = add_city(neighbor, PlotId(u32::MAX));
        let unrostered = add_city(neighbor, PlotId(1));
        let absent = CityId(u32::MAX);
        game.players.get_mut(founder).unwrap().cities = vec![source];
        game.players.get_mut(neighbor).unwrap().cities =
            vec![far, nearby, absent, far, invalid_center, nearby];
        let faith = game.world.religions.insert(Religion {
            founder,
            holy_city: Some(source),
            ..Default::default()
        });
        game.players.get_mut(founder).unwrap().religion = Some(faith);
        add_pressure(&mut game, source, faith, 6_000);

        for (owner, origin, destination) in [
            (founder, source, far),
            (founder, source, far),
            (neighbor, far, source),
            (founder, source, nearby),
            (founder, source, invalid_center),
            (founder, source, unrostered),
            (founder, source, absent),
            (founder, source, source),
        ] {
            let trader = game.units.insert(Unit {
                owner,
                kind: UnitKind::Trader,
                hp: 100,
                ..Default::default()
            });
            game.trade_routes.insert(crate::trade::TradeRoute {
                owner,
                origin,
                destination,
                trader,
                path: Vec::new(),
                path_domains: Vec::new(),
                path_index: 0,
                returning: true,
                elapsed_turns: 0,
                started_turn: None,
            });
        }

        assert!(settle_passive_spread(&rules, &mut game, founder));
        for (city, expected) in [
            (source, 6_000),
            (nearby, 10),
            (far, 3),
            (invalid_center, 1),
            (unrostered, 0),
        ] {
            assert_eq!(
                pressure_raw(game.cities.get(city).unwrap(), faith),
                expected * PRESSURE_SCALE,
                "pressure for {city:?}"
            );
        }
    }
}

pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    reconcile(game);
    promotions::refresh_pilgrims(rules, game);
    grant_pending_units(rules, game);
    for city in game.cities.ids().collect::<Vec<_>>() {
        let old = game.systems.religion.population[&city];
        on_population_changed(game, city, old);
    }
    vec![]
}
/// Direct city yields from local religious effects.
/// Religious Community Gold is reported by Trade Route yield queries.
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    beliefs::city_yields(rules, game, city)
}
pub fn plot_yields(rules: &Ruleset, game: &Game, owner: PlayerId, plot: PlotId) -> Yields {
    beliefs::plot_yields(rules, game, owner, plot)
}
pub(crate) fn pagoda_favor(rules: &Ruleset, game: &Game, actor: PlayerId) -> i64 {
    game.cities
        .iter()
        .filter(|(id, c)| c.owner == actor && building(rules, game, *id, BuildingKind::Pagoda))
        .count() as i64
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    settle_end_turn(rules, game);
    settle_recurring_income(rules, game, actor);
    settle_passive_spread(rules, game, actor);
    vec![]
}

pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game) {
    grant_pending_units(rules, game);
    promotions::refresh_pilgrims(rules, game);
}

pub(crate) fn settle_recurring_income(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let alliance = crate::diplomacy::alliance_religious_faith(game, actor);
    let founder = founder_recurring_yields(rules, game, actor);
    let _difficulty = crate::setup::game_difficulty::modifiers(game, actor);

    let satyagraha = { crate::civilization::complete::stock_satyagraha_faith(rules, game, actor) };
    let p = game.players.get_mut(actor).unwrap();
    let gold_percent = { 0 };
    credit_founder_gold(p, founder.gold, gold_percent);
    {
        credit_stock_recurring_faith(
            p,
            0,
            i64::from(alliance) + i64::from(founder.faith) + satyagraha,
        );
    }
}

pub(crate) fn credit_founder_gold(player: &mut Player, founder: i32, percent: i32) {
    player.add_generated_gold_saturating(crate::query::apply_percent(founder, percent));
}

pub(crate) fn credit_stock_recurring_faith(
    player: &mut Player,
    city_q8: i64,
    national_hundredths: i64,
) {
    if !player.in_anarchy() {
        let national = crate::model::stock_q8_from_cents(national_hundredths);
        player.faith.add_stock_q8(city_q8.saturating_add(national));
    }
}
/// Pure founder income; Science/Culture are sampled with ordinary settlement inputs.
pub fn founder_recurring_yields(rules: &Ruleset, game: &Game, actor: PlayerId) -> Yields {
    crate::modifier::founder_recurring_yields(rules, game, actor)
}

pub(crate) use beliefs::righteousness_worship_discount;
pub use beliefs::{
    allows_building_faith_purchase, amenities, border_growth_percent, follower_belief_active,
    great_person_bonus, housing, population_growth_percent, worship_building_allowed,
};

/// Validate canonical cross references without inventing omitted beliefs or followers.
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    symbols::validate_symbols(rules, game)?;
    if game
        .systems
        .religion
        .pending_unit_grants
        .iter()
        .any(|reward| {
            reward
                .religion
                .is_some_and(|religion| !game.world.religions.contains(religion))
        })
    {
        return Err("pending religious reward has missing religion".into());
    }
    for (&id, choices) in &game.systems.religion.promotion_choices {
        if game
            .units
            .get(id)
            .is_none_or(|u| u.kind != UnitKind::Apostle)
            || choices.is_empty()
            || choices.len() != choices.iter().collect::<BTreeSet<_>>().len()
            || choices
                .iter()
                .any(|promotion| !APOSTLE_PROMOTIONS.contains(promotion))
        {
            return Err("invalid pending apostle promotion".into());
        }
    }
    if game
        .systems
        .religion
        .last_majority
        .iter()
        .any(|(city, religion)| {
            !game.cities.contains(*city) || !game.world.religions.contains(*religion)
        })
    {
        return Err("invalid last city majority religion".into());
    }
    if game
        .systems
        .religion
        .secular_pressure
        .iter()
        .any(|(id, n)| *n < 0 || !game.cities.contains(*id))
        || game
            .systems
            .religion
            .fractional_pressure
            .iter()
            .any(|(id, rs)| {
                !game.cities.contains(*id)
                    || rs
                        .iter()
                        .any(|(r, n)| !game.world.religions.contains(*r) || !(0..100).contains(n))
            })
        || game
            .systems
            .religion
            .city_pressure_remainder
            .iter()
            .any(|(id, rs)| {
                !game.cities.contains(*id)
                    || rs.iter().any(|(religion, remainder)| {
                        !game.world.religions.contains(*religion)
                            || *remainder >= crate::environment::speed_percent(game)
                    })
            })
    {
        return Err("invalid persistent city pressure".into());
    }
    let mut claimed = BeliefSet::default();
    for (_, p) in game.players.iter() {
        if let Some(belief) = p.pantheon
            && !claimed.insert(belief)
        {
            return Err("duplicate pantheon".into());
        }
    }
    let mut beliefs_claimed = BeliefSet::default();
    for (_, r) in game.world.religions.iter() {
        if !game.players.contains(r.founder)
            || r.holy_city.is_some_and(|id| !game.cities.contains(id))
        {
            return Err("religion has dangling founder/holy city".into());
        }
        for belief in r.beliefs.iter() {
            if !beliefs_claimed.insert(belief) {
                return Err("duplicate religion belief".into());
            }
        }
    }
    for (_, c) in game.cities.iter() {
        let mut buckets = BTreeSet::new();
        if c.religious_pressure_order
            .iter()
            .any(|id| !game.world.religions.contains(*id) || !buckets.insert(*id))
        {
            return Err("invalid religious pressure bucket order".into());
        }
        let follower_limit =
            u64::from(c.population) * if c.religion_status.is_some() { 2 } else { 1 };
        if c.religion_followers
            .values()
            .map(|&n| u64::from(n))
            .sum::<u64>()
            > follower_limit
            || c.religious_pressure
                .iter()
                .any(|(id, p)| *p < 0 || !game.world.religions.contains(*id))
            || c.religious_pressure_subunits
                .iter()
                .any(|(id, subunits)| *subunits == 0 || !c.religious_pressure.contains_key(id))
            || c.religion_status.as_ref().is_some_and(|status| {
                status
                    .majority
                    .is_some_and(|id| !c.religion_followers.contains_key(&id))
                    || status
                        .initiated
                        .iter()
                        .any(|id| !c.religious_pressure.contains_key(id))
            })
        {
            return Err("invalid city religion state".into());
        }
    }
    if game
        .systems
        .religion
        .dar_e_mehr_since
        .keys()
        .any(|id| !game.cities.contains(*id))
    {
        return Err("Dar-e Mehr age references unknown city".into());
    }
    if game
        .units
        .iter()
        .filter_map(|(_, unit)| unit.religion)
        .chain(game.units.unplaced_religions())
        .any(|id| !game.world.religions.contains(id))
    {
        return Err("unit references unknown religion".into());
    }
    Ok(())
}

/// Notify creation/repair, preserving the canonical era through capture and serialization.
pub fn building_completed(game: &mut Game, city: CityId, key: BuildingKind) {
    if key == BuildingKind::DarEMehr {
        game.systems.religion.surviving_dar_e_mehr.remove(&city);
        game.systems
            .religion
            .dar_e_mehr_since
            .insert(city, game.world.era);
    }
}
pub fn building_repaired(game: &mut Game, city: CityId, key: BuildingKind) {
    if key == BuildingKind::DarEMehr && game.systems.religion.surviving_dar_e_mehr.remove(&city) {
        return;
    }
    building_completed(game, city, key);
}
fn strength_bonus(rules: &Ruleset, game: &Game, u: &Unit) -> i32 {
    use crate::modifier::Effect;
    let modifier_bonus: i32 =
        crate::query::unit_modifier_effects(rules, game, u, crate::rules::UnitClass::Religious)
            .filter_map(|effect| {
                if let Effect::ReligiousStrength(n) = *effect {
                    Some(n)
                } else {
                    None
                }
            })
            .sum();
    let governor = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == u.owner && (c.plot == u.plot || c.territory.contains(&u.plot)))
        .map(|(id, _)| crate::diplomacy::religious_strength_bonus(game, id))
        .max()
        .unwrap_or(0);
    use crate::modifier::recipient::{
        Modifier, UnitCondition, UnitDefinitionCondition, UnitModifier,
    };
    let typed: i32 =
        crate::ordinary_content::ActivePolicySources::definitions(rules, game, u.owner, None)
            .flat_map(|(_, policy)| &policy.modifiers)
            .filter_map(|modifier| {
                let Modifier::Unit(UnitModifier::ReligiousStrength(adjustment)) = modifier else {
                    return None;
                };
                adjustment
                    .conditions
                    .iter()
                    .all(|condition| match condition {
                        UnitCondition::Owner(condition) => condition.matches(game, u.owner),
                        UnitCondition::Definition(UnitDefinitionCondition::Kind(kind)) => {
                            u.kind == *kind
                        }
                        UnitCondition::Definition(UnitDefinitionCondition::Class(class)) => rules
                            .units
                            .get(u.kind)
                            .is_some_and(|unit| unit.class == *class),
                        UnitCondition::Definition(UnitDefinitionCondition::Domain(domain)) => rules
                            .units
                            .get(u.kind)
                            .is_some_and(|unit| unit.domain == *domain),
                        UnitCondition::Terrain(terrain) => game
                            .board
                            .get(u.plot)
                            .is_some_and(|plot| plot.terrain == *terrain),
                        UnitCondition::InOwnedOrAlliedTerritory => game
                            .board
                            .get(u.plot)
                            .and_then(|plot| plot.owner)
                            .is_some_and(|owner| {
                                owner == u.owner
                                    || game
                                        .diplomacy
                                        .relation(u.owner, owner)
                                        .is_some_and(|r| r.alliance)
                            }),
                        UnitCondition::OtherThanSourceUnit
                        | UnitCondition::WithinSourceRadius(_) => false,
                    })
                    .then_some(adjustment.value)
            })
            .sum();
    modifier_bonus + governor + typed
}
