//! Borrowed combat admission, staged before expensive protection/path queries.
use super::*;
use crate::{
    engine::{AttackMode, AttackTarget},
    geography::Sight,
    query::{MovementCapabilities, UnitStats},
    visibility::intelligence::{PlayerEntityKnowledge, PublicCity, PublicDistrict, PublicUnit},
};
use std::cmp::Reverse;

pub(crate) mod priority_target;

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
    Unit(&'a PublicUnit),
    City(&'a PublicCity),
    District(DistrictId, &'a PublicDistrict),
}

impl CurrentTarget<'_> {
    pub(super) fn plot(&self) -> PlotId {
        match self {
            Self::Unit(unit) => unit.plot,
            Self::City(city) => city.plot,
            Self::District(_, district) => district.plot,
        }
    }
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolvedAttackTarget {
    Physical(AttackTarget),
    GreatPerson(u32, PlotId),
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

    fn current(self, target: AttackTarget) -> Option<CurrentTarget<'a>> {
        Some(match target {
            AttackTarget::Unit(id) => CurrentTarget::Unit(self.entities.units.current(id)?),
            AttackTarget::City(id) => CurrentTarget::City(self.entities.cities.current(id)?),
            AttackTarget::District(id) => {
                CurrentTarget::District(id, self.entities.districts.current(id)?)
            }
            AttackTarget::Plot(_) => return None,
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

#[derive(Clone, Copy)]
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
            require(
                self.unit.hp > 0 && self.melee_movement,
                "unit cannot attack",
            )?;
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
        target: AttackTarget,
    ) -> Result<(Sight, ResolvedAttackTarget), &'static str> {
        let mode = self.mode(mode)?;
        if mode.stock_plot_melee() {
            return mode.plot_attack(target);
        }
        if mode.stock_plot_ranged() {
            return mode.ranged_plot_attack(target);
        }
        require(
            !matches!(target, AttackTarget::Plot(_)),
            "plot targets require ordinary stock unit combat",
        )?;
        Ok((
            mode.authoritative_target(target)?,
            ResolvedAttackTarget::Physical(target),
        ))
    }
}

impl<'a> ModeAssessment<'_, 'a> {
    fn authoritative_target(&self, target: AttackTarget) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let Knowledge::Actor { game, actor } = a.knowledge else {
            unreachable!()
        };
        let (owner, plot, district_hp, definition, embarked, melee_civilian) = match target {
            AttackTarget::Unit(id) => {
                let u = game.units.get(id).ok_or("target does not exist")?;
                // Stock plot attacks already prioritize the defensible site.
                require(
                    a.rules.id == crate::content::STOCK_RULESET_ID
                        || !crate::fortifications::protects(game, u.owner, u.plot),
                    "unit protected by fortified site",
                )?;
                (
                    u.owner,
                    u.plot,
                    None,
                    Some(
                        a.rules
                            .units
                            .get(u.kind.as_str())
                            .ok_or("unknown target kind")?,
                    ),
                    u.embarked,
                    u.hp > 0 && self.can_melee_target_civilian(&u.kind, u.embarked),
                )
            }
            AttackTarget::District(id) => {
                let d = game.districts.get(id).ok_or("target does not exist")?;
                let hp = d
                    .fortification
                    .as_ref()
                    .ok_or("district is not defensible")?
                    .inner_hp;
                require(
                    a.rules.id == crate::content::STOCK_RULESET_ID || hp > 0,
                    "district already defeated",
                )?;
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
                let c = game.cities.get(id).ok_or("target does not exist")?;
                (c.owner, c.plot, None, None, false, false)
            }
            AttackTarget::Plot(_) => unreachable!("plot is resolved before target admission"),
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
            distance: game.board.distance(a.unit.plot, plot),
        };
        self.target(&facts)?;
        if let AttackTarget::Unit(id) = target {
            let stock_noncombat = self.stock_noncombat_target(&facts);
            self.protection(
                &facts,
                Protection {
                    support_allowed: stock_noncombat
                        || support_attack_allowed(a.rules, game, a.id, id),
                    unit_visible: crate::visibility::unit_visible(a.rules, game, actor, id),
                    exposed_aircraft: crate::air::ranged_target_allowed(a.rules, game, id),
                },
            )?;
        }
        self.approach(facts)
    }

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

    pub(super) fn stock_plot_melee(&self) -> bool {
        self.mode == AttackMode::Melee && self.attacker.rules.id == crate::content::STOCK_RULESET_ID
    }

    pub(super) fn stock_plot_ranged(&self) -> bool {
        self.mode != AttackMode::Melee && self.attacker.rules.id == crate::content::STOCK_RULESET_ID
    }

    fn game_and_actor(&self) -> (&'a Game, PlayerId) {
        match self.attacker.knowledge {
            Knowledge::Actor { game, actor } => (game, actor),
            Knowledge::Borrowed(disclosed) => (disclosed.game, disclosed.actor),
        }
    }

    fn disclosed(&self) -> Option<Disclosed<'a>> {
        match self.attacker.knowledge {
            Knowledge::Borrowed(disclosed) => Some(disclosed),
            Knowledge::Actor { .. } => None,
        }
    }

    fn target_plot(&self, target: AttackTarget) -> Option<PlotId> {
        if let AttackTarget::Plot(plot) = target {
            return Some(plot);
        }
        let (game, actor) = self.game_and_actor();
        if let Some(disclosed) = self.disclosed() {
            return Some(disclosed.current(target)?.plot());
        }
        let plot = match target {
            AttackTarget::Unit(id) => {
                if !crate::visibility::unit_visible(self.attacker.rules, game, actor, id) {
                    return None;
                }
                game.units.get(id)?.plot
            }
            AttackTarget::City(id) => game.cities.get(id)?.plot,
            AttackTarget::District(id) => game.districts.get(id)?.plot,
            AttackTarget::Plot(_) => unreachable!(),
        };
        game.players
            .get(actor)?
            .visible
            .contains(&plot)
            .then_some(plot)
    }

    fn plot_attack(
        &self,
        requested: AttackTarget,
    ) -> Result<(Sight, ResolvedAttackTarget), &'static str> {
        let plot = self.target_plot(requested).ok_or("target does not exist")?;
        self.melee_placement(plot)?;
        let target = self
            .melee_defender(plot)
            .ok_or("plot has no visible melee defender")?;
        if !matches!(requested, AttackTarget::Plot(_)) {
            require(
                target == ResolvedAttackTarget::Physical(requested),
                "another target is the melee defender for this plot",
            )?;
        }
        let sight = match target {
            ResolvedAttackTarget::Physical(target) => self.physical_target(target)?,
            ResolvedAttackTarget::GreatPerson(index, _) => {
                let (game, _) = self.game_and_actor();
                let person = &game.systems.culture.people[index as usize];
                let sea = crate::culture::person_is_admiral(person) || person.embarked(game);
                require(
                    (self.attacker.definition.domain == Domain::Sea) == sea,
                    "melee target is on another surface",
                )?;
                Sight::Clear
            }
        };
        Ok((sight, target))
    }

    fn physical_target(&self, target: AttackTarget) -> Result<Sight, &'static str> {
        match self.disclosed() {
            Some(disclosed) => {
                self.borrowed_target(disclosed.current(target).ok_or("target is not visible")?)
            }
            None => self.authoritative_target(target),
        }
    }

    fn ranged_plot_attack(
        &self,
        requested: AttackTarget,
    ) -> Result<(Sight, ResolvedAttackTarget), &'static str> {
        let (game, actor) = self.game_and_actor();
        let plot = self.target_plot(requested).ok_or("target does not exist")?;
        require(
            game.players
                .get(actor)
                .is_some_and(|player| player.visible.contains(&plot)),
            "target is not visible",
        )?;
        require(
            game.board
                .distance(self.attacker.unit.plot, plot)
                .is_some_and(|distance| distance <= self.max_target_distance()),
            "target out of range",
        )?;
        let target = self
            .ranged_defender(plot)
            .ok_or("plot has no visible ranged defender")?;
        require(
            matches!(requested, AttackTarget::Plot(_)) || target == requested,
            "another target is the ranged defender for this plot",
        )?;
        Ok((
            self.physical_target(target)?,
            ResolvedAttackTarget::Physical(target),
        ))
    }

    fn melee_placement(&self, plot: PlotId) -> Result<(), &'static str> {
        let (game, actor) = self.game_and_actor();
        let a = self.attacker;
        require(
            game.board.distance(a.unit.plot, plot) == Some(1),
            "melee target must be adjacent",
        )?;
        require(
            game.players
                .get(actor)
                .is_some_and(|p| p.visible.contains(&plot)),
            "target is not visible",
        )?;
        let (tile, passable) = match self.disclosed() {
            Some(disclosed) => (
                disclosed.tile(plot),
                crate::geography::known_natural_wonder_at(game, actor, plot)
                    .is_none_or(|(_, wonder)| crate::geography::definition(wonder).passable),
            ),
            None => (game.board.get(plot), crate::geography::passable(game, plot)),
        };
        require(passable, "melee target terrain is impassable")?;
        let mut defensible_at_war = false;
        if let Some((_, city, defensible)) = self.defensible_site(plot, tile)
            && city.owner != actor
        {
            if crate::query::at_war(game, actor, city.owner) {
                defensible_at_war = defensible;
            } else {
                require(
                    super::historical_district_base_strength(game, city) <= 0,
                    "neutral fortified district blocks melee attack",
                )?;
            }
        }
        let target = Target {
            plot,
            district_hp: None,
            definition: None,
            embarked: false,
            melee_civilian: false,
            at_war: false,
            visible: true,
            distance: Some(1),
        };
        for id in super::movement_participants(game, a.id) {
            let unit = game
                .units
                .get(id)
                .ok_or("missing melee movement participant")?;
            let definition = a
                .rules
                .units
                .get_kind(&unit.kind)
                .ok_or("unknown participant kind")?;
            require(
                tile.is_none_or(|tile| {
                    crate::query::movement::territorial_entry_allowed(a.rules, game, id, tile.owner)
                }),
                "closed borders block melee attack",
            )?;
            if defensible_at_war && super::military(a.rules, unit) {
                require(
                    definition.ranged <= definition.melee && definition.bombard <= definition.melee,
                    "unit cannot use melee against a fortified district",
                )?;
            }
            self.approach_for(target, id)?;
        }
        Ok(())
    }

    /// Installed Garrison capacity and current wartime defensibility are independent.
    fn defensible_site(
        &self,
        plot: PlotId,
        tile: Option<&Plot>,
    ) -> Option<(AttackTarget, &'a City, bool)> {
        let (game, _) = self.game_and_actor();
        let tile = tile?;
        let disclosed = self.disclosed();
        if let Some(id) = tile.city {
            let city = game.cities.get(id).filter(|city| city.plot == plot)?;
            if let Some(disclosed) = disclosed {
                let known = disclosed.entities.cities.current(id)?;
                require(
                    known.plot == plot && known.owner == city.owner,
                    "stale city",
                )
                .ok()?;
            }
            return Some((AttackTarget::City(id), city, true));
        }
        let id = tile.district?;
        let district = match disclosed {
            Some(disclosed) => disclosed.district(id, plot)?,
            None => game
                .districts
                .get(id)
                .filter(|district| district.plot == plot)?,
        };
        self.attacker
            .rules
            .districts
            .get(district.kind.as_str())
            .filter(|definition| definition.defensible)?;
        Some((
            AttackTarget::District(id),
            game.cities.get(district.city)?,
            crate::production::district_operational(district),
        ))
    }

    fn melee_defender(&self, plot: PlotId) -> Option<ResolvedAttackTarget> {
        let a = self.attacker;
        let (game, actor) = self.game_and_actor();
        let disclosed = self.disclosed();
        let hostile = |owner| {
            game.players.get(owner).is_some_and(|player| player.alive)
                && crate::query::at_war(game, actor, owner)
        };
        let tile = match disclosed {
            Some(disclosed) => disclosed.tile(plot),
            None => game.board.get(plot),
        };
        if let Some((target, city, true)) = self.defensible_site(plot, tile)
            && hostile(city.owner)
        {
            return Some(ResolvedAttackTarget::Physical(target));
        }
        game.main_plot_occupants_in_entry_order(a.rules, plot)
            .into_iter()
            .filter_map(|occupant| match occupant {
                MainPlotOccupant::Unit(id) => {
                    let unit = game.units.get(id)?;
                    if let Some(disclosed) = disclosed {
                        let known = disclosed.entities.units.current(id)?;
                        if known.plot != plot
                            || known.owner != unit.owner
                            || known.kind != unit.kind
                        {
                            return None;
                        }
                    }
                    if !crate::visibility::unit_visible(a.rules, game, actor, id) {
                        return None;
                    }
                    let definition = a.rules.units.get_kind(&unit.kind)?;
                    (unit.hp > 0 && hostile(unit.owner) && definition.domain != Domain::Air).then(
                        || {
                            (
                                ResolvedAttackTarget::Physical(AttackTarget::Unit(id)),
                                stock_raw_combat_strengths(a.rules, game, id, unit, definition)
                                    .melee,
                            )
                        },
                    )
                }
                MainPlotOccupant::GreatPerson(index) => {
                    let owner = visible_melee_person_owner(game, actor, index, plot)?;
                    hostile(owner).then_some((ResolvedAttackTarget::GreatPerson(index, plot), 0))
                }
            })
            .reduce(|best, candidate| {
                if candidate.1 > best.1 {
                    candidate
                } else {
                    best
                }
            })
            .map(|(target, _)| target)
    }

    fn ranged_defender(&self, plot: PlotId) -> Option<AttackTarget> {
        let a = self.attacker;
        let (game, actor) = self.game_and_actor();
        let disclosed = self.disclosed();
        let hostile = |owner| {
            game.players.get(owner).is_some_and(|player| player.alive)
                && crate::query::at_war(game, actor, owner)
        };
        let tile = match disclosed {
            Some(disclosed) => disclosed.tile(plot),
            None => game.board.get(plot),
        };
        if let Some((target, city, true)) = self.defensible_site(plot, tile)
            && hostile(city.owner)
        {
            return Some(target);
        }
        let layer = a.rules.stock_unit_location_layer(&a.unit.kind)?;
        let mut best = None;
        let mut consider = |id, unit: &Unit| {
            let Some(definition) = a.rules.units.get_kind(&unit.kind) else {
                return;
            };
            if !hostile(unit.owner)
                || unit.hp <= 0
                || definition.domain == Domain::Air
                || a.rules.stock_unit_location_layer(&unit.kind) != Some(layer)
            {
                return;
            }
            let strengths = stock_raw_combat_strengths(a.rules, game, id, unit, definition);
            if !strengths.is_combat() {
                return;
            }
            let candidate = (
                strengths.melee,
                Reverse(game.units.plot_entry_order(id)),
                Reverse(id),
            );
            if best.is_none_or(|current| candidate > current) {
                best = Some(candidate);
            }
        };
        if let Some(disclosed) = disclosed {
            for (id, known) in disclosed.entities.current_units_at(plot) {
                if let Some(unit) = game.units.get(id)
                    && unit.plot == plot
                    && unit.owner == known.owner
                    && unit.kind == known.kind
                {
                    consider(id, unit);
                }
            }
        } else {
            for (id, unit) in game.units.iter().filter(|(_, unit)| unit.plot == plot) {
                if crate::visibility::unit_visible(a.rules, game, actor, id) {
                    consider(id, unit);
                }
            }
        }
        best.map(|(_, _, Reverse(id))| AttackTarget::Unit(id))
    }

    pub(super) fn borrowed_attack(
        &self,
        target: AttackTarget,
    ) -> Result<(Sight, ResolvedAttackTarget), &'static str> {
        if self.stock_plot_melee() {
            return self.plot_attack(target);
        }
        if self.stock_plot_ranged() {
            return self.ranged_plot_attack(target);
        }
        Ok((
            self.physical_target(target)?,
            ResolvedAttackTarget::Physical(target),
        ))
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
            !ranged || self.stock_plot_ranged() || target.district_hp.is_none_or(|hp| hp > 1),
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
            CurrentTarget::Unit(unit) => self.disclosed_unit(DisclosedUnit {
                owner: unit.owner,
                plot: unit.plot,
                kind: unit.kind.as_str(),
                embarked: unit.embarked,
                hp: unit.hp,
                patrolling: unit.patrolling,
            }),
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
        require(
            self.attacker.rules.id == crate::content::STOCK_RULESET_ID || hp > 0,
            "district already defeated",
        )?;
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

    fn disclosed_unit(&self, unit: DisclosedUnit<'_>) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let definition = a.rules.units.get(unit.kind).ok_or("unknown target kind")?;
        let target =
            self.disclosed_target(unit.owner, unit.plot, None, Some((definition, unit)))?;
        let airborne = definition.domain == Domain::Air;
        let stock_noncombat = self.stock_noncombat_target(&target);
        let (support_allowed, exposed_aircraft) = match a.knowledge {
            Knowledge::Borrowed(disclosed) => {
                require(
                    a.rules.id == crate::content::STOCK_RULESET_ID
                        || !disclosed.protects(unit.owner, unit.plot),
                    "unit protected by fortified site",
                )?;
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
        if self.stock_plot_melee() {
            // Placement already checked the approach for every formation member.
            require_melee_bridge_surface(self.attacker.definition.domain, &target, || {
                self.target_deck(target.plot)
            })?;
            Ok(Sight::Clear)
        } else {
            self.approach_for(target, self.attacker.id)
        }
    }

    fn target_deck(&self, plot: PlotId) -> bool {
        let a = self.attacker;
        match a.knowledge {
            Knowledge::Actor { game, .. } => crate::bridges::deck(a.rules, game, plot),
            Knowledge::Borrowed(disclosed) => disclosed.deck(a.rules, plot),
        }
    }

    fn approach_for(&self, target: Target<'_>, id: UnitId) -> Result<Sight, &'static str> {
        let a = self.attacker;
        let (game, _) = self.game_and_actor();
        let participant_capabilities;
        let (unit, definition, capabilities) = if id == a.id {
            (a.unit, a.definition, a.capabilities.as_ref())
        } else {
            let unit = game
                .units
                .get(id)
                .ok_or("missing melee movement participant")?;
            let definition = a
                .rules
                .units
                .get_kind(&unit.kind)
                .ok_or("unknown participant kind")?;
            participant_capabilities = crate::query::movement_capabilities(a.rules, game, id);
            (unit, definition, participant_capabilities.as_ref())
        };
        let ranged = self.mode != AttackMode::Melee;
        let plot = target.plot;
        let approach = match a.knowledge {
            Knowledge::Actor { game, actor } => Approach {
                sight: if ranged && a.stats.range <= 2 {
                    crate::geography::actor_line_of_sight_from(
                        game,
                        actor,
                        unit.plot,
                        plot,
                        a.elevated_source,
                    )
                } else {
                    Sight::Clear
                },
                cliff: !ranged && crate::cliffs::blocked(a.rules, game, id, plot),
                bridge: if ranged {
                    Default::default()
                } else {
                    crate::bridges::step(a.rules, game, unit.plot, plot)
                },
                naval_edge: ranged || crate::canals::naval_edge(a.rules, game, unit.plot, plot),
                naval_passage: !ranged && crate::canals::naval_passage(a.rules, game, plot),
                traversal: if ranged {
                    Traversal::disclosed(game.board.get(plot), capabilities)
                } else {
                    Traversal::authoritative(game.board.get(plot), capabilities)?
                },
            },
            Knowledge::Borrowed(disclosed) => {
                let from = unit.plot;
                let tile = disclosed.tile(plot);
                let cliff = !ranged && disclosed.cliff(a.rules, unit, plot);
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
                    bridge: if ranged {
                        Default::default()
                    } else {
                        disclosed.bridge_step(a.rules, from, plot)
                    },
                    naval_edge: ranged || disclosed.naval_edge(from, plot),
                    naval_passage: !ranged && disclosed.naval_passage(a.rules, plot),
                    traversal: Traversal::disclosed(tile, capabilities),
                }
            }
        };
        admit_path(
            unit,
            definition,
            self.mode,
            &target,
            &approach,
            id == a.id,
            || self.target_deck(plot),
        )
    }
}

fn require_melee_bridge_surface(
    attacker: Domain,
    target: &Target<'_>,
    deck: impl FnOnce() -> bool,
) -> Result<(), &'static str> {
    let different_surface = target.definition.is_some_and(|defender| {
        (attacker == Domain::Land) != (defender.domain == Domain::Land && !target.embarked)
    });
    require(
        !different_surface || !deck(),
        "melee target is on the other bridge surface",
    )
}

/// Pure final path admission; reached only after ready mode, cheap target and protection stages.
fn admit_path(
    unit: &Unit,
    definition: &crate::rules::UnitDef,
    mode: AttackMode,
    target: &Target<'_>,
    path: &Approach<'_>,
    lead: bool,
    deck: impl FnOnce() -> bool,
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
        require(
            !lead || !embarked_after,
            "land melee cannot attack onto water",
        )?;
        require_melee_bridge_surface(definition.domain, target, deck)?;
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

pub(crate) struct DisclosedPlotDefender {
    pub(crate) owner: PlayerId,
    pub(crate) hp: Option<i32>,
    pub(crate) city: bool,
}

pub(crate) fn disclosed_plot_defender(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    entities: &PlayerEntityKnowledge,
    attacker: UnitId,
    mode: AttackMode,
    plot: PlotId,
) -> Option<DisclosedPlotDefender> {
    let disclosed = Disclosed::with_entities(game, actor, entities)?;
    let assessment = Assessment::borrowed(rules, disclosed, attacker).ok()?;
    let (_, target) = assessment
        .mode(mode)
        .ok()?
        .borrowed_attack(AttackTarget::Plot(plot))
        .ok()?;
    let (owner, hp, city) = match target {
        ResolvedAttackTarget::Physical(target) => match disclosed.current(target)? {
            CurrentTarget::Unit(unit) => (unit.owner, Some(unit.hp), false),
            CurrentTarget::City(city) => (city.owner, Some(city.hp), true),
            CurrentTarget::District(id, site) => {
                (site.owner, disclosed.district_hp(id, site), false)
            }
        },
        ResolvedAttackTarget::GreatPerson(index, _) => (
            visible_melee_person_owner(game, actor, index, plot)?,
            None,
            false,
        ),
    };
    Some(DisclosedPlotDefender { owner, hp, city })
}
