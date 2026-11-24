use super::*;
use crate::{
    action_space::{ActionFamily, Family},
    engine::Command,
    tactics::{attack_availability, observation::attack_discovery::visit_plot_ranges},
};

pub(crate) fn enabled(rules: &Ruleset, unit: &Unit) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID && unit.kind == "spec_ops"
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> Result<UnitId, &'static str> {
    let assessment = Assessment::actor(rules, game, actor, unit)?;
    let (sight, defender) = assessment.priority_mode()?.priority_target(plot)?;
    require(sight == Sight::Clear, "ranged line of sight unconfirmed")?;
    Ok(defender)
}

pub(crate) fn sight(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> Option<Sight> {
    let disclosed = Disclosed::new(game, actor)?;
    let assessment = Assessment::borrowed(rules, disclosed, unit).ok()?;
    let (sight, _) = assessment
        .priority_mode()
        .ok()?
        .priority_target(plot)
        .ok()?;
    Some(sight)
}

pub(crate) fn options(rules: &Ruleset, game: &Game, actor: PlayerId, unit: UnitId) -> Vec<Family> {
    let Some(disclosed) = Disclosed::new(game, actor) else {
        return Vec::new();
    };
    let Ok(assessment) = Assessment::borrowed(rules, disclosed, unit) else {
        return Vec::new();
    };
    let Ok(mode) = assessment.priority_mode() else {
        return Vec::new();
    };
    let mut plots = BTreeSet::new();
    let board = &game.board;
    visit_plot_ranges(
        board.width,
        board.height,
        board.wrap_x,
        assessment.plot(),
        mode.max_target_distance(),
        |start, end| {
            plots.extend(
                disclosed
                    .entities
                    .units
                    .current_in_plots(start, end)
                    .filter(|(_, target)| crate::query::at_war(game, actor, target.owner))
                    .map(|(_, target)| target.plot),
            );
        },
    );
    let mut confirmed = Vec::new();
    let mut unconfirmed = Vec::new();
    for plot in plots {
        let command = Command::PriorityTarget { unit, plot };
        match mode.priority_target(plot) {
            Ok((Sight::Clear, _)) => confirmed.push(command),
            Ok((Sight::Unconfirmed, _)) => unconfirmed.push(command),
            _ => {}
        }
    }
    [(Sight::Unconfirmed, unconfirmed), (Sight::Clear, confirmed)]
        .into_iter()
        .filter(|(_, commands)| !commands.is_empty())
        .filter_map(|(sight, commands)| {
            Some(Family {
                availability: attack_availability(sight)?,
                resolves: Vec::new(),
                choices: ActionFamily::Base(commands),
            })
        })
        .collect()
}

impl<'a> Assessment<'a> {
    fn priority_mode(&self) -> Result<ModeAssessment<'_, 'a>, &'static str> {
        require(
            enabled(self.rules, self.unit),
            "Priority Target requires stock Spec Ops",
        )?;
        require(
            self.unit.hp > 0 && !self.unit.movement.is_empty(),
            "Priority Target requires remaining movement",
        )?;
        let mode = self.mode(AttackMode::Ranged)?;
        let (game, actor) = mode.game_and_actor();
        let disclosed = mode.disclosed();
        require(
            !crate::unit_orders::hold_placement::overstacked_with(
                self.rules,
                game,
                self.id,
                |plot| {
                    game.units.iter().filter_map(move |(id, unit)| {
                        let contact = |disclosed: Disclosed<'_>| {
                            disclosed.entities.units.current(id).is_some_and(|contact| {
                                contact.plot == plot
                                    && contact.owner == unit.owner
                                    && contact.kind == unit.kind
                            })
                        };
                        let cargo = game.systems.air.aircraft.get(&id).is_some_and(|aircraft| {
                            matches!(aircraft.base, crate::air::Base::Carrier(_))
                        });
                        (unit.plot == plot
                            && !cargo
                            && (unit.owner == actor || disclosed.is_none_or(contact)))
                        .then_some(unit)
                    })
                },
                |owner, plot| owner == actor || disclosed.is_none_or(|view| view.visible(plot)),
            ),
            "overstacked formation cannot use Priority Target",
        )?;
        Ok(mode)
    }
}

impl ModeAssessment<'_, '_> {
    fn priority_target(&self, plot: PlotId) -> Result<(Sight, UnitId), &'static str> {
        let a = self.attacker;
        let (game, actor) = self.game_and_actor();
        let distance = game.board.distance(a.unit.plot, plot);
        require(
            distance.is_some_and(|n| n <= self.max_target_distance()),
            "target out of range",
        )?;
        require(
            game.players
                .get(actor)
                .is_some_and(|p| p.visible.contains(&plot)),
            "target is not visible",
        )?;
        let disclosed = self.disclosed();
        let tile = match disclosed {
            Some(disclosed) => disclosed.tile(plot),
            None => game.board.get(plot),
        };
        require(
            !self
                .defensible_site(plot, tile)
                .is_some_and(|(_, city, defensible)| {
                    defensible && query::at_war(game, actor, city.owner)
                }),
            "hostile defensible district blocks Priority Target",
        )?;

        let selected = game
            .main_plot_occupants_in_entry_order(a.rules, plot)
            .into_iter()
            .find(|&resident| self.preferred_priority_defender(plot, resident));
        // The normal defender fallback only finds combat units or civilians for
        // stock Spec Ops. Neither can pass the command's final check.
        let Some(MainPlotOccupant::Unit(id)) = selected else {
            return Err("plot has no eligible Priority Target defender");
        };
        let unit = game.units.get(id).unwrap();
        let definition = a.rules.units.get_kind(&unit.kind).unwrap();
        require(
            definition.formation_class() != FormationClass::Civilian
                && query::unit_base_melee_defense(game, unit, definition) <= 0
                && definition.ranged <= 0
                && definition.bombard <= 0,
            "selected defender is ineligible for Priority Target",
        )?;
        let target = Target {
            plot,
            district_hp: None,
            definition: Some(definition),
            embarked: unit.embarked,
            melee_civilian: false,
            at_war: true,
            visible: true,
            distance,
        };
        self.approach(target).map(|sight| (sight, id))
    }

    fn preferred_priority_defender(&self, plot: PlotId, resident: MainPlotOccupant) -> bool {
        let (game, actor) = self.game_and_actor();
        let rules = self.attacker.rules;
        let id = match resident {
            MainPlotOccupant::Unit(id) => id,
            MainPlotOccupant::GreatPerson(index) => {
                return visible_melee_person_owner(game, actor, index, plot).is_some_and(|owner| {
                    query::at_war(game, actor, owner)
                        && game.systems.culture.people[index as usize].embarked(game)
                });
            }
        };
        let Some(unit) = game.units.get(id) else {
            return false;
        };
        let Some(definition) = rules.units.get_kind(&unit.kind) else {
            return false;
        };
        if unit.hp <= 0
            || definition.domain == Domain::Air
            || !game
                .players
                .get(unit.owner)
                .is_some_and(|owner| owner.alive)
            || !query::at_war(game, actor, unit.owner)
            || (definition.formation_class() != FormationClass::Support
                && (!unit.embarked || definition.can_fight_while_embarked))
        {
            return false;
        }
        match self.disclosed() {
            Some(disclosed) => disclosed.entities.units.current(id).is_some_and(|contact| {
                contact.plot == plot
                    && contact.owner == unit.owner
                    && contact.kind == unit.kind
                    && contact.embarked == unit.embarked
                    && contact.hp > 0
            }),
            None => visibility::unit_visible(rules, game, actor, id),
        }
    }
}
