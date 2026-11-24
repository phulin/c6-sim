use super::*;

pub(super) fn land_target(tile: &Plot) -> bool {
    !matches!(tile.terrain, Terrain::Coast | Terrain::Ocean)
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    target: Target,
    shared: Option<crate::civilization::enkidu::Recipient>,
}

enum Target {
    Civilian(UnitId),
    Outpost(PlotId),
    TribalVillage(PlotId),
    Infrastructure(InfrastructurePillage),
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    target: &PillageTarget,
) -> Result<Plan, String> {
    let player = command_player(game, actor)?;
    let unmet = || "tactical prerequisites unmet".to_owned();
    if rules.id != crate::content::STOCK_RULESET_ID {
        return prepare_authored(rules, game, actor, player, unit, plot, target).ok_or_else(unmet);
    }

    let raid = StockRaid::ready(rules, game, actor, unit).ok_or_else(unmet)?;
    let tile = game.board.get(plot).ok_or_else(unmet)?;
    let selected = raid
        .target(plot, tile, |_, _| true)
        .filter(|selected| selected == target)
        .ok_or_else(unmet)?;
    if raid.has_standalone_great_person(plot) {
        return Err("Coastal Raid cannot resolve a Great Person occupying the target plot".into());
    }
    if raid.requires_retreat(&selected) {
        return Err("Coastal Raid cannot resolve this civilian's forced retreat".into());
    }
    let target = match selected {
        PillageTarget::Civilian(id) => Target::Civilian(id),
        PillageTarget::Outpost => Target::Outpost(plot),
        PillageTarget::TribalVillage => Target::TribalVillage(plot),
        PillageTarget::Improvement | PillageTarget::District | PillageTarget::Building(_) => {
            Target::Infrastructure(
                raid.prepare_infrastructure(plot, tile, selected)
                    .ok_or_else(unmet)?,
            )
        }
        PillageTarget::Route => return Err(unmet()),
    };
    Ok(Plan::new(rules, game, actor, unit, tile, target))
}

fn prepare_authored(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    unit: UnitId,
    plot: PlotId,
    target: &PillageTarget,
) -> Option<Plan> {
    let u = game.units.get(unit)?;
    let tile = game.board.get(plot)?;
    if u.owner != actor
        || u.hp <= 0
        || u.movement.is_empty()
        || !crate::civilization::complete::can_coastal_raid(rules, game, unit)
        || game.board.distance(u.plot, plot) != Some(1)
        || !player.visible.contains(&plot)
        || !land_target(tile)
        || (!matches!(
            target,
            PillageTarget::Outpost | PillageTarget::TribalVillage | PillageTarget::Civilian(_)
        ) && !pillage::hostile_tile(tile, |owner| {
            crate::systems::is_at_war(game, actor, owner)
        }))
    {
        return None;
    }
    let target = match target {
        PillageTarget::Civilian(target) => {
            let victim = game.units.get(*target)?;
            if victim.plot != plot
                || !crate::visibility::unit_visible(rules, game, actor, *target)
                || !capturable_civilian(rules, game, *target)
                || !crate::systems::is_at_war(game, actor, victim.owner)
                || game
                    .units
                    .iter()
                    .any(|(_, v)| v.plot == plot && v.owner == actor && civilian(rules, v))
            {
                return None;
            }
            Target::Civilian(*target)
        }
        PillageTarget::Outpost
            if game.world.camps.contains_key(&plot) && player.kind != PlayerKind::Barbarian =>
        {
            Target::Outpost(plot)
        }
        PillageTarget::TribalVillage if crate::npc::village_available(game, unit, plot) => {
            Target::TribalVillage(plot)
        }
        PillageTarget::Improvement | PillageTarget::District | PillageTarget::Building(_) => {
            Target::Infrastructure(pillage::prepare_infrastructure_pillage(
                rules, game, plot, tile, target,
            )?)
        }
        _ => return None,
    };
    if pillage::defended(rules, game, actor, plot) {
        return None;
    }
    Some(Plan::new(rules, game, actor, unit, tile, target))
}

pub(super) struct StockRaid<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    unit: UnitId,
    source: PlotId,
}

impl<'a> StockRaid<'a> {
    pub(super) fn ready(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Option<Self> {
        let unit = game.units.get(id)?;
        let definition = rules.units.get_kind(&unit.kind)?;
        let free_raid = stock_free_raid(unit);
        if unit.owner != actor
            || unit.hp <= 0
            || definition.domain != Domain::Sea
            || !military(rules, unit)
            || !crate::civilization::complete::can_coastal_raid(rules, game, id)
            || !crate::query::is_water(game.board.get(unit.plot)?)
        {
            return None;
        }
        let cost = pillage_movement_cost(game, id);
        (free_raid
            || unit.movement >= cost
            || unit.movement >= crate::readiness::individual_allowance(rules, game, id))
        .then_some(Self {
            rules,
            game,
            actor,
            unit: id,
            source: unit.plot,
        })
    }

    pub(super) fn target(
        &self,
        plot: PlotId,
        tile: &Plot,
        include_unit: impl Fn(UnitId, &Unit) -> bool,
    ) -> Option<PillageTarget> {
        let Self {
            rules,
            game,
            actor,
            unit,
            source,
        } = *self;
        if game.board.distance(source, plot) != Some(1)
            || !crate::query::is_passable_land(tile)
            || tile.feature == Some(Feature::Ice)
            || !crate::geography::passable(game, plot)
            || tile.owner == Some(actor)
            || tile.city.is_some()
        {
            return None;
        }
        let district = tile.district.and_then(|id| {
            let live = game.board.get(plot)?;
            (live.owner == tile.owner && live.district == Some(id))
                .then(|| game.districts.get(id))
                .flatten()
                .filter(|district| district.plot == plot)
        });
        if district.is_some_and(|district| {
            rules
                .districts
                .get(district.kind.as_str())
                .is_some_and(|d| d.defensible)
        }) {
            return None;
        }

        let at_war = |owner| crate::systems::is_at_war(game, actor, owner);
        // Any eligible noncombat occupant can enable the raid. The first hostile
        // noncombat occupant in plot order becomes its outcome.
        let mut civilian = None;
        let mut civilian_enables_raid = false;
        for id in game.units.ids_at_plot_in_entry_order(plot) {
            let occupant = game.units.get(id).unwrap();
            let Some(definition) = rules.units.get_kind(&occupant.kind) else {
                continue;
            };
            // Traders, covert agents and religious units have separate location layers.
            if occupant.hp <= 0
                || matches!(occupant.kind.as_str(), "trader" | "spy")
                || definition.class == UnitClass::Religious
                || !include_unit(id, occupant)
            {
                continue;
            }
            if !at_war(occupant.owner) || military(rules, occupant) {
                return None;
            }
            civilian.get_or_insert(PillageTarget::Civilian(id));
            civilian_enables_raid |= occupant.religious_strength == 0;
        }
        if civilian_enables_raid {
            return civilian;
        }
        if !tile.owner.is_none_or(at_war) {
            return None;
        }

        let site = if crate::npc::village_available(game, unit, plot) {
            PillageTarget::TribalVillage
        } else if game.world.camps.contains_key(&plot)
            && game.players.get(actor)?.kind != PlayerKind::Barbarian
        {
            PillageTarget::Outpost
        } else if let Some(improvement) = &tile.improvement {
            if improvement.pillaged
                || improvement.kind == "airstrip"
                    && crate::air::airstrip_owner(rules, game, plot, tile) == Some(actor)
            {
                return None;
            }
            PillageTarget::Improvement
        } else {
            let district = district?;
            if district.kind == "city_center"
                || tile.wonder.is_some()
                || game
                    .cities
                    .get(district.city)
                    .is_some_and(|city| !at_war(city.owner))
            {
                return None;
            }
            pillage::direct_district_target(rules, district)?
        };
        Some(civilian.unwrap_or(site))
    }

    pub(super) fn requires_retreat(&self, target: &PillageTarget) -> bool {
        let PillageTarget::Civilian(id) = target else {
            return false;
        };
        self.game.units.get(*id).is_some_and(|unit| {
            matches!(
                unit.kind.as_str(),
                "archaeologist" | "great_prophet" | "naturalist" | "rock_band"
            )
        })
    }

    pub(super) fn has_standalone_great_person(&self, plot: PlotId) -> bool {
        query::great_person_occupants(self.game, |at| at == plot)
            .next()
            .is_some()
    }

    fn prepare_infrastructure(
        &self,
        plot: PlotId,
        tile: &Plot,
        target: PillageTarget,
    ) -> Option<InfrastructurePillage> {
        let damage = InfrastructureDamage::on_tile(plot, tile, target);
        let district = damage.district_target();
        let kind = if district {
            self.game.districts.get(tile.district?)?.kind.as_str()
        } else {
            tile.improvement.as_ref()?.kind.as_str()
        };
        Some(InfrastructurePillage {
            damage,
            family: pillage::base_kind(self.rules, kind).to_owned(),
            reward: pillage::reward_for_kind(self.rules, kind, district).unwrap_or(Plunder::None),
        })
    }
}

fn stock_free_raid(unit: &Unit) -> bool {
    unit.kind == "barbary_corsair"
}

impl Plan {
    fn new(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        tile: &Plot,
        target: Target,
    ) -> Self {
        let shared = if matches!(target, Target::Infrastructure(_)) {
            tile.owner
                .and_then(|enemy| crate::civilization::enkidu::recipient(rules, game, unit, enemy))
        } else {
            None
        };
        Self {
            actor,
            unit,
            target,
            shared,
        }
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let mut events = Vec::new();
        self.raid(rules, game, &mut events);
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }

    fn raid(self, rules: &Ruleset, game: &mut Game, events: &mut Vec<String>) {
        let Self {
            actor,
            unit,
            target,
            shared,
        } = self;
        let stock = rules.id == crate::content::STOCK_RULESET_ID;
        let free_raid = stock && stock_free_raid(game.units.get(unit).unwrap());
        if stock && !matches!(target, Target::Civilian(_)) {
            credit_loot(game, actor, unit, stock);
        }
        match target {
            Target::TribalVillage(plot) => {
                let reward = crate::npc::collect_village(rules, game, unit, plot)
                    .expect("validated coastal village collection");
                finish_raid_movement(game, unit, free_raid);
                events.push(format!("Tribal village reward: {reward:?}"));
                return;
            }
            Target::Outpost(plot) => {
                let remaining = game.units.get(unit).unwrap().movement;
                clear_outpost(rules, game, unit, plot);
                if free_raid {
                    game.units.get_mut(unit).unwrap().movement = remaining;
                }
            }
            Target::Civilian(target) => {
                let victim = game.units.get(target).unwrap();
                if !stock || capturable_civilian(rules, game, target) {
                    resolve_hostile_civilian_loss(rules, game, target, Some((actor, unit)), events);
                } else if rules
                    .units
                    .get_kind(&victim.kind)
                    .is_some_and(|def| def.class == UnitClass::Support)
                {
                    crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, target);
                }
                finish_raid_movement(game, unit, free_raid);
            }
            Target::Infrastructure(pillage) if stock => {
                let movement_cost = if free_raid {
                    crate::MovementPoints::ZERO
                } else {
                    game.units.get(unit).unwrap().movement
                };
                set_infrastructure_damage(rules, game, &pillage.damage, false);
                finish_pillage(
                    rules,
                    game,
                    actor,
                    unit,
                    pillage,
                    PillageEffects {
                        movement_cost,
                        shared,
                    },
                );
            }
            Target::Infrastructure(pillage) => {
                apply_pillage(rules, game, actor, unit, pillage, shared);
            }
        }
        if !stock && has(game, unit, "loot") {
            let gold = credit_loot(game, actor, unit, stock);
            crate::civilization::enkidu::share_plunder(
                rules,
                game,
                shared,
                crate::yields::Yields {
                    gold,
                    ..crate::yields::Yields::ZERO
                },
                0,
            );
        }
    }
}

fn credit_loot(game: &mut Game, actor: PlayerId, unit: UnitId, stock: bool) -> i32 {
    if !has(game, unit, "loot") {
        return 0;
    }
    let scaled = combat::scaled_naval_promotion_gold(game, 50);
    let gold = if stock { scaled / 100 * 100 } else { scaled };
    game.players
        .get_mut(actor)
        .unwrap()
        .add_generated_gold_saturating(gold);
    gold
}

fn finish_raid_movement(game: &mut Game, unit: UnitId, free_raid: bool) {
    let raider = game.units.get_mut(unit).unwrap();
    raider.mark_activity();
    if !free_raid {
        raider.movement = crate::MovementPoints::ZERO;
    }
}
