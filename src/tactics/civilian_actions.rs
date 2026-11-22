use super::*;

pub(crate) struct CapturePlan {
    actor: PlayerId,
    unit: UnitId,
    target: UnitId,
    plot: PlotId,
}

pub(crate) fn prepare_capture(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    target: UnitId,
) -> Result<CapturePlan, String> {
    command_player(game, actor, false)?;
    CapturePlan::prepare_for_player(rules, game, actor, unit, target)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

impl CapturePlan {
    pub(super) fn prepare_for_player(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        target: UnitId,
    ) -> Option<Self> {
        let attacker = game.units.get(unit)?;
        if attacker.owner != actor
            || attacker.hp <= 0
            || attacker.movement.is_empty()
            || !military(rules, attacker)
            || is_escorted(game, unit)
        {
            return None;
        }

        let victim = game.units.get(target)?;
        let plot = victim.plot;
        if !capturable_civilian(rules, game, target)
            || !crate::visibility::unit_visible(rules, game, actor, target)
            || !crate::systems::is_at_war(game, actor, victim.owner)
            || game
                .board
                .distance(attacker.plot, plot)
                .is_none_or(|d| d > 1)
            || crate::cliffs::blocked_for(rules, game, attacker, plot)
            || !capture_approach(rules, game, attacker, plot)
        {
            return None;
        }

        let deck = crate::bridges::deck(rules, game, plot);
        let victim_on_deck = crate::bridges::deck_unit(rules, &victim.kind, victim.embarked);
        let same_surface = |u: &Unit| {
            !deck || crate::bridges::deck_unit(rules, &u.kind, u.embarked) == victim_on_deck
        };
        if !same_surface(attacker)
            || game.units.iter().any(|(id, occupant)| {
                id != unit
                    && occupant.plot == plot
                    && same_surface(occupant)
                    && (military(rules, occupant)
                        || occupant.owner == actor && civilian(rules, occupant))
            })
        {
            return None;
        }

        Some(Self {
            actor,
            unit,
            target,
            plot,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let mut events = Vec::new();
        resolve_hostile_civilian_loss(
            rules,
            game,
            self.target,
            Some((self.actor, self.unit)),
            &mut events,
        );
        move_escort(
            rules,
            game,
            self.unit,
            self.plot,
            crate::MovementPoints::ZERO,
        );
        events.extend(on_unit_enter(rules, game, self.unit));
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }
}

fn capture_approach(rules: &Ruleset, game: &Game, attacker: &Unit, plot: PlotId) -> bool {
    let Some(tile) = game.board.get(plot) else {
        return false;
    };
    if tile.city.is_some() || tile.terrain == Terrain::Mountain {
        return false;
    }

    let from = attacker.plot;
    let water = crate::query::is_water(tile);
    match rules.units[attacker.kind.as_str()].domain {
        Domain::Sea => {
            (water || crate::canals::naval_passage(rules, game, plot))
                && crate::canals::naval_edge(rules, game, from, plot)
        }
        Domain::Land => {
            let land_edge = crate::bridges::land_edge(rules, game, from, plot);
            (!crate::bridges::deck(rules, game, from) || from == plot || land_edge)
                && (!water || land_edge || from == plot && crate::bridges::deck(rules, game, plot))
        }
        Domain::Air => false,
    }
}

pub(crate) struct ResolutionPlan {
    unit: UnitId,
    return_to: Option<PlayerId>,
}

pub(crate) fn prepare_resolution(
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    liberate: bool,
) -> Result<ResolutionPlan, String> {
    command_player(game, actor, true)?;
    ResolutionPlan::prepare_for_player(game, actor, unit, liberate)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

impl ResolutionPlan {
    pub(super) fn prepare_for_player(
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        liberate: bool,
    ) -> Option<Self> {
        let civilian = game.units.get(unit)?;
        let &original = game.systems.tactics.liberation.get(&unit)?;
        if civilian.owner != actor
            || civilian.hp <= 0
            || liberate && !game.players.get(original).is_some_and(|p| p.alive)
        {
            return None;
        }

        Some(Self {
            unit,
            return_to: liberate.then_some(original),
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let mut events = Vec::new();
        game.systems.tactics.liberation.remove(&self.unit);
        if let Some(original) = self.return_to {
            transfer_civilian(rules, game, original, self.unit);
            game.systems.tactics.liberation.remove(&self.unit);
            events.push("civilian liberated".into());
        }
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }
}
