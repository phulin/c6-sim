//! Direct and automatic air encounters.
use super::{
    decision::{Facts, ObservedUnit},
    *,
};
use crate::model::DistrictKind;
use crate::rules::FormationClass;
use crate::tactics::combat_assessment::visible_melee_person_owner;
use crate::tactics::{
    AttackMethod, CombatContext, CombatStrength, Experience, StockRawCombatStrengths,
    stock_raw_combat_strengths,
};

pub(super) fn stock_conventional(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

pub(super) fn stock_can_attack_owner(facts: Facts<'_>, owner: PlayerId) -> bool {
    let Facts { game, actor, .. } = facts;
    let Some(defender) = game.players.get(owner).filter(|player| player.alive) else {
        return false;
    };
    if owner == actor || crate::diplomacy::has_permanent_alliance(game, actor, owner) {
        return false;
    }
    if facts.at_war(owner) {
        return true;
    }
    // The combat check asks whether declaration is permissible. First contact
    // and a separately issued war declaration are independent orders.
    facts.player.civilization != "canada"
        && defender.civilization != "canada"
        && crate::diplomacy::alliance(game, actor, owner).is_none()
        && !crate::diplomacy::stock_team_war_has_relationship(game, actor, owner)
        && game
            .diplomacy
            .relation(actor, owner)
            .is_none_or(|relation| {
                !relation.friendship && !relation.alliance && relation.peace_until <= game.turn
            })
}

fn can_strike_air(rules: &Ruleset, game: &Game, striker: UnitId) -> bool {
    let unit = game.units.get(striker).unwrap();
    required_unit_definition(rules, &unit.kind).class == UnitClass::AirFighter
}

fn protected_patrol(game: &Game, plot: PlotId) -> bool {
    game.units
        .iter()
        .any(|(_, u)| u.plot == plot && crate::fortifications::protects(game, u.owner, plot))
}
pub fn direct_target_allowed(
    rules: &Ruleset,
    game: &Game,
    attacker: UnitId,
    target: UnitId,
    mode: crate::rules::AttackMode,
) -> bool {
    let Some(v) = game.units.get(target) else {
        return false;
    };
    if crate::fortifications::protects(game, v.owner, v.plot) {
        return false;
    }
    if required_unit_definition(rules, &v.kind).domain != Domain::Air {
        return true;
    }
    let Some(u) = game.units.get(attacker) else {
        return false;
    };
    let d = required_unit_definition(rules, &u.kind);
    d.domain != Domain::Air
        && mode != crate::rules::AttackMode::Melee
        && d.attack_modes.contains(&mode)
        && ranged_target_allowed(rules, game, target)
}
pub fn ranged_target_allowed(rules: &Ruleset, game: &Game, target: UnitId) -> bool {
    let Some(v) = game.units.get(target) else {
        return false;
    };
    !crate::fortifications::protects(game, v.owner, v.plot)
        && (required_unit_definition(rules, &v.kind).domain != Domain::Air
            || (game
                .systems
                .air
                .aircraft
                .get(&target)
                .is_some_and(|a| a.patrol.is_some())
                && !protected_patrol(game, v.plot)))
}

pub(super) fn strike_target_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
    target: UnitId,
) -> bool {
    let Some(v) = game.units.get(target) else {
        return false;
    };
    if crate::fortifications::protects(game, v.owner, v.plot) {
        return false;
    }
    let fighter = required_unit_definition(rules, &game.units.get(attacker).unwrap().kind).class
        == UnitClass::AirFighter;
    let d = required_unit_definition(rules, &v.kind);
    if matches!(d.class, UnitClass::Civilian | UnitClass::Religious) {
        return false;
    }
    if d.domain == Domain::Air {
        return can_strike_air(rules, game, attacker)
            && game
                .systems
                .air
                .aircraft
                .get(&target)
                .is_some_and(|a| a.patrol.is_some())
            && !protected_patrol(game, v.plot);
    }
    // Visible patrols are the fighter's target; concealed units cannot affect admission.
    !fighter
        || !game.systems.air.aircraft.iter().any(|(id, a)| {
            a.patrol == Some(v.plot)
                && game.units.get(*id).is_some_and(|u| u.owner == v.owner)
                && crate::visibility::unit_visible(rules, game, actor, *id)
        })
}
/// Disclosed strike admission for one owned aircraft.
pub(super) struct StrikeQuery<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    id: UnitId,
    attacker: &'a Unit,
    range: u32,
    fighter: bool,
    stock_stats: Option<StockRawCombatStrengths>,
}

#[derive(Clone, Copy)]
enum StockSelection {
    Check,
    Execute { exclude_air: bool },
}

impl<'a, 'r> StrikeQuery<'a, 'r> {
    pub fn new(rules: &'r Ruleset, facts: Facts<'a>, id: UnitId) -> Result<Self, String> {
        let stock = stock_conventional(rules);
        let attacker = if stock {
            ready_for_air_attack(rules, facts.game, facts.actor, id)?
        } else {
            facts
                .owned_unit(id)
                .filter(|unit| {
                    unit.hp > 0 && !unit.movement.is_empty() && facts.aircraft(id).is_some()
                })
                .ok_or("aircraft not ready")?
        };
        if attacker.attacks_remaining == 0 {
            return Err("aircraft has no attacks remaining".into());
        }
        let definition = rules
            .units
            .get_kind(&attacker.kind)
            .ok_or("unknown aircraft type")?;
        Ok(Self {
            rules,
            facts,
            id,
            attacker,
            range: facts.range(rules, id, definition.range),
            fighter: definition.class == UnitClass::AirFighter,
            stock_stats: stock
                .then(|| stock_raw_combat_strengths(rules, facts.game, id, attacker, definition)),
        })
    }

    pub fn allows(&self, target: Target) -> bool {
        if self.stock_stats.is_some() {
            return self.stock_target(target).is_ok();
        }
        match target {
            Target::Unit(id) => self
                .facts
                .observed_unit(self.rules, id)
                .is_some_and(|unit| {
                    self.reaches_enemy(unit.owner, unit.plot) && self.unit_allowed(unit)
                }),
            Target::City(id) => self
                .facts
                .visible_city(id)
                .is_some_and(|(owner, plot)| self.reaches_enemy(owner, plot)),
            Target::District(id) => self
                .facts
                .visible_fortified_site(id)
                .is_some_and(|(owner, plot)| self.reaches_enemy(owner, plot)),
            Target::Plot(_) => false,
        }
    }

    pub fn commands(&self, unit: UnitId) -> impl Iterator<Item = Command> + '_ {
        let (start, end) = self.facts.range_rows(self.attacker.plot, self.range);
        let mut targets = self.facts.foreign_targets(start, end);
        if let Some(stats) = &self.stock_stats {
            let mut plots: BTreeSet<_> = targets
                .into_iter()
                .filter_map(|target| self.stock_alias_plot(target))
                .collect();
            if stats.bombard > stats.ranged {
                plots.extend(
                    self.facts
                        .visible_within(self.attacker.plot, self.range)
                        .filter(|&plot| {
                            self.facts.strike_tile(plot).is_some_and(|tile| {
                                tile.improvement.is_some() || tile.district.is_some()
                            })
                        }),
                );
            }
            targets = plots.into_iter().map(Target::Plot).collect();
        }
        targets.into_iter().filter_map(move |target| {
            self.allows(target)
                .then_some(Command::Strike { unit, target })
        })
    }

    pub(super) fn stock_target(
        &self,
        target: Target,
    ) -> Result<(PlotId, StrikePrimary), &'static str> {
        let plot = self
            .stock_alias_plot(target)
            .ok_or("missing Air Attack target")?;
        if !self
            .facts
            .distance(self.attacker.plot, plot)
            .is_some_and(|distance| distance <= self.range)
        {
            return Err("Air Attack target is out of range");
        }
        let tile = self
            .facts
            .strike_tile(plot)
            .ok_or("Air Attack target plot is not visible")?;
        if let Some(site) = self.stock_site(plot, tile) {
            return self.stock_alias_matches(target, plot, StrikePrimary::Entity(site));
        }
        let stats = self.stock_stats.as_ref().ok_or("invalid aircraft")?;
        let Some((checked, owner)) = self.stock_defender(plot, StockSelection::Check) else {
            if pillage::stock_location_eligible(self.facts, self.attacker, stats, plot, tile, 0) {
                return self.stock_alias_matches(target, plot, StrikePrimary::Location);
            }
            return Err("Air Attack found no eligible target on the plot");
        };
        if !self.stock_checked_unit_allowed(checked, owner, stats) {
            return Err("The selected Air Attack defender cannot be attacked");
        }
        let defender = match self.stock_defender(
            plot,
            StockSelection::Execute {
                exclude_air: stats.bombard > stats.ranged,
            },
        ) {
            Some((MainPlotOccupant::Unit(id), _)) => StrikePrimary::Entity(StrikeTarget::Unit(id)),
            Some((MainPlotOccupant::GreatPerson(index), _)) => StrikePrimary::GreatPerson(index),
            None => StrikePrimary::Location,
        };
        self.stock_alias_matches(target, plot, defender)
    }

    fn stock_alias_plot(&self, target: Target) -> Option<PlotId> {
        match target {
            Target::Plot(plot) => Some(plot),
            Target::Unit(id) => self
                .facts
                .observed_unit(self.rules, id)
                .map(|unit| unit.plot),
            Target::City(id) => self.facts.visible_city(id).map(|(_, plot)| plot),
            Target::District(id) => self.facts.strike_district(id).map(|(_, site)| site.plot),
        }
    }

    fn stock_alias_matches(
        &self,
        requested: Target,
        plot: PlotId,
        selected: StrikePrimary,
    ) -> Result<(PlotId, StrikePrimary), &'static str> {
        if !matches!(requested, Target::Plot(_))
            && StrikeTarget::from_alias(requested).map(StrikePrimary::Entity) != Some(selected)
        {
            return Err("The specified target is not the selected Air Attack defender");
        }
        Ok((plot, selected))
    }

    fn stock_site(&self, plot: PlotId, tile: &Plot) -> Option<StrikeTarget> {
        if let Some(id) = tile.city {
            let (owner, city_plot) = self.facts.visible_city(id)?;
            return (city_plot == plot && self.facts.at_war(owner))
                .then_some(StrikeTarget::City(id));
        }
        let id = tile.district?;
        let (owner, site) = self.facts.strike_district(id)?;
        (site.plot == plot
            && site.construction == crate::production::ConstructionStatus::Complete
            && !site.pillaged
            && self.facts.at_war(owner)
            && DistrictKind::from_key(site.kind.as_str())
                .and_then(|kind| self.rules.districts.get(kind))
                .is_some_and(|def| def.defensible)
            && self.facts.game.districts.get(id)?.fortification.is_some())
        .then_some(StrikeTarget::District(id))
    }

    fn stock_defender(
        &self,
        plot: PlotId,
        selection: StockSelection,
    ) -> Option<(MainPlotOccupant, PlayerId)> {
        let Facts { game, actor, .. } = self.facts;
        game.main_plot_occupants_in_entry_order(self.rules, plot)
            .into_iter()
            .filter_map(|occupant| {
                let (owner, rank, air) = match occupant {
                    MainPlotOccupant::Unit(id) => {
                        let seen = self.facts.observed_unit(self.rules, id)?;
                        let unit = game.units.get(id)?;
                        if seen.plot != plot
                            || seen.owner != unit.owner
                            || seen.kind != &unit.kind
                            || seen.hp <= 0
                            || unit.hp <= 0
                        {
                            return None;
                        }
                        let definition = self.rules.units.get_kind(&unit.kind)?;
                        (
                            unit.owner,
                            stock_raw_combat_strengths(self.rules, game, id, unit, definition)
                                .melee,
                            definition.domain == Domain::Air,
                        )
                    }
                    MainPlotOccupant::GreatPerson(index) => (
                        visible_melee_person_owner(game, actor, index, plot)?,
                        0,
                        false,
                    ),
                };
                let eligible = match selection {
                    StockSelection::Check => owner != actor,
                    StockSelection::Execute { exclude_air } => {
                        self.facts.at_war(owner) && (!exclude_air || !air)
                    }
                };
                eligible.then_some((occupant, owner, rank))
            })
            .reduce(|best, candidate| {
                if candidate.2 > best.2 {
                    candidate
                } else {
                    best
                }
            })
            .map(|(occupant, owner, _)| (occupant, owner))
    }

    fn stock_checked_unit_allowed(
        &self,
        target: MainPlotOccupant,
        owner: PlayerId,
        stats: &StockRawCombatStrengths,
    ) -> bool {
        let game = self.facts.game;
        let MainPlotOccupant::Unit(id) = target else {
            return false;
        };
        let Some(definition) = game
            .units
            .get(id)
            .and_then(|unit| self.rules.units.get_kind(&unit.kind))
        else {
            return false;
        };
        stats.is_combat()
            && (definition.domain == Domain::Air
                || definition.formation_class() != FormationClass::Civilian
                    && (stats.ranged > 0 || stats.bombard > 0))
            && stock_can_attack_owner(self.facts, owner)
    }

    fn reaches_enemy(&self, owner: PlayerId, plot: PlotId) -> bool {
        self.facts.at_war(owner)
            && self
                .facts
                .distance(self.attacker.plot, plot)
                .is_some_and(|d| d <= self.range)
    }

    fn unit_allowed(&self, target: ObservedUnit<'_>) -> bool {
        let Some(definition) = self.rules.units.get_kind(target.kind) else {
            return false;
        };
        if matches!(definition.class, UnitClass::Civilian | UnitClass::Religious)
            || self.protected(target.owner, target.plot)
            || definition.class == UnitClass::Support && !self.support_allowed(target)
        {
            return false;
        }
        if definition.domain == Domain::Air {
            can_strike_air(self.rules, self.facts.game, self.id)
                && target.patrolling
                && !self.facts.any_unit_at(self.rules, target.plot, |_, other| {
                    self.protected(other.owner, target.plot)
                })
        } else {
            !self.fighter
                || !self.facts.any_unit_at(self.rules, target.plot, |_, other| {
                    other.owner == target.owner && other.patrolling
                })
        }
    }

    fn protected(&self, owner: PlayerId, plot: PlotId) -> bool {
        self.facts.visible_plots().contains(&plot)
            && crate::fortifications::protects(self.facts.game, owner, plot)
    }

    fn support_allowed(&self, target: ObservedUnit<'_>) -> bool {
        if matches!(
            required_unit_definition(self.rules, &self.attacker.kind).class,
            UnitClass::AirFighter | UnitClass::AirBomber
        ) {
            return true;
        }
        let mut guards = Vec::new();
        self.facts.any_unit_at(self.rules, target.plot, |_, guard| {
            if guard.owner == target.owner {
                guards.push((guard.kind.as_str(), guard.embarked));
            }
            false
        });
        crate::tactics::support_attack_allowed_disclosed(
            self.rules,
            self.attacker,
            (target.kind.as_str(), target.embarked),
            || {
                crate::bridges::disclosed_deck(
                    self.rules,
                    self.facts.visible_tile(target.plot),
                    self.facts.game.world.wonder_sites.get(&target.plot),
                )
            },
            guards.into_iter(),
        )
    }
}
/// AA strength shared by direct strike defense and automatic interception.
fn aa_base(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let u = game.units.get(id).unwrap();
    let base = aa_strength(rules, u);
    if base == 0 {
        return 0;
    }
    let base = if crate::tactics::gdr_upgrade(rules, game, id, "advanced_ai") {
        130
    } else {
        base
    };
    base + crate::tactics::formation_anti_air_bonus(game, id)
        + crate::diplomacy::anti_air_bonus(game, u.owner, u.plot)
}
fn fighter_on_patrol(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    required_unit_definition(rules, &unit.kind).class == UnitClass::AirFighter
        && game
            .systems
            .air
            .aircraft
            .get(&id)
            .is_some_and(|a| a.patrol.is_some())
}

fn adjacent_support(
    game: &Game,
    defender: UnitId,
    target: PlotId,
    can_support: impl Fn(UnitId, &Unit) -> bool,
) -> i32 {
    let owner = game.units.get(defender).unwrap().owner;
    5 * game
        .units
        .iter()
        .filter(|(id, u)| {
            *id != defender
                && u.owner == owner
                && u.hp > 0
                && game.board.distance(u.plot, target) == Some(1)
                && can_support(*id, u)
        })
        .count() as i32
}

/// Even units that cannot fight while embarked can contribute AA support.
fn aa_support(rules: &Ruleset, game: &Game, defender: UnitId, target: PlotId) -> i32 {
    adjacent_support(game, defender, target, |_, unit| {
        aa_strength(rules, unit) > 0
    })
}

pub(super) fn missile_defense(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlotId,
    launcher: Launcher,
) -> Option<i32> {
    let submarine = matches!(launcher, Launcher::NuclearSubmarine(_));
    game.units
        .iter()
        .filter(|(_, u)| {
            u.hp > 0
                && can_intercept_with_aa(rules, u)
                && crate::systems::is_at_war(game, actor, u.owner)
                && game.board.distance(u.plot, target).is_some_and(|d| d <= 1)
                && !(submarine && matches!(u.kind.as_str(), "anti_air_gun" | "battleship"))
        })
        .map(|(id, _)| aa_base(rules, game, id) + aa_support(rules, game, id, target))
        .max()
}

pub(super) fn stock_missile_defender(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlotId,
    launcher: Launcher,
) -> Option<UnitId> {
    let submarine = match launcher {
        Launcher::NuclearSubmarine(id) => Some(id),
        _ => None,
    };
    let strongest = |plots: &[PlotId]| {
        let mut best = None;
        for &plot in plots {
            for id in game.units.ids_at_plot_in_entry_order(plot) {
                let unit = game.units.get(id).unwrap();
                if unit.owner == actor
                    || unit.hp <= 0
                    || stock_aa_definition(rules, unit) <= 0
                    || submarine.is_some()
                        && unit.embarked
                        && !required_unit_definition(rules, &unit.kind).can_fight_while_embarked
                    || game
                        .systems
                        .air
                        .aircraft
                        .get(&id)
                        .is_some_and(|aircraft| matches!(aircraft.base, Base::Carrier(_)))
                {
                    continue;
                }
                let context = CombatContext {
                    opponent: submarine.map(crate::engine::AttackTarget::Unit),
                    attacking: false,
                    method: AttackMethod::AntiAir,
                    from: unit.plot,
                    to: target,
                };
                let modifier = crate::tactics::combat_modifier_at(rules, game, id, &context, None);
                let rank = with_injury(
                    rules,
                    game,
                    id,
                    (effective_aa(rules, game, id) + modifier).into(),
                    0,
                );
                if best.is_none_or(|(_, strength)| rank > strength) {
                    best = Some((id, rank));
                }
            }
        }
        best.map(|(id, _)| id)
    };
    strongest(&[target]).or_else(|| strongest(&reaction_neighbors(game, target)))
}

pub(super) fn stock_missile_defense_strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    submarine: Option<UnitId>,
    target: PlotId,
) -> CombatStrength {
    let unit = game.units.get(id).unwrap();
    let context = CombatContext {
        opponent: submarine.map(crate::engine::AttackTarget::Unit),
        attacking: false,
        method: AttackMethod::Ranged,
        from: unit.plot,
        to: target,
    };
    let modifiers = if submarine.is_some() {
        air_strength_modifier(rules, game, id, &context, true, Some(target))
    } else {
        crate::tactics::combat_modifier_at(rules, game, id, &context, Some(target))
    };
    let strength = effective_aa(rules, game, id)
        + modifiers
        + crate::tactics::plot_defense(game, target)
        + crate::tactics::fortification_bonus(rules, game, id);
    with_injury(rules, game, id, strength.into(), 0)
}

pub(super) fn strike_defense(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let unit = game.units.get(id).unwrap();
    let definition = required_unit_definition(rules, &unit.kind);
    if can_intercept_with_aa(rules, unit) {
        return aa_base(rules, game, id) + aa_support(rules, game, id, unit.plot);
    }
    let defense = crate::query::unit_defensive_strength(rules, game, id).unwrap();
    if unit.embarked && definition.domain == Domain::Land {
        defense
    } else {
        defense.max(10)
    }
}

fn can_intercept_with_aa(rules: &Ruleset, unit: &Unit) -> bool {
    (!unit.embarked || required_unit_definition(rules, &unit.kind).can_fight_while_embarked)
        && aa_strength(rules, unit) > 0
}

fn stock_aa_definition(rules: &Ruleset, unit: &Unit) -> i32 {
    match unit.kind.as_str() {
        "battleship" => 90,
        "minas_geraes" => 95,
        _ => aa_strength(rules, unit),
    }
}

fn effective_aa(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let unit = game.units.get(id).unwrap();
    let base = stock_aa_definition(rules, unit);
    if base <= 0 {
        return base;
    }
    let unit_bonus = 40 * i32::from(crate::tactics::gdr_upgrade(rules, game, id, "advanced_ai"))
        + crate::diplomacy::anti_air_bonus(game, unit.owner, unit.plot);
    base + crate::tactics::formation_anti_air_bonus(game, id) + unit_bonus.max(0)
}

#[derive(Clone, Copy)]
enum ReactionKind {
    Fighter,
    AntiAir,
}

impl ReactionKind {
    fn method(self) -> AttackMethod {
        match self {
            Self::Fighter => AttackMethod::AirInterception,
            Self::AntiAir => AttackMethod::AntiAir,
        }
    }

    fn supports(self, rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
        let definition = required_unit_definition(rules, &unit.kind);
        match self {
            Self::Fighter => {
                definition.domain == Domain::Air
                    && definition.melee > 0
                    && game
                        .systems
                        .air
                        .aircraft
                        .get(&id)
                        .is_some_and(|a| a.patrol == Some(unit.plot))
            }
            Self::AntiAir => effective_aa(rules, game, id) > 0,
        }
    }

    fn eligible(self, rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
        unit.hp > 0
            && match self {
                Self::Fighter => self.supports(rules, game, id, unit),
                Self::AntiAir => {
                    stock_aa_definition(rules, unit) > 0
                        && (!unit.embarked
                            || required_unit_definition(rules, &unit.kind).can_fight_while_embarked)
                }
            }
    }
}

fn reaction_neighbors(game: &Game, plot: PlotId) -> Vec<PlotId> {
    let geometry = game.board.geometry();
    let center = geometry.hex(plot).expect("prepared air mission target");
    let mut neighbors = Vec::with_capacity(6);
    for direction in [5, 0, 1, 2, 3, 4] {
        if let Some(neighbor) = geometry.id_at(center.neighbor(direction))
            && neighbor != plot
            && !neighbors.contains(&neighbor)
        {
            neighbors.push(neighbor);
        }
    }
    neighbors
}

fn reaction_rank(rules: &Ruleset, game: &Game, id: UnitId, kind: ReactionKind) -> CombatStrength {
    let unit = game.units.get(id).unwrap();
    let base = match kind {
        ReactionKind::Fighter => required_unit_definition(rules, &unit.kind).melee,
        ReactionKind::AntiAir => effective_aa(rules, game, id),
    };
    let modifier = crate::tactics::combat_modifier_at(
        rules,
        game,
        id,
        &CombatContext {
            opponent: None,
            attacking: false,
            method: kind.method(),
            from: unit.plot,
            to: unit.plot,
        },
        None,
    );
    with_injury(rules, game, id, (base + modifier).into(), 0)
}

fn select_reaction(
    rules: &Ruleset,
    game: &Game,
    striker: UnitId,
    center: PlotId,
    neighbors: &[PlotId],
    target: Option<UnitId>,
    kind: ReactionKind,
) -> Option<UnitId> {
    let owner = game.units.get(striker).unwrap().owner;
    let strongest = |plots: &[PlotId]| {
        let mut best = None;
        // Plot entry order resolves ties. The simulator stores one map layer.
        for plot in plots {
            for id in game.units.ids_at_plot_in_entry_order(*plot) {
                let unit = game.units.get(id).unwrap();
                if unit.owner == owner
                    || Some(id) == target
                    || !kind.eligible(rules, game, id, unit)
                {
                    continue;
                }
                let rank = reaction_rank(rules, game, id, kind);
                if best.is_none_or(|(_, strength)| rank > strength) {
                    best = Some((id, rank));
                }
            }
        }
        best.map(|(id, _)| id)
    };
    strongest(&[center]).or_else(|| strongest(neighbors))
}

fn reaction_support(
    rules: &Ruleset,
    game: &Game,
    interceptor: UnitId,
    neighbors: &[PlotId],
    kind: ReactionKind,
) -> i64 {
    let owner = game.units.get(interceptor).unwrap().owner;
    game.units
        .iter()
        .filter(|(id, unit)| {
            *id != interceptor
                && unit.owner == owner
                && neighbors.contains(&unit.plot)
                && kind.supports(rules, game, *id, unit)
        })
        .map(|(_, unit)| {
            let damage = 100_i64 - i64::from(unit.hp);
            let fraction = (damage as f32 * 0.01_f32 * 256.0_f32).floor() as i64;
            (256 - fraction) * 5
        })
        .sum()
}

struct FighterReaction {
    unit: UnitId,
    dealt: i32,
    received: i32,
}

pub(super) struct Reactions {
    fighter: Option<FighterReaction>,
    anti_air: Option<(UnitId, i32)>,
}

impl Reactions {
    pub fn roll(
        rules: &Ruleset,
        game: &mut Game,
        striker: UnitId,
        center: PlotId,
        target: Option<UnitId>,
    ) -> Self {
        let neighbors = reaction_neighbors(game, center);
        let mut rng = game.rng.gameplay.clone();
        let mut encounter = |kind| {
            let id = select_reaction(rules, game, striker, center, &neighbors, target, kind)?;
            let aa = matches!(kind, ReactionKind::AntiAir);
            let context = CombatContext {
                opponent: Some(crate::engine::AttackTarget::Unit(id)),
                attacking: true,
                method: kind.method(),
                from: game.units.get(striker).unwrap().plot,
                to: center,
            };
            let interceptor_strength = reaction_strength(
                rules,
                game,
                id,
                &CombatContext {
                    opponent: Some(crate::engine::AttackTarget::Unit(striker)),
                    attacking: false,
                    ..context
                },
                aa,
            )
            .with_fixed_modifiers(reaction_support(rules, game, id, &neighbors, kind));
            let striker_strength = reaction_strength(rules, game, striker, &context, false);
            let striker_base =
                required_unit_definition(rules, &game.units.get(striker).unwrap().kind).melee;
            let dealt = roll_unit_damage(
                &mut rng,
                interceptor_strength,
                striker_strength,
                striker_base,
            )
            .against_unit();
            let received = if aa {
                0
            } else {
                let fighter_base =
                    required_unit_definition(rules, &game.units.get(id).unwrap().kind).melee;
                roll_unit_damage(
                    &mut rng,
                    striker_strength,
                    interceptor_strength,
                    fighter_base,
                )
                .against_unit()
            };
            Some(FighterReaction {
                unit: id,
                dealt,
                received,
            })
        };
        let fighter = encounter(ReactionKind::Fighter);
        let anti_air = encounter(ReactionKind::AntiAir).map(|r| (r.unit, r.dealt));
        game.rng.gameplay = rng;
        Self { fighter, anti_air }
    }

    pub fn damage(&self) -> i32 {
        self.fighter.as_ref().map_or(0, |r| r.dealt) + self.anti_air.map_or(0, |(_, d)| d)
    }

    pub fn apply(
        self,
        rules: &Ruleset,
        game: &mut Game,
        striker: UnitId,
        direct_target: Option<(UnitId, i32)>,
        trace: &mut Vec<String>,
    ) {
        let attacker = game.units.get(striker).unwrap().clone();
        let fighter = self.fighter.as_ref();
        let mut remaining = attacker.hp;
        let mut killer = None;
        for (id, damage) in fighter
            .map(|r| (r.unit, r.dealt))
            .into_iter()
            .chain(self.anti_air)
            .chain(direct_target)
        {
            let lethal = remaining > 0 && remaining <= damage;
            remaining -= damage;
            if lethal {
                killer = Some(crate::engine::defeat::Killer::unit(game, id));
            }
        }
        let striker_killer = crate::engine::defeat::Killer::unit(game, striker);
        game.units.get_mut(striker).unwrap().hp = remaining;
        if let Some((target, _)) = direct_target {
            crate::npc::on_unit_combat(rules, game, striker, target);
        }
        if let Some(reaction) = fighter {
            let id = reaction.unit;
            let interceptor = game.units.get(id).unwrap().clone();
            mark_patrol_combat(game, striker);
            mark_patrol_combat(game, id);
            game.units.get_mut(id).unwrap().hp -= reaction.received;
            research_boosts::record(
                game,
                interceptor.owner,
                ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
            );
            let experience_strength = |id, unit: &Unit| {
                crate::tactics::unit_experience_strength(
                    game,
                    id,
                    unit,
                    required_unit_definition(rules, &unit.kind),
                    AttackMethod::Melee,
                )
            };
            let own_strength = experience_strength(id, &interceptor);
            let enemy_strength = experience_strength(striker, &attacker);
            let shared = crate::civilization::enkidu::recipient(rules, game, id, attacker.owner);
            xp(
                rules,
                game,
                id,
                shared,
                Experience::Unit {
                    own_strength,
                    enemy_strength,
                    ranged: false,
                    initiated: false,
                    defeated_enemy: false,
                    opponent: game.players.get(attacker.owner).unwrap().kind,
                },
            );
            defeat_air_combatant(rules, game, id, &striker_killer, trace);
        }
        if let Some(killer) = killer {
            defeat_air_combatant(rules, game, striker, &killer, trace);
        }
    }
}

const ZERO_BASE_UNIT_DAMAGE: CombatDamageRoll = CombatDamageRoll::Rounded(65);

pub(super) fn roll_unit_damage(
    rng: &mut crate::rng::Rng,
    attack: CombatStrength,
    defense: CombatStrength,
    receiving_base: i32,
) -> CombatDamageRoll {
    if receiving_base <= 0 {
        ZERO_BASE_UNIT_DAMAGE
    } else {
        CombatDamageRoll::from_fixed_strengths(attack, defense, roll_damage_base(rng))
    }
}

pub(super) fn strike_great_person(
    rules: &Ruleset,
    game: &mut Game,
    striker: UnitId,
    person: u32,
    plot: PlotId,
    reactions: Reactions,
    events: &mut Vec<String>,
) {
    use crate::diplomacy::BattleParticipant;

    let unit = game.units.get(striker).unwrap();
    let actor = unit.owner;
    let defender = game.systems.culture.people[person as usize].owner;
    let attacker_damage = CombatResultDamage::unit(unit.hp, reactions.damage());
    // Great People have no base defense, so their primary hit does not draw RNG.
    let hit = ZERO_BASE_UNIT_DAMAGE.against_unit();
    let (hp, killed) = crate::culture::damage_standalone_person(rules, game, person, hit);
    reactions.apply(rules, game, striker, None, events);
    record_stock_combat(
        game,
        plot,
        [actor, defender],
        [attacker_damage, CombatResultDamage::unit(hp, hit)],
    );
    crate::diplomacy::record_stock_battle(
        rules,
        game,
        plot,
        BattleParticipant::Unit {
            owner: actor,
            killed: !game.units.contains(striker),
        },
        BattleParticipant::Unit {
            owner: defender,
            killed,
        },
        false,
    );
}

fn defeat_air_combatant(
    rules: &Ruleset,
    game: &mut Game,
    victim: UnitId,
    killer: &crate::engine::defeat::Killer,
    trace: &mut Vec<String>,
) {
    if crate::engine::defeat::resolve(rules, game, victim, killer, trace)
        && killer.unit.as_ref().is_some_and(|(_, unit)| {
            required_unit_definition(rules, &unit.kind).class == UnitClass::AirFighter
        })
    {
        research_boosts::record(
            game,
            killer.actor,
            ResearchEvent::Occurred(Historical::FighterKill),
        );
    }
}

pub(super) fn diplomatic_strength(game: &Game, owner: PlayerId, opponent: PlayerId) -> i32 {
    crate::diplomacy::visibility_combat_bonus(game, owner, opponent)
        + crate::diplomacy::alliance_combat_bonus(game, owner, opponent)
}

pub(super) fn direct_aa_strength(rules: &Ruleset, game: &Game, id: UnitId) -> Option<i32> {
    let unit = game.units.get(id).unwrap();
    if required_unit_definition(rules, &unit.kind).class == UnitClass::AirFighter {
        return None;
    }
    let base = effective_aa(rules, game, id);
    (base > 0).then_some(base)
}

pub(super) fn stock_direct_defense(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
    effective_aa: Option<i32>,
) -> CombatStrength {
    let defender = game.units.get(id).unwrap();
    if required_unit_definition(rules, &defender.kind).domain == Domain::Air {
        return reaction_strength(rules, game, id, ctx, false).with_fixed_modifiers(
            reaction_support(
                rules,
                game,
                id,
                &reaction_neighbors(game, defender.plot),
                ReactionKind::Fighter,
            ),
        );
    }
    let base = effective_aa.unwrap_or_else(|| {
        crate::query::unit_defensive_strength(rules, game, id).unwrap()
            + crate::query::unit_injury_penalty(rules, game, id, defender)
            + crate::engine::terrain_and_fortification_defense(
                rules,
                game,
                id,
                crate::engine::TerrainDefense::UnitAttack,
            )
    });
    let defense = base + air_strength_modifier(rules, game, id, ctx, true, Some(defender.plot));
    let support = effective_aa.map_or(0, |_| {
        reaction_support(
            rules,
            game,
            id,
            &reaction_neighbors(game, defender.plot),
            ReactionKind::AntiAir,
        )
    });
    with_injury(rules, game, id, defense.into(), 0).with_fixed_modifiers(support)
}

pub(super) fn with_injury(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    strength: CombatStrength,
    additional_damage: i32,
) -> CombatStrength {
    let unit = game.units.get(id).unwrap();
    if crate::tactics::ignores_wounded_penalty(game, id) {
        return strength;
    }
    let reduction = crate::query::injury_reduction_percent(rules, game, unit.owner);
    strength.with_injury(100 - unit.hp + additional_damage, reduction)
}

fn reaction_strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
    aa: bool,
) -> CombatStrength {
    let base = if aa {
        effective_aa(rules, game, id)
    } else {
        crate::query::unit_stats(rules, game, id).unwrap().melee
            + crate::query::unit_injury_penalty(rules, game, id, game.units.get(id).unwrap())
    };
    let strength = base + air_strength_modifier(rules, game, id, ctx, aa, Some(ctx.to));
    with_injury(rules, game, id, strength.into(), 0)
}

fn strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    opponent: UnitId,
    method: AttackMethod,
    attacking: bool,
    aa: bool,
) -> i32 {
    let u = game.units.get(id).unwrap();
    let v = game.units.get(opponent).unwrap();
    let base = if aa {
        aa_base(rules, game, id)
    } else {
        crate::query::unit_stats(rules, game, id)
            .unwrap()
            .melee
            .max(10)
    };
    base + air_strength_modifier(
        rules,
        game,
        id,
        &CombatContext {
            opponent: Some(crate::engine::AttackTarget::Unit(opponent)),
            attacking,
            method,
            from: u.plot,
            to: v.plot,
        },
        aa,
        Some(u.plot),
    )
}

fn air_strength_modifier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
    aa: bool,
    defense_plot: Option<PlotId>,
) -> i32 {
    let u = game.units.get(id).unwrap();
    let v = game.units.get(ctx.unit().unwrap()).unwrap();
    crate::civilization::enkidu::strength(rules, game, u.owner, v.owner)
        + diplomatic_strength(game, u.owner, v.owner)
        + crate::tactics::combat_modifier_at(rules, game, id, ctx, defense_plot)
        + if !aa && ctx.method == AttackMethod::AntiAir {
            crate::tactics::anti_air_defense_bonus(game, id)
        } else {
            0
        }
}
pub(super) fn xp(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    shared: Option<crate::civilization::enkidu::Recipient>,
    context: Experience,
) {
    if !game.units.get(id).is_some_and(|u| {
        u.hp > 0 && required_unit_definition(rules, &u.kind).class != UnitClass::Support
    }) {
        return;
    }
    let gain = crate::tactics::experience_gain(rules, game, id, context);
    let shared_gain = shared.map_or(0, |r| {
        crate::tactics::shared_experience_gain(rules, game, r.unit, context)
    });
    crate::tactics::award_experience(game, id, gain);
    crate::civilization::enkidu::share_xp(game, shared, shared_gain);
}
struct Encounter {
    attacker: UnitId,
    defender: UnitId,
    attack: i32,
    defense: i32,
    fighter: bool,
    initiated: bool,
    // An interceptor can kill the striking aircraft before the main attack resolves.
    main_combatants: Option<(UnitId, UnitId)>,
}
/// Damage is simultaneous; immutable killer facts survive reciprocal defeat.
fn encounter(rules: &Ruleset, game: &mut Game, encounter: Encounter, trace: &mut Vec<String>) {
    let Encounter {
        attacker,
        defender,
        attack,
        defense,
        fighter,
        initiated,
        main_combatants,
    } = encounter;
    let a = game.units.get(attacker).unwrap().clone();
    let d = game.units.get(defender).unwrap().clone();
    let ak = crate::engine::defeat::Killer::unit(game, attacker);
    let dk = crate::engine::defeat::Killer::unit(game, defender);
    let roll = roll_damage_base(&mut game.rng.gameplay);
    let damage = CombatDamageRoll::from_strengths(attack, defense, roll).against_unit();
    let retaliation = if fighter {
        let roll = roll_damage_base(&mut game.rng.gameplay);
        CombatDamageRoll::from_strengths(defense, attack, roll).against_unit()
    } else {
        0
    };
    let shared_a = crate::civilization::enkidu::recipient(rules, game, attacker, d.owner);
    let shared_d = crate::civilization::enkidu::recipient(rules, game, defender, a.owner);
    mark_patrol_combat(game, defender);
    if fighter {
        mark_patrol_combat(game, attacker);
    }
    game.units.get_mut(defender).unwrap().hp -= damage;
    game.units.get_mut(attacker).unwrap().hp -= retaliation;
    let killed_d = d.hp <= damage;
    let killed_a = a.hp <= retaliation;
    crate::diplomacy::record_battle(
        rules,
        game,
        a.owner,
        d.owner,
        crate::diplomacy::BattleLocation::Plot(d.plot),
        killed_a,
        killed_d,
    );
    if fighter {
        let attack_strength = crate::tactics::unit_experience_strength(
            game,
            attacker,
            &a,
            required_unit_definition(rules, &a.kind),
            AttackMethod::Melee,
        );
        let defense_strength = crate::tactics::unit_experience_strength(
            game,
            defender,
            &d,
            required_unit_definition(rules, &d.kind),
            AttackMethod::Melee,
        );
        xp(
            rules,
            game,
            attacker,
            shared_a,
            Experience::Unit {
                own_strength: attack_strength,
                enemy_strength: defense_strength,
                ranged: false,
                initiated,
                defeated_enemy: initiated && killed_d,
                opponent: game.players.get(d.owner).unwrap().kind,
            },
        );
        if initiated {
            xp(
                rules,
                game,
                defender,
                shared_d,
                Experience::Unit {
                    own_strength: defense_strength,
                    enemy_strength: attack_strength,
                    ranged: false,
                    initiated: false,
                    defeated_enemy: false,
                    opponent: game.players.get(a.owner).unwrap().kind,
                },
            );
        }
    }
    if let Some((attacker, defender)) = main_combatants {
        crate::npc::on_unit_combat(rules, game, attacker, defender);
    }
    for (id, killer, killed, owner, kind) in [
        (defender, &ak, killed_d, a.owner, &a.kind),
        (attacker, &dk, killed_a, d.owner, &d.kind),
    ] {
        if killed
            && crate::engine::defeat::resolve(rules, game, id, killer, trace)
            && required_unit_definition(rules, kind).class == UnitClass::AirFighter
        {
            research_boosts::record(
                game,
                owner,
                ResearchEvent::Occurred(Historical::FighterKill),
            );
        }
    }
}
pub(super) fn dogfight(
    rules: &Ruleset,
    game: &mut Game,
    attacker: UnitId,
    defender: UnitId,
    initiated: bool,
    trace: &mut Vec<String>,
) {
    if !game.units.contains(defender) {
        return;
    }
    let owner = game.units.get(defender).unwrap().owner;
    research_boosts::record(
        game,
        owner,
        ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
    );
    let attack = strength(
        rules,
        game,
        attacker,
        defender,
        AttackMethod::AirInterception,
        true,
        false,
    );
    let defense = strength(
        rules,
        game,
        defender,
        attacker,
        AttackMethod::AirInterception,
        false,
        false,
    );
    let defense = defense
        + adjacent_support(
            game,
            defender,
            game.units.get(defender).unwrap().plot,
            |id, unit| fighter_on_patrol(rules, game, id, unit),
        );
    encounter(
        rules,
        game,
        Encounter {
            attacker,
            defender,
            attack,
            defense,
            fighter: true,
            initiated,
            main_combatants: Some((attacker, defender)),
        },
        trace,
    );
}
#[derive(Default)]
pub(super) struct Interception {
    pub fighter: bool,
}
/// Ground AA ranks with support. Fighters rank by encounter strength and
/// receive support after selection. Both break ties by stable ID.
pub(super) fn intercept(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attacker: UnitId,
    plot: PlotId,
    main_target: Option<UnitId>,
    trace: &mut Vec<String>,
) -> Interception {
    let mut result = Interception::default();
    let excluded = main_target.filter(|&id| {
        game.units
            .get(id)
            .is_some_and(|unit| required_unit_definition(rules, &unit.kind).domain == Domain::Air)
    });
    for fighter in [false, true] {
        if !game.units.contains(attacker) {
            break;
        }
        let method = if fighter {
            AttackMethod::AirInterception
        } else {
            AttackMethod::AntiAir
        };
        let mut candidates = Vec::new();
        for (id, u) in game.units.iter() {
            if id == attacker
                || Some(id) == excluded
                || u.hp <= 0
                || u.owner == actor
                || (fighter && !crate::systems::is_at_war(game, actor, u.owner))
                || !game.board.distance(u.plot, plot).is_some_and(|n| n <= 1)
            {
                continue;
            }
            if if fighter {
                fighter_on_patrol(rules, game, id, u)
            } else {
                can_intercept_with_aa(rules, u)
            } {
                let encounter_strength =
                    strength(rules, game, id, attacker, method, true, !fighter);
                let ranking_strength = if fighter {
                    encounter_strength
                } else {
                    encounter_strength + aa_support(rules, game, id, plot)
                };
                candidates.push((id, ranking_strength));
            }
        }
        let Some((id, ranking_strength)) = candidates
            .iter()
            .copied()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        else {
            continue;
        };
        let defense = strength(rules, game, attacker, id, method, false, false);
        let mut attack = ranking_strength;
        if fighter {
            result.fighter = true;
            let owner = game.units.get(id).unwrap().owner;
            attack += 5 * candidates
                .iter()
                .filter(|&&(other, _)| other != id && game.units.get(other).unwrap().owner == owner)
                .count() as i32;
            research_boosts::record(
                game,
                owner,
                ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
            );
        }
        encounter(
            rules,
            game,
            Encounter {
                attacker: id,
                defender: attacker,
                attack,
                defense,
                fighter,
                initiated: false,
                main_combatants: main_target.map(|target| (attacker, target)),
            },
            trace,
        );
    }
    result
}
