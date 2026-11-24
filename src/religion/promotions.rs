use super::*;

pub(super) const APOSTLE_PROMOTIONS: [PromotionId; 9] = [
    PromotionId::Orator,
    PromotionId::Proselytizer,
    PromotionId::Translator,
    PromotionId::Pilgrim,
    PromotionId::IndulgenceVendor,
    PromotionId::HeathenConversion,
    PromotionId::Debater,
    PromotionId::Martyr,
    PromotionId::Chaplain,
];

pub fn apostle_promotions() -> [&'static str; 9] {
    APOSTLE_PROMOTIONS.map(PromotionId::key)
}
pub fn promotion_choices(game: &Game, id: UnitId) -> Vec<String> {
    game.units
        .get(id)
        .into_iter()
        .flat_map(|unit| unacquired_promotion_choices(game, id, unit))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn unacquired_promotion_choices<'a>(
    game: &'a Game,
    id: UnitId,
    unit: &'a Unit,
) -> impl Iterator<Item = &'a str> {
    game.systems
        .religion
        .promotion_choices
        .get(&id)
        .into_iter()
        .flatten()
        .filter(|&key| !unit.promotions.contains(key))
        .map(String::as_str)
}
fn grants_martyr(rules: &Ruleset, game: &Game, actor: PlayerId) -> bool {
    crate::ordinary_content::wonder_effects(rules, game, actor).any(|(_, _, effect)| {
        *effect == crate::ordinary_content::WonderEffect::ApostleMartyrPromotion
    })
}
pub(super) fn offer(rules: &Ruleset, game: &mut Game, actor: PlayerId, id: UnitId) {
    if grants_martyr(rules, game, actor) {
        game.units
            .get_mut(id)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Martyr);
    }
    let yerevan = crate::diplomacy::has_suzerain_ability(
        game,
        actor,
        crate::diplomacy::SuzerainAbility::Yerevan,
    );
    let unit = game.units.get(id);
    let unacquired = APOSTLE_PROMOTIONS
        .into_iter()
        .filter(|&promotion| unit.is_none_or(|u| !u.promotions.contains_id(promotion)));
    let used = game
        .systems
        .religion
        .promotion_cycle
        .entry(actor)
        .or_default();
    if unacquired
        .clone()
        .all(|promotion| used.contains(promotion.key()))
    {
        used.clear();
    }
    let choices = if yerevan {
        unacquired.map(|promotion| promotion.key().into()).collect()
    } else {
        let mut pool: Vec<_> = unacquired
            .filter(|promotion| !used.contains(promotion.key()))
            .collect();
        let mut choices = Vec::new();
        while !pool.is_empty() && choices.len() < 3 {
            let n = game.rng.gameplay.below(pool.len() as u32).unwrap() as usize;
            choices.push(pool.remove(n).key().into());
        }
        choices
    };
    game.systems.religion.promotion_choices.insert(id, choices);
}
pub(super) fn promotion_ready(unit: &Unit, key: &str) -> bool {
    !unit.movement.is_empty() && !unit.promotions.contains(key)
}

pub(super) fn promotion_available(game: &Game, id: UnitId, unit: &Unit, key: &str) -> bool {
    promotion_ready(unit, key)
        && game
            .systems
            .religion
            .promotion_choices
            .get(&id)
            .is_some_and(|choices| choices.iter().any(|choice| choice == key))
}

pub(crate) struct ApostlePromotionPlan {
    apostle: UnitId,
    actor: PlayerId,
    promotion: String,
}

impl ApostlePromotionPlan {
    pub(crate) fn prepare(
        game: &Game,
        actor: PlayerId,
        apostle: UnitId,
        promotion: &str,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        let u = unit(game, actor, apostle, Some("apostle"))?;
        if !promotion_available(game, apostle, u, promotion) {
            return Err("available apostle promotion required".into());
        }
        Ok(Self {
            apostle,
            actor,
            promotion: promotion.into(),
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let u = game.units.get_mut(self.apostle).unwrap();
        if let Some(promotion) = PromotionId::from_key(&self.promotion) {
            if promotion == PromotionId::Orator {
                u.charges += 2;
            }
            u.promotions.insert_id(promotion);
        } else {
            u.promotions.insert(self.promotion.clone());
        }
        u.mark_activity();
        u.movement = crate::MovementPoints::ZERO;
        let state = &mut game.systems.religion;
        state
            .promotion_cycle
            .entry(self.actor)
            .or_default()
            .insert(self.promotion);
        state.promotion_choices.remove(&self.apostle);
        let remaining = state.extra_promotions.entry(self.apostle).or_default();
        if *remaining > 0 {
            *remaining -= 1;
            offer(rules, game, self.actor, self.apostle);
        }
        vec!["religion command completed".into()]
    }
}

pub(super) fn heathen_conversion_ready(u: &Unit) -> bool {
    u.charges > 0
        && !u.movement.is_empty()
        && u.promotions.contains_id(PromotionId::HeathenConversion)
}

pub(crate) struct HeathenConversionPlan {
    apostle: UnitId,
    actor: PlayerId,
    targets: Vec<UnitId>,
}

impl HeathenConversionPlan {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        apostle: UnitId,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        let u = unit(game, actor, apostle, Some("apostle"))?;
        let requirements = "adjacent visible barbarian and Heathen Conversion charge required";
        if !heathen_conversion_ready(u) {
            return Err(requirements.into());
        }
        let mut targets = Vec::new();
        for (id, target) in game.units.iter() {
            if game
                .players
                .get(target.owner)
                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                && near(game, u.plot, target.plot, 1)
                && crate::visibility::unit_visible(rules, game, actor, id)
            {
                crate::lifecycle::check_unit_transfer(
                    game,
                    id,
                    actor,
                    &crate::lifecycle::UnitTransfer::Exhaust,
                )?;
                targets.push(id);
            }
        }
        if targets.is_empty() {
            return Err(requirements.into());
        }
        Ok(Self {
            apostle,
            actor,
            targets,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        for target in self.targets {
            crate::engine::transfer_unit(rules, game, target, self.actor)
                .expect("unit transfer already checked");
        }
        charge(rules, game, self.apostle);
        vec!["religion command completed".into()]
    }
}

pub(super) fn can_condemn_with(rules: &Ruleset, unit: &Unit) -> bool {
    !unit.movement.is_empty()
        && unit.attacks_remaining > 0
        && rules.units.get(unit.kind.as_str()).is_some_and(|d| {
            !matches!(
                d.class,
                crate::rules::UnitClass::Civilian
                    | crate::rules::UnitClass::Religious
                    | crate::rules::UnitClass::Support
            )
        })
}

pub(super) fn condemn_target(unit: &Unit, owner: PlayerId, kind: &str, plot: PlotId) -> bool {
    owner != unit.owner && plot == unit.plot && religious_kind(kind)
}

pub(crate) struct CondemnPlan {
    military: UnitId,
    religious: UnitId,
    actor: PlayerId,
    target_plot: PlotId,
    target_religion: Option<ReligionId>,
}

pub(crate) fn prepare_condemn(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    military: UnitId,
    religious: UnitId,
) -> Result<CondemnPlan, String> {
    let p = living_major(game, actor)?;
    let a = unit(game, actor, military, None)?;
    let b = game.units.get(religious).ok_or("unknown religious unit")?;
    if !can_condemn_with(rules, a)
        || !condemn_target(a, b.owner, &b.kind, b.plot)
        || (!crate::systems::is_at_war(game, actor, b.owner)
            && !b.religion.is_some_and(|religion| {
                crate::congress::can_condemn_at_peace(game, actor, religion)
            }))
        || !p.visible.contains(&b.plot)
    {
        return Err("visible foreign religious unit on the same tile, war or Congress authorization, and military action required".into());
    }
    Ok(CondemnPlan {
        military,
        religious,
        actor,
        target_plot: b.plot,
        target_religion: b.religion,
    })
}

impl CondemnPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        if let Some(religion) = self.target_religion {
            crate::congress::on_condemn(game, self.actor, religion);
            let cities: Vec<_> = game
                .cities
                .iter()
                .filter(|(_, c)| near(game, c.plot, self.target_plot, 6))
                .map(|(id, _)| id)
                .collect();
            for c in cities {
                super::effects::initialize_population(game, c);
                let secular = game.systems.religion.secular_pressure[&c];
                let before = game.cities.get(c).and_then(majority);
                let city = game.cities.get_mut(c).unwrap();
                subtract_pressure(city, religion, 125);
                recompute_city_followers(game, c, secular, before);
                notify_majority_changed_by(
                    game,
                    c,
                    before,
                    Some(self.actor),
                    ConversionSource::Condemn,
                );
            }
        }
        remove_unit(rules, game, self.religious);
        let a = game.units.get_mut(self.military).unwrap();
        a.attacks_remaining -= 1;
        a.mark_attack();
        a.movement = crate::MovementPoints::ZERO;
        vec!["religion command completed".into()]
    }
}
/// Pilgrim is a one-time reward upon reaching a natural wonder; call after movement/upkeep.
pub fn refresh_pilgrims(rules: &Ruleset, game: &mut Game) {
    let owners: BTreeSet<_> = game
        .players
        .ids()
        .filter(|actor| grants_martyr(rules, game, *actor))
        .collect();
    for (_, u) in game
        .units
        .iter_mut()
        .filter(|(_, u)| u.kind == "apostle" && owners.contains(&u.owner))
    {
        u.promotions.insert_id(PromotionId::Martyr);
    }

    let empty: Vec<_> = game
        .systems
        .religion
        .promotion_choices
        .keys()
        .copied()
        .filter(|id| promotion_choices(game, *id).is_empty())
        .collect();
    for id in empty {
        if let Some(owner) = game.units.get(id).map(|u| u.owner) {
            offer(rules, game, owner, id);
        }
    }
    let ids: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| pilgrim_can_visit(u) && pilgrim_site(game, u.plot))
        .map(|(id, _)| id)
        .collect();
    for id in ids {
        claim_pilgrim_visit(game.units.get_mut(id).unwrap());
    }
}

fn pilgrim_can_visit(u: &crate::model::Unit) -> bool {
    u.promotions.contains_id(PromotionId::Pilgrim) && !u.promotions.contains("pilgrim_visited")
}

fn pilgrim_site(game: &Game, plot: crate::ids::PlotId) -> bool {
    std::iter::once(plot)
        .chain(game.board.neighbors(plot))
        .any(|id| game.board.get(id).is_some_and(|p| p.wonder.is_some()))
}

fn claim_pilgrim_visit(u: &mut crate::model::Unit) {
    u.charges += 3;
    u.promotions.insert("pilgrim_visited".into());
}

pub(super) fn visit_pilgrim_waypoint(game: &mut Game, id: UnitId, plot: crate::ids::PlotId) {
    if game.units.get(id).is_some_and(pilgrim_can_visit) && pilgrim_site(game, plot) {
        claim_pilgrim_visit(game.units.get_mut(id).unwrap());
    }
}
