//! Ordinary military promotion trees. Prerequisites are alternatives, not cumulative requirements.
use super::*;

mod membership;
pub use membership::{PromotionId, PromotionSet};

use PromotionId::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromotionDef {
    pub id: PromotionId,
    pub class: UnitClass,
    /// Personal ability; never granted to an escorted companion.
    pub scales_cliffs: bool,
    pub prerequisites: &'static [PromotionId],
}
/// Definitions in stock index order within each promotion class.
pub const PROMOTIONS: &[PromotionDef] = &[
    PromotionDef {
        id: Battlecry,
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[],
    },
    PromotionDef {
        id: Tortoise,
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[],
    },
    PromotionDef {
        id: Commando,
        scales_cliffs: true,
        class: UnitClass::Melee,
        prerequisites: &[Battlecry, Amphibious],
    },
    PromotionDef {
        id: Amphibious,
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[Tortoise, Commando],
    },
    PromotionDef {
        id: Zweihander,
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[Commando, Amphibious],
    },
    PromotionDef {
        id: UrbanWarfare,
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[Commando, Amphibious],
    },
    PromotionDef {
        id: EliteGuard,
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[Zweihander, UrbanWarfare],
    },
    PromotionDef {
        id: Volley,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[],
    },
    PromotionDef {
        id: Garrison,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[],
    },
    PromotionDef {
        id: ArrowStorm,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[Volley],
    },
    PromotionDef {
        id: Incendiaries,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[Garrison],
    },
    PromotionDef {
        id: Suppression,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[ArrowStorm, Incendiaries],
    },
    PromotionDef {
        id: Emplacement,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[ArrowStorm, Incendiaries],
    },
    PromotionDef {
        id: ExpertMarksman,
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[Suppression, Emplacement],
    },
    PromotionDef {
        id: Echelon,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        id: Thrust,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        id: Square,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[Echelon],
    },
    PromotionDef {
        id: Schiltron,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[Thrust],
    },
    PromotionDef {
        id: Redeploy,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[Square, Schiltron],
    },
    PromotionDef {
        id: ChokePoints,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[Square, Schiltron],
    },
    PromotionDef {
        id: HoldTheLine,
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[Redeploy, ChokePoints],
    },
    PromotionDef {
        id: Caparison,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        id: Coursers,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        id: Depredation,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[Caparison],
    },
    PromotionDef {
        id: DoubleEnvelopment,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[Coursers],
    },
    PromotionDef {
        id: SpikingTheGuns,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[Depredation, DoubleEnvelopment],
    },
    PromotionDef {
        id: Pursuit,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[Depredation, DoubleEnvelopment],
    },
    PromotionDef {
        id: EscortMobility,
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[SpikingTheGuns, Pursuit],
    },
    PromotionDef {
        id: Charge,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        id: Barding,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        id: Marauding,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[Charge, Rout],
    },
    PromotionDef {
        id: Rout,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[Barding, Marauding],
    },
    PromotionDef {
        id: ArmorPiercing,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[Marauding, Rout],
    },
    PromotionDef {
        id: ReactiveArmor,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[Rout],
    },
    PromotionDef {
        id: Breakthrough,
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[ArmorPiercing, ReactiveArmor],
    },
    PromotionDef {
        id: GrapeShot,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[],
    },
    PromotionDef {
        id: CrewWeapons,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[],
    },
    PromotionDef {
        id: Shrapnel,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[GrapeShot],
    },
    PromotionDef {
        id: Shells,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[CrewWeapons],
    },
    PromotionDef {
        id: AdvancedRangefinding,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[Shrapnel, Shells],
    },
    PromotionDef {
        id: ExpertCrew,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[Shrapnel, Shells],
    },
    PromotionDef {
        id: ForwardObservers,
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[AdvancedRangefinding, ExpertCrew],
    },
    PromotionDef {
        id: Ranger,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[],
    },
    PromotionDef {
        id: Alpine,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[],
    },
    PromotionDef {
        id: Sentry,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[Ranger, Alpine],
    },
    PromotionDef {
        id: Guerrilla,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[Ranger, Alpine],
    },
    PromotionDef {
        id: Spyglass,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[Sentry],
    },
    PromotionDef {
        id: Ambush,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[Guerrilla],
    },
    PromotionDef {
        id: Camouflage,
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[Spyglass, Ambush],
    },
    PromotionDef {
        id: Embolon,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[],
    },
    PromotionDef {
        id: Helmsman,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[],
    },
    PromotionDef {
        id: ReinforcedHull,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[Embolon],
    },
    PromotionDef {
        id: Rutter,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[Helmsman],
    },
    PromotionDef {
        id: AuxiliaryShips,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[Rutter, ReinforcedHull],
    },
    PromotionDef {
        id: Convoy,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[Rutter, ReinforcedHull],
    },
    PromotionDef {
        id: CreepingAttack,
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[Convoy, AuxiliaryShips],
    },
    PromotionDef {
        id: LineOfBattle,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[],
    },
    PromotionDef {
        id: Bombardment,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[],
    },
    PromotionDef {
        id: PreparatoryFire,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[LineOfBattle],
    },
    PromotionDef {
        id: RollingBarrage,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[Bombardment],
    },
    PromotionDef {
        id: SupplyFleet,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[PreparatoryFire, RollingBarrage],
    },
    PromotionDef {
        id: ProximityFuses,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[PreparatoryFire, RollingBarrage],
    },
    PromotionDef {
        id: CoincidenceRangefinding,
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[SupplyFleet, ProximityFuses],
    },
    PromotionDef {
        id: Loot,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[],
    },
    PromotionDef {
        id: Boarding,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[],
    },
    PromotionDef {
        id: SwiftKeel,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[Loot, HomingTorpedoes],
    },
    PromotionDef {
        id: HomingTorpedoes,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[Boarding, SwiftKeel],
    },
    PromotionDef {
        id: Observation,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[SwiftKeel],
    },
    PromotionDef {
        id: SilentRunning,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[HomingTorpedoes],
    },
    PromotionDef {
        id: Wolfpack,
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[Observation, SilentRunning],
    },
    PromotionDef {
        id: FlightDeck,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[],
    },
    PromotionDef {
        id: HangarDeck,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[FlightDeck, AdvancedEngines],
    },
    PromotionDef {
        id: FoldingWings,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[HangarDeck, DeckCrews],
    },
    PromotionDef {
        id: ScoutPlanes,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[],
    },
    PromotionDef {
        id: AdvancedEngines,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[ScoutPlanes, HangarDeck],
    },
    PromotionDef {
        id: DeckCrews,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[AdvancedEngines, FoldingWings],
    },
    PromotionDef {
        id: Supercarrier,
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[FoldingWings, DeckCrews],
    },
    PromotionDef {
        id: Dogfighting,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[],
    },
    PromotionDef {
        id: CockpitArmor,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[],
    },
    PromotionDef {
        id: Interceptor,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[Dogfighting],
    },
    PromotionDef {
        id: Strafe,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[CockpitArmor],
    },
    PromotionDef {
        id: GroundCrews,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[Interceptor],
    },
    PromotionDef {
        id: TankBuster,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[Strafe],
    },
    PromotionDef {
        id: DropTanks,
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[GroundCrews, TankBuster],
    },
    PromotionDef {
        id: BoxFormation,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[],
    },
    PromotionDef {
        id: EvasiveManeuvers,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[],
    },
    PromotionDef {
        id: TorpedoBomber,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[BoxFormation, EvasiveManeuvers],
    },
    PromotionDef {
        id: CloseAirSupport,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[BoxFormation, EvasiveManeuvers],
    },
    PromotionDef {
        id: TacticalMaintenance,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[TorpedoBomber],
    },
    PromotionDef {
        id: LongRange,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[CloseAirSupport],
    },
    PromotionDef {
        id: Superfortress,
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[TacticalMaintenance, LongRange],
    },
];
pub const MONK_PROMOTIONS: &[(PromotionId, &[PromotionId])] = &[
    (ShadowStrike, &[]),
    (TwilightVeil, &[]),
    (ExplodingPalms, &[ShadowStrike, TwilightVeil]),
    (Disciples, &[ShadowStrike, TwilightVeil]),
    (SweepingWind, &[ExplodingPalms, Disciples]),
    (DancingCrane, &[ExplodingPalms, Disciples]),
    (CobraStrike, &[SweepingWind, DancingCrane]),
];
pub const NIHANG_PROMOTIONS: &[(PromotionId, &[PromotionId])] = &[
    (Tegh, &[]),
    (TrehsoolMukh, &[]),
    (JangiMojeh, &[Tegh, Sanjo]),
    (Sanjo, &[TrehsoolMukh, JangiMojeh]),
    (JangiKara, &[JangiMojeh, Sanjo]),
];
fn definitions(
    rules: &Ruleset,
    kind: &str,
) -> impl Iterator<Item = (PromotionId, &'static [PromotionId])> + use<> {
    let special = match kind {
        "warrior_monk" => Some(MONK_PROMOTIONS),
        "nihang" => Some(NIHANG_PROMOTIONS),
        _ => None,
    };
    let class = rules.units.get(kind).map(|d| d.class);
    special.unwrap_or_default().iter().copied().chain(
        PROMOTIONS
            .iter()
            .filter(move |p| special.is_none() && class == Some(p.class))
            .map(|p| (p.id, p.prerequisites)),
    )
}

fn can_gain(selected: &PromotionSet, id: PromotionId, prerequisites: &[PromotionId]) -> bool {
    !selected.contains_id(id)
        && (prerequisites.is_empty()
            || prerequisites
                .iter()
                .any(|&parent| selected.contains_id(parent)))
}

pub(super) fn formation_level_limit(
    rules: &Ruleset,
    kind: &UnitKind,
    selected: &PromotionSet,
) -> usize {
    // Include already-owned promotions outside the current tree, such as from earlier unit types.
    selected.len()
        + definitions(rules, kind)
            .filter(|(id, _)| !selected.contains_id(*id))
            .count()
}

pub fn promotion_choices(rules: &Ruleset, u: &Unit) -> Vec<&'static str> {
    tree_choices(rules, &u.kind, &u.promotions)
        .map(PromotionId::key)
        .collect()
}

fn tree_choices<'a>(
    rules: &Ruleset,
    kind: &UnitKind,
    selected: &'a PromotionSet,
) -> impl Iterator<Item = PromotionId> + use<'a> {
    definitions(rules, kind)
        .filter(move |&(id, prerequisites)| can_gain(selected, id, prerequisites))
        .map(|(id, _)| id)
}

pub(crate) fn ready(game: &Game, actor: PlayerId, id: UnitId, u: &Unit) -> bool {
    u.owner == actor
        && u.hp > 0
        && !u.movement.is_empty()
        && (game.ruleset_id != crate::content::STOCK_RULESET_ID
            || (!u.standing_order.automates_movement()
                && !matches!(u.waiting(), Some((_, Some(_))))))
        && (u.promotion_ready
            || free_promotion_count(game, id) > 0
            || u.experience >= experience_threshold(game, promotion_level(game, id)))
}

struct ReadyUnit<'a> {
    kind: &'a UnitKind,
    selected: &'a PromotionSet,
    hp: i32,
    movement: crate::MovementPoints,
    level: u32,
    remaining_placed_credits: Option<u32>,
}

fn ready_unit(game: &Game, actor: PlayerId, id: UnitId) -> Option<ReadyUnit<'_>> {
    if let Some(unit) = game.units.get(id) {
        if !ready(game, actor, id, unit) {
            return None;
        }
        let credits = free_promotion_count(game, id);
        return Some(ReadyUnit {
            kind: &unit.kind,
            selected: &unit.promotions,
            hp: unit.hp,
            movement: unit.movement,
            level: promotion_level(game, id),
            remaining_placed_credits: Some(if unit.promotion_ready {
                credits
            } else {
                credits.saturating_sub(1)
            }),
        });
    }
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return None;
    }
    let unit = game.units.unplaced(id)?;
    let progress = unit.promotion_progress()?;
    let movement = unit.readiness?.movement;
    if unit.owner != actor
        || unit.hp() <= 0
        || movement.is_empty()
        || !(progress.promotion_ready
            || progress.experience >= experience_threshold(game, progress.promotion_level))
    {
        return None;
    }
    Some(ReadyUnit {
        kind: &unit.kind,
        selected: &progress.promotions,
        hp: unit.hp(),
        movement,
        level: progress.promotion_level,
        remaining_placed_credits: None,
    })
}

pub(crate) fn available_choices<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> impl Iterator<Item = &'static str> + use<'a> {
    ready_unit(game, actor, id)
        .filter(|unit| rules.units.contains_key(unit.kind.as_str()))
        .map(|unit| tree_choices(rules, unit.kind, unit.selected))
        .into_iter()
        .flatten()
        .map(PromotionId::key)
}

pub(super) fn inherit_formation_promotions(
    rules: &Ruleset,
    unit: &mut Unit,
    source: &PromotionSet,
) {
    // Visit each definition once. Earlier grants can satisfy a later prerequisite.
    for (id, prerequisites) in definitions(rules, &unit.kind) {
        if source.contains_id(id) && can_gain(&unit.promotions, id, prerequisites) {
            unit.promotions.insert_id(id);
        }
    }
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    promotion: PromotionId,
    next_level: u32,
    hp: i32,
    movement: crate::MovementPoints,
    placed: Option<PlacedPromotion>,
}

struct PlacedPromotion {
    remaining_credits: u32,
    previous_allowances: Vec<(UnitId, crate::MovementPoints)>,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    promotion: &str,
) -> Result<Plan, String> {
    let player = command_player(game, actor)?;
    prepare_for_player(rules, game, actor, player, unit, promotion)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

pub(super) fn prepare_for_player(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    unit: UnitId,
    promotion: &str,
) -> Option<Plan> {
    let u = ready_unit(game, actor, unit)?;
    let promotion = PromotionId::from_key(promotion)?;
    tree_choices(rules, u.kind, u.selected).find(|&id| id == promotion)?;
    let movement = if crate::civilization::complete::promotion_ends_movement(rules, player) {
        crate::MovementPoints::ZERO
    } else {
        u.movement
    };
    Some(Plan {
        actor,
        unit,
        promotion,
        next_level: u.level.saturating_add(1),
        hp: u.hp.saturating_add(50).min(100),
        movement,
        placed: u
            .remaining_placed_credits
            .map(|remaining_credits| PlacedPromotion {
                remaining_credits,
                previous_allowances: crate::query::escort_allowances(rules, game, unit),
            }),
    })
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        if let Some(placed) = &self.placed {
            let tactics = &mut game.systems.tactics;
            if placed.remaining_credits == 0 {
                tactics.free_promotions.remove(&self.unit);
            } else {
                tactics
                    .free_promotions
                    .insert(self.unit, placed.remaining_credits);
            }
            tactics.promotion_levels.insert(self.unit, self.next_level);
            let u = game.units.get_mut(self.unit).unwrap();
            if rules.id != crate::content::STOCK_RULESET_ID {
                u.preserve_legacy_recovery_eligibility();
                u.mark_activity();
            }
            u.promotion_ready = false;
            u.promotions.insert_id(self.promotion);
            u.hp = self.hp;
            u.movement = self.movement;
        } else {
            let unit = game.units.unplaced_mut(self.unit).unwrap();
            let progress = unit.promotion_progress_mut().unwrap();
            progress.promotion_level = self.next_level;
            progress.promotion_ready = false;
            progress.promotions.insert_id(self.promotion);
            if let Some(upgrade) = &mut unit.upgrade {
                upgrade.hp = self.hp;
            }
            unit.readiness.as_mut().unwrap().movement = self.movement;
        }
        crate::research_boosts::record(
            game,
            self.actor,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::UnitPromoted,
            ),
        );
        if let Some(placed) = self.placed {
            cleanup(game);
            crate::query::reconcile_escort_allowances(rules, game, placed.previous_allowances);
            if self.promotion == EscortMobility {
                escorts::loan_after_promotion(rules, game, self.unit);
            }
        }
        vec!["tactical action completed".into()]
    }
}
