use super::*;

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

    fn base_cost(self, rules: &Ruleset) -> Option<i64> {
        let base = rules.units.get(self.key())?.faith_cost;
        (base > 0).then_some(i64::from(base))
    }
}

pub fn purchase_cost(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> Option<i32> {
    let c = game.cities.get(city)?;
    let religion = majority(c)?;
    let kind = PurchaseKind::parse(kind)?;
    quote(
        rules,
        game,
        c.owner,
        city,
        religion,
        kind,
        kind.base_cost(rules)?,
    )
}

fn quote(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    religion: ReligionId,
    kind: PurchaseKind,
    base: i64,
) -> Option<i32> {
    let key = kind.key();
    let count = i64::from(
        game.systems
            .religion
            .purchase_counts
            .get(&actor)
            .and_then(|v| v.get(key))
            .copied()
            .unwrap_or(0),
    );
    let mut cost = base
        + if kind == PurchaseKind::WarriorMonk {
            0
        } else {
            count * 500
        };
    cost = cost
        * i64::from((100 - crate::government::purchase_discount(rules, game, actor, true)).max(0))
        / 100;
    let wonder_discount: i32 = crate::ordinary_content::wonder_effects(rules, game, actor)
        .filter_map(|(_, _, effect)| match effect {
            crate::ordinary_content::WonderEffect::ReligiousUnitPurchaseDiscount(
                discounted,
                percent,
            ) if discounted == key => Some(*percent),
            _ => None,
        })
        .sum();
    cost = cost * i64::from((100 - wonder_discount).max(0)) / 100;
    if kind == PurchaseKind::WarriorMonk {
        cost =
            cost * i64::from(
                (100 - crate::diplomacy::citystate_unit_purchase_discount(game, city)).max(0),
            ) / 100;
    }
    cost = cost * i64::from(crate::environment::speed_percent(game)) / 100;
    if has(game, religion, "holy_order")
        && effective_religion(game, actor) == Some(religion)
        && matches!(kind, PurchaseKind::Missionary | PurchaseKind::Apostle)
    {
        cost = cost * 70 / 100;
    }
    let policy = crate::ordinary_content::unit_production_cost_percent(rules, game, actor, key);
    i32::try_from(cost * i64::from(100 + policy) / 100).ok()
}

struct Eligibility<'a> {
    majority: Option<ReligionId>,
    holy_site: bool,
    required_building: bool,
    inquisitions: &'a BTreeSet<ReligionId>,
    warrior_monks: bool,
    faith: i32,
}

impl Eligibility<'_> {
    fn assess(
        self,
        rules: &Ruleset,
        kind: PurchaseKind,
        price: impl FnOnce(ReligionId, i64) -> Option<i32>,
    ) -> Result<(ReligionId, i32), &'static str> {
        let religion = self.majority.ok_or("city requires a majority religion")?;
        if !self.holy_site || !self.required_building {
            return Err("active Holy Site and shrine/temple required");
        }
        if kind == PurchaseKind::Inquisitor && !self.inquisitions.contains(&religion) {
            return Err("religion has not launched an inquisition");
        }
        if kind == PurchaseKind::WarriorMonk && !self.warrior_monks {
            return Err("Warrior Monks belief required");
        }
        let base = kind.base_cost(rules).ok_or("unsupported religious unit")?;
        let cost = price(religion, base).ok_or("unsupported religious unit")?;
        if self.faith < cost {
            return Err("insufficient faith");
        }
        Ok((religion, cost))
    }
}

pub(super) fn center_slot_open<'a>(mut kinds: impl Iterator<Item = &'a str>) -> bool {
    !kinds.any(religious_kind)
}

pub(super) fn live_quote(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
    faith: i32,
    kind: PurchaseKind,
) -> Result<(ReligionId, i32), &'static str> {
    let eligibility = Eligibility {
        majority: majority(c),
        holy_site: holy_site(rules, game, city),
        required_building: building(rules, game, city, kind.required_building()),
        inquisitions: &game.systems.religion.inquisitions,
        warrior_monks: kind == PurchaseKind::WarriorMonk
            && follower_belief_active(rules, game, city, "warrior_monks"),
        faith,
    };
    eligibility.assess(rules, kind, |religion, base| {
        quote(rules, game, c.owner, city, religion, kind, base)
    })
}

pub(crate) struct PurchasePlan {
    city: CityId,
    kind: PurchaseKind,
    religion: ReligionId,
    cost: i32,
    plot: PlotId,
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
    let plot = if kind == PurchaseKind::WarriorMonk {
        crate::query::deployment_plot(rules, game, city, kind.key())
            .ok_or("no legal Warrior Monk deployment")?
    } else {
        if !center_slot_open(
            game.units
                .iter()
                .filter(|(_, u)| u.plot == c.plot)
                .map(|(_, u)| u.kind.as_str()),
        ) {
            return Err("religious unit occupies city".into());
        }
        c.plot
    };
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
    let id = crate::engine::create_unit_in_city(rules, game, actor, kind, plan.plot, plan.city);
    game.units.get_mut(id).unwrap().religion = Some(plan.religion);
    game.players.get_mut(actor).unwrap().faith -= plan.cost;
    *game
        .systems
        .religion
        .purchase_counts
        .entry(actor)
        .or_default()
        .entry(kind.into())
        .or_default() += 1;
    if let Some(stats) = crate::query::unit_stats(rules, game, id) {
        game.units
            .get_mut(id)
            .unwrap()
            .reset_movement(stats.movement);
    }
    vec!["religion command completed".into()]
}

/// A known slot makes the order available even if an earlier destination is hidden.
/// Conditional choices depend on a possible slot under fog.
pub(super) fn observed(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    v: &Observation,
    city: CityId,
    c: &City,
    facts: &CityReligionFacts,
    kind: PurchaseKind,
) -> Option<bool> {
    let eligibility = Eligibility {
        majority: v.city_majorities.get(&city).copied().flatten(),
        holy_site: facts.holy_site,
        required_building: facts.active_buildings.contains(kind.required_building()),
        inquisitions: &v.inquisitions,
        warrior_monks: facts.warrior_monks,
        faith: v.faith,
    };
    eligibility
        .assess(rules, kind, |_, _| {
            facts.prices.get(kind.key()).copied().flatten()
        })
        .ok()?;
    if kind == PurchaseKind::WarriorMonk {
        return crate::query::construction::observed_deployment(rules, o, city, c, kind.key());
    }
    center_slot_open(
        o.units
            .iter()
            .filter(|(_, u)| u.plot == c.plot)
            .map(|(_, u)| u.kind.as_str()),
    )
    .then_some(!o.visible.contains(&c.plot))
}
