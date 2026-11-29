//! Local candidate selection before combat admission.
use super::super::combat_assessment::{
    Assessment, CurrentTarget, Disclosed, DisclosedPlotDefender, ModeAssessment,
    ResolvedAttackTarget, visible_melee_person_owner,
};
use crate::{
    action_space::{ActionFamily, AttackOptions, Availability, Family},
    engine::{AttackMode, AttackTarget},
    geography::Sight,
    hex::HexGeometry,
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    rules::Ruleset,
    visibility::intelligence::PlayerEntityKnowledge,
};
use std::collections::BTreeSet;

pub(crate) fn attack_sight(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
    mode: AttackMode,
    target: AttackTarget,
) -> Option<Sight> {
    let disclosed = Disclosed::new(game, actor)?;
    let assessment = Assessment::borrowed(rules, disclosed, attacker).ok()?;
    assessment
        .mode(mode)
        .ok()?
        .borrowed_attack(target)
        .ok()
        .map(|(sight, _)| sight)
}

pub(crate) fn attack_options(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
) -> Vec<Family> {
    let Some(disclosed) = Disclosed::new(game, actor) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    visit_attack_modes(rules, disclosed, attacker, |mode, assessment, from| {
        let mut targets = AttackTargets::default();
        visit_targets(
            game,
            actor,
            disclosed,
            assessment,
            from,
            |target, sight, _| {
                targets.record(target, Ok(sight));
            },
        );
        targets.sort();
        out.extend(targets.families(attacker, mode));
    });
    out
}

pub(crate) fn visit_confirmed_attacks(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
    entities: &PlayerEntityKnowledge,
    mut visit: impl FnMut(AttackMode, AttackTarget, DisclosedPlotDefender),
) {
    let Some(disclosed) = Disclosed::with_entities(game, actor, entities) else {
        return;
    };
    let mut confirmed = Vec::new();
    visit_attack_modes(rules, disclosed, attacker, |mode, assessment, from| {
        visit_targets(
            game,
            actor,
            disclosed,
            assessment,
            from,
            |target, sight, defender| {
                if sight == Sight::Clear {
                    confirmed.push((target, defender));
                }
            },
        );
        confirmed.sort_unstable_by_key(|(target, _)| target_order(target));
        confirmed.dedup_by_key(|(target, _)| *target);
        for (target, defender) in confirmed.drain(..) {
            let defender = match defender {
                DiscoveredDefender::Plot(resolved) => disclosed.resolved_defender(resolved),
                DiscoveredDefender::Direct(current) => Some(disclosed.current_defender(current)),
            };
            if let Some(defender) = defender {
                visit(mode, target, defender);
            }
        }
    });
}

fn visit_attack_modes<'a>(
    rules: &'a Ruleset,
    disclosed: Disclosed<'a>,
    attacker: UnitId,
    mut visit: impl FnMut(AttackMode, &ModeAssessment<'_, 'a>, PlotId),
) {
    let Ok(assessment) = Assessment::borrowed(rules, disclosed, attacker) else {
        return;
    };
    for &mode in assessment.supported_modes() {
        if let Ok(mode_assessment) = assessment.mode(mode) {
            visit(mode, &mode_assessment, assessment.plot());
        }
    }
}

enum DiscoveredDefender<'a> {
    Plot(ResolvedAttackTarget),
    Direct(CurrentTarget<'a>),
}

fn visit_targets<'a>(
    game: &Game,
    actor: PlayerId,
    disclosed: Disclosed<'a>,
    assessment: &ModeAssessment<'_, 'a>,
    from: PlotId,
    mut visit: impl FnMut(AttackTarget, Sight, DiscoveredDefender<'a>),
) {
    let board = &game.board;
    if assessment.stock_plot_melee() {
        for plot in board.neighbors(from) {
            if has_melee_contacts(disclosed, game, actor, plot) {
                let target = AttackTarget::Plot(plot);
                if let Ok((sight, defender)) = assessment.borrowed_attack(target) {
                    visit(target, sight, DiscoveredDefender::Plot(defender));
                }
            }
        }
        return;
    }

    let stock_plot_ranged = assessment.stock_plot_ranged();
    let mut plots = BTreeSet::new();
    visit_plot_ranges(
        board.width,
        board.height,
        board.wrap_x,
        from,
        assessment.max_target_distance(),
        |start, end| {
            let units = disclosed
                .entities
                .units
                .current_in_plots(start, end)
                .map(|(id, unit)| (AttackTarget::Unit(id), CurrentTarget::Unit(unit)));
            let cities = disclosed
                .entities
                .cities
                .current_in_plots(start, end)
                .map(|(id, city)| (AttackTarget::City(id), CurrentTarget::City(city)));
            let districts = disclosed
                .entities
                .districts
                .current_in_plots(start, end)
                .map(|(id, site)| {
                    (
                        AttackTarget::District(id),
                        CurrentTarget::District(id, site),
                    )
                });
            for (id, target) in units.chain(cities).chain(districts) {
                if stock_plot_ranged {
                    plots.insert(target.plot());
                } else if let Ok(sight) = assessment.borrowed_target(target) {
                    visit(id, sight, DiscoveredDefender::Direct(target));
                }
            }
        },
    );
    for plot in plots {
        let target = AttackTarget::Plot(plot);
        if let Ok((sight, defender)) = assessment.borrowed_attack(target) {
            visit(target, sight, DiscoveredDefender::Plot(defender));
        }
    }
}

fn has_melee_contacts(
    disclosed: Disclosed<'_>,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> bool {
    let hostile = |owner| crate::query::at_war(game, actor, owner);
    disclosed
        .entities
        .current_units_at(plot)
        .any(|(_, unit)| hostile(unit.owner))
        || disclosed
            .entities
            .current_cities_at(plot)
            .any(|(_, city)| hostile(city.owner))
        || disclosed
            .entities
            .current_districts_at(plot)
            .any(|(_, district)| hostile(district.owner))
        || game
            .systems
            .culture
            .people
            .iter()
            .enumerate()
            .any(|(index, _)| {
                visible_melee_person_owner(game, actor, index as u32, plot).is_some_and(hostile)
            })
}

pub(crate) fn attack_availability(sight: Sight) -> Option<Availability> {
    match sight {
        Sight::Clear => Some(Availability::Conditional {
            reason: "Target access or private abilities may prevent this order".into(),
        }),
        Sight::Unconfirmed => Some(Availability::Unconfirmed {
            reason: "Ranged line of sight needs current tile knowledge".into(),
        }),
        Sight::Blocked => None,
    }
}

#[derive(Default)]
pub(super) struct AttackTargets {
    confirmed: Vec<AttackTarget>,
    unconfirmed: Vec<AttackTarget>,
}

impl AttackTargets {
    pub(super) fn record(&mut self, target: AttackTarget, sight: Result<Sight, &'static str>) {
        match sight {
            Ok(Sight::Clear) => self.confirmed.push(target),
            Ok(Sight::Unconfirmed) => self.unconfirmed.push(target),
            _ => {}
        }
    }

    fn sort(&mut self) {
        self.confirmed.sort_unstable_by_key(target_order);
        self.confirmed.dedup();
        self.unconfirmed.sort_unstable_by_key(target_order);
    }

    pub(super) fn families(
        self,
        attacker: UnitId,
        mode: AttackMode,
    ) -> impl Iterator<Item = Family> {
        [
            (Sight::Unconfirmed, self.unconfirmed),
            (Sight::Clear, self.confirmed),
        ]
        .into_iter()
        .filter(|(_, targets)| !targets.is_empty())
        .filter_map(move |(sight, targets)| {
            Some(Family {
                availability: attack_availability(sight)?,
                resolves: Vec::new(),
                choices: ActionFamily::Attack(AttackOptions {
                    attacker,
                    mode,
                    targets,
                }),
            })
        })
    }
}

fn target_order(target: &AttackTarget) -> (u8, u32) {
    match target {
        AttackTarget::Unit(id) => (0, id.0),
        AttackTarget::City(id) => (1, id.0),
        AttackTarget::District(id) => (2, id.0),
        AttackTarget::Plot(id) => (3, id.0),
    }
}

pub(in crate::tactics) fn visit_plot_ranges(
    width: u32,
    height: u32,
    wrap_x: bool,
    from: PlotId,
    range: u32,
    mut visit: impl FnMut(PlotId, PlotId),
) {
    let Some(center) = HexGeometry::new(width, height, wrap_x).and_then(|g| g.hex(from)) else {
        return;
    };
    let width = i64::from(width);
    let radius = i64::from(range);
    let center_row = i64::from(center.r);
    let first_row = (center_row - radius).max(0);
    let last_row = (center_row + radius).min(i64::from(height) - 1);
    for row in first_row..=last_row {
        let dr = row - center_row;
        // A hex within the radius satisfies both |dq| <= radius and |dq + dr| <= radius.
        // Normalize the columns from those axial bounds. This includes every shift used
        // by HexGeometry::distance, and the assessment rechecks actual wrapped distance.
        let column = i64::from(center.q) + row / 2;
        let first = column + (-radius).max(-radius - dr);
        let last = column + radius.min(radius - dr);
        let mut collect = |start: i64, end: i64| {
            let start = PlotId((row * width + start) as u32);
            let end = PlotId((row * width + end) as u32);
            visit(start, end);
        };
        if wrap_x {
            let length = (last - first + 1).min(width);
            let start = first.rem_euclid(width);
            let end = start + length - 1;
            collect(start, end.min(width - 1));
            if end >= width {
                collect(0, end - width);
            }
        } else if first < width && last >= 0 {
            collect(first.max(0), last.min(width - 1));
        }
    }
}
