use super::*;
use crate::{
    engine::{GameEvent, emit_game_event},
    environment::{HistoricMoment, historic_moment},
    ordinary_content::{PolicyEffect, active_policy_effects},
};

pub(super) const EVANGELIZE_CHARGES: u32 = 3;

pub(super) fn inquisition_charges<'a>(mut effects: impl Iterator<Item = &'a PolicyEffect>) -> u32 {
    if effects.any(|effect| *effect == PolicyEffect::InquisitionOneCharge) {
        1
    } else {
        3
    }
}

pub(super) fn founded_religion(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    game.players
        .get(actor)?
        .religion
        .filter(|&id| {
            game.world
                .religions
                .get(id)
                .is_some_and(|religion| religion.founder == actor)
        })
        .or_else(|| {
            game.world
                .religions
                .iter()
                .find_map(|(id, religion)| (religion.founder == actor).then_some(id))
        })
}

pub(super) fn stock_inquisition_launch(
    game: &Game,
    actor: PlayerId,
    unit: &Unit,
) -> Option<ReligionId> {
    if unit.kind != "apostle" || unit.movement.is_empty() {
        return None;
    }
    founded_religion(game, actor).filter(|id| !game.systems.religion.inquisitions.contains(id))
}

pub(super) fn evangelize_category_open(religion: &Religion, category: Category) -> bool {
    matches!(
        category,
        Category::Founder | Category::Worship | Category::Enhancer
    ) && !religion
        .beliefs
        .iter()
        .any(|key| definition(key).is_some_and(|belief| belief.category == category))
}

pub(super) fn city_claims_plot(city: &City, plot: PlotId) -> bool {
    city.plot == plot || city.territory.contains(&plot)
}

fn founder_apostle_ready(
    game: &Game,
    actor: PlayerId,
    unit: &Unit,
    religion: &Religion,
    charges: u32,
) -> bool {
    religion.founder == actor
        && unit.charges >= charges
        && (game
            .board
            .get(unit.plot)
            .is_some_and(|p| p.owner == Some(actor))
            || game
                .cities
                .iter()
                .any(|(_, city)| city.owner == actor && city_claims_plot(city, unit.plot)))
}

enum Effect {
    Evangelize {
        belief: &'static str,
        completed: bool,
    },
    LaunchInquisition {
        retained_charges: Option<u32>,
    },
}

pub(crate) struct ApostleDecisionPlan {
    actor: PlayerId,
    apostle: UnitId,
    religion: ReligionId,
    effect: Effect,
}

impl ApostleDecisionPlan {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
    ) -> Result<Self, String> {
        let apostle = match *command {
            Command::Evangelize { apostle, .. } | Command::LaunchInquisition { apostle } => apostle,
            _ => unreachable!("apostle decision requires its own command"),
        };
        living_major(game, actor)?;
        let unit = unit(game, actor, apostle, Some("apostle"))?;
        if matches!(command, Command::LaunchInquisition { .. })
            && rules.id == crate::content::STOCK_RULESET_ID
        {
            let religion = stock_inquisition_launch(game, actor, unit).ok_or(
                "movable Apostle and an unused Inquisition for the founded religion required",
            )?;
            if !game
                .board
                .get(unit.plot)
                .is_some_and(|plot| plot.owner == Some(actor))
            {
                return Err("Inquisition requires owned territory".into());
            }
            let charges = inquisition_charges(active_policy_effects(rules, game, actor));
            if unit.charges < charges {
                return Err("Apostle has insufficient charges to launch an Inquisition".into());
            }
            let retained_charges = (charges < EVANGELIZE_CHARGES && unit.charges > charges)
                .then(|| unit.charges - charges);
            return Ok(Self {
                actor,
                apostle,
                religion,
                effect: Effect::LaunchInquisition { retained_charges },
            });
        }
        let religion = unit.religion.ok_or("unit has no religion")?;
        let faith = game.world.religions.get(religion);
        let effect = match command {
            Command::Evangelize { belief, .. } => {
                let faith = faith.ok_or("unknown religion")?;
                let belief = definition(belief).ok_or("unsupported belief")?;
                if !founder_apostle_ready(game, actor, unit, faith, EVANGELIZE_CHARGES)
                    || !evangelize_category_open(faith, belief.category)
                    || !available(rules, game, belief.key, belief.category)
                {
                    return Err("evangelize requires founder apostle with three charges and an unfilled belief category".into());
                }
                Effect::Evangelize {
                    belief: belief.key,
                    // The inherited Pantheon is stored alongside the religion's four beliefs.
                    completed: faith.beliefs.len() == 4,
                }
            }
            Command::LaunchInquisition { .. } => {
                let charges = inquisition_charges(active_policy_effects(rules, game, actor));
                if !faith
                    .is_some_and(|faith| founder_apostle_ready(game, actor, unit, faith, charges))
                    || game.systems.religion.inquisitions.contains(&religion)
                {
                    return Err("founder apostle with sufficient charges required".into());
                }
                Effect::LaunchInquisition {
                    retained_charges: None,
                }
            }
            _ => unreachable!("apostle decision requires its own command"),
        };
        Ok(Self {
            actor,
            apostle,
            religion,
            effect,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            apostle,
            religion,
            effect,
        } = self;
        let completed = match effect {
            Effect::Evangelize { belief, completed } => {
                game.world
                    .religions
                    .get_mut(religion)
                    .unwrap()
                    .beliefs
                    .insert(belief.into());
                remove_unit(rules, game, apostle);
                completed
            }
            Effect::LaunchInquisition { retained_charges } => {
                game.systems.religion.inquisitions.insert(religion);
                if let Some(charges) = retained_charges {
                    let unit = game.units.get_mut(apostle).unwrap();
                    unit.charges = charges;
                    unit.movement = crate::MovementPoints::ZERO;
                    unit.resume_attention();
                } else if rules.id == crate::content::STOCK_RULESET_ID {
                    crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, apostle);
                } else {
                    remove_unit(rules, game, apostle);
                }
                false
            }
        };
        if completed {
            emit_game_event(game, GameEvent::ReligionCompleted { actor, religion });
            historic_moment(game, actor, HistoricMoment::ReligionCompleted);
        }
        vec!["religion command completed".into()]
    }
}
