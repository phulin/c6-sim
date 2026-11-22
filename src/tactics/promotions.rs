//! Ordinary military promotion trees. Prerequisites are alternatives, not cumulative requirements.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromotionDef {
    pub key: &'static str,
    pub class: UnitClass,
    /// Personal ability; never granted to an escorted companion.
    pub scales_cliffs: bool,
    pub prerequisites: &'static [&'static str],
}
/// Definitions in stock index order within each promotion class.
pub const PROMOTIONS: &[PromotionDef] = &[
    PromotionDef {
        key: "battlecry",
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "tortoise",
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "commando",
        scales_cliffs: true,
        class: UnitClass::Melee,
        prerequisites: &["battlecry", "amphibious"],
    },
    PromotionDef {
        key: "amphibious",
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &["tortoise", "commando"],
    },
    PromotionDef {
        key: "zweihander",
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &["commando", "amphibious"],
    },
    PromotionDef {
        key: "urban_warfare",
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &["commando", "amphibious"],
    },
    PromotionDef {
        key: "elite_guard",
        scales_cliffs: false,
        class: UnitClass::Melee,
        prerequisites: &["zweihander", "urban_warfare"],
    },
    PromotionDef {
        key: "volley",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "garrison",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "arrow_storm",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &["volley"],
    },
    PromotionDef {
        key: "incendiaries",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &["garrison"],
    },
    PromotionDef {
        key: "suppression",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &["arrow_storm", "incendiaries"],
    },
    PromotionDef {
        key: "emplacement",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &["arrow_storm", "incendiaries"],
    },
    PromotionDef {
        key: "expert_marksman",
        scales_cliffs: false,
        class: UnitClass::Ranged,
        prerequisites: &["suppression", "emplacement"],
    },
    PromotionDef {
        key: "echelon",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "thrust",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "square",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &["echelon"],
    },
    PromotionDef {
        key: "schiltron",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &["thrust"],
    },
    PromotionDef {
        key: "redeploy",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &["square", "schiltron"],
    },
    PromotionDef {
        key: "choke_points",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &["square", "schiltron"],
    },
    PromotionDef {
        key: "hold_the_line",
        scales_cliffs: false,
        class: UnitClass::AntiCavalry,
        prerequisites: &["redeploy", "choke_points"],
    },
    PromotionDef {
        key: "caparison",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "coursers",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "depredation",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &["caparison"],
    },
    PromotionDef {
        key: "double_envelopment",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &["coursers"],
    },
    PromotionDef {
        key: "spiking_the_guns",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &["depredation", "double_envelopment"],
    },
    PromotionDef {
        key: "pursuit",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &["depredation", "double_envelopment"],
    },
    PromotionDef {
        key: "escort_mobility",
        scales_cliffs: false,
        class: UnitClass::LightCavalry,
        prerequisites: &["spiking_the_guns", "pursuit"],
    },
    PromotionDef {
        key: "charge",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "barding",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &[],
    },
    PromotionDef {
        key: "marauding",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &["charge", "rout"],
    },
    PromotionDef {
        key: "rout",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &["barding", "marauding"],
    },
    PromotionDef {
        key: "armor_piercing",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &["marauding", "rout"],
    },
    PromotionDef {
        key: "reactive_armor",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &["rout"],
    },
    PromotionDef {
        key: "breakthrough",
        scales_cliffs: false,
        class: UnitClass::HeavyCavalry,
        prerequisites: &["armor_piercing", "reactive_armor"],
    },
    PromotionDef {
        key: "grape_shot",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[],
    },
    PromotionDef {
        key: "crew_weapons",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &[],
    },
    PromotionDef {
        key: "shrapnel",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &["grape_shot"],
    },
    PromotionDef {
        key: "shells",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &["crew_weapons"],
    },
    PromotionDef {
        key: "advanced_rangefinding",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &["shrapnel", "shells"],
    },
    PromotionDef {
        key: "expert_crew",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &["shrapnel", "shells"],
    },
    PromotionDef {
        key: "forward_observers",
        scales_cliffs: false,
        class: UnitClass::Siege,
        prerequisites: &["advanced_rangefinding", "expert_crew"],
    },
    PromotionDef {
        key: "ranger",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[],
    },
    PromotionDef {
        key: "alpine",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &[],
    },
    PromotionDef {
        key: "sentry",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &["ranger", "alpine"],
    },
    PromotionDef {
        key: "guerrilla",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &["ranger", "alpine"],
    },
    PromotionDef {
        key: "spyglass",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &["sentry"],
    },
    PromotionDef {
        key: "ambush",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &["guerrilla"],
    },
    PromotionDef {
        key: "camouflage",
        scales_cliffs: false,
        class: UnitClass::Recon,
        prerequisites: &["spyglass", "ambush"],
    },
    PromotionDef {
        key: "embolon",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "helmsman",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &[],
    },
    PromotionDef {
        key: "reinforced_hull",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &["embolon"],
    },
    PromotionDef {
        key: "rutter",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &["helmsman"],
    },
    PromotionDef {
        key: "auxiliary_ships",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &["rutter", "reinforced_hull"],
    },
    PromotionDef {
        key: "convoy",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &["rutter", "reinforced_hull"],
    },
    PromotionDef {
        key: "creeping_attack",
        scales_cliffs: false,
        class: UnitClass::NavalMelee,
        prerequisites: &["convoy", "auxiliary_ships"],
    },
    PromotionDef {
        key: "line_of_battle",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "bombardment",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &[],
    },
    PromotionDef {
        key: "preparatory_fire",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &["line_of_battle"],
    },
    PromotionDef {
        key: "rolling_barrage",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &["bombardment"],
    },
    PromotionDef {
        key: "supply_fleet",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &["preparatory_fire", "rolling_barrage"],
    },
    PromotionDef {
        key: "proximity_fuses",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &["preparatory_fire", "rolling_barrage"],
    },
    PromotionDef {
        key: "coincidence_rangefinding",
        scales_cliffs: false,
        class: UnitClass::NavalRanged,
        prerequisites: &["supply_fleet", "proximity_fuses"],
    },
    PromotionDef {
        key: "loot",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[],
    },
    PromotionDef {
        key: "boarding",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &[],
    },
    PromotionDef {
        key: "swift_keel",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &["loot", "homing_torpedoes"],
    },
    PromotionDef {
        key: "homing_torpedoes",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &["boarding", "swift_keel"],
    },
    PromotionDef {
        key: "observation",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &["swift_keel"],
    },
    PromotionDef {
        key: "silent_running",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &["homing_torpedoes"],
    },
    PromotionDef {
        key: "wolfpack",
        scales_cliffs: false,
        class: UnitClass::NavalRaider,
        prerequisites: &["observation", "silent_running"],
    },
    PromotionDef {
        key: "flight_deck",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[],
    },
    PromotionDef {
        key: "hangar_deck",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &["flight_deck", "advanced_engines"],
    },
    PromotionDef {
        key: "folding_wings",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &["hangar_deck", "deck_crews"],
    },
    PromotionDef {
        key: "scout_planes",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &[],
    },
    PromotionDef {
        key: "advanced_engines",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &["scout_planes", "hangar_deck"],
    },
    PromotionDef {
        key: "deck_crews",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &["advanced_engines", "folding_wings"],
    },
    PromotionDef {
        key: "supercarrier",
        scales_cliffs: false,
        class: UnitClass::NavalCarrier,
        prerequisites: &["folding_wings", "deck_crews"],
    },
    PromotionDef {
        key: "dogfighting",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[],
    },
    PromotionDef {
        key: "cockpit_armor",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &[],
    },
    PromotionDef {
        key: "interceptor",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &["dogfighting"],
    },
    PromotionDef {
        key: "strafe",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &["cockpit_armor"],
    },
    PromotionDef {
        key: "ground_crews",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &["interceptor"],
    },
    PromotionDef {
        key: "tank_buster",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &["strafe"],
    },
    PromotionDef {
        key: "drop_tanks",
        scales_cliffs: false,
        class: UnitClass::AirFighter,
        prerequisites: &["ground_crews", "tank_buster"],
    },
    PromotionDef {
        key: "box_formation",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[],
    },
    PromotionDef {
        key: "evasive_maneuvers",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &[],
    },
    PromotionDef {
        key: "torpedo_bomber",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &["box_formation", "evasive_maneuvers"],
    },
    PromotionDef {
        key: "close_air_support",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &["box_formation", "evasive_maneuvers"],
    },
    PromotionDef {
        key: "tactical_maintenance",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &["torpedo_bomber"],
    },
    PromotionDef {
        key: "long_range",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &["close_air_support"],
    },
    PromotionDef {
        key: "superfortress",
        scales_cliffs: false,
        class: UnitClass::AirBomber,
        prerequisites: &["tactical_maintenance", "long_range"],
    },
];
pub const MONK_PROMOTIONS: &[(&str, &[&str])] = &[
    ("shadow_strike", &[]),
    ("twilight_veil", &[]),
    ("exploding_palms", &["shadow_strike", "twilight_veil"]),
    ("disciples", &["shadow_strike", "twilight_veil"]),
    ("sweeping_wind", &["exploding_palms", "disciples"]),
    ("dancing_crane", &["exploding_palms", "disciples"]),
    ("cobra_strike", &["sweeping_wind", "dancing_crane"]),
];
pub const NIHANG_PROMOTIONS: &[(&str, &[&str])] = &[
    ("tegh", &[]),
    ("trehsool_mukh", &[]),
    ("jangi_mojeh", &["tegh", "sanjo"]),
    ("sanjo", &["trehsool_mukh", "jangi_mojeh"]),
    ("jangi_kara", &["jangi_mojeh", "sanjo"]),
];
fn definitions(
    rules: &Ruleset,
    kind: &str,
) -> impl Iterator<Item = (&'static str, &'static [&'static str])> + use<> {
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
            .map(|p| (p.key, p.prerequisites)),
    )
}

fn can_gain(unit: &Unit, key: &str, prerequisites: &[&str]) -> bool {
    !unit.promotions.contains(key)
        && (prerequisites.is_empty() || prerequisites.iter().any(|k| unit.promotions.contains(*k)))
}

pub(super) fn formation_level_limit(rules: &Ruleset, unit: &Unit) -> usize {
    // Include already-owned promotions outside the current tree, such as from earlier unit types.
    unit.promotions.len()
        + definitions(rules, &unit.kind)
            .filter(|(key, _)| !unit.promotions.contains(*key))
            .count()
}

pub fn promotion_choices(rules: &Ruleset, u: &Unit) -> Vec<&'static str> {
    definitions(rules, &u.kind)
        .filter(|(key, prerequisites)| can_gain(u, key, prerequisites))
        .map(|(key, _)| key)
        .collect()
}

pub(super) fn inherit_formation_promotions(
    rules: &Ruleset,
    unit: &mut Unit,
    source: &BTreeSet<Key>,
) {
    // Visit each definition once. Earlier grants can satisfy a later prerequisite.
    for (key, prerequisites) in definitions(rules, &unit.kind) {
        if source.contains(key) && can_gain(unit, key, prerequisites) {
            unit.promotions.insert(key.into());
        }
    }
}

pub(crate) struct Plan {
    actor: PlayerId,
    unit: UnitId,
    promotion: &'static str,
    next_level: u32,
    remaining_credits: u32,
    hp: i32,
    movement: crate::MovementPoints,
    previous_allowances: Vec<(UnitId, crate::MovementPoints)>,
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    promotion: &str,
) -> Result<Plan, String> {
    let player = command_player(game, actor, false)?;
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
    let u = game.units.get(unit)?;
    if u.owner != actor || u.hp <= 0 || u.movement.is_empty() {
        return None;
    }
    let level = promotion_level(game, unit);
    let credits = free_promotion_count(game, unit);
    let threshold =
        experience_required_at_speed(level as usize, crate::environment::speed_percent(game));
    if credits == 0 && u.experience < threshold {
        return None;
    }
    let promotion = promotion_choices(rules, u)
        .into_iter()
        .find(|&choice| choice == promotion)?;
    let movement = if crate::civilization::complete::promotion_ends_movement(rules, player) {
        crate::MovementPoints::ZERO
    } else {
        u.movement
    };
    Some(Plan {
        actor,
        unit,
        promotion,
        next_level: level.saturating_add(1),
        remaining_credits: credits.saturating_sub(1),
        hp: u.hp.saturating_add(50).min(100),
        movement,
        previous_allowances: crate::query::escort_allowances(rules, game, unit),
    })
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let tactics = &mut game.systems.tactics;
        if self.remaining_credits == 0 {
            tactics.free_promotions.remove(&self.unit);
        } else {
            tactics
                .free_promotions
                .insert(self.unit, self.remaining_credits);
        }
        tactics.promotion_levels.insert(self.unit, self.next_level);
        let u = game.units.get_mut(self.unit).unwrap();
        u.preserve_legacy_recovery_eligibility();
        u.mark_activity();
        u.promotions.insert(self.promotion.into());
        u.hp = self.hp;
        u.movement = self.movement;
        crate::research_boosts::record(
            game,
            self.actor,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::UnitPromoted,
            ),
        );
        cleanup(game);
        crate::query::reconcile_escort_allowances(rules, game, self.previous_allowances);
        if self.promotion == "escort_mobility" {
            escorts::loan_after_promotion(rules, game, self.unit);
        }
        vec!["tactical action completed".into()]
    }
}
