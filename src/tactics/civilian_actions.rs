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
    command_player(game, actor)?;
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
            || crate::query::remaining_movement(rules, game, unit).is_empty()
            || !military(rules, attacker)
            || is_escorted(game, unit)
        {
            return None;
        }

        let victim = game.units.get(target)?;
        let plot = victim.plot;
        let bridge = crate::bridges::step(rules, game, attacker.plot, plot);
        if !capturable_civilian(rules, game, target)
            || !crate::visibility::unit_visible(rules, game, actor, target)
            || !crate::systems::is_at_war(game, actor, victim.owner)
            || game
                .board
                .distance(attacker.plot, plot)
                .is_none_or(|d| d > 1)
            || crate::cliffs::blocked_for(rules, game, attacker, plot)
            || !capture_approach(rules, game, unit, attacker, plot, bridge)
        {
            return None;
        }

        let deck = crate::bridges::deck(rules, game, plot);
        let victim_on_deck = crate::bridges::deck_unit(rules, &victim.kind, victim.embarked);
        let same_surface = |u: &Unit| {
            !deck || crate::bridges::deck_unit(rules, &u.kind, u.embarked) == victim_on_deck
        };
        let attacker_on_deck = deck
            && crate::bridges::deck_unit(
                rules,
                &attacker.kind,
                attacker.embarked && !bridge.stock_destination(),
            );
        if (deck && attacker_on_deck != victim_on_deck)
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
        let captor = game.units.get_mut(self.unit).unwrap();
        if captor.plot == self.plot {
            captor.preserve_legacy_recovery_eligibility();
        } else {
            update_recovery_after_action(game, self.unit);
        }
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

fn capture_approach(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    attacker: &Unit,
    plot: PlotId,
    bridge: crate::bridges::Step,
) -> bool {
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
        Domain::Land => land_capture_approach(
            tile,
            bridge,
            attacker.embarked,
            from == plot,
            || crate::bridges::deck(rules, game, from),
            || crate::query::movement_capabilities(rules, game, id),
        ),
        Domain::Air => false,
    }
}

/// Shared direct capture admission for Land attackers.
pub(super) fn land_capture_approach(
    tile: &Plot,
    bridge: crate::bridges::Step,
    embarked: bool,
    same_tile: bool,
    source_deck: impl FnOnce() -> bool,
    capabilities: impl FnOnce() -> Option<crate::query::MovementCapabilities>,
) -> bool {
    let water = crate::query::is_water(tile);
    if bridge.stock() {
        return !bridge.land_arrives_embarked(embarked, water)
            && capabilities().is_some_and(|caps| {
                crate::query::step_terrain_entry_allowed(&caps, tile, false, bridge, embarked)
            });
    }
    let source_deck = source_deck();
    let land_edge = bridge.land_edge();
    (!source_deck || same_tile || land_edge) && (!water || land_edge || same_tile && source_deck)
}
