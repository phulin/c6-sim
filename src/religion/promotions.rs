use super::*;
pub fn apostle_promotions() -> [&'static str; 9] {
    [
        "orator",
        "proselytizer",
        "translator",
        "pilgrim",
        "indulgence_vendor",
        "heathen_conversion",
        "debater",
        "martyr",
        "chaplain",
    ]
}
pub fn promotion_choices(game: &Game, id: UnitId) -> Vec<String> {
    game.systems
        .religion
        .promotion_choices
        .get(&id)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|key| {
            game.units
                .get(id)
                .is_some_and(|u| !u.promotions.contains(key))
        })
        .collect()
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
            .insert("martyr".into());
    }
    let all = apostle_promotions();
    let yerevan = crate::diplomacy::has_suzerain_ability(
        game,
        actor,
        crate::diplomacy::SuzerainAbility::Yerevan,
    );
    let used = game
        .systems
        .religion
        .promotion_cycle
        .entry(actor)
        .or_default();
    if all
        .iter()
        .filter(|k| {
            game.units
                .get(id)
                .is_none_or(|u| !u.promotions.contains(**k))
        })
        .all(|k| used.contains(*k))
    {
        used.clear();
    }
    let mut pool: Vec<String> = all
        .into_iter()
        .filter(|k| {
            !used.contains(*k)
                && game
                    .units
                    .get(id)
                    .is_none_or(|u| !u.promotions.contains(*k))
        })
        .map(String::from)
        .collect();
    let mut choices = vec![];
    if yerevan {
        choices = apostle_promotions()
            .into_iter()
            .filter(|k| {
                game.units
                    .get(id)
                    .is_none_or(|u| !u.promotions.contains(*k))
            })
            .map(String::from)
            .collect();
    } else {
        while !pool.is_empty() && choices.len() < 3 {
            let n = game.rng.gameplay.below(pool.len() as u32).unwrap() as usize;
            choices.push(pool.remove(n));
        }
    }
    game.systems.religion.promotion_choices.insert(id, choices);
}
pub(super) fn validate_promotion(
    game: &Game,
    actor: PlayerId,
    id: UnitId,
    key: &str,
) -> Result<(), String> {
    let u = unit(game, actor, id, Some("apostle"))?;
    if u.movement.is_empty()
        || u.promotions.contains(key)
        || !promotion_choices(game, id).iter().any(|k| k == key)
    {
        return Err("available apostle promotion required".into());
    }
    Ok(())
}
pub(super) fn promote(rules: &Ruleset, game: &mut Game, id: UnitId, key: String) {
    let u = game.units.get_mut(id).unwrap();
    u.promotions.insert(key.clone());
    if key == "orator" {
        u.charges += 2;
    }
    u.mark_activity();
    u.movement = crate::MovementPoints::ZERO;
    let actor = u.owner;
    game.systems
        .religion
        .promotion_cycle
        .entry(actor)
        .or_default()
        .insert(key);
    game.systems.religion.promotion_choices.remove(&id);
    let remaining = game
        .systems
        .religion
        .extra_promotions
        .entry(id)
        .or_default();
    if *remaining > 0 {
        *remaining -= 1;
        offer(rules, game, actor, id);
    }
}
pub(super) fn validate_conversion(
    _rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<(), String> {
    let u = unit(game, actor, id, Some("apostle"))?;
    if u.charges == 0
        || u.movement.is_empty()
        || !u.promotions.contains("heathen_conversion")
        || !game.units.iter().any(|(_, v)| {
            game.players
                .get(v.owner)
                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                && near(game, u.plot, v.plot, 1)
                && game.players.get(actor).unwrap().visible.contains(&v.plot)
        })
    {
        return Err("adjacent visible barbarian and Heathen Conversion charge required".into());
    }
    Ok(())
}
pub(super) fn convert_barbarians(rules: &Ruleset, game: &mut Game, actor: PlayerId, id: UnitId) {
    let plot = game.units.get(id).unwrap().plot;
    let visible = game.players.get(actor).unwrap().visible.clone();
    let ids: Vec<_> = game
        .units
        .iter()
        .filter(|(_, v)| {
            game.players
                .get(v.owner)
                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                && near(game, plot, v.plot, 1)
                && visible.contains(&v.plot)
        })
        .map(|(id, _)| id)
        .collect();
    for i in ids {
        crate::engine::transfer_unit(rules, game, i, actor).expect("validated living recipient");
    }
    charge(rules, game, id);
}
pub(super) fn can_condemn_with(rules: &Ruleset, unit: &Unit) -> bool {
    !unit.movement.is_empty()
        && unit.attacks_remaining > 0
        && rules.units.get(&unit.kind).is_some_and(|d| {
            !matches!(
                d.class,
                crate::rules::UnitClass::Civilian
                    | crate::rules::UnitClass::Religious
                    | crate::rules::UnitClass::Support
            )
        })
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
        || !religious_kind(&b.kind)
        || b.owner == actor
        || a.plot != b.plot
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
                if let Some(p) = city.religious_pressure.get_mut(&religion) {
                    *p = (*p - 125).max(0);
                }
                recompute_with_secular(city, secular);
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
        u.promotions.insert("martyr".into());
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
    u.promotions.contains("pilgrim") && !u.promotions.contains("pilgrim_visited")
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
