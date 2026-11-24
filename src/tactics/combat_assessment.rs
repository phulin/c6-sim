//! Borrowed combat admission, staged before expensive protection/path queries.
use super::*;
use crate::{
    engine::{AttackMode, AttackTarget},
    geography::Sight,
    query::{MovementCapabilities, UnitStats},
    visibility::intelligence::{PlayerEntityKnowledge, PublicCity, PublicDistrict, PublicUnit},
};

enum Knowledge<'a> {
    Actor { game: &'a Game, actor: PlayerId },
    Borrowed(Disclosed<'a>),
}

/// The game is available to derive owned facts and the public fields of
/// currently visible sites. Foreign target identity comes from publication.
#[derive(Clone, Copy)]
pub(super) struct Disclosed<'a> {
    game: &'a Game,
    pub(super) entities: &'a PlayerEntityKnowledge,
    actor: PlayerId,
    player: &'a Player,
}

pub(super) enum CurrentTarget<'a> {
    Unit(UnitId, &'a PublicUnit),
    City(&'a PublicCity),
    District(DistrictId, &'a PublicDistrict),
}

#[derive(Clone, Copy)]
struct DisclosedUnit<'a> {
    owner: PlayerId,
    plot: PlotId,
    kind: &'a str,
    embarked: bool,
    hp: i32,
    patrolling: bool,
}

pub(crate) enum DirectMeleeCivilian {
    Capture,
    Retreat,
}

pub(crate) fn stock_direct_melee_civilian(
    rules: &Ruleset,
    attacker: Domain,
    kind: &str,
    embarked: bool,
) -> Option<DirectMeleeCivilian> {
    let same_surface = match attacker {
        Domain::Land => !embarked,
        Domain::Sea => embarked,
        Domain::Air => false,
    };
    if rules.id != crate::content::STOCK_RULESET_ID || !same_surface {
        return None;
    }
    if capturable_civilian_kind(rules, kind) {
        Some(DirectMeleeCivilian::Capture)
    } else if civilian_retreat::eligible_kind(rules, kind) {
        Some(DirectMeleeCivilian::Retreat)
    } else {
        None
    }
}

pub(crate) fn visible_melee_person_owner(
    game: &Game,
    actor: PlayerId,
    index: u32,
    plot: PlotId,
) -> Option<PlayerId> {
    let person = game.systems.culture.people.get(index as usize)?;
    let (at, _) = person.on_map()?;
    (at == plot && person.charges > 0 && game.players.get(actor)?.visible.contains(&plot))
        .then_some(person.owner)
}

impl<'a> Disclosed<'a> {
    pub(super) fn new(game: &'a Game, actor: PlayerId) -> Option<Self> {
        Self::with_entities(
            game,
            actor,
            game.systems.entity_knowledge.for_player(actor)?,
        )
    }

    pub(super) fn with_entities(
        game: &'a Game,
        actor: PlayerId,
        entities: &'a PlayerEntityKnowledge,
    ) -> Option<Self> {
        Some(Self {
            game,
            actor,
            player: game.players.get(actor)?,
            entities,
        })
    }

    pub(super) fn current(self, target: AttackTarget) -> Option<CurrentTarget<'a>> {
        Some(match target {
            AttackTarget::Unit(id) => CurrentTarget::Unit(id, self.entities.units.current(id)?),
            AttackTarget::City(id) => CurrentTarget::City(self.entities.cities.current(id)?),
            AttackTarget::District(id) => {
                CurrentTarget::District(id, self.entities.districts.current(id)?)
            }
        })
    }

    pub(super) fn visible(self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
    }

    pub(super) fn tile(self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    fn wonder_site(self, plot: PlotId) -> Option<&'a WonderSite> {
        self.game.world.wonder_sites.get(&plot).filter(|site| {
            self.visible(plot)
                || self
                    .game
                    .cities
                    .get(site.city)
                    .is_some_and(|city| city.owner == self.actor)
        })
    }

    fn district(self, id: DistrictId, plot: PlotId) -> Option<&'a District> {
        let district = self.game.districts.get(id).filter(|d| d.plot == plot)?;
        let owner = self.game.cities.get(district.city)?.owner;
        (owner == self.actor
            || (self.visible(plot)
                && self
                    .entities
                    .districts
                    .current(id)
                    .is_some_and(|known| known.plot == plot && known.owner == owner)))
        .then_some(district)
    }

    fn district_hp(self, id: DistrictId, known: &PublicDistrict) -> Option<i32> {
        if !self.visible(known.plot) {
            return None;
        }
        let district = self.district(id, known.plot)?;
        (self.game.cities.get(district.city)?.owner == known.owner)
            .then_some(district.fortification.as_ref()?.inner_hp)
    }

    pub(super) fn protects(self, owner: PlayerId, plot: PlotId) -> bool {
        if owner == self.actor {
            return self.tile(plot).is_some_and(|tile| {
                tile.city
                    .and_then(|id| self.game.cities.get(id))
                    .is_some_and(|city| city.owner == owner && city.hp > 0)
                    || tile
                        .district
                        .and_then(|id| self.game.districts.get(id))
                        .is_some_and(|district| {
                            self.game
                                .cities
                                .get(district.city)
                                .is_some_and(|c| c.owner == owner)
                                && district
                                    .fortification
                                    .as_ref()
                                    .is_some_and(|f| f.inner_hp > 0)
                        })
            });
        }
        self.entities
            .current_cities_at(plot)
            .any(|(_, city)| city.owner == owner && city.hp > 0)
            || self.entities.current_districts_at(plot).any(|(id, site)| {
                site.owner == owner && self.district_hp(id, site).is_some_and(|hp| hp > 0)
            })
    }

    pub(super) fn protected_patrol(self, plot: PlotId) -> bool {
        self.entities
            .current_units_at(plot)
            .any(|(_, unit)| self.protects(unit.owner, plot))
            || (self.protects(self.actor, plot)
                && self.player.units.iter().any(|&id| {
                    self.game
                        .units
                        .get(id)
                        .is_some_and(|unit| unit.owner == self.actor && unit.plot == plot)
                }))
    }

    pub(super) fn deck(self, rules: &Ruleset, plot: PlotId) -> bool {
        crate::bridges::disclosed_deck(rules, self.tile(plot), self.wonder_site(plot))
    }

    pub(super) fn bridge_step(
        self,
        rules: &Ruleset,
        from: PlotId,
        to: PlotId,
    ) -> crate::bridges::Step {
        crate::bridges::disclosed_step(
            rules,
            self.game.board.geometry(),
            from,
            to,
            |plot| self.tile(plot),
            |plot| self.wonder_site(plot),
        )
    }

    pub(super) fn cliff(self, rules: &Ruleset, unit: &Unit, to: PlotId) -> bool {
        let from = unit.plot;
        self.player
            .known_cliff_edges
            .get(&crate::cliffs::edge(from, to))
            == Some(&true)
            && crate::cliffs::land_shore_checks(rules, unit)
            && crate::cliffs::shore_blocked(
                self.game,
                self.actor,
                (from, to),
                (self.tile(from), self.tile(to)),
                self.bridge_step(rules, from, to),
                unit.embarked,
            )
    }

    pub(super) fn naval_edge(self, from: PlotId, to: PlotId) -> bool {
        self.naval_ports(from).admits(to) && self.naval_ports(to).admits(from)
    }

    pub(super) fn naval_passage(self, rules: &Ruleset, plot: PlotId) -> bool {
        crate::canals::disclosed_naval_passage(rules, self.tile(plot), self.visible(plot), |id| {
            self.district(id, plot).is_some_and(|district| {
                crate::canals::is_canal(rules, district.kind.as_str())
                    && crate::production::district_operational(district)
            })
        })
    }

    fn naval_ports(self, plot: PlotId) -> crate::traversal::Ports<'a> {
        let Some(tile) = self.tile(plot) else {
            return crate::traversal::Ports::Unknown;
        };
        crate::canals::disclosed_ports(
            tile.district
                .and_then(|id| self.district(id, plot))
                .map(|d| &d.layout),
            self.wonder_site(plot).map(|site| &site.layout),
        )
    }
}

/// Prepared once per ready attacker. Rejected actors never enumerate targets.
pub(crate) struct Assessment<'a> {
    rules: &'a Ruleset,
    id: UnitId,
    unit: &'a Unit,
    definition: &'a crate::rules::UnitDef,
    stats: UnitStats,
    capabilities: Option<MovementCapabilities>,
    melee_movement: bool,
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
    district_hp: Option<i32>,
    definition: Option<&'a crate::rules::UnitDef>,
    embarked: bool,
    melee_civilian: bool,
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
    bridge: crate::bridges::Step,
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

    fn disclosed(tile: Option<&'a Plot>, capabilities: Option<&'a MovementCapabilities>) -> Self {
        Self { tile, capabilities }
    }
}

fn require(ok: bool, error: &'static str) -> Result<(), &'static str> {
    if ok { Ok(()) } else { Err(error) }
}

/// Cheap shared actor rejection precedes stat, support and target work.
fn ready(
    rules: &Ruleset,
    unit: &Unit,
    definition: &crate::rules::UnitDef,
) -> Result<(), &'static str> {
    require(unit.kind != "spy", "use Espionage commands for spies")?;
    require(
        definition.domain != Domain::Air,
        "use Air commands for aircraft",
    )?;
    require(
        super::combat::attack_ready(rules, unit, definition),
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
    let own_walls = |game: &Game, tile: Option<&Plot>| {
        tile.and_then(|tile| tile.city).is_some_and(|id| {
            game.cities
                .get(id)
                .is_some_and(|city| city.owner == unit.owner)
                && crate::fortifications::capacity(rules, game, id) > 0
        })
    };
    match knowledge {
        Knowledge::Actor { game, .. } => own_walls(game, game.board.get(unit.plot)),
        Knowledge::Borrowed(disclosed) => own_walls(disclosed.game, disclosed.tile(unit.plot)),
    }
}

impl<'a> Assessment<'a> {
    pub(crate) fn actor(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<Self, &'static str> {
        Self::for_owned(rules, game, actor, id, Knowledge::Actor { game, actor })
    }

    pub(super) fn borrowed(
        rules: &'a Ruleset,
        disclosed: Disclosed<'a>,
        id: UnitId,
    ) -> Result<Self, &'static str> {
        Self::for_owned(
            rules,
            disclosed.game,
            disclosed.actor,
            id,
            Knowledge::Borrowed(disclosed),
        )
    }

    fn for_owned(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
        knowledge: Knowledge<'a>,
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
        ready(rules, unit, definition)?;
        if matches!(knowledge, Knowledge::Borrowed(_)) {
            require(
                unit.hp > 0 && !definition.attack_modes.is_empty(),
                "unit cannot attack",
            )?;
        }
        let stats = crate::query::unit_stats(rules, game, id).ok_or("unknown attacker kind")?;
        let stock = rules.id == crate::content::STOCK_RULESET_ID;
        let after_moving = super::combat::attack_after_movement(
            rules,
            definition,
            unit,
            || {
                if stock {
                    crate::query::unescorted_unit_stats(rules, game, id).map(|s| s.movement)
                } else {
                    Some(stats.movement)
                }
            },
            || match knowledge {
                Knowledge::Borrowed(disclosed) => disclosed.player.units.iter().any(|&id| {
                    game.units.get(id).is_some_and(|convoy| {
                        convoy.owner == actor
                            && convoy.kind == "supply_convoy"
                            && game
                                .board
                                .distance(unit.plot, convoy.plot)
                                .is_some_and(|d| d <= 1)
                    })
                }),
                _ => near_support(game, id, &["supply_convoy"], 1),
            },
        );
        Ok(Self {
            rules,
            id,
            unit,
            definition,
            stats,
            capabilities: crate::query::movement_capabilities(rules, game, id),
            melee_movement: !stock || !crate::query::remaining_movement(rules, game, id).is_empty(),
            after_moving,
            elevated_source: elevated_garrison(rules, &knowledge, unit, definition),
            knowledge,
        })
    }

    pub(super) fn plot(&self) -> PlotId {
        self.unit.plot
    }

    pub(super) fn supported_modes(&self) -> &[AttackMode] {
        &self.definition.attack_modes
    }
    pub(super) fn mode(&self, mode: AttackMode) -> Result<ModeAssessment<'_, 'a>, &'static str> {
        require(
            self.definition.attack_modes.contains(&mode),
            "unit does not support attack mode",
        )?;
        require(
            !self.unit.embarked
                || self.definition.can_fight_while_embarked
                || mode == AttackMode::Melee,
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
        if self.rules.id == crate::content::STOCK_RULESET_ID && mode == AttackMode::Melee {
            require(self.melee_movement, "unit cannot attack")?;
        } else {
            require(self.after_moving, "unit cannot attack after moving")?;
        }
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
        let (owner, plot, district_hp, definition, embarked, melee_civilian) = match target {
            AttackTarget::Unit(id) => {
                let u = game.units.get(*id).ok_or("target does not exist")?;
                require(
                    !crate::fortifications::protects(game, u.owner, u.plot),
                    "unit protected by fortified site",
                )?;
                (
                    u.owner,
                    u.plot,
                    None,
                    Some(
                        self.rules
                            .units
                            .get(u.kind.as_str())
                            .ok_or("unknown target kind")?,
                    ),
                    u.embarked,
                    u.hp > 0 && mode.can_melee_target_civilian(&u.kind, u.embarked),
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
                    Some(hp),
                    None,
                    false,
                    false,
                )
            }
            AttackTarget::City(id) => {
                let c = game.cities.get(*id).ok_or("target does not exist")?;
                (c.owner, c.plot, None, None, false, false)
            }
        };
        let facts = Target {
            plot,
            district_hp,
            definition,
            embarked,
            melee_civilian,
            at_war: owner != actor && crate::query::at_war(game, actor, owner),
            visible: game
                .players
                .get(actor)
                .is_some_and(|p| p.visible.contains(&plot)),
            distance: game.board.distance(self.unit.plot, plot),
        };
        mode.target(&facts)?;
        if let AttackTarget::Unit(id) = target {
            let stock_noncombat = mode.stock_noncombat_target(&facts);
            mode.protection(
                &facts,
                Protection {
                    support_allowed: stock_noncombat
                        || support_attack_allowed(self.rules, game, self.id, *id),
                    unit_visible: crate::visibility::unit_visible(self.rules, game, actor, *id),
                    exposed_aircraft: crate::air::ranged_target_allowed(self.rules, game, *id),
                },
            )?;
            if stock_noncombat {
                mode.require_stock_defender(*id, plot)?;
            }
        }
        mode.approach(facts)
    }
}

impl<'a> ModeAssessment<'_, 'a> {
    fn can_melee_target_civilian(&self, kind: &str, embarked: bool) -> bool {
        self.mode == AttackMode::Melee
            && stock_direct_melee_civilian(
                self.attacker.rules,
                self.attacker.definition.domain,
                kind,
                embarked,
            )
            .is_some()
    }

    fn stock_noncombat_target(&self, target: &Target<'_>) -> bool {
        self.attacker.rules.id == crate::content::STOCK_RULESET_ID
            && self.mode == AttackMode::Melee
            && (target.melee_civilian
                || target.definition.is_some_and(|d| {
                    d.formation_class() == crate::rules::FormationClass::Support
                        && d.melee <= 0
                        && d.ranged <= 0
                        && d.bombard <= 0
                }))
    }

    fn require_stock_defender(&self, target: UnitId, plot: PlotId) -> Result<(), &'static str> {
        use std::cmp::Reverse;

        let a = self.attacker;
        let (game, actor) = match a.knowledge {
            Knowledge::Actor { game, actor } => (game, actor),
            Knowledge::Borrowed(disclosed) => (disclosed.game, disclosed.actor),
        };
        let hostile = |owner| {
            game.players.get(owner).is_some_and(|player| player.alive)
                && crate::query::at_war(game, actor, owner)
        };
        // Every positive-strength defender wins against the noncombat target.
        let best = game
            .main_plot_occupants_in_entry_order(a.rules, plot)
            .into_iter()
            .enumerate()
            .filter_map(|(order, occupant)| {
                let id = match occupant {
                    MainPlotOccupant::Unit(id) => id,
                    MainPlotOccupant::GreatPerson(index) => {
                        let owner = visible_melee_person_owner(game, actor, index, plot)?;
                        return hostile(owner).then_some((occupant, false, Reverse(order)));
                    }
                };
                let (owner, definition, hp, armed) = match a.knowledge {
                    Knowledge::Actor { .. } => {
                        if !crate::visibility::unit_visible(a.rules, game, actor, id) {
                            return None;
                        }
                        let unit = game.units.get(id)?;
                        let definition = a.rules.units.get_kind(&unit.kind)?;
                        (
                            unit.owner,
                            definition,
                            unit.hp,
                            crate::query::unit_base_melee_defense(game, unit, definition) > 0,
                        )
                    }
                    Knowledge::Borrowed(disclosed) => {
                        let unit = disclosed.entities.units.current(id)?;
                        if unit.plot != plot {
                            return None;
                        }
                        let definition = a.rules.units.get_kind(&unit.kind)?;
                        (
                            unit.owner,
                            definition,
                            unit.hp,
                            definition.melee > 0
                                || unit.embarked
                                    && !definition.can_fight_while_embarked
                                    && !matches!(
                                        definition.formation_class(),
                                        FormationClass::Civilian | FormationClass::Support
                                    ),
                        )
                    }
                };
                (hp > 0 && hostile(owner) && definition.domain != Domain::Air).then_some((
                    occupant,
                    armed,
                    Reverse(order),
                ))
            })
            .max_by_key(|&(_, armed, order)| (armed, order));
        require(
            best.is_some_and(|(occupant, _, _)| occupant == MainPlotOccupant::Unit(target)),
            "another unit is the melee defender for this plot",
        )
    }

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
        let ranged = self.mode != AttackMode::Melee;
        require(
            ranged || !target.embarked || self.attacker.definition.domain != Domain::Land,
            "land melee cannot attack embarked units",
        )?;
        if let Some(d) = target.definition {
            require(
                !matches!(d.class, UnitClass::Religious | UnitClass::Civilian)
                    || target.melee_civilian,
                "use CaptureCivilian for civilians or theological combat for religious units",
            )?;
            require(
                d.domain != Domain::Air || self.mode != AttackMode::Melee,
                "aircraft require a ranged attack against an exposed patrol",
            )?;
        }
        require(
            ranged
                || self.attacker.definition.domain != Domain::Land
                || target.definition.is_none_or(|d| d.domain != Domain::Sea),
            "land melee cannot attack naval units",
        )?;
        require(
            target
                .distance
                .is_some_and(|n| n <= self.max_target_distance()),
            "target out of range",
        )?;
        require(
            !ranged || target.district_hp.is_none_or(|hp| hp > 1),
            "ranged attacks cannot defeat districts",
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

    pub(super) fn borrowed_target(&self, target: CurrentTarget<'_>) -> Result<Sight, &'static str> {
        let Knowledge::Borrowed(disclosed) = self.attacker.knowledge else {
            unreachable!()
        };
        match target {
            CurrentTarget::Unit(id, unit) => self.disclosed_unit(
                id,
                DisclosedUnit {
                    owner: unit.owner,
                    plot: unit.plot,
                    kind: unit.kind.as_str(),
                    embarked: unit.embarked,
                    hp: unit.hp,
                    patrolling: unit.patrolling,
                },
            ),
            CurrentTarget::City(city) => {
                let target = self.disclosed_target(city.owner, city.plot, None, None)?;
                self.approach(target)
            }
            CurrentTarget::District(id, site) => {
                let hp = disclosed
                    .district_hp(id, site)
                    .ok_or("district is not defensible")?;
                self.disclosed_site(site.owner, site.plot, hp)
            }
        }
    }

    fn disclosed_site(
        &self,
        owner: PlayerId,
        plot: PlotId,
        hp: i32,
    ) -> Result<Sight, &'static str> {
        require(hp > 0, "district already defeated")?;
        let target = self.disclosed_target(owner, plot, Some(hp), None)?;
        self.approach(target)
    }

    fn disclosed_target(
        &self,
        owner: PlayerId,
        plot: PlotId,
        district_hp: Option<i32>,
        unit: Option<(&'a crate::rules::UnitDef, DisclosedUnit<'_>)>,
    ) -> Result<Target<'a>, &'static str> {
        let a = self.attacker;
        let (at_war, visible, distance) = match a.knowledge {
            Knowledge::Borrowed(disclosed) => (
                crate::query::at_war(disclosed.game, disclosed.actor, owner),
                disclosed.visible(plot),
                disclosed.game.board.distance(a.unit.plot, plot),
            ),
            Knowledge::Actor { .. } => unreachable!(),
        };
        let target = Target {
            plot,
            district_hp,
            definition: unit.as_ref().map(|(definition, _)| *definition),
            embarked: unit.as_ref().is_some_and(|(_, unit)| unit.embarked),
            melee_civilian: unit.is_some_and(|(_, unit)| {
                unit.hp > 0 && self.can_melee_target_civilian(unit.kind, unit.embarked)
            }),
            at_war,
            visible,
            distance,
        };
        self.target(&target)?;
        Ok(target)
    }

    fn disclosed_unit(&self, id: UnitId, unit: DisclosedUnit<'_>) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let definition = a.rules.units.get(unit.kind).ok_or("unknown target kind")?;
        let target =
            self.disclosed_target(unit.owner, unit.plot, None, Some((definition, unit)))?;
        let airborne = definition.domain == Domain::Air;
        let stock_noncombat = self.stock_noncombat_target(&target);
        let (support_allowed, exposed_aircraft) = match a.knowledge {
            Knowledge::Borrowed(disclosed) => {
                require(
                    !disclosed.protects(unit.owner, unit.plot),
                    "unit protected by fortified site",
                )?;
                if stock_noncombat {
                    self.require_stock_defender(id, unit.plot)?;
                }
                (
                    stock_noncombat
                        || support_attack_allowed_disclosed(
                            a.rules,
                            a.unit,
                            (unit.kind, unit.embarked),
                            || disclosed.deck(a.rules, unit.plot),
                            disclosed
                                .entities
                                .current_units_at(unit.plot)
                                .filter(|(_, guard)| guard.owner == unit.owner)
                                .map(|(_, guard)| (guard.kind.as_str(), guard.embarked)),
                        ),
                    !airborne || (unit.patrolling && !disclosed.protected_patrol(unit.plot)),
                )
            }
            Knowledge::Actor { .. } => unreachable!(),
        };
        self.protection(
            &target,
            Protection {
                support_allowed,
                unit_visible: true,
                exposed_aircraft,
            },
        )?;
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
                bridge: if ranged {
                    Default::default()
                } else {
                    crate::bridges::step(a.rules, game, a.unit.plot, plot)
                },
                naval_edge: ranged || crate::canals::naval_edge(a.rules, game, a.unit.plot, plot),
                naval_passage: !ranged && crate::canals::naval_passage(a.rules, game, plot),
                traversal: if ranged {
                    Traversal::disclosed(game.board.get(plot), a.capabilities.as_ref())
                } else {
                    Traversal::authoritative(game.board.get(plot), a.capabilities.as_ref())?
                },
            },
            Knowledge::Borrowed(disclosed) => {
                let from = a.unit.plot;
                let tile = disclosed.tile(plot);
                let cliff = !ranged && disclosed.cliff(a.rules, a.unit, plot);
                Approach {
                    sight: if ranged && a.stats.range <= 2 {
                        crate::geography::actor_line_of_sight_from(
                            disclosed.game,
                            disclosed.actor,
                            from,
                            plot,
                            a.elevated_source,
                        )
                    } else {
                        Sight::Clear
                    },
                    cliff,
                    target_deck: !ranged && disclosed.deck(a.rules, plot),
                    bridge: if ranged {
                        Default::default()
                    } else {
                        disclosed.bridge_step(a.rules, from, plot)
                    },
                    naval_edge: ranged || disclosed.naval_edge(from, plot),
                    naval_passage: !ranged && disclosed.naval_passage(a.rules, plot),
                    traversal: Traversal::disclosed(tile, a.capabilities.as_ref()),
                }
            }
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
        let land = definition.domain == Domain::Land;
        let embarked_after = land && path.bridge.land_arrives_embarked(unit.embarked, water);
        require(!embarked_after, "land melee cannot attack onto water")?;
        if path.target_deck
            && let Some(d) = target.definition
        {
            require(
                land == (d.domain == Domain::Land && !target.embarked),
                "melee target is on the other bridge surface",
            )?;
        }
        let traversal = &path.traversal;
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
                    crate::query::step_terrain_entry_allowed(
                        caps,
                        tile,
                        path.naval_passage,
                        path.bridge,
                        unit.embarked,
                    )
                }),
            "melee target terrain is impassable",
        )?;
    }
    Ok(path.sight)
}
