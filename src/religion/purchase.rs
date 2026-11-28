use super::*;
use crate::civilization::traits::{Trait, has as has_trait};

mod placement;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurchaseKind {
    Missionary,
    Apostle,
    Guru,
    Inquisitor,
    WarriorMonk,
}

impl PurchaseKind {
    pub(super) const ALL: [Self; 5] = [
        Self::Missionary,
        Self::Apostle,
        Self::Guru,
        Self::Inquisitor,
        Self::WarriorMonk,
    ];

    pub(super) fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Missionary => "missionary",
            Self::Apostle => "apostle",
            Self::Guru => "guru",
            Self::Inquisitor => "inquisitor",
            Self::WarriorMonk => "warrior_monk",
        }
    }

    fn required_building(self) -> &'static str {
        match self {
            Self::Missionary => "shrine",
            _ => "temple",
        }
    }
}

pub fn purchase_cost(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> Option<i32> {
    let c = game.cities.get(city)?;
    let kind = PurchaseKind::parse(kind)?;
    let religion = majority(c);
    if religion.is_none() && requires_city_majority(rules, kind) {
        return None;
    }
    quote(rules, game, c.owner, city, religion, kind)
}

fn requires_city_majority(_rules: &Ruleset, kind: PurchaseKind) -> bool {
    kind != PurchaseKind::WarriorMonk
}

fn quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    _religion: Option<ReligionId>,
    kind: PurchaseKind,
) -> Option<i32> {
    let key = kind.key();
    let wonder_discount: i32 = crate::ordinary_content::wonder_effects(rules, game, actor)
        .filter_map(|(_, _, effect)| match effect {
            crate::ordinary_content::WonderEffect::ReligiousUnitPurchaseDiscount(
                discounted,
                percent,
            ) if discounted == key => Some(*percent),
            _ => None,
        })
        .sum();
    {
        let holy_order = if matches!(kind, PurchaseKind::Missionary | PurchaseKind::Apostle) {
            let eligible_faith = apostle_decisions::founded_religion(game, actor).or_else(|| {
                game.players
                    .get(actor)
                    .filter(|player| has_trait(rules, player, Trait::ReligiousConvert))
                    .and_then(|_| empire_majority(game, actor))
            });
            eligible_faith.is_some_and(|id| has(game, id, BeliefId::HolyOrder))
        } else {
            false
        };
        let discount = wonder_discount.saturating_add(if holy_order { 30 } else { 0 });
        return crate::query::stock_special_faith_unit_cost(
            rules,
            game,
            actor,
            Some(city),
            key,
            discount,
        );
    }
}

struct Eligibility {
    majority: Option<ReligionId>,
    required_building: Result<(), &'static str>,
    inquisition: bool,
    warrior_monks: bool,
    faith: FaithBalance,
}

impl Eligibility {
    fn assess(
        self,
        rules: &Ruleset,
        kind: PurchaseKind,
        price: impl FnOnce(Option<ReligionId>) -> Option<i32>,
    ) -> Result<(Option<ReligionId>, i32), &'static str> {
        if self.majority.is_none() && requires_city_majority(rules, kind) {
            return Err("city requires a majority religion");
        }
        self.required_building?;
        if kind == PurchaseKind::Inquisitor && !self.inquisition {
            return Err("player has not launched an inquisition");
        }
        if kind == PurchaseKind::WarriorMonk && !self.warrior_monks {
            return Err("Warrior Monks belief required");
        }
        let cost = price(self.majority).ok_or("unsupported religious unit")?;
        if !self.faith.can_afford(cost) {
            return Err("insufficient faith");
        }
        Ok((self.majority, cost))
    }
}

pub(super) fn stock_required_building(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    kind: PurchaseKind,
) -> bool {
    let required = kind.required_building();
    city.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .flat_map(District::intact_buildings)
        .any(|building| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::Building,
                building,
                required,
            )
        })
}

fn stock_warrior_monks_available(rules: &Ruleset, game: &Game, city: &City) -> bool {
    if !game
        .players
        .get(city.owner)
        .is_some_and(|owner| has_trait(rules, owner, Trait::Dharma))
    {
        return majority(city).is_some_and(|id| has(game, id, BeliefId::WarriorMonks));
    }
    let mut enabling = game
        .world
        .religions
        .iter()
        .filter(|(_, religion)| religion.beliefs.contains_id(BeliefId::WarriorMonks))
        .peekable();
    enabling.peek().is_some()
        && enabling.all(|(id, _)| {
            city.religion_followers
                .get(&id)
                .is_some_and(|count| *count > 0)
        })
}

pub(super) fn live_quote(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
    faith: FaithBalance,
    kind: PurchaseKind,
) -> Result<(Option<ReligionId>, i32), &'static str> {
    let majority = majority(c);
    let required_building = {
        stock_required_building(rules, game, c, kind)
            .then_some(())
            .ok_or(if kind == PurchaseKind::Missionary {
                "intact Shrine required"
            } else {
                "intact Temple required"
            })
    };
    let inquisition = || {
        let religion = { apostle_decisions::founded_religion(game, c.owner) };
        religion.is_some_and(|id| game.systems.religion.inquisitions.contains(&id))
    };
    let eligibility = Eligibility {
        majority,
        required_building,
        inquisition: kind == PurchaseKind::Inquisitor && inquisition(),
        warrior_monks: kind == PurchaseKind::WarriorMonk && {
            stock_warrior_monks_available(rules, game, c)
        },
        faith,
    };
    eligibility.assess(rules, kind, |religion| {
        quote(rules, game, c.owner, city, religion, kind)
    })
}

pub(crate) struct PurchasePlan {
    city: CityId,
    kind: PurchaseKind,
    religion: Option<ReligionId>,
    cost: i32,
    plot: Option<PlotId>,
}

fn assess_purchase(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    kind: &str,
) -> Result<PurchasePlan, String> {
    let c = game
        .cities
        .get(city)
        .filter(|c| c.owner == actor)
        .ok_or("owned city required")?;
    let kind = PurchaseKind::parse(kind).ok_or("unsupported religious unit")?;
    let faith = game.players.get(actor).ok_or("insufficient faith")?.faith;
    let (religion, cost) = live_quote(rules, game, city, c, faith, kind)?;
    let plot = { placement::stock_purchase_plot(rules, game, city, c, kind)? };
    let religion = religion
        .or_else(|| apostle_decisions::founded_religion(game, actor))
        .or_else(|| empire_majority(game, actor));
    Ok(PurchasePlan {
        city,
        kind,
        religion,
        cost,
        plot,
    })
}

pub fn purchase_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    kind: &str,
) -> Result<(), String> {
    assess_purchase(rules, game, actor, city, kind).map(|_| ())
}

pub(crate) fn prepare_purchase(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    kind: &str,
) -> Result<PurchasePlan, String> {
    game.players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .ok_or("living major player required")?;
    assess_purchase(rules, game, actor, city, kind)
}

pub(crate) fn apply_purchase(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plan: PurchasePlan,
) -> Vec<String> {
    let kind = plan.kind.key();

    {
        game.players.get_mut(actor).unwrap().faith.spend(plan.cost);
    }
    let Some(religion) = plan.religion else {
        return vec!["religion command completed".into()];
    };
    let id = if let Some(plot) = plan.plot {
        let id = crate::engine::create_unit_in_city(rules, game, actor, kind, plot, plan.city);
        game.units.get_mut(id).unwrap().religion = Some(religion);
        id
    } else {
        crate::formation_production::pricing::record_city_unit(rules, game, actor, kind);
        crate::lifecycle::create_unplaced_religious_unit(rules, game, actor, kind, religion)
    };
    {
        if plan.kind == PurchaseKind::WarriorMonk {
            crate::tactics::award_stock_city_training_experience(rules, game, plan.city, id);
        }
        crate::tactics::on_unit_created(rules, game, id);
    }
    {
        if let Some(unit) = game.units.get_mut(id) {
            unit.movement = crate::MovementPoints::ZERO;
            unit.resume_attention();
        } else if plan.kind == PurchaseKind::WarriorMonk {
            game.units.unplaced_mut(id).unwrap().reset_readiness(
                crate::model::UnplacedUnitReadiness {
                    movement: crate::MovementPoints::ZERO,
                    attacks_remaining: 1,
                },
            );
        }
    }
    if plan.plot.is_none() {
        return vec![format!(
            "City {} purchased {kind} without a legal deployment slot",
            plan.city.0
        )];
    }
    vec!["religion command completed".into()]
}
