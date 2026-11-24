use super::*;
use crate::{
    action_space::{ActionFamily, Family},
    engine::Command,
    tactics::{
        AttackMethod, attack_availability, observation::attack_discovery::visit_plot_ranges,
    },
};

pub(crate) fn enabled(rules: &Ruleset, unit: &Unit) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
        && (unit.kind == "spec_ops"
            || rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(ordinary_aircraft))
}

fn ordinary_aircraft(definition: &crate::rules::UnitDef) -> bool {
    // Stock aircraft get Bypass Combat Unit through their unit class.
    definition.domain == Domain::Air
        && matches!(
            definition.class,
            UnitClass::AirFighter | UnitClass::AirBomber
        )
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> Result<(UnitId, AttackMethod), &'static str> {
    let assessment = Assessment::for_priority(rules, unit, Knowledge::Actor { game, actor })?;
    let mode = assessment.priority_mode()?;
    let (sight, defender) = mode.priority_target(plot)?;
    require(sight == Sight::Clear, "ranged line of sight unconfirmed")?;
    Ok((defender, mode.mode.into()))
}

pub(crate) fn sight(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
) -> Option<Sight> {
    let disclosed = Disclosed::new(game, actor)?;
    let assessment = Assessment::for_priority(rules, unit, Knowledge::Borrowed(disclosed)).ok()?;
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
    let Ok(assessment) = Assessment::for_priority(rules, unit, Knowledge::Borrowed(disclosed))
    else {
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
    fn for_priority(
        rules: &'a Ruleset,
        id: UnitId,
        knowledge: Knowledge<'a>,
    ) -> Result<Self, &'static str> {
        let (game, actor) = match knowledge {
            Knowledge::Actor { game, actor } => (game, actor),
            Knowledge::Borrowed(disclosed) => (disclosed.game, disclosed.actor),
        };
        let unit = game
            .units
            .get(id)
            .filter(|unit| unit.owner == actor)
            .ok_or("unit is not owned")?;
        require(
            enabled(rules, unit),
            "Priority Target requires stock Spec Ops or an aircraft",
        )?;
        require(
            unit.hp > 0 && !unit.movement.is_empty(),
            "Priority Target requires remaining movement",
        )?;
        let definition = rules
            .units
            .get_kind(&unit.kind)
            .ok_or("unknown attacker kind")?;
        if !ordinary_aircraft(definition) {
            return Self::for_owned(rules, game, actor, id, knowledge);
        }
        require(
            game.board.get(unit.plot).is_some(),
            "aircraft is not on the map",
        )?;
        require(unit.attacks_remaining > 0, "aircraft cannot attack")?;
        let stats = query::unit_stats(rules, game, id).ok_or("unknown attacker kind")?;
        Ok(Self {
            rules,
            id,
            unit,
            definition,
            stats,
            capabilities: None,
            melee_movement: false,
            after_moving: super::super::can_attack_after_moving(rules, game, id),
            elevated_source: false,
            knowledge,
        })
    }

    fn priority_mode(&self) -> Result<ModeAssessment<'_, 'a>, &'static str> {
        let aircraft = ordinary_aircraft(self.definition);
        let mode = if aircraft {
            require(self.after_moving, "unit cannot attack after moving")?;
            let game = match self.knowledge {
                Knowledge::Actor { game, .. } => game,
                Knowledge::Borrowed(disclosed) => disclosed.game,
            };
            let strength =
                stock_raw_combat_strengths(self.rules, game, self.id, self.unit, self.definition);
            require(
                strength.ranged > 0 || strength.bombard > 0,
                "aircraft has no ranged or bombard strength",
            )?;
            let mode = if strength.bombard > strength.ranged {
                AttackMode::Bombard
            } else {
                AttackMode::Ranged
            };
            ModeAssessment {
                attacker: self,
                mode,
            }
        } else {
            self.mode(AttackMode::Ranged)?
        };
        let (game, actor) = mode.game_and_actor();
        let disclosed = mode.disclosed();
        require(
            !crate::unit_orders::hold_placement::overstacked_with(
                self.rules,
                game,
                self.id,
                |plot| {
                    game.units.iter().filter_map(move |(id, unit)| {
                        if unit.plot != plot {
                            return None;
                        }
                        let contact = |disclosed: Disclosed<'_>| {
                            disclosed.entities.units.current(id).is_some_and(|contact| {
                                contact.plot == plot
                                    && contact.owner == unit.owner
                                    && contact.kind == unit.kind
                            })
                        };
                        // Carrier-based units remain in the aircraft placement count.
                        let cargo = !aircraft
                            && game.systems.air.aircraft.get(&id).is_some_and(|aircraft| {
                                matches!(aircraft.base, crate::air::Base::Carrier(_))
                            });
                        (!cargo && (unit.owner == actor || disclosed.is_none_or(contact)))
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
        // The normal defender fallback finds combat units and civilians, both
        // of which fail the command's final check.
        let Some(MainPlotOccupant::Unit(id)) = selected else {
            return Err("plot has no eligible Priority Target defender");
        };
        let unit = game.units.get(id).unwrap();
        let definition = a.rules.units.get_kind(&unit.kind).unwrap();
        require(
            definition.formation_class() != FormationClass::Civilian
                && !stock_raw_combat_strengths(a.rules, game, id, unit, definition).is_combat(),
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
            || (definition.domain == Domain::Air && !ordinary_aircraft(self.attacker.definition))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aircraft_priority_target_prepares_bombard_only_when_stronger_than_ranged() {
        let mut rules = Ruleset::stock();
        let mut game = crate::setup::new_game(
            &rules,
            crate::setup::GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let aircraft = game.players.get(actor).unwrap().units[0];
        let origin = game.units.get(aircraft).unwrap().plot;
        let enemy = PlayerId(1);
        let defender = game.units.insert(Unit {
            owner: enemy,
            kind: "anti_air_gun".into(),
            plot: origin,
            hp: 100,
            ..Unit::default()
        });
        game.players.get_mut(enemy).unwrap().units.push(defender);
        game.diplomacy.relation_mut(actor, enemy).at_war = true;
        for (kind, expected) in [
            ("fighter", AttackMethod::Ranged),
            ("bomber", AttackMethod::Bombard),
            ("bomber", AttackMethod::Ranged),
        ] {
            let unit = game.units.get_mut(aircraft).unwrap();
            unit.kind = kind.into();
            unit.movement = crate::MovementPoints::ONE;
            unit.attacks_remaining = 1;
            if kind == "bomber" && expected == AttackMethod::Ranged {
                let bomber = rules.units.get_mut(kind).unwrap();
                bomber.ranged = bomber.bombard;
            }
            visibility::refresh_visibility(&rules, &mut game);
            assert_eq!(
                prepare(&rules, &game, actor, aircraft, origin),
                Ok((defender, expected))
            );
        }
        let bomber = rules.units.get_mut("bomber").unwrap();
        bomber.ranged = 0;
        bomber.bombard = 0;
        assert_eq!(
            prepare(&rules, &game, actor, aircraft, origin),
            Err("aircraft has no ranged or bombard strength")
        );
    }
}
