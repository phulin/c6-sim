//! Borrowed combat admission, staged before expensive protection/path queries.
use super::*;
use crate::{
    engine::{AttackMode, AttackTarget},
    geography::Sight,
    query::{MovementCapabilities, UnitStats},
    visibility::{CityView, UnitView},
};

enum Knowledge<'a> {
    Actor { game: &'a Game, actor: PlayerId },
    Observed(&'a crate::visibility::Observation),
}

/// Prepared once per ready attacker. Rejected actors never enumerate targets.
pub(crate) struct Assessment<'a> {
    rules: &'a Ruleset,
    id: UnitId,
    unit: &'a Unit,
    definition: &'a crate::rules::UnitDef,
    stats: UnitStats,
    capabilities: Option<MovementCapabilities>,
    after_moving: bool,
    elevated_source: bool,
    knowledge: Knowledge<'a>,
}

/// A supported, ready mode. Discovery creates this once before visiting targets.
pub(super) struct ModeAssessment<'s, 'a> {
    attacker: &'s Assessment<'a>,
    mode: AttackMode,
}

struct Target<'a> {
    plot: PlotId,
    hp: i32,
    definition: Option<&'a crate::rules::UnitDef>,
    embarked: bool,
    at_war: bool,
    visible: bool,
    distance: Option<u32>,
}
struct Protection {
    support_allowed: bool,
    unit_visible: bool,
    exposed_aircraft: bool,
}
struct Approach<'a> {
    sight: Sight,
    cliff: bool,
    target_deck: bool,
    source_deck: bool,
    land_edge: bool,
    naval_edge: bool,
    naval_passage: bool,
    traversal: Traversal<'a>,
}

/// Missing observation facts are conditional, not proof of impassable terrain.
/// Authoritative melee admission constructs complete facts before the pure core.
struct Traversal<'a> {
    tile: Option<&'a Plot>,
    capabilities: Option<&'a MovementCapabilities>,
}
impl<'a> Traversal<'a> {
    fn authoritative(
        tile: Option<&'a Plot>,
        capabilities: Option<&'a MovementCapabilities>,
    ) -> Result<Self, &'static str> {
        let capabilities = capabilities.ok_or("unknown movement capabilities")?;
        let tile = tile.ok_or("melee target terrain is impassable")?;
        Ok(Self {
            tile: Some(tile),
            capabilities: Some(capabilities),
        })
    }
    fn observed(tile: Option<&'a Plot>, capabilities: Option<&'a MovementCapabilities>) -> Self {
        Self { tile, capabilities }
    }
}

fn require(ok: bool, error: &'static str) -> Result<(), &'static str> {
    if ok { Ok(()) } else { Err(error) }
}

pub(super) fn observed_enemy(o: &crate::visibility::Observation, owner: PlayerId) -> bool {
    owner != o.player_id && o.known_players.get(&owner).is_some_and(|p| p.at_war)
}

/// Cheap shared actor rejection precedes stat, support and target work.
fn ready(unit: &Unit, definition: &crate::rules::UnitDef) -> Result<(), &'static str> {
    require(unit.kind != "spy", "use Espionage commands for spies")?;
    require(
        definition.domain != Domain::Air,
        "use Air commands for aircraft",
    )?;
    require(
        super::combat::attack_ready(unit, definition),
        "unit cannot attack",
    )?;
    require(
        !matches!(
            definition.class,
            UnitClass::Support | UnitClass::Civilian | UnitClass::Religious
        ),
        "unit cannot initiate military combat",
    )
}

fn elevated_garrison(
    rules: &Ruleset,
    knowledge: &Knowledge<'_>,
    unit: &Unit,
    definition: &crate::rules::UnitDef,
) -> bool {
    if definition.domain != Domain::Land
        || unit.embarked
        || !definition
            .attack_modes
            .iter()
            .any(|mode| *mode != AttackMode::Melee)
    {
        return false;
    }
    match knowledge {
        Knowledge::Actor { game, .. } => game
            .board
            .get(unit.plot)
            .and_then(|tile| tile.city)
            .is_some_and(|id| {
                game.cities
                    .get(id)
                    .is_some_and(|city| city.owner == unit.owner)
                    && crate::fortifications::capacity(rules, game, id) > 0
            }),
        Knowledge::Observed(o) => {
            let Some(id) = o.known_tiles.get(&unit.plot).and_then(|tile| tile.city) else {
                return false;
            };
            let Some((_, city)) = o.cities.iter().find(|(city_id, _)| *city_id == id) else {
                return false;
            };
            city.owner == unit.owner
                && (city.walls > 0
                    || o.domains
                        .tactics
                        .as_ref()
                        .and_then(|view| view.outer_recovery.get(&id))
                        .is_some_and(|recovery| {
                            recovery.sites.iter().any(|site| {
                                site.id == crate::fortifications::FortifiedSiteId::City(id)
                            })
                        }))
        }
    }
}

impl<'a> Assessment<'a> {
    pub(crate) fn actor(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<Self, &'static str> {
        let unit = game
            .units
            .get(id)
            .filter(|unit| unit.owner == actor)
            .ok_or("unit is not owned")?;
        let definition = rules
            .units
            .get(unit.kind.as_str())
            .ok_or("unknown attacker kind")?;
        ready(unit, definition)?;
        let stats = crate::query::unit_stats(rules, game, id).ok_or("unknown attacker kind")?;
        let after_moving = super::combat::attack_after_movement(
            definition,
            unit,
            || Some(stats.movement),
            || near_support(game, id, &["supply_convoy"], 1),
        );
        let knowledge = Knowledge::Actor { game, actor };
        Ok(Self {
            rules,
            id,
            unit,
            definition,
            stats,
            capabilities: crate::query::movement_capabilities(rules, game, id),
            after_moving,
            elevated_source: elevated_garrison(rules, &knowledge, unit, definition),
            knowledge,
        })
    }
    pub(super) fn observed(
        rules: &'a Ruleset,
        o: &'a crate::visibility::Observation,
        id: UnitId,
        unit: &'a Unit,
    ) -> Option<Self> {
        let definition = rules.units.get(unit.kind.as_str())?;
        ready(unit, definition).ok()?;
        if definition.attack_modes.is_empty() {
            return None;
        }
        let after_moving = super::combat::attack_after_movement_observed(definition, unit, o, id);
        let knowledge = Knowledge::Observed(o);
        Some(Self {
            rules,
            id,
            unit,
            definition,
            stats: o.owned_unit_stats.get(&id).cloned().unwrap_or(UnitStats {
                melee: definition.melee,
                ranged: definition.ranged,
                bombard: definition.bombard,
                movement: unit.movement,
                range: definition.range,
                sight: definition.sight,
            }),
            capabilities: o.unit_movement.get(&id).copied(),
            after_moving,
            elevated_source: elevated_garrison(rules, &knowledge, unit, definition),
            knowledge,
        })
    }
    pub(super) fn mode(&self, mode: AttackMode) -> Result<ModeAssessment<'_, 'a>, &'static str> {
        require(
            self.definition.attack_modes.contains(&mode),
            "unit does not support attack mode",
        )?;
        require(
            !self.unit.embarked || mode == AttackMode::Melee,
            "embarked units can only attack when landing",
        )?;
        require(
            match mode {
                AttackMode::Melee => self.stats.melee,
                AttackMode::Ranged => self.stats.ranged,
                AttackMode::Bombard => self.stats.bombard,
            } > 0,
            "attack mode has no strength",
        )?;
        require(self.after_moving, "unit cannot attack after moving")?;
        require(
            self.definition.melee > 0 || mode != AttackMode::Melee,
            "unit cannot initiate military combat",
        )?;
        Ok(ModeAssessment {
            attacker: self,
            mode,
        })
    }
    pub(crate) fn attack(
        &self,
        mode: AttackMode,
        target: &AttackTarget,
    ) -> Result<Sight, &'static str> {
        let mode = self.mode(mode)?;
        let Knowledge::Actor { game, actor } = self.knowledge else {
            unreachable!()
        };
        let (owner, plot, hp, definition, embarked) = match target {
            AttackTarget::Unit(id) => {
                let u = game.units.get(*id).ok_or("target does not exist")?;
                require(
                    !crate::fortifications::protects(game, u.owner, u.plot),
                    "unit protected by fortified site",
                )?;
                (
                    u.owner,
                    u.plot,
                    u.hp,
                    Some(
                        self.rules
                            .units
                            .get(u.kind.as_str())
                            .ok_or("unknown target kind")?,
                    ),
                    u.embarked,
                )
            }
            AttackTarget::District(id) => {
                let d = game.districts.get(*id).ok_or("target does not exist")?;
                let hp = d
                    .fortification
                    .as_ref()
                    .ok_or("district is not defensible")?
                    .inner_hp;
                require(hp > 0, "district already defeated")?;
                (
                    game.cities
                        .get(d.city)
                        .ok_or("district city missing")?
                        .owner,
                    d.plot,
                    hp,
                    None,
                    false,
                )
            }
            AttackTarget::City(id) => {
                let c = game.cities.get(*id).ok_or("target does not exist")?;
                (c.owner, c.plot, c.hp, None, false)
            }
        };
        let facts = Target {
            plot,
            hp,
            definition,
            embarked,
            at_war: owner != actor && crate::query::at_war(game, actor, owner),
            visible: game
                .players
                .get(actor)
                .is_some_and(|p| p.visible.contains(&plot)),
            distance: game.board.distance(self.unit.plot, plot),
        };
        mode.target(&facts)?;
        if let AttackTarget::Unit(id) = target {
            mode.protection(
                &facts,
                Protection {
                    support_allowed: support_attack_allowed(self.rules, game, self.id, *id),
                    unit_visible: crate::visibility::unit_visible(self.rules, game, actor, *id),
                    exposed_aircraft: crate::air::ranged_target_allowed(self.rules, game, *id),
                },
            )?;
        }
        mode.approach(facts)
    }
}

impl<'a> ModeAssessment<'_, 'a> {
    pub(super) fn max_target_distance(&self) -> u32 {
        if self.mode == AttackMode::Melee {
            1
        } else {
            self.attacker.stats.range
        }
    }

    /// Cheap shared target predicates run before support, aircraft or path queries.
    fn target(&self, target: &Target<'_>) -> Result<(), &'static str> {
        require(target.at_war, "target must be at war")?;
        require(target.visible, "target is not visible")?;
        if let Some(d) = target.definition {
            require(
                !matches!(d.class, UnitClass::Religious | UnitClass::Civilian),
                "use CaptureCivilian for civilians or theological combat for religious units",
            )?;
            require(
                d.domain != Domain::Air || self.mode != AttackMode::Melee,
                "aircraft require a ranged attack against an exposed patrol",
            )?;
        }
        let ranged = self.mode != AttackMode::Melee;
        require(
            ranged
                || !target.embarked
                || self.attacker.definition.domain != Domain::Land
                || self.attacker.definition.class == UnitClass::GiantDeathRobot,
            "land melee cannot attack embarked units",
        )?;
        require(
            target
                .distance
                .is_some_and(|n| n <= self.max_target_distance()),
            "target out of range",
        )?;
        require(
            target.definition.is_some() || !ranged || target.hp > 1,
            "ranged attacks cannot capture cities",
        )
    }
    fn protection(&self, target: &Target<'_>, facts: Protection) -> Result<(), &'static str> {
        require(
            facts.support_allowed,
            "support is protected by its military defender",
        )?;
        require(facts.unit_visible, "target unit is concealed")?;
        require(
            target.definition.is_none_or(|d| d.domain != Domain::Air) || facts.exposed_aircraft,
            "aircraft require a ranged attack against an exposed patrol",
        )
    }
    pub(super) fn observed_unit(&self, u: &'a UnitView) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let Knowledge::Observed(o) = a.knowledge else {
            unreachable!()
        };
        require(
            !crate::fortifications::observed_protects(o, u.owner, u.plot),
            "unit protected by fortified site",
        )?;
        let definition = a.rules.units.get(&u.kind).ok_or("unknown target kind")?;
        let target = Target {
            plot: u.plot,
            hp: u.hp,
            definition: Some(definition),
            embarked: u.embarked,
            at_war: observed_enemy(o, u.owner),
            visible: o.visible.contains(&u.plot),
            distance: crate::action_space::distance(o, a.unit.plot, u.plot),
        };
        self.target(&target)?;
        self.protection(
            &target,
            Protection {
                support_allowed: support_attack_allowed_view(a.rules, o, a.unit, u),
                unit_visible: true,
                exposed_aircraft: definition.domain != Domain::Air
                    || (u.patrolling && !crate::air::protected_patrol_observed(o, u.plot)),
            },
        )?;
        self.approach(target)
    }
    pub(super) fn observed_city(&self, c: &'a CityView) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let Knowledge::Observed(o) = a.knowledge else {
            unreachable!()
        };
        let target = Target {
            plot: c.plot,
            hp: c.hp,
            definition: None,
            embarked: false,
            at_war: observed_enemy(o, c.owner),
            visible: o.visible.contains(&c.plot),
            distance: crate::action_space::distance(o, a.unit.plot, c.plot),
        };
        self.target(&target)?;
        self.approach(target)
    }
    pub(super) fn observed_site(
        &self,
        s: &crate::fortifications::FortifiedSiteView,
    ) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let Knowledge::Observed(o) = a.knowledge else {
            unreachable!()
        };
        require(s.inner_hp > 0, "district already defeated")?;
        let target = Target {
            plot: s.plot,
            hp: s.inner_hp,
            definition: None,
            embarked: false,
            at_war: observed_enemy(o, s.owner),
            visible: o.visible.contains(&s.plot),
            distance: crate::action_space::distance(o, a.unit.plot, s.plot),
        };
        self.target(&target)?;
        self.approach(target)
    }
    fn approach(&self, target: Target<'_>) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let ranged = self.mode != AttackMode::Melee;
        let plot = target.plot;
        let approach = match a.knowledge {
            Knowledge::Actor { game, actor } => Approach {
                sight: if ranged && a.stats.range <= 2 {
                    crate::geography::actor_line_of_sight_from(
                        game,
                        actor,
                        a.unit.plot,
                        plot,
                        a.elevated_source,
                    )
                } else {
                    Sight::Clear
                },
                cliff: !ranged && crate::cliffs::blocked(a.rules, game, a.id, plot),
                target_deck: !ranged && crate::bridges::deck(a.rules, game, plot),
                source_deck: !ranged && crate::bridges::deck(a.rules, game, a.unit.plot),
                land_edge: !ranged && crate::bridges::land_edge(a.rules, game, a.unit.plot, plot),
                naval_edge: ranged || crate::canals::naval_edge(a.rules, game, a.unit.plot, plot),
                naval_passage: !ranged && crate::canals::naval_passage(a.rules, game, plot),
                traversal: if ranged {
                    Traversal::observed(game.board.get(plot), a.capabilities.as_ref())
                } else {
                    Traversal::authoritative(game.board.get(plot), a.capabilities.as_ref())?
                },
            },
            Knowledge::Observed(o) => Approach {
                sight: if ranged && a.stats.range <= 2 {
                    crate::geography::observed_line_of_sight_from(
                        o,
                        a.unit.plot,
                        plot,
                        a.elevated_source,
                    )
                } else {
                    Sight::Clear
                },
                cliff: !ranged && crate::cliffs::observed_blocked(a.rules, o, a.id, a.unit, plot),
                target_deck: !ranged && crate::bridges::observed_deck(a.rules, o, plot),
                source_deck: !ranged && crate::bridges::observed_deck(a.rules, o, a.unit.plot),
                land_edge: !ranged
                    && crate::bridges::observed_land_edge(a.rules, o, a.unit.plot, plot),
                naval_edge: ranged || crate::canals::observed_naval_edge(o, a.unit.plot, plot),
                naval_passage: !ranged && crate::canals::observed_naval_passage(a.rules, o, plot),
                traversal: Traversal::observed(o.known_tiles.get(&plot), a.capabilities.as_ref()),
            },
        };
        admit_path(a.unit, a.definition, self.mode, &target, &approach)
    }
}

/// Pure final path admission; reached only after ready mode, cheap target and protection stages.
fn admit_path(
    unit: &Unit,
    definition: &crate::rules::UnitDef,
    mode: AttackMode,
    target: &Target<'_>,
    path: &Approach<'_>,
) -> Result<Sight, &'static str> {
    require(
        !matches!(path.sight, Sight::Blocked),
        "ranged target obscured",
    )?;
    let ranged = mode != AttackMode::Melee;
    if !ranged {
        require(!path.cliff, "cliff blocks land assault")?;
        let water = path.traversal.tile.is_some_and(crate::query::is_water);
        require(
            !water
                || definition.domain != Domain::Land
                || definition.class == UnitClass::GiantDeathRobot
                || (!unit.embarked && path.land_edge),
            "land melee cannot attack onto water",
        )?;
        if path.target_deck
            && let Some(d) = target.definition
        {
            // Robots never embark. Other land units reach the deck only over a
            // land connection while already on land (the execution convention).
            let embarked_after = definition.domain == Domain::Land
                && definition.class != UnitClass::GiantDeathRobot
                && water
                && (unit.embarked || !path.land_edge);
            let arriving_deck = definition.domain == Domain::Land && !embarked_after;
            require(
                arriving_deck == (d.domain == Domain::Land && !target.embarked),
                "melee target is on the other bridge surface",
            )?;
        }
        let traversal = &path.traversal;
        require(
            traversal.capabilities.is_none_or(|caps| {
                caps.domain != Domain::Land
                    || unit.embarked
                    || !path.source_deck
                    || !traversal
                        .tile
                        .is_some_and(|tile| !crate::query::is_water(tile))
                    || path.land_edge
            }),
            "land attack does not follow the bridge connection",
        )?;
        require(
            traversal
                .capabilities
                .is_none_or(|caps| caps.domain != Domain::Sea || path.naval_edge),
            "naval attack does not follow the Canal connection",
        )?;
        require(
            traversal
                .tile
                .zip(traversal.capabilities)
                .is_none_or(|(tile, caps)| {
                    (caps.domain == Domain::Land && !unit.embarked && path.land_edge)
                        || crate::query::terrain_entry_allowed_with_passage(
                            caps,
                            tile,
                            path.naval_passage,
                        )
                }),
            "melee target terrain is impassable",
        )?;
    }
    Ok(path.sight)
}
