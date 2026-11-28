//! Ordinary Gathering Storm city-state roster. Scenario/replaced identities are marked.
use super::*;
use crate::model::DistrictKind;
mod stock_quests;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuzerainAbility {
    Akkad,
    Anshan,
    Antananarivo,
    Armagh,
    Auckland,
    Ayutthaya,
    BandarBrunei,
    Bologna,
    Brussels,
    BuenosAires,
    Caguana,
    Cahokia,
    Cardiff,
    Chinguetti,
    Fez,
    Geneva,
    Granada,
    Hattusa,
    HongKong,
    Hunza,
    Jerusalem,
    Johannesburg,
    Kabul,
    Kandy,
    Kumasi,
    LaVenta,
    Lahore,
    MexicoCity,
    Mitla,
    Mogadishu,
    MohenjoDaro,
    Muscat,
    Nalanda,
    NanMadol,
    Nazca,
    Ngazargamu,
    Preslav,
    RapaNui,
    Samarkand,
    Singapore,
    Taruga,
    Valletta,
    VaticanCity,
    Venice,
    Vilnius,
    Wolin,
    Yerevan,
    Zanzibar,
}
#[derive(Clone, Copy, Debug)]
pub struct CityStateDefinition {
    pub key: &'static str,
    pub name: &'static str,
    pub category: CityStateCategory,
    pub ability: SuzerainAbility,
    pub content: &'static str,
}
macro_rules! cs {
    ($key:literal,$name:literal,$cat:ident,$ability:ident,$content:literal) => {
        CityStateDefinition {
            key: $key,
            name: $name,
            category: CityStateCategory::$cat,
            ability: SuzerainAbility::$ability,
            content: $content,
        }
    };
}
pub const CITY_STATE_ROSTER: &[CityStateDefinition] = &[
    cs!("akkad", "Akkad", Militaristic, Akkad, "gathering_storm"),
    cs!("anshan", "Anshan", Scientific, Anshan, "babylon"),
    cs!(
        "antananarivo",
        "Antananarivo",
        Cultural,
        Antananarivo,
        "vikings"
    ),
    cs!("armagh", "Armagh", Religious, Armagh, "vikings"),
    cs!("auckland", "Auckland", Industrial, Auckland, "vikings"),
    cs!("ayutthaya", "Ayutthaya", Cultural, Ayutthaya, "portugal"),
    cs!(
        "bandar_brunei",
        "Bandar Brunei",
        Trade,
        BandarBrunei,
        "khmer_indonesia"
    ),
    cs!("bologna", "Bologna", Scientific, Bologna, "gathering_storm"),
    cs!("brussels", "Brussels", Industrial, Brussels, "base"),
    cs!(
        "buenos_aires",
        "Buenos Aires",
        Industrial,
        BuenosAires,
        "base"
    ),
    cs!(
        "caguana",
        "Caguana",
        Cultural,
        Caguana,
        "maya_gran_colombia"
    ),
    cs!("cahokia", "Cahokia", Trade, Cahokia, "gathering_storm"),
    cs!("cardiff", "Cardiff", Industrial, Cardiff, "gathering_storm"),
    cs!("chinguetti", "Chinguetti", Religious, Chinguetti, "babylon"),
    cs!("fez", "Fez", Scientific, Fez, "gathering_storm"),
    cs!("geneva", "Geneva", Scientific, Geneva, "base"),
    cs!("granada", "Granada", Militaristic, Granada, "vikings"),
    cs!("hattusa", "Hattusa", Scientific, Hattusa, "base"),
    cs!("hong_kong", "Hong Kong", Industrial, HongKong, "base"),
    cs!("hunza", "Hunza", Trade, Hunza, "maya_gran_colombia"),
    cs!("jerusalem", "Jerusalem", Religious, Jerusalem, "base"),
    cs!(
        "johannesburg",
        "Johannesburg",
        Industrial,
        Johannesburg,
        "maya_gran_colombia"
    ),
    cs!("kabul", "Kabul", Militaristic, Kabul, "base"),
    cs!("kandy", "Kandy", Religious, Kandy, "base"),
    cs!("kumasi", "Kumasi", Cultural, Kumasi, "base"),
    cs!("la_venta", "La Venta", Religious, LaVenta, "base"),
    cs!(
        "lahore",
        "Lahore",
        Militaristic,
        Lahore,
        "maya_gran_colombia"
    ),
    cs!(
        "mexico_city",
        "Mexico City",
        Industrial,
        MexicoCity,
        "gathering_storm"
    ),
    cs!("mitla", "Mitla", Scientific, Mitla, "babylon"),
    cs!("mogadishu", "Mogadishu", Trade, Mogadishu, "portugal"),
    cs!(
        "mohenjo_daro",
        "Mohenjo-Daro",
        Cultural,
        MohenjoDaro,
        "base"
    ),
    cs!("muscat", "Muscat", Trade, Muscat, "vikings"),
    cs!("nalanda", "Nalanda", Scientific, Nalanda, "babylon"),
    cs!("nan_madol", "Nan Madol", Cultural, NanMadol, "base"),
    cs!("nazca", "Nazca", Religious, Nazca, "gathering_storm"),
    cs!(
        "ngazargamu",
        "Ngazargamu",
        Militaristic,
        Ngazargamu,
        "gathering_storm"
    ),
    cs!("preslav", "Preslav", Militaristic, Preslav, "base"),
    cs!("rapa_nui", "Rapa Nui", Cultural, RapaNui, "gathering_storm"),
    cs!("samarkand", "Samarkand", Trade, Samarkand, "babylon"),
    cs!(
        "singapore",
        "Singapore",
        Industrial,
        Singapore,
        "maya_gran_colombia"
    ),
    cs!("taruga", "Taruga", Scientific, Taruga, "maya_gran_colombia"),
    cs!("valletta", "Valletta", Militaristic, Valletta, "base"),
    cs!(
        "vatican_city",
        "Vatican City",
        Religious,
        VaticanCity,
        "maya_gran_colombia"
    ),
    cs!("venice", "Venice", Trade, Venice, "byzantium_gaul"),
    cs!("vilnius", "Vilnius", Cultural, Vilnius, "base"),
    cs!("wolin", "Wolin", Militaristic, Wolin, "babylon"),
    cs!("yerevan", "Yerevan", Religious, Yerevan, "base"),
    cs!("zanzibar", "Zanzibar", Trade, Zanzibar, "base"),
];
/// Eligible identities in native Gathering Storm definition order.
pub(crate) const STOCK_CITY_STATE_KEYS: &[&str] = &[
    "brussels",
    "buenos_aires",
    "geneva",
    "hattusa",
    "hong_kong",
    "bandar_brunei",
    "jerusalem",
    "kabul",
    "kandy",
    "kumasi",
    "la_venta",
    "mogadishu",
    "mohenjo_daro",
    "nan_madol",
    "preslav",
    "valletta",
    "vilnius",
    "yerevan",
    "zanzibar",
    "venice",
    "anshan",
    "akkad",
    "bologna",
    "cahokia",
    "cardiff",
    "fez",
    "mexico_city",
    "nazca",
    "ngazargamu",
    "rapa_nui",
];

pub fn city_state_definition(key: &str) -> Option<&'static CityStateDefinition> {
    CITY_STATE_ROSTER.iter().find(|d| d.key == key)
}
pub fn has_suzerain_ability(game: &Game, actor: PlayerId, ability: SuzerainAbility) -> bool {
    // Only a living Major can have its own Suzerain ability. An alliance can
    // still grant one through a partner, so keep that path when alliances exist.
    if game.systems.diplomacy.alliances.is_empty()
        && !game
            .players
            .get(actor)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
    {
        return false;
    }
    game.systems.diplomacy.city_states.iter().any(|(&id, s)| {
        crate::congress::citystate_unique_allowed(game, s.category)
            && city_state_definition(s.identity.key()).is_some_and(|d| d.ability == ability)
            && (suzerain(game, id) == Some(actor) || alliance_shared_suzerain(game, actor, id))
            && !crate::systems::is_at_war(game, actor, id)
    })
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArmyLevy {
    pub city_state: PlayerId,
    pub controller: PlayerId,
    pub units: Vec<UnitId>,
    pub expires: u32,
    pub paid: i32,
    pub returned: bool,
    /// City-State activations still owed by a stock levy. A zero counter before
    /// return records units retained when the City-State died during the levy.
    /// Older records use `expires`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_turns_remaining: Option<u32>,
}

impl ArmyLevy {
    fn has_return_schedule(&self) -> bool {
        !self.returned && self.stock_turns_remaining != Some(0)
    }
}

pub(crate) struct LevyPlan {
    levy: ArmyLevy,
    duration: u32,
}

fn levy_units<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city_state: PlayerId,
) -> impl Iterator<Item = (UnitId, &'a crate::rules::UnitDef)> + 'a {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    stock
        .then(|| game.units.ids_for_owner_in_slot_order(city_state))
        .into_iter()
        .flatten()
        .chain((!stock).then(|| game.units.ids()).into_iter().flatten())
        .filter_map(move |id| {
            let kind = if let Some(unit) = game.units.get(id) {
                if unit.owner != city_state
                    || stock && (unit.hp <= 0 || game.units.original_owner(id) != Some(city_state))
                {
                    return None;
                }
                &unit.kind
            } else {
                &game
                    .units
                    .unplaced(id)
                    .filter(|u| u.owner == city_state)?
                    .kind
            };
            let definition = rules.units.get_kind(kind)?;
            let eligible = if stock {
                definition.melee > 0
                    || definition.ranged > 0
                    || definition.bombard > 0
                    || definition.formation_class() == crate::rules::FormationClass::Support
            } else {
                !matches!(
                    definition.class,
                    crate::rules::UnitClass::Civilian | crate::rules::UnitClass::Religious
                )
            };
            eligible.then_some((id, definition))
        })
}
/// Sum of the eligible units' raw Standard-speed costs, in hundredths.
pub fn levy_cost(rules: &Ruleset, game: &Game, city_state: PlayerId) -> i32 {
    levy_units(rules, game, city_state)
        .map(|(_, definition)| definition.cost)
        .fold(0, i32::saturating_add)
}
/// Levy price at the saved Game Speed with the actor's discounts, in hundredths of Gold.
pub fn levy_price(rules: &Ruleset, game: &Game, actor: PlayerId, city_state: PlayerId) -> i32 {
    levy_price_from_units(rules, game, actor, levy_units(rules, game, city_state))
}

fn levy_price_from_units<'a>(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    units: impl Iterator<Item = (UnitId, &'a crate::rules::UnitDef)>,
) -> i32 {
    let sumeria = game
        .players
        .get(actor)
        .is_some_and(|p| p.civilization == "sumeria");
    let foreign_ministry = has_foreign_ministry(game, actor);
    if rules.id == crate::content::STOCK_RULESET_ID {
        let speed = i128::from(crate::environment::speed_percent(game));
        // Each definition's whole Production cost enters the Gold conversion separately.
        // Gold from Production is ×4, and the levy surcharge retains 25%.
        let mut price_q8 = units
            .map(|(_, definition)| i128::from(definition.cost) * speed / 10_000)
            .sum::<i128>()
            * 256;
        if sumeria {
            price_q8 /= 2;
        }
        if foreign_ministry {
            price_q8 /= 2;
        }
        return (price_q8 / 256).clamp(0, i128::from(i32::MAX / 100)) as i32 * 100;
    }

    let cost = units.map(|(_, def)| def.cost).fold(0, i32::saturating_add);
    let speed = crate::environment::speed_percent(game);
    let mut paid = i64::from(cost) * i64::from(speed) / 100;
    if sumeria {
        paid /= 2;
    }
    if game
        .players
        .get(actor)
        .is_some_and(|p| p.leader == "varangian_harald")
    {
        paid /= 4;
    }
    if foreign_ministry {
        paid /= 2;
    }
    paid.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn has_foreign_ministry(game: &Game, actor: PlayerId) -> bool {
    game.players
        .get(actor)
        .into_iter()
        .flat_map(|player| &player.cities)
        .filter_map(|&id| game.cities.get(id))
        .flat_map(|city| &city.districts)
        .filter_map(|&id| game.districts.get(id))
        .any(|district| district.building_operational("foreign_ministry"))
}
pub(super) fn prepare_levy(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<LevyPlan, &'static str> {
    if !contact(game, actor, city_state)
        || game
            .players
            .get(city_state)
            .is_none_or(|p| p.kind != PlayerKind::CityState)
        || suzerain(game, city_state) != Some(actor)
        || crate::systems::is_at_war(game, actor, city_state)
    {
        return Err("levy requires peaceful suzerainty");
    }
    if game
        .systems
        .diplomacy
        .levies
        .iter()
        .any(|l| l.city_state == city_state && l.has_return_schedule())
    {
        return Err("army already levied");
    }
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let army: Vec<_> = levy_units(rules, game, city_state).collect();
    let paid = levy_price_from_units(rules, game, actor, army.iter().copied());
    let can_pay = game.players.get(actor).is_some_and(|player| {
        if stock {
            player.gold.exceeds_cents(paid)
        } else {
            paid > 0 && player.gold.cents() >= paid
        }
    });
    if army.is_empty() || !can_pay {
        return Err("no eligible army or insufficient levy gold");
    }
    let mut units = Vec::with_capacity(army.len());
    for (unit, _) in army {
        if game.units.get(unit).is_some() {
            crate::lifecycle::check_unit_transfer(
                game,
                unit,
                actor,
                &crate::lifecycle::UnitTransfer::Levy,
            )
            .map_err(|_| "levy includes a unit with unsupported ownership transfer")?;
        }
        units.push(unit);
    }
    let speed = u64::from(crate::environment::speed_percent(game));
    let duration = (30 * speed / 100).max(1) as u32;
    let rounds = duration - u32::from(stock && game.active_player < city_state);
    Ok(LevyPlan {
        levy: ArmyLevy {
            city_state,
            controller: actor,
            units,
            expires: game.turn.saturating_add(rounds),
            paid,
            returned: false,
            stock_turns_remaining: stock.then_some(duration),
        },
        duration,
    })
}
pub(super) fn levy_offer_gold(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> Option<i32> {
    prepare_levy(rules, game, actor, city_state)
        .ok()
        .map(|plan| plan.levy.paid)
}
pub fn validate_levy(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> Result<(), String> {
    prepare_levy(rules, game, actor, city_state)
        .map(|_| ())
        .map_err(str::to_owned)
}
impl LevyPlan {
    pub(super) fn execute(self, rules: &Ruleset, game: &mut Game) -> Option<u32> {
        let Self { mut levy, duration } = self;
        let actor = levy.controller;
        let city_state = levy.city_state;
        let stock = levy.stock_turns_remaining.is_some();
        let near_enemy = game.cities.iter().any(|(_, city)| {
            city.owner == city_state
                && game.cities.iter().any(|(_, enemy)| {
                    game.players.get(enemy.owner).is_some_and(|p| {
                        p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
                    }) && crate::systems::is_at_war(game, actor, enemy.owner)
                        && game
                            .board
                            .distance(city.plot, enemy.plot)
                            .is_some_and(|distance| distance <= 6)
                })
        });
        if stock {
            game.players
                .get_mut(actor)
                .unwrap()
                .gold
                .spend_cents(levy.paid);
        }
        let units = std::mem::take(&mut levy.units);
        let mut acquired = Vec::new();
        for id in units {
            if stock {
                if !transfer_stock_levied_unit(rules, game, id, actor) {
                    continue;
                }
            } else {
                crate::lifecycle::transfer_unit(
                    rules,
                    game,
                    id,
                    actor,
                    crate::lifecycle::UnitTransfer::Levy,
                )
                .expect("validated levy players and units exist");
            }
            levy.units.push(id);
            if let Some(kind) = game.units.get(id).map(|u| u.kind.clone()) {
                if stock {
                    acquired.push(kind);
                } else {
                    on_unit_acquired(rules, game, actor, &kind);
                }
            }
        }
        let scheduled_duration = if stock && !is_living_city_state(game, city_state) {
            levy.stock_turns_remaining = Some(0);
            None
        } else {
            Some(duration)
        };
        let authored_levy = if stock {
            game.systems.diplomacy.levies.push(levy);
            for kind in acquired {
                on_unit_acquired(rules, game, actor, &kind);
            }
            None
        } else {
            game.players
                .get_mut(actor)
                .unwrap()
                .gold
                .spend_cents(levy.paid);
            Some(levy)
        };
        if game
            .players
            .get(actor)
            .is_some_and(|p| p.leader == "matthias_corvinus")
        {
            grant_envoys(rules, game, actor, city_state, 2);
        }
        if let Some(levy) = authored_levy {
            game.systems.diplomacy.levies.push(levy);
        }
        historic_moment(
            game,
            actor,
            HistoricMoment::CityStateArmyLevied {
                city_state,
                near_enemy,
            },
        );
        scheduled_duration
    }
}

fn transfer_stock_levied_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    recipient: PlayerId,
) -> bool {
    if game.units.unplaced(id).is_some() {
        crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
        return false;
    }
    crate::lifecycle::transfer_unit(
        rules,
        game,
        id,
        recipient,
        crate::lifecycle::UnitTransfer::Levy,
    )
    .expect("validated levy players and units exist");
    game.systems.air.unpair_aircraft(id);
    if !super::border_expulsion::recheck_levied_unit_placement(rules, game, id) {
        crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, id);
        return false;
    }
    let unit = game.units.get_mut(id).unwrap();
    unit.mark_activity();
    unit.activity = UnitActivity::Active;
    unit.movement = crate::MovementPoints::ZERO;
    unit.attacks_remaining = 1;
    unit.upgrade_finished_moves = false;
    unit.recovery_eligible = Some(false);
    true
}
pub fn levy_army(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city_state: PlayerId,
) -> Vec<String> {
    vec![match prepare_levy(rules, game, actor, city_state) {
        Ok(plan) => match plan.execute(rules, game) {
            Some(duration) => format!(
                "City-state {} army levied for {duration} rounds",
                city_state.0
            ),
            None => format!(
                "City-state {} army levied without a return schedule",
                city_state.0
            ),
        },
        Err(e) => format!("levy rejected: {e}"),
    }]
}
pub fn advance_levies(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = Vec::new();
    advance_levies_with_changes(rules, game, &mut events);
    events
}

pub(crate) fn advance_levies_with_changes(
    rules: &Ruleset,
    game: &mut Game,
    events: &mut Vec<String>,
) -> bool {
    settle_levies(rules, game, None, events)
}

pub(super) fn advance_stock_levy_activation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) -> Vec<String> {
    if rules.id != crate::content::STOCK_RULESET_ID || !is_living_city_state(game, actor) {
        return Vec::new();
    }
    let mut events = Vec::new();
    settle_levies(rules, game, Some(actor), &mut events);
    events
}

fn settle_levies(
    rules: &Ruleset,
    game: &mut Game,
    city_state_turn: Option<PlayerId>,
    events: &mut Vec<String>,
) -> bool {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let returning: Vec<_> = game
        .systems
        .diplomacy
        .levies
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            let expired = if stock {
                city_state_turn == Some(l.city_state)
                    && l.stock_turns_remaining
                        .map_or(game.turn >= l.expires, |n| n == 1)
            } else {
                game.turn >= l.expires
            };
            l.has_return_schedule()
                && (expired
                    || stock && !is_living_city_state(game, l.city_state)
                    || suzerain(game, l.city_state) != Some(l.controller)
                    || !stock && crate::systems::is_at_war(game, l.controller, l.city_state))
        })
        .map(|(i, _)| i)
        .collect();
    if let Some(city_state) = city_state_turn {
        for levy in &mut game.systems.diplomacy.levies {
            if levy.city_state == city_state
                && levy.has_return_schedule()
                && let Some(remaining) = &mut levy.stock_turns_remaining
            {
                *remaining -= 1;
            }
        }
    }
    let changed = !returning.is_empty();
    for i in returning {
        let levy = &game.systems.diplomacy.levies[i];
        // Defeat during a return can settle later levies before this loop reaches them.
        if levy.returned {
            continue;
        }
        let cs = levy.city_state;
        let controller = levy.controller;
        let legacy = levy.stock_turns_remaining.is_none();
        let units: Vec<_> = if stock {
            stock_levy_members(game, levy).collect()
        } else {
            levy.units.clone()
        };
        let defeated = stock && !is_living_city_state(game, cs);
        let levy = &mut game.systems.diplomacy.levies[i];
        levy.returned = true;
        if defeated && let Some(remaining) = &mut levy.stock_turns_remaining {
            *remaining = 0;
        }
        for id in units {
            if stock {
                if !stock_levy_unit_can_return(game, &game.systems.diplomacy.levies[i], id) {
                    continue;
                }
                if legacy {
                    game.units.restore_original_owner(id, cs);
                }
                if defeated {
                    crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
                } else if game.units.unplaced(id).is_some() {
                    crate::lifecycle::recall_stock_unplaced_levy(rules, game, id, cs);
                } else {
                    // The matching mark may belong to an older retained levy.
                    for other in &mut game.systems.diplomacy.levies {
                        if !other.returned && other.controller == controller {
                            other.units.retain(|&unit| unit != id);
                        }
                    }
                    transfer_stock_levied_unit(rules, game, id, cs);
                }
            } else if game
                .units
                .get(id)
                .is_some_and(|unit| unit.owner == controller)
            {
                crate::lifecycle::transfer_unit(
                    rules,
                    game,
                    id,
                    cs,
                    crate::lifecycle::UnitTransfer::Levy,
                )
                .expect("recorded levy players and units exist");
            }
        }
        events.push(format!("City-state {} levy returned", cs.0));
    }
    changed
}

fn stock_levy_members<'a>(game: &'a Game, levy: &'a ArmyLevy) -> impl Iterator<Item = UnitId> + 'a {
    game.units
        .ids_for_owner_in_slot_order(levy.controller)
        .filter(move |&id| is_levied_unit(game, id) && stock_levy_unit_can_return(game, levy, id))
}

fn stock_levy_unit_can_return(game: &Game, levy: &ArmyLevy, id: UnitId) -> bool {
    let original = game.units.original_owner(id);
    game.units.registered_owner(id) == Some(levy.controller)
        && game.units.get(id).is_none_or(|unit| unit.hp > 0)
        && (original == Some(levy.city_state)
            || levy.stock_turns_remaining.is_none()
                && original == Some(levy.controller)
                && levy.units.contains(&id))
}

pub(super) fn interrupted_envoy_levy(
    game: &Game,
    city_state: PlayerId,
    enemy_controller: Option<PlayerId>,
    stock: bool,
) -> Option<(usize, PlayerId)> {
    enemy_controller.and_then(|former| {
        game.systems
            .diplomacy
            .levies
            .iter()
            .position(|levy| {
                levy.city_state == city_state
                    && levy.controller == former
                    && levy.has_return_schedule()
                    && if stock {
                        stock_levy_members(game, levy).next().is_some()
                    } else {
                        game.turn < levy.expires
                            && levy.units.iter().any(|&id| {
                                game.units.get(id).is_some_and(|unit| unit.owner == former)
                            })
                    }
            })
            .map(|index| (index, former))
    })
}
pub fn citystate_great_people_bonus(game: &Game, city: CityId, class: &str) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if !has_suzerain_ability(game, c.owner, SuzerainAbility::Bologna) {
        return 0;
    }
    let kind = match class {
        "scientist" => DistrictKind::Campus,
        "engineer" => DistrictKind::IndustrialZone,
        "merchant" => DistrictKind::CommercialHub,
        "prophet" => DistrictKind::HolySite,
        "general" => DistrictKind::Encampment,
        "admiral" => DistrictKind::Harbor,
        "writer" | "artist" | "musician" => DistrictKind::TheaterSquare,
        _ => return 0,
    };
    c.districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(|d| {
            !d.pillaged
                && (d.kind == kind
                    || matches!(
                        (kind, d.kind),
                        (
                            DistrictKind::Campus,
                            DistrictKind::Seowon | DistrictKind::Observatory
                        ) | (
                            DistrictKind::IndustrialZone,
                            DistrictKind::Hansa | DistrictKind::Oppidum
                        ) | (DistrictKind::CommercialHub, DistrictKind::Suguba)
                            | (DistrictKind::HolySite, DistrictKind::Lavra)
                            | (
                                DistrictKind::Encampment,
                                DistrictKind::Ikanda | DistrictKind::Thanh
                            )
                            | (
                                DistrictKind::Harbor,
                                DistrictKind::RoyalNavyDockyard | DistrictKind::Cothon
                            )
                            | (DistrictKind::TheaterSquare, DistrictKind::Acropolis)
                    ))
        })
        .map(|d| {
            if kind != DistrictKind::TheaterSquare {
                return 100 * (1 + d.operating_buildings().count() as i32);
            }
            let buildings: &[&str] = match class {
                "writer" => &["amphitheater"],
                "artist" => &["art_museum", "archaeological_museum"],
                "musician" => &["broadcast_center"],
                _ => &[],
            };
            100 * (i32::from(class == "writer")
                + d.operating_buildings()
                    .filter(|b| buildings.contains(&b.as_str()))
                    .count() as i32)
        })
        .sum()
}
pub fn citystate_production_percent(game: &Game, city: CityId, production: &Production) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    match production {
        Production::Wonder { .. }
            if has_suzerain_ability(game, c.owner, SuzerainAbility::Brussels) =>
        {
            15
        }
        Production::Project(_)
            if has_suzerain_ability(game, c.owner, SuzerainAbility::HongKong) =>
        {
            20
        }
        _ => 0,
    }
}
fn has_citystate_freshwater(game: &Game, city: CityId) -> bool {
    game.cities
        .get(city)
        .is_some_and(|c| has_suzerain_ability(game, c.owner, SuzerainAbility::MohenjoDaro))
}
pub fn citystate_housing(game: &Game, city: CityId, base_water_housing: i32) -> i32 {
    if has_citystate_freshwater(game, city) {
        crate::query::housing::freshwater_bonus(base_water_housing)
    } else {
        0
    }
}
pub(crate) fn citystate_housing_sources(
    evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>,
) {
    use crate::query::housing::{HousingEffect, HousingSource};
    if has_citystate_freshwater(evaluation.game, evaluation.city_id) {
        evaluation.add(
            HousingSource::CityState(SuzerainAbility::MohenjoDaro),
            HousingEffect::FreshwaterMinimum,
        );
    }
    for (plot, key) in special_improvement_housing_plots(evaluation.game, evaluation.city_id) {
        evaluation.add(
            HousingSource::CityStateImprovement(plot, key),
            HousingEffect::Flat(1),
        );
    }
}
pub fn citystate_amenities(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let mut n = 0;
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Muscat)
        && c.districts.iter().any(|&id| {
            game.districts
                .get(id)
                .is_some_and(|d| !d.pillaged && d.kind == DistrictKind::CommercialHub)
        })
    {
        n += 1;
    }
    n
}
/// Flat worked-tile bonuses, hundredths. The caller supplies only worked plots.
pub fn citystate_plot_yields(_rules: &Ruleset, game: &Game, city: CityId, plot: PlotId) -> Yields {
    let (Some(c), Some(p)) = (game.cities.get(city), game.board.get(plot)) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    if p.terrain == Terrain::Coast && has_suzerain_ability(game, c.owner, SuzerainAbility::Auckland)
    {
        out.production += if game
            .players
            .get(c.owner)
            .is_some_and(|p| p.era >= Era::Industrial)
        {
            200
        } else {
            100
        };
    }
    out
}
pub fn citystate_extra_city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Johannesburg) {
        let types: std::collections::BTreeSet<_> = c
            .territory
            .iter()
            .filter(|&&plot| {
                !crate::air::fallout_at(game, plot) && !crate::environment::flood_at(game, plot)
            })
            .filter_map(|&id| game.board.get(id))
            .filter(|p| p.city.is_some() || p.improvement.as_ref().is_some_and(|i| !i.pillaged))
            .filter_map(|p| p.resource.as_ref())
            .filter(|k| rules.resources.contains_key(k.as_str()))
            .collect();
        out.production += types.len() as i32
            * if game
                .players
                .get(c.owner)
                .is_some_and(|p| p.technologies.contains("industrialization"))
            {
                200
            } else {
                100
            };
    }
    if has_suzerain_ability(game, c.owner, SuzerainAbility::NanMadol) {
        for &id in &c.districts {
            if let Some(d) = game.districts.get(id)
                && !d.pillaged
                && (game.board.get(d.plot).is_some_and(crate::query::is_water)
                    || game
                        .board
                        .neighbors(d.plot)
                        .iter()
                        .any(|&p| game.board.get(p).is_some_and(crate::query::is_water)))
            {
                out.culture += 200;
            }
        }
    }
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Anshan) {
        for w in &game.systems.culture.works {
            if w.location.city() == Some(city) {
                match w.kind {
                    crate::culture::WorkKind::Writing => out.science += 200,
                    crate::culture::WorkKind::Relic | crate::culture::WorkKind::Artifact => {
                        out.science += 100
                    }
                    _ => {}
                }
            }
        }
    }
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Kandy) {
        out.faith += game
            .systems
            .culture
            .works
            .iter()
            .filter(|w| {
                w.location.city() == Some(city) && matches!(w.kind, crate::culture::WorkKind::Relic)
            })
            .count() as i32
            * 200;
    }
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Singapore) {
        let partners: std::collections::BTreeSet<_> = game
            .trade_routes
            .iter()
            .filter(|(_, r)| r.origin == city)
            .filter_map(|(_, r)| game.cities.get(r.destination).map(|c| c.owner))
            .filter(|&p| {
                p != c.owner
                    && game
                        .players
                        .get(p)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
            })
            .collect();
        out.production += partners.len() as i32 * 200;
    }
    let _ = rules;
    out
}
pub fn citystate_science_percent(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if !has_suzerain_ability(game, c.owner, SuzerainAbility::Taruga) {
        return 0;
    }
    let resources: std::collections::BTreeSet<_> = c
        .territory
        .iter()
        .filter_map(|&id| game.board.get(id))
        .filter(|p| p.improvement.as_ref().is_some_and(|i| !i.pillaged))
        .filter_map(|p| p.resource.as_ref())
        .filter(|k| {
            rules
                .resources
                .get(k.as_str())
                .is_some_and(|r| r.class == crate::rules::ResourceClass::Strategic)
        })
        .collect();
    resources.len() as i32 * 5
}
pub fn citystate_route_yields(game: &Game, origin: CityId, destination: CityId) -> Yields {
    let (Some(o), Some(d)) = (game.cities.get(origin), game.cities.get(destination)) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    let districts = o
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(|d| {
            !d.pillaged
                && !matches!(
                    d.kind,
                    DistrictKind::CityCenter
                        | DistrictKind::Aqueduct
                        | DistrictKind::Dam
                        | DistrictKind::Canal
                        | DistrictKind::Neighborhood
                )
        })
        .count() as i32;
    if game
        .players
        .get(d.owner)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
        && has_suzerain_ability(game, o.owner, SuzerainAbility::Kumasi)
    {
        out.culture += districts * 200;
        out.gold += districts * 100;
    }
    if has_suzerain_ability(game, o.owner, SuzerainAbility::Chinguetti) {
        out.faith += (o.population as i32) * 100;
    }
    out
}
pub fn citystate_growth_percent(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Mitla)
        && c.districts.iter().any(|&id| {
            game.districts
                .get(id)
                .is_some_and(|d| !d.pillaged && d.kind == DistrictKind::Campus)
        })
    {
        15
    } else {
        0
    }
}
pub fn citystate_regional_range(game: &Game, actor: PlayerId) -> u32 {
    if has_suzerain_ability(game, actor, SuzerainAbility::MexicoCity) {
        3
    } else {
        0
    }
}
pub fn citystate_faith_building_purchase(
    game: &Game,
    actor: PlayerId,
    district: DistrictKind,
) -> bool {
    matches!(
        district,
        DistrictKind::CityCenter | DistrictKind::Encampment
    ) && has_suzerain_ability(game, actor, SuzerainAbility::Valletta)
}
pub fn citystate_improvement_unlocked(game: &Game, actor: PlayerId, kind: &str) -> bool {
    let ability = match kind {
        "monastery" => SuzerainAbility::Armagh,
        "batey" => SuzerainAbility::Caguana,
        "cahokia_mounds" => SuzerainAbility::Cahokia,
        "alcazar" => SuzerainAbility::Granada,
        "colossal_head" => SuzerainAbility::LaVenta,
        "mahavihara" => SuzerainAbility::Nalanda,
        "nazca_line" => SuzerainAbility::Nazca,
        "moai" => SuzerainAbility::RapaNui,
        "trading_dome" => SuzerainAbility::Samarkand,
        _ => return false,
    };
    has_suzerain_ability(game, actor, ability)
}
pub fn citystate_unit_purchase_discount(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let buildings = c
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(|d| !d.pillaged && d.kind == DistrictKind::Encampment)
        .map(|d| d.operating_buildings().count())
        .sum::<usize>();
    if buildings == 0 || !has_suzerain_ability(game, c.owner, SuzerainAbility::Ngazargamu) {
        return 0;
    }
    (buildings.min(3) * 20) as i32
}
pub fn citystate_attack_experience_percent(game: &Game, actor: PlayerId) -> i32 {
    if has_suzerain_ability(game, actor, SuzerainAbility::Kabul) {
        100
    } else {
        0
    }
}
pub fn citystate_ignores_walls(
    game: &Game,
    actor: PlayerId,
    class: crate::rules::UnitClass,
) -> bool {
    matches!(
        class,
        crate::rules::UnitClass::Melee | crate::rules::UnitClass::AntiCavalry
    ) && has_suzerain_ability(game, actor, SuzerainAbility::Akkad)
}
pub fn citystate_trade_pillage_immune(game: &Game, actor: PlayerId) -> bool {
    has_suzerain_ability(game, actor, SuzerainAbility::Mogadishu)
}
/// A discovered natural wonder grants one relic only if compatible storage exists.
pub fn on_natural_wonder_discovered(_rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !has_suzerain_ability(game, actor, SuzerainAbility::Kandy) {
        return;
    }
    let slot = game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|p| &p.cities)
        .flat_map(|&id| crate::culture::slots(game, id))
        .find(|slot| {
            crate::culture::can_place_work(game, actor, slot, crate::culture::WorkKind::Relic)
                && !game
                    .systems
                    .culture
                    .works
                    .iter()
                    .any(|w| w.location == *slot)
        });
    if let Some(slot) = slot {
        game.systems.culture.works.push(crate::culture::Work {
            name: format!(
                "Relic of discovery {}",
                game.systems.culture.works.len() + 1
            ),
            creator: "Kandy".into(),
            kind: crate::culture::WorkKind::Relic,
            era: game.world.era,
            origin: actor,
            location: slot.into(),
        });
    }
}
/// Public city-state power from each Harbor building.
pub fn citystate_power(game: &Game, city: CityId) -> u32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if !has_suzerain_ability(game, c.owner, SuzerainAbility::Cardiff) {
        return 0;
    }
    let districts = c
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(|d| d.city == city);
    let buildings = if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        districts
            .flat_map(District::intact_buildings)
            .filter(|key| matches!(key.as_str(), "lighthouse" | "shipyard" | "seaport"))
            .count()
    } else {
        districts
            .filter(|d| d.kind == DistrictKind::Harbor)
            .flat_map(District::operating_buildings)
            .count()
    };
    buildings as u32 * 2
}
/// Flat faith produced by a player's diplomatic mission to a city-state.
pub fn amani_resource_access(
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
    luxury: bool,
) -> bool {
    game.players.get(actor).is_some_and(|p| {
        p.governors.iter().any(|g| {
            g.kind == GovernorKind::Amani
                && g.is_established(game.turn)
                && g.promotions.contains_id(if luxury {
                    Promotion::Affluence
                } else {
                    Promotion::ForeignInvestor
                })
                && g.city
                    .and_then(|id| game.cities.get(id))
                    .is_some_and(|c| c.owner == city_state)
        })
    })
}
/// Recurring resource access from city-state relationships for one owner.
pub(crate) fn citystate_resource_income(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    has_domestic_deposit: impl Fn(&str) -> bool,
) -> BTreeMap<Key, i32> {
    let mut additions = BTreeMap::new();
    if !game
        .players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    {
        return additions;
    }
    for (&cs, state) in &game.systems.diplomacy.city_states {
        if crate::systems::is_at_war(game, actor, cs) {
            continue;
        }
        let Some(city_state) = game
            .players
            .get(cs)
            .filter(|p| p.alive && p.kind == PlayerKind::CityState)
        else {
            continue;
        };
        let sovereign = suzerain(game, cs) == Some(actor);
        let investor = amani_resource_access(game, actor, cs, false);
        if !sovereign && !investor {
            continue;
        }
        let mut seen = std::collections::BTreeSet::new();
        for city in city_state
            .cities
            .iter()
            .filter_map(|id| game.cities.get(*id))
        {
            for &plot in &city.territory {
                let Some(_tile) = game.board.get(plot).filter(|tile| tile.owner == Some(cs)) else {
                    continue;
                };
                let Some(key) = crate::resources::connected_site_deposit(rules, game, plot) else {
                    continue;
                };
                if rules.resources[key].class == crate::rules::ResourceClass::Strategic
                    && crate::resources::resource_revealed(rules, game, actor, key)
                    && seen.insert(plot)
                {
                    *additions.entry(key.into()).or_default() +=
                        if sovereign && investor { 4 } else { 2 };
                }
            }
        }
        if sovereign
            && crate::congress::citystate_unique_allowed(game, state.category)
            && city_state_definition(state.identity.key())
                .is_some_and(|definition| definition.ability == SuzerainAbility::Hattusa)
        {
            for key in rules.resources.keys() {
                if !has_domestic_deposit(key)
                    && crate::resources::resource_revealed(rules, game, actor, key)
                {
                    *additions.entry(key.clone()).or_default() += 2;
                }
            }
        }
    }
    additions
}
pub fn citystate_building_completion_yields(game: &Game, city: CityId, cost: i32) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    Yields {
        culture: if has_suzerain_ability(game, c.owner, SuzerainAbility::Ayutthaya) {
            cost / 10
        } else {
            0
        },
        ..Yields::ZERO
    }
}
/// Ethiopia-update building tiers used by this combined stock profile.
pub fn envoy_city_yield_amount(rules: &Ruleset, game: &Game, city: CityId, cs: PlayerId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(state) = game.systems.diplomacy.city_states.get(&cs) else {
        return 0;
    };
    let envoys = effective_envoys(game, c.owner, cs);
    if envoys == 0 {
        return 0;
    }
    EnvoyCityYields::new(rules, game, city, c).amount(state.category, envoys)
}

const ENVOY_CATEGORY_COUNT: usize = CityStateCategory::Trade as usize + 1;
const ENVOY_TIER_COUNT: usize = 3;

#[derive(Default)]
struct EnvoyBuildingTiers {
    category: [Option<usize>; ENVOY_CATEGORY_COUNT],
    consulate: bool,
    chancery: bool,
}

impl EnvoyBuildingTiers {
    fn record_family(&mut self, key: &str) {
        use CityStateCategory::*;
        let (category, tier) = match key {
            "library" => (Scientific, 0),
            "university" => (Scientific, 1),
            "research_lab" => (Scientific, 2),
            "amphitheater" => (Cultural, 0),
            "art_museum" | "archaeological_museum" => (Cultural, 1),
            "broadcast_center" => (Cultural, 2),
            "shrine" => (Religious, 0),
            "temple" => (Religious, 1),
            "barracks" | "stable" => (Militaristic, 0),
            "armory" => (Militaristic, 1),
            "military_academy" => (Militaristic, 2),
            "workshop" => (Industrial, 0),
            "factory" => (Industrial, 1),
            "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant" => (Industrial, 2),
            "market" | "lighthouse" => (Trade, 0),
            "bank" | "shipyard" => (Trade, 1),
            "stock_exchange" | "seaport" => (Trade, 2),
            "consulate" => {
                self.consulate = true;
                return;
            }
            "chancery" => {
                self.chancery = true;
                return;
            }
            _ => return,
        };
        let lowest = self.category[category as usize].get_or_insert(tier);
        *lowest = (*lowest).min(tier);
    }
}

/// Operating building counts shared by all contributing City-States for one city.
#[derive(Default)]
pub(super) struct EnvoyCityYields {
    capital: bool,
    category_buildings: [[i32; ENVOY_TIER_COUNT]; ENVOY_CATEGORY_COUNT],
    consulates: i32,
    chanceries: i32,
}

impl EnvoyCityYields {
    pub(super) fn new(rules: &Ruleset, game: &Game, city_id: CityId, city: &City) -> Self {
        let mut yields = Self {
            capital: game
                .players
                .get(city.owner)
                .is_some_and(|p| p.capital == Some(city_id)),
            ..Self::default()
        };
        let buildings = city
            .districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .flat_map(|d| d.operating_buildings());
        for key in buildings {
            let mut tiers = civilization::infrastructure::fold_ancestors(
                rules,
                ContentKind::Building,
                key,
                EnvoyBuildingTiers::default(),
                EnvoyBuildingTiers::record_family,
            )
            .map_or_else(|_| EnvoyBuildingTiers::default(), |(_, tiers)| tiers);

            // Worship eligibility uses the installed building's exact key.
            if matches!(
                key.as_str(),
                "cathedral"
                    | "gurdwara"
                    | "meeting_house"
                    | "mosque"
                    | "pagoda"
                    | "stupa"
                    | "synagogue"
                    | "wat"
                    | "dar_e_mehr"
            ) {
                tiers.category[CityStateCategory::Religious as usize].get_or_insert(2);
            }
            for (counts, tier) in yields.category_buildings.iter_mut().zip(tiers.category) {
                if let Some(tier) = tier {
                    counts[tier] += 1;
                }
            }
            yields.consulates += i32::from(tiers.consulate);
            yields.chanceries += i32::from(tiers.chancery);
        }
        yields
    }

    pub(super) fn amount(&self, category: CityStateCategory, envoys: u32) -> i32 {
        let [first, second, third] = self.category_buildings[category as usize];
        let mut amount = i32::from(self.capital) + first;
        if envoys >= 3 {
            amount += (second + self.consulates) * 2;
        }
        if envoys >= 6 {
            amount += (third + self.chanceries) * 3;
        }
        amount
            * if category == CityStateCategory::Trade {
                200
            } else {
                100
            }
    }
}
/// The owner's current passive Envoy terms. Influence values are in hundredths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvoyInfluenceProgress {
    pub bank: i32,
    pub gain_per_round: i64,
    pub threshold: i32,
    pub envoys_per_award: u32,
}

pub(crate) fn banked_envoy_influence(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .diplomacy
        .envoy_influence
        .get(&actor)
        .copied()
        .unwrap_or(0)
}

pub(crate) fn envoy_influence_progress(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
) -> Option<EnvoyInfluenceProgress> {
    if !player.alive || player.kind != PlayerKind::Major {
        return None;
    }
    let policy = crate::ordinary_content::influence_bonus(rules, game, actor)?;
    let (base, standard_threshold, envoys_per_award) =
        match rules.governments.get(player.government.as_str())?.tier {
            0 => (1, 100, 1),
            1 => (3, 100, 1),
            2 => (5, 150, 2),
            3 => (7, 200, 3),
            4 => (9, 250, 4),
            _ => return None, // Invalid definitions reject at the snapshot boundary.
        };
    let buildings: i64 = player
        .cities
        .iter()
        .filter_map(|&id| game.cities.get(id))
        .flat_map(|c| &c.districts)
        .filter_map(|&id| game.districts.get(id))
        .map(|d| {
            2 * i64::from(d.building_operational("consulate"))
                + 3 * i64::from(d.building_operational("chancery"))
        })
        .sum();
    let base = if player.in_anarchy() { 0 } else { base };
    let rate = (base + buildings + i64::from(alliance_envoy_points(game, actor))) * 100
        + i64::from(policy);
    let percent = 100
        + i64::from(
            crate::government::abilities(rules, game, actor).map_or(0, |a| a.influence_percent),
        );
    let threshold = standard_threshold * i64::from(crate::environment::speed_percent(game));
    Some(EnvoyInfluenceProgress {
        bank: banked_envoy_influence(game, actor),
        gain_per_round: (rate.saturating_mul(percent) / 100).max(0),
        threshold: threshold.min(i64::from(i32::MAX)) as i32,
        envoys_per_award,
    })
}

pub fn advance_envoy_influence(rules: &Ruleset, game: &mut Game) {
    let updates: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, player)| {
            envoy_influence_progress(rules, game, id, player).map(|q| (id, q))
        })
        .collect();
    for (id, progress) in updates {
        let points = i64::from(progress.bank) + progress.gain_per_round;
        let threshold = i64::from(progress.threshold);
        game.systems
            .diplomacy
            .envoy_influence
            .insert(id, (points % threshold) as i32);
        let awards = points / threshold;
        if awards > 0 {
            let envoys = u32::try_from(awards)
                .unwrap_or(u32::MAX)
                .saturating_mul(progress.envoys_per_award);
            let player = game.players.get_mut(id).unwrap();
            player.unassigned_envoys = player.unassigned_envoys.saturating_add(envoys);
        }
    }
}
/// Install independent public-content definitions; placement restrictions are queried separately.
pub fn install_citystate_rules(rules: &mut Ruleset) {
    use crate::rules::{FlightTourismSource, ImprovementDef, Requirements, UnitClass, UnitDef};
    for (key, name, yields, housing, amenities) in [
        (
            "monastery",
            "Monastery",
            Yields {
                faith: 200,
                ..Yields::ZERO
            },
            1,
            0,
        ),
        (
            "batey",
            "Batey",
            Yields {
                culture: 100,
                ..Yields::ZERO
            },
            0,
            0,
        ),
        (
            "cahokia_mounds",
            "Cahokia Mounds",
            Yields {
                gold: 300,
                ..Yields::ZERO
            },
            1,
            0,
        ),
        (
            "alcazar",
            "Alcázar",
            Yields {
                culture: 200,
                ..Yields::ZERO
            },
            0,
            0,
        ),
        (
            "colossal_head",
            "Colossal Head",
            Yields {
                faith: 200,
                ..Yields::ZERO
            },
            0,
            0,
        ),
        (
            "mahavihara",
            "Mahavihara",
            Yields {
                science: 200,
                ..Yields::ZERO
            },
            1,
            0,
        ),
        ("nazca_line", "Nazca Line", Yields::ZERO, 0, 0),
        (
            "moai",
            "Moai",
            Yields {
                culture: 100,
                ..Yields::ZERO
            },
            0,
            0,
        ),
        (
            "trading_dome",
            "Trading Dome",
            Yields {
                gold: 200,
                ..Yields::ZERO
            },
            0,
            0,
        ),
        (
            "fishery",
            "Fishery",
            Yields {
                food: 100,
                ..Yields::ZERO
            },
            0,
            0,
        ),
        (
            "city_park",
            "City Park",
            Yields {
                culture: 100,
                ..Yields::ZERO
            },
            0,
            0,
        ),
    ] {
        rules
            .improvements
            .entry(key.into())
            .or_insert(ImprovementDef {
                automatic_fortification: key == "alcazar",
                flight_tourism_source: match key {
                    "alcazar" | "batey" | "moai" => Some(FlightTourismSource::Culture),
                    "colossal_head" => Some(FlightTourismSource::Faith),
                    _ => None,
                },
                tourism: 0,
                adjacency_effects: Vec::new(),
                forbidden_features: Vec::new(),
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: name.into(),
                yields,
                housing_hundredths: if key == "fishery" { 50 } else { housing * 100 },
                amenities,
                valid_terrains: if key == "fishery" {
                    vec![Terrain::Coast]
                } else {
                    vec![
                        Terrain::Grassland,
                        Terrain::Plains,
                        Terrain::Desert,
                        Terrain::Tundra,
                        Terrain::Snow,
                    ]
                },
                ..ImprovementDef::default()
            });
    }
    for (key, name) in [("cinnamon", "Cinnamon"), ("cloves", "Cloves")] {
        rules
            .resources
            .entry(key.into())
            .or_insert(crate::rules::ResourceDef {
                name: name.into(),
                class: crate::rules::ResourceClass::Luxury,
                acquisition: crate::rules::ResourceAcquisition::Granted,
                amenity_cities: 6,
                ..crate::rules::ResourceDef::default()
            });
    }
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    rules.units.entry("nihang".into()).or_insert(UnitDef {
        can_fortify: true,
        can_alert: true,
        worker: Default::default(),
        attack_modes: vec![crate::rules::AttackMode::Melee],
        name: "Nihang".into(),
        class: UnitClass::Melee,
        cost: if stock { 10000 } else { 20000 },
        gold_cost: 0,
        // This reference price is also inherited by authored rules cloned from stock.
        faith_cost: 20000,
        acquisition: crate::rules::UnitAcquisition::PurchaseOnly,
        maintenance: 200,
        movement: 2,
        sight: 2,
        melee: 25,
        requirements: Requirements::default(),
        ..UnitDef::default()
    });
}
pub fn citystate_unit_available(game: &Game, actor: PlayerId, kind: &str) -> bool {
    kind == "nihang" && has_suzerain_ability(game, actor, SuzerainAbility::Lahore)
}
pub fn on_citystate_building_completed(game: &mut Game, actor: PlayerId, key: &str) {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID
        && matches!(key, "barracks" | "armory" | "military_academy")
    {
        game.systems
            .diplomacy
            .nihang_training
            .entry(actor)
            .or_default()
            .insert(key.into());
    }
}
pub fn nihang_strength(game: &Game, actor: PlayerId) -> i32 {
    live_unit_melee(game, "nihang", actor, 25)
}

fn authored_nihang_strength(game: &Game, actor: PlayerId) -> i32 {
    25 + 15
        * game
            .systems
            .diplomacy
            .nihang_training
            .get(&actor)
            .map_or(0, |s| s.len().min(3)) as i32
}
/// Combat Strength from currently owned, intact military training buildings.
pub(crate) fn stock_nihang_training_bonus(game: &Game, owner: PlayerId) -> i32 {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return 0;
    }
    let buildings = game
        .players
        .get(owner)
        .into_iter()
        .flat_map(|player| player.cities.iter().copied())
        .filter_map(|id| {
            let city = game.cities.get(id).filter(|city| city.owner == owner)?;
            Some((id, city))
        })
        .flat_map(|(id, city)| {
            city.districts
                .iter()
                .filter_map(|&district| game.districts.get(district))
                .filter(move |district| district.city == id)
        })
        .flat_map(District::intact_buildings);
    let mut tiers = [false; 3];
    for key in buildings {
        let tier = match key.as_str() {
            "barracks" | "basilikoi_paides" => 0,
            "armory" => 1,
            "military_academy" => 2,
            _ => continue,
        };
        tiers[tier] = true;
        if tiers == [true; 3] {
            break;
        }
    }
    15 * tiers.into_iter().filter(|&granted| granted).count() as i32
}

pub(crate) fn live_unit_melee(game: &Game, kind: &str, owner: PlayerId, base: i32) -> i32 {
    if kind != "nihang" {
        return base;
    }
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        base.saturating_add(stock_nihang_training_bonus(game, owner))
    } else {
        authored_nihang_strength(game, owner)
    }
}

pub fn citystate_loyalty(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if has_suzerain_ability(game, c.owner, SuzerainAbility::Preslav) {
        c.districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .filter(|d| !d.pillaged && d.kind == DistrictKind::Encampment)
            .map(|d| d.operating_buildings().count() as i32 * 2)
            .sum()
    } else {
        0
    }
}
pub fn citystate_adjacency_percent(game: &Game, city: CityId, kind: DistrictKind) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if kind != DistrictKind::TheaterSquare
        || !has_suzerain_ability(game, c.owner, SuzerainAbility::Vilnius)
    {
        return 0;
    }
    game.systems
        .diplomacy
        .alliances
        .values()
        .filter(|a| a.until > game.turn && (a.a == c.owner || a.b == c.owner))
        .map(|a| a.level_at(game) as i32 * 50)
        .max()
        .unwrap_or(0)
}
pub fn citystate_defensive_strength(game: &Game, actor: PlayerId) -> i32 {
    if game
        .players
        .get(actor)
        .is_none_or(|p| p.kind != PlayerKind::CityState)
    {
        return 0;
    }
    suzerain(game, actor).map_or(0, |s| {
        effective_envoys(game, s, actor).min(i32::MAX as u32) as i32
    })
}
/// Extra yields beyond the installed improvement's base yields.
pub fn special_improvement_yields(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
) -> Yields {
    let (Some(c), Some(tile)) = (game.cities.get(city), game.board.get(plot)) else {
        return Yields::ZERO;
    };
    let Some(p) = game.players.get(c.owner) else {
        return Yields::ZERO;
    };
    let mut neighbor_ids = [PlotId(0); 6];
    let adjacent = game
        .board
        .geometry()
        .neighbors_into(plot, &mut neighbor_ids);
    let neighbors = || adjacent.iter().filter_map(|&id| game.board.get(id));
    let mut y = Yields::ZERO;
    // Nazca Lines cannot be worked, but affect their neighbors regardless of ownership.
    let lines = neighbors()
        .filter(|p| {
            p.improvement
                .as_ref()
                .is_some_and(|i| !i.pillaged && i.kind == "nazca_line")
        })
        .count() as i32;
    if lines > 0 {
        y.faith += lines * 100;
        if tile.resource.is_some() {
            y.faith += lines * 100;
        }
        if tile.terrain == Terrain::Desert && p.civics.contains("civil_service") {
            y.food += lines * 100;
        }
        if !tile.hills && p.technologies.contains("mass_production") {
            y.production += lines * 100;
        }
    }
    let Some(i) = tile.improvement.as_ref().filter(|i| !i.pillaged) else {
        return y;
    };
    let district_count = || neighbors().filter(|p| p.district.is_some()).count() as i32;
    match i.kind.as_str() {
        "monastery" => {
            y.faith += district_count() / 2 * 100;
        }
        "fishery" => {
            y.food += neighbors()
                .filter(|p| p.terrain == Terrain::Coast && p.resource.is_some())
                .count() as i32
                * 100;
            if governor_has(game, city, GovernorKind::Liang, None) {
                y.production += 100;
            }
        }
        "city_park" => {
            if governor_has(game, city, GovernorKind::Liang, None) {
                y.culture += 200;
            }
        }
        "mahavihara" => {
            for n in neighbors() {
                if let Some(d) = n.district.and_then(|id| game.districts.get(id)) {
                    if matches!(
                        d.kind,
                        DistrictKind::Campus | DistrictKind::Observatory | DistrictKind::Seowon
                    ) {
                        y.science += if p.technologies.contains("scientific_theory") {
                            200
                        } else {
                            100
                        };
                    }
                    if matches!(d.kind, DistrictKind::HolySite | DistrictKind::Lavra) {
                        y.faith += 100;
                    }
                }
            }
        }
        "cahokia_mounds" => {
            if p.technologies.contains("replaceable_parts") {
                y.food += district_count() * 100;
            } else if p.civics.contains("feudalism") {
                y.food += district_count() / 2 * 100;
            }
        }
        "batey" => {
            let count = neighbors()
                .filter(|n| {
                    n.resource
                        .as_deref()
                        .and_then(|k| rules.resources.get(k))
                        .is_some_and(|r| r.class == crate::rules::ResourceClass::Bonus)
                        || n.district
                            .and_then(|id| game.districts.get(id))
                            .is_some_and(|d| d.kind == DistrictKind::EntertainmentComplex)
                })
                .count() as i32;
            y.culture += count
                * if p.civics.contains("exploration") {
                    200
                } else {
                    100
                };
        }
        "colossal_head" => {
            let count = neighbors()
                .filter(|n| matches!(n.feature, Some(Feature::Woods | Feature::Rainforest)))
                .count() as i32;
            y.faith += if p.civics.contains("humanism") {
                count * 100
            } else {
                count / 2 * 100
            };
        }
        "alcazar" => {
            y.science += i32::from(crate::geography::appeal(rules, game, plot).max(0)) * 50;
        }
        "trading_dome" => {
            y.gold += neighbors()
                .filter(|n| {
                    n.resource
                        .as_deref()
                        .and_then(|k| rules.resources.get(k))
                        .is_some_and(|r| r.class == crate::rules::ResourceClass::Luxury)
                })
                .count() as i32
                * 100;
        }
        "moai" => {
            let mut count = 0;
            let mut coastal = false;
            for neighbor in neighbors() {
                if neighbor
                    .improvement
                    .as_ref()
                    .is_some_and(|i| !i.pillaged && i.kind == "moai")
                {
                    count += 1;
                }
                coastal |= neighbor.terrain == Terrain::Coast;
            }
            y.culture += if p.civics.contains("medieval_faires") {
                count * 100
            } else {
                count / 2 * 100
            };
            if coastal {
                y.culture += 100;
            }
            if game
                .systems
                .environment
                .hazards
                .get(&plot)
                .is_some_and(|h| h.volcanic_soil)
                || adjacent.iter().any(|id| {
                    game.systems
                        .environment
                        .hazards
                        .get(id)
                        .is_some_and(|h| h.volcanic_soil)
                })
            {
                y.culture += 200;
            }
        }
        _ => {}
    }
    y
}
pub fn validate_special_improvement(
    game: &Game,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
    kind: &str,
) -> Result<(), String> {
    let tile = game.board.get(plot).ok_or("unknown improvement plot")?;
    let special = matches!(
        kind,
        "monastery"
            | "batey"
            | "cahokia_mounds"
            | "alcazar"
            | "colossal_head"
            | "mahavihara"
            | "nazca_line"
            | "moai"
            | "trading_dome"
            | "fishery"
            | "city_park"
    );
    if !special {
        return Ok(());
    }
    if !citystate_improvement_unlocked(game, actor, kind) && !allows_improvement(game, city, kind) {
        return Err("improvement requires its suzerain ability or governor promotion".into());
    }
    if matches!(
        kind,
        "batey" | "mahavihara" | "cahokia_mounds" | "nazca_line"
    ) && tile.hills
    {
        return Err("improvement requires flat terrain".into());
    }
    if kind == "moai" {
        if !matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
            && !game
                .systems
                .environment
                .hazards
                .get(&plot)
                .is_some_and(|h| h.volcanic_soil)
        {
            return Err("Moai requires plains, grassland or volcanic soil".into());
        }
        if game.board.neighbors(plot).iter().any(|&id| {
            game.board
                .get(id)
                .is_some_and(|p| matches!(p.feature, Some(Feature::Woods | Feature::Rainforest)))
        }) {
            return Err("Moai cannot be adjacent to woods or rainforest".into());
        }
    }
    if kind == "nazca_line" && tile.terrain != Terrain::Desert {
        return Err("Nazca Line requires desert".into());
    }
    if kind == "fishery" && tile.terrain != Terrain::Coast {
        return Err("Fishery requires coast".into());
    }
    if kind == "cahokia_mounds" && tile.terrain == Terrain::Snow {
        return Err("Cahokia Mounds cannot be built on snow".into());
    }
    if kind != "fishery"
        && matches!(
            tile.feature,
            Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
        )
    {
        return Err("clear feature before this improvement".into());
    }
    if kind != "cahokia_mounds" && tile.feature == Some(Feature::Floodplains) {
        return Err("this improvement cannot occupy floodplains".into());
    }
    if matches!(
        kind,
        "monastery"
            | "batey"
            | "cahokia_mounds"
            | "alcazar"
            | "mahavihara"
            | "city_park"
            | "trading_dome"
    ) && game.board.neighbors(plot).iter().any(|&id| {
        game.board
            .get(id)
            .and_then(|p| p.improvement.as_ref())
            .is_some_and(|i| i.kind == kind)
    }) {
        return Err("this improvement cannot be adjacent to another of its kind".into());
    }
    Ok(())
}
fn special_improvement_housing_plots(
    game: &Game,
    city: CityId,
) -> impl Iterator<Item = (PlotId, &str)> {
    game.cities
        .get(city)
        .and_then(|city| Some((city, game.players.get(city.owner)?)))
        .into_iter()
        .flat_map(move |(city, player)| {
            city.territory.iter().filter_map(move |&id| {
                let improvement = game.board.get(id)?.improvement.as_ref()?;
                (!improvement.pillaged
                    && match improvement.kind.as_str() {
                        "cahokia_mounds" => player.civics.contains("cultural_heritage"),
                        "monastery" => player.civics.contains("colonialism"),
                        _ => false,
                    })
                .then_some((id, improvement.kind.as_str()))
            })
        })
}

pub fn special_improvement_housing(game: &Game, city: CityId) -> i32 {
    special_improvement_housing_plots(game, city).count() as i32
}
pub fn special_improvement_amenities(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let mounds = c
        .territory
        .iter()
        .filter(|&&id| {
            game.board
                .get(id)
                .and_then(|p| p.improvement.as_ref())
                .is_some_and(|i| !i.pillaged && i.kind == "cahokia_mounds")
        })
        .count();
    let cap = if game
        .players
        .get(c.owner)
        .is_some_and(|p| p.civics.contains("natural_history"))
    {
        2
    } else {
        1
    };
    let parks = c
        .territory
        .iter()
        .filter(|&&id| {
            game.board
                .get(id)
                .and_then(|p| p.improvement.as_ref())
                .is_some_and(|i| !i.pillaged && i.kind == "city_park")
                && game
                    .board
                    .neighbors(id)
                    .iter()
                    .any(|&n| game.board.get(n).is_some_and(crate::query::is_water))
        })
        .count();
    mounds.min(cap) as i32 + parks as i32
}
/// Consumes semantic transition events once. No read-only query consumes RNG.
pub fn on_citystate_event(
    rules: &Ruleset,
    game: &mut Game,
    event: &crate::engine::GameEvent,
) -> Vec<String> {
    use crate::engine::GameEvent;
    let mut trace = Vec::new();
    complete_event_quests(rules, game, event, &mut trace);
    match event {
        GameEvent::CityCaptured { previous_owner, .. }
            if game
                .players
                .get(*previous_owner)
                .is_some_and(|p| p.kind == PlayerKind::CityState && p.cities.is_empty()) =>
        {
            clear_received_envoys(game, *previous_owner, None);
        }
        GameEvent::CityLiberated { actor, city } => {
            if let Some(cs) = game.cities.get(*city).map(|c| c.owner).filter(|&id| {
                game.players
                    .get(id)
                    .is_some_and(|p| p.kind == PlayerKind::CityState)
            }) {
                award_city_state_liberation(rules, game, *actor, *city, cs, &mut trace);
                align_city_state_wars(game);
                super::border_expulsion::relocate(
                    rules,
                    game,
                    super::border_expulsion::AccessLoss::CityStateLiberation {
                        city: *city,
                        liberator: *actor,
                    },
                    &mut trace,
                );
            }
        }

        GameEvent::ImprovementBuilt { actor, kind, .. } if kind == "mahavihara" => {
            if game
                .systems
                .diplomacy
                .nalanda_technology_granted
                .insert(*actor)
            {
                let choices: Vec<_> = rules
                    .technologies
                    .keys()
                    .filter(|k| {
                        game.players
                            .get(*actor)
                            .is_some_and(|p| !p.technologies.contains(*k))
                    })
                    .cloned()
                    .collect();
                if let Some(i) = game.rng.gameplay.below(choices.len() as u32) {
                    crate::engine::grant_research(rules, game, *actor, &choices[i as usize], false)
                        .expect("eligible Nalanda technology");
                }
            }
        }
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::Building(key),
            ..
        } => {
            on_citystate_building_completed(game, *actor, key);
            let cost = rules.buildings.get(key.as_str()).map_or(0, |d| d.cost);
            let bonus = citystate_building_completion_yields(game, *city, cost);
            let faith = building_completion_faith(game, *city, cost);
            if let Some(p) = game.players.get_mut(*actor) {
                p.add_generated_faith(&rules.id, faith);
                crate::research::credit_yields(rules, game, *actor, 0, bonus.culture);
            }
        }
        GameEvent::UnitKilled {
            actor,
            victim_kind,
            victim_strength,
            victim_owner,
            attacker,
            killer,
            ..
        } if has_suzerain_ability(game, *actor, SuzerainAbility::Wolin) => {
            if game
                .players
                .get(*victim_owner)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
                && let Some(attacker) = killer
                    .as_ref()
                    .map(|k| k.kind.as_str())
                    .or_else(|| {
                        attacker
                            .and_then(|id| game.units.get(id))
                            .map(|u| u.kind.as_str())
                    })
                    .and_then(|kind| rules.units.get(kind))
                && let Some(d) = rules.units.get(victim_kind)
                && !matches!(
                    d.class,
                    crate::rules::UnitClass::Civilian
                        | crate::rules::UnitClass::Religious
                        | crate::rules::UnitClass::Support
                )
            {
                let class = if attacker.domain == crate::rules::Domain::Sea {
                    crate::culture::Class::Admiral
                } else {
                    crate::culture::Class::General
                };
                crate::culture::earn_person_points(
                    rules,
                    game,
                    *actor,
                    class,
                    victim_strength.max(&0) * 25,
                );
            }
        }
        GameEvent::ReligionConverted {
            actor: Some(actor),
            city,
            source,
            ..
        } if source.qualifies_for_fez(rules) => {
            // First attributable conversion is history even before suzerainty or
            // during anarchy. A later reconversion cannot manufacture a reward.
            let first = game.systems.diplomacy.fez_converted.insert((*actor, *city));
            if first && has_suzerain_ability(game, *actor, SuzerainAbility::Fez) {
                let reward = Yields {
                    science: game.cities.get(*city).map_or(0, |c| {
                        c.population.min(i32::MAX as u32 / 2000) as i32 * 2000
                    }),
                    ..Yields::ZERO
                }
                .scale_percent(crate::environment::speed_percent(game) as i32);
                crate::research::credit_yields(rules, game, *actor, reward.science, 0);
            }
        }
        _ => {}
    }
    trace
}
/// Additional trade yield from actual destination luxuries and origin trading domes.
pub fn citystate_route_resource_yields(
    rules: &Ruleset,
    game: &Game,
    origin: CityId,
    destination: CityId,
) -> Yields {
    let (Some(o), Some(d)) = (game.cities.get(origin), game.cities.get(destination)) else {
        return Yields::ZERO;
    };
    if o.owner == d.owner {
        return Yields::ZERO;
    }
    let mut y = Yields::ZERO;
    if has_suzerain_ability(game, o.owner, SuzerainAbility::Venice) {
        let luxuries = d
            .territory
            .iter()
            .filter(|&&id| {
                game.board
                    .distance(d.plot, id)
                    .is_some_and(|distance| distance <= 3)
            })
            .filter_map(|&id| {
                game.board
                    .get(id)
                    .filter(|plot| plot.owner == Some(d.owner))
            })
            .filter_map(|plot| crate::query::revealed_tile_resource(rules, game, d.owner, plot))
            .filter(|key| rules.resources[*key].class == crate::rules::ResourceClass::Luxury)
            .count();
        y.gold += luxuries as i32 * 100;
    }
    y.gold += o
        .territory
        .iter()
        .filter(|&&id| {
            game.board
                .get(id)
                .and_then(|p| p.improvement.as_ref())
                .is_some_and(|i| !i.pillaged && i.kind == "trading_dome")
        })
        .count() as i32
        * 100;
    y
}
/// Distinct resources supplied by diplomacy; the shared allocator assigns cities.
pub fn amenity_resource_keys(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> std::collections::BTreeSet<String> {
    let mut resources = bonus_amenity_resource_keys(rules, game, actor);
    resources.extend(city_state_luxury_imports(rules, game, actor).into_keys());
    if has_suzerain_ability(game, actor, SuzerainAbility::Zanzibar) {
        resources.extend(["cinnamon".into(), "cloves".into()]);
    }
    resources
}

pub(crate) fn city_state_luxury_imports(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<Key, i32> {
    let mut resources = BTreeMap::<Key, i32>::new();
    for &cs in game.systems.diplomacy.city_states.keys() {
        let sources = luxury_access_count(game, actor, cs, suzerain(game, cs));
        if sources == 0 {
            continue;
        }
        for (key, amount) in crate::resources::domestic_luxuries(rules, game, cs) {
            let copies = resources.entry(key).or_default();
            *copies = copies.saturating_add(amount.saturating_mul(i32::from(sources)));
        }
    }
    resources
}

pub(crate) fn bonus_amenity_resource_keys(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeSet<Key> {
    let Some(p) = game.players.get(actor) else {
        return std::collections::BTreeSet::new();
    };
    let mut resources = std::collections::BTreeSet::new();
    if has_suzerain_ability(game, actor, SuzerainAbility::BuenosAires) {
        for (key, &amount) in p.resources.iter() {
            if amount > 0
                && rules
                    .resources
                    .get(key)
                    .is_some_and(|r| r.class == crate::rules::ResourceClass::Bonus)
            {
                resources.insert(key.clone());
            }
        }
        for &id in &p.cities {
            if let Some(c) = game.cities.get(id) {
                for &plot in &c.territory {
                    if let Some(tile) = game.board.get(plot)
                        && crate::resources::connected_deposit(rules, game, plot).is_some()
                        && tile.owner == Some(actor)
                        && let Some(key) = tile.resource.as_deref()
                        && rules
                            .resources
                            .get(key)
                            .is_some_and(|r| r.class == crate::rules::ResourceClass::Bonus)
                    {
                        resources.insert(key.to_owned());
                    }
                }
            }
        }
    }
    resources
}

fn luxury_access_count(
    game: &Game,
    actor: PlayerId,
    city_state: PlayerId,
    suzerain: Option<PlayerId>,
) -> u8 {
    if is_at_war(game, actor, city_state) {
        return 0;
    }
    u8::from(suzerain == Some(actor))
        + u8::from(amani_resource_access(game, actor, city_state, true))
}

pub(crate) fn city_state_luxury_access(
    game: &Game,
    city_state: PlayerId,
) -> BTreeMap<PlayerId, u8> {
    if !is_living_city_state(game, city_state) {
        return BTreeMap::new();
    }
    let suzerain = suzerain(game, city_state);
    game.players
        .iter()
        .filter_map(|(owner, player)| {
            let count = luxury_access_count(game, owner, city_state, suzerain);
            (player.alive && player.kind == PlayerKind::Major && count > 0)
                .then_some((owner, count))
        })
        .collect()
}

pub(crate) fn special_luxury_access_owners(
    game: &Game,
    city_state: PlayerId,
) -> BTreeSet<PlayerId> {
    let Some(state) = game.systems.diplomacy.city_states.get(&city_state) else {
        return BTreeSet::new();
    };
    if !is_living_city_state(game, city_state)
        || !crate::congress::citystate_unique_allowed(game, state.category)
        || !city_state_definition(state.identity.key()).is_some_and(|definition| {
            matches!(
                definition.ability,
                SuzerainAbility::Zanzibar | SuzerainAbility::BuenosAires
            )
        })
    {
        return BTreeSet::new();
    }
    let suzerain = suzerain(game, city_state);
    game.players
        .iter()
        .filter_map(|(owner, player)| {
            (player.alive
                && player.kind == PlayerKind::Major
                && !is_at_war(game, owner, city_state)
                && (suzerain == Some(owner) || alliance_shared_suzerain(game, owner, city_state)))
            .then_some(owner)
        })
        .collect()
}

/// Remove only the copied objective that caused this resolution, before callbacks.
fn remove_matching_quest(game: &mut Game, cs: PlayerId, actor: PlayerId, quest: &Quest) -> bool {
    let Some(state) = game.systems.diplomacy.city_states.get_mut(&cs) else {
        return false;
    };
    if state.quests.get(&actor) != Some(quest) {
        return false;
    }
    state.quests.remove(&actor);
    true
}
/// Canonical city loss calls this before any downstream callbacks can reward quests.
pub(crate) fn on_citystate_city_lost(game: &mut Game, owner: PlayerId) {
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::CityState && p.cities.is_empty())
    {
        discard_citystate_quests(game, owner);
    }
}

fn award_city_state_liberation(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    city_state: PlayerId,
    trace: &mut Vec<String>,
) {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if stock && !is_stock_original_city_state_capital(game, city, city_state) {
        return;
    }
    let envoys = match game.world.era {
        Era::Ancient if stock => 2,
        Era::Ancient | Era::Classical | Era::Medieval => 3,
        Era::Renaissance | Era::Industrial => 6,
        _ => 9,
    };
    let award = EnvoyAward::Liberation(envoys);
    if !stock {
        trace.extend(place_envoys(rules, game, actor, city_state, award));
        return;
    }
    let placement = game
        .players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .map(|p| prepare_envoy_placement(rules, game, actor, p, city_state, award));
    clear_received_envoys(game, city_state, placement.as_ref().map(|p| p.actor));
    if let Some(placement) = placement {
        trace.extend(apply_envoy_placement(rules, game, placement));
        peace_after_liberation(game, actor, city_state);
    }
}

pub(crate) fn clear_defeated_stock_city_state(game: &mut Game, owner: PlayerId) {
    discard_citystate_quests(game, owner);
    clear_received_envoys(game, owner, None);
    let state = &mut game.systems.diplomacy;
    for opponent in game.players.ids().filter(|&id| id != owner) {
        let key = Diplomacy::key(owner, opponent);
        state.wars.remove(&key);
        state.aligned_wars.remove(&key);
    }
}

fn is_stock_original_city_state_capital(game: &Game, city: CityId, city_state: PlayerId) -> bool {
    is_living_city_state(game, city_state)
        && crate::capital::domination_city(game, city_state) == Some(city)
        && game
            .cities
            .get(city)
            .is_some_and(|state| state.owner == city_state && state.founder == city_state)
}

fn clear_received_envoys(game: &mut Game, owner: PlayerId, except: Option<PlayerId>) {
    for (actor, player) in game
        .players
        .iter_mut()
        .filter(|(id, _)| Some(*id) != except)
    {
        clear_city_state_envoys(&mut game.systems.diplomacy, actor, player, owner);
    }
}

pub(crate) fn discard_citystate_quests(game: &mut Game, owner: PlayerId) {
    if let Some(state) = game.systems.diplomacy.city_states.get_mut(&owner) {
        state.quests.clear();
    }
}

pub(crate) fn discard_quests_for_defeated_major(game: &mut Game, major: PlayerId) {
    for state in game.systems.diplomacy.city_states.values_mut() {
        state.quests.remove(&major);
    }
}

fn stock_quest_kind(game: &Game, quest: &Quest) -> Option<StockQuestKind> {
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        quest.stock_kind()
    } else {
        None
    }
}

pub(super) fn complete_quest(
    rules: &Ruleset,
    game: &mut Game,
    cs: PlayerId,
    actor: PlayerId,
    quest: &Quest,
) -> bool {
    let stock_kind = stock_quest_kind(game, quest);
    let peaceful = !crate::systems::is_at_war(game, actor, cs);
    let living_major = quest_major_recipient(game, actor).is_some();
    // A matching stock quest completes even when influence rules prevent its Envoy award.
    let award_envoy = if stock_kind.is_some() {
        peaceful && living_major && is_living_city_state(game, cs) && contact(game, actor, cs)
    } else {
        if !peaceful
            || !living_major
            || quest_issuer(game, cs).is_none()
            || game
                .systems
                .diplomacy
                .quest_war_suspended
                .contains(&(cs, actor))
        {
            return false;
        }
        true
    };
    if !remove_matching_quest(game, cs, actor, quest) {
        return false;
    }
    let diplomacy = &mut game.systems.diplomacy;
    diplomacy
        .quest_completed_era
        .insert((cs, actor, game.world.era));
    if let Some(kind) = stock_kind {
        diplomacy
            .last_completed_stock_quest
            .entry(cs)
            .or_default()
            .insert(actor, kind);
    }
    if award_envoy {
        place_envoys(rules, game, actor, cs, EnvoyAward::Quest);
    }
    true
}

pub(super) fn fail_quest(game: &mut Game, cs: PlayerId, actor: PlayerId, quest: &Quest) -> bool {
    if stock_quest_kind(game, quest).is_none()
        && (quest_issuer(game, cs).is_none() || quest_major_recipient(game, actor).is_none())
    {
        return false;
    }
    if !remove_matching_quest(game, cs, actor, quest) {
        return false;
    }
    game.systems
        .diplomacy
        .quest_failed_era
        .insert((cs, actor, game.world.era));
    true
}
pub(super) fn boost_quest_impossible(game: &Game, actor: PlayerId, quest: &Quest) -> bool {
    game.players.get(actor).is_some_and(|p| match quest {
        Quest::BoostTechnology(key) => {
            p.technologies.contains(key) && !p.boosted_techs.contains(key)
        }
        Quest::BoostCivic(key) => p.civics.contains(key) && !p.boosted_civics.contains(key),
        _ => false,
    })
}
/// Central boost producer calls this after marking the boost, before instant research.
pub(crate) fn on_quest_research_boosted(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    civic: bool,
) {
    let quest = if civic {
        Quest::BoostCivic(key.into())
    } else {
        Quest::BoostTechnology(key.into())
    };
    let issuers: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter(|(_, s)| s.quests.get(&actor) == Some(&quest))
        .map(|(&cs, _)| cs)
        .collect();
    for cs in issuers {
        complete_quest(rules, game, cs, actor, &quest);
    }
}
/// Called only on the actual false-to-true war transition, including aligned wars.
pub(super) fn suspend_war_quests(game: &mut Game, a: PlayerId, b: PlayerId) {
    let pair = match (
        game.players.get(a).map(|p| p.kind),
        game.players.get(b).map(|p| p.kind),
    ) {
        (Some(PlayerKind::CityState), Some(PlayerKind::Major)) => (a, b),
        (Some(PlayerKind::Major), Some(PlayerKind::CityState)) => (b, a),
        _ => return,
    };
    game.systems.diplomacy.quest_war_suspended.insert(pair);
    let quest = game
        .systems
        .diplomacy
        .city_states
        .get(&pair.0)
        .and_then(|s| s.quests.get(&pair.1))
        .cloned();
    if let Some(quest) = quest {
        fail_quest(game, pair.0, pair.1, &quest);
    }
}
/// Peace alone does not renew requests; personal eras never call this hook.
pub(crate) fn on_quest_world_era_changed(rules: &Ruleset, game: &mut Game) {
    let retained = game
        .systems
        .diplomacy
        .quest_war_suspended
        .iter()
        .copied()
        .filter(|&(cs, actor)| crate::systems::is_at_war(game, cs, actor))
        .collect();
    game.systems.diplomacy.quest_war_suspended = retained;
    if rules.id == crate::content::STOCK_RULESET_ID {
        stock_quests::retry_at_world_era(rules, game);
    }
}
pub fn on_great_person_recruited(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: crate::culture::Class,
) {
    settle_great_person_recruitment_quests(rules, game, actor, class, None);
}

pub(crate) fn settle_great_person_recruitment_quests(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: crate::culture::Class,
    stock_closed_classes: Option<&[crate::culture::Class]>,
) {
    let quests: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter(|(_, s)| s.quests.get(&actor) == Some(&Quest::RecruitGreatPerson(class)))
        .map(|(&cs, _)| cs)
        .collect();
    for cs in quests {
        complete_quest(rules, game, cs, actor, &Quest::RecruitGreatPerson(class));
    }
    if rules.id == crate::content::STOCK_RULESET_ID {
        fail_unavailable_great_person_quests(rules, game, stock_closed_classes);
    }
}
pub(crate) fn reconcile_great_person_quests(rules: &Ruleset, game: &mut Game) {
    if rules.id != crate::content::STOCK_RULESET_ID {
        fail_unavailable_great_person_quests(rules, game, None);
    }
}

fn fail_unavailable_great_person_quests(
    rules: &Ruleset,
    game: &mut Game,
    stock_closed_classes: Option<&[crate::culture::Class]>,
) {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let mut open_races = BTreeMap::new();
    let mut failed = Vec::new();
    for (&cs, state) in &game.systems.diplomacy.city_states {
        for (&recipient, quest) in &state.quests {
            let Quest::RecruitGreatPerson(class) = *quest else {
                continue;
            };
            let open = *open_races.entry(class).or_insert_with(|| {
                stock_closed_classes.map_or_else(
                    || crate::culture::race_is_open(game, class),
                    |closed| !closed.contains(&class),
                )
            });
            if (open
                && (stock
                    || crate::culture::eligible_to_earn_person(rules, game, recipient, class)))
                || (stock_closed_classes.is_none()
                    && game.flow.pending_events.iter().any(|event| {
                        matches!(event, crate::engine::GameEvent::GreatPersonRecruited {
                        actor, class: recruited, ..
                    } if *actor == recipient && *recruited == class)
                    }))
            {
                continue;
            }
            failed.push((cs, recipient, class));
        }
    }
    for (cs, recipient, class) in failed {
        fail_quest(game, cs, recipient, &Quest::RecruitGreatPerson(class));
    }
}
/// Resolve explicit target removals immediately, preserving the clearing actor.
/// Stock radius-based quests resolve when OutpostCleared reaches its listener.
pub(crate) fn invalidate_outpost_quests(game: &mut Game, plot: PlotId, clearer: Option<PlayerId>) {
    reconcile_outpost_quests(game, plot, clearer, false);
}

fn reconcile_outpost_quests(
    game: &mut Game,
    plot: PlotId,
    clearer: Option<PlayerId>,
    after_unit_cleared: bool,
) {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    let failed: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .flat_map(|(&cs, state)| {
            let game = &*game;
            state.quests.iter().filter_map(move |(&recipient, quest)| {
                let invalid = match quest {
                    Quest::DestroyBarbarianOutpost(target) => {
                        *target == plot && Some(recipient) != clearer
                    }
                    Quest::ClearBarbarianOutpost => {
                        (!stock || after_unit_cleared)
                            && Some(recipient) != clearer
                            && !stock_quests::has_nearby_outpost(game, cs)
                    }
                    _ => false,
                };
                invalid.then(|| (cs, recipient, quest.clone()))
            })
        })
        .collect();
    for (cs, recipient, quest) in failed {
        fail_quest(game, cs, recipient, &quest);
    }
}
pub(super) fn eligible_train_unit_quest(
    rules: &Ruleset,
    game: &Game,
    recipient: PlayerId,
    kind: &str,
) -> bool {
    let Some(player) = game.players.get(recipient) else {
        return false;
    };
    let Some(unit) = rules.units.get(kind) else {
        return false;
    };
    train_unit_quest_eligible(&civilization::ContentAccess::new(rules, player), kind, unit)
}

fn train_unit_quest_eligible(
    content: &civilization::ContentAccess<'_>,
    kind: &str,
    unit: &crate::rules::UnitDef,
) -> bool {
    let (rules, player) = (content.rules, content.player);
    let technology_era = unit
        .requirements
        .technology
        .as_ref()
        .and_then(|key| rules.technologies.get(key))
        .map(|research| research.era);
    let civic_era = unit
        .requirements
        .civic
        .as_ref()
        .and_then(|key| rules.civics.get(key))
        .map(|research| research.era);
    (unit.melee > 0 || unit.ranged > 0 || unit.bombard > 0)
        && unit.acquisition == crate::rules::UnitAcquisition::Trainable
        && technology_era.max(civic_era) == Some(player.era)
        && content.available(ContentKind::Unit, kind)
        && !train_unit_upgrade_available(content, unit)
}

fn train_unit_upgrade_available(
    content: &civilization::ContentAccess<'_>,
    unit: &crate::rules::UnitDef,
) -> bool {
    unit.upgrades_to.as_deref().is_some_and(|upgrade| {
        crate::unit_economy::availability_with_content(content, upgrade)
            .is_some_and(|available| available.owned_identity && available.unlocked)
    })
}

/// Research rechecks the direct upgrade for the recipient who completed it.
fn reconcile_train_unit_quests(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let content = civilization::ContentAccess::new(rules, player);
    let failed: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter_map(|(&cs, state)| {
            let quest @ Quest::TrainUnit(kind) = state.quests.get(&actor)? else {
                return None;
            };
            let unit = rules.units.get(kind)?;
            train_unit_upgrade_available(&content, unit).then(|| (cs, quest.clone()))
        })
        .collect();
    for (cs, quest) in failed {
        fail_quest(game, cs, actor, &quest);
    }
}

fn complete_event_quests(
    rules: &Ruleset,
    game: &mut Game,
    event: &crate::engine::GameEvent,
    trace: &mut Vec<String>,
) {
    use crate::engine::GameEvent;
    if let GameEvent::ResearchCompleted { actor, key, civic } = event {
        reconcile_train_unit_quests(rules, game, *actor);
        let quest = if *civic {
            Quest::BoostCivic(key.clone())
        } else {
            Quest::BoostTechnology(key.clone())
        };
        let issuers: Vec<_> = game
            .systems
            .diplomacy
            .city_states
            .iter()
            .filter(|(_, s)| s.quests.get(actor) == Some(&quest))
            .map(|(&cs, _)| cs)
            .collect();
        for cs in issuers {
            if rules.id == crate::content::STOCK_RULESET_ID
                || boost_quest_impossible(game, *actor, &quest)
            {
                fail_quest(game, cs, *actor, &quest);
            } else {
                complete_quest(rules, game, cs, *actor, &quest);
            }
        }
        if !*civic {
            let quest = Quest::Research(key.clone());
            let issuers: Vec<_> = game
                .systems
                .diplomacy
                .city_states
                .iter()
                .filter(|(_, s)| s.quests.get(actor) == Some(&quest))
                .map(|(&cs, _)| cs)
                .collect();
            for cs in issuers {
                complete_quest(rules, game, cs, *actor, &quest);
            }
        }
        return;
    }
    if let GameEvent::OutpostCleared {
        actor,
        plot,
        unit,
        unit_plot,
        ..
    } = event
    {
        let live_unit_plot = || {
            game.units
                .get(*unit)
                .filter(|unit| unit.owner == *actor)
                .map(|unit| unit.plot)
        };
        let position = if rules.id == crate::content::STOCK_RULESET_ID {
            Some(unit_plot.or_else(live_unit_plot).unwrap_or(*plot))
        } else {
            live_unit_plot()
        };
        let issuers: Vec<_> = game
            .systems
            .diplomacy
            .city_states
            .iter()
            .filter_map(|(&cs, state)| {
                let quest = state.quests.get(actor)?;
                let done = match quest {
                    Quest::DestroyBarbarianOutpost(target) => target == plot,
                    Quest::ClearBarbarianOutpost => {
                        position.is_some_and(|pos| stock_quests::near_capital(game, cs, pos))
                    }
                    _ => false,
                };
                done.then(|| (cs, quest.clone()))
            })
            .collect();
        for (cs, quest) in issuers {
            complete_quest(rules, game, cs, *actor, &quest);
        }
        // Reconcile outstanding requests after awarding any qualifying clearer.
        reconcile_outpost_quests(game, *plot, None, true);
        return;
    }
    if let GameEvent::UnitCreated { actor, kind } = event {
        on_unit_acquired(rules, game, *actor, kind);
        return;
    }
    if let GameEvent::ReligionConverted {
        religion,
        city,
        city_owner,
        ..
    } = event
    {
        stock_quests::complete_religion(rules, game, *city_owner, *city, *religion);
    }
    let condition = match event {
        GameEvent::ProductionCompleted {
            actor,
            item: Production::District { kind, .. },
            ..
        } => Some((*actor, Quest::ConstructDistrict(*kind), None)),
        GameEvent::TradeEstablished {
            actor, destination, ..
        } => game
            .cities
            .get(*destination)
            .map(|city| (*actor, Quest::TradeRoute, Some(city.owner))),
        GameEvent::ReligionConverted {
            religion,
            city,
            city_owner,
            ..
        } => game
            .cities
            .get(*city)
            .filter(|city| {
                city.owner == *city_owner
                    && game.systems.diplomacy.city_states.contains_key(city_owner)
                    && crate::religion::majority(city) == Some(*religion)
                    && crate::religion::empire_majority(game, *city_owner) == Some(*religion)
            })
            .and_then(|_| {
                game.world
                    .religions
                    .get(*religion)
                    .map(|r| (r.founder, Quest::ConvertReligion, Some(*city_owner)))
            }),
        _ => None,
    };
    let Some((actor, achieved, issuer)) = condition else {
        return;
    };
    let quests: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter(|&(&cs, _)| issuer.is_none_or(|issuer| issuer == cs))
        .filter_map(|(&cs, state)| {
            let pending = state.quests.get(&actor)?;
            let matches = match (&achieved, pending) {
                (Quest::ConstructDistrict(actual), Quest::ConstructDistrict(requested)) => {
                    crate::civilization::is_kind(
                        rules,
                        ContentKind::District,
                        actual.as_str(),
                        requested.as_str(),
                    )
                }
                _ => &achieved == pending,
            };
            matches.then(|| (cs, pending.clone()))
        })
        .collect();
    for (cs, quest) in quests {
        if complete_quest(rules, game, cs, actor, &quest)
            && matches!(quest, Quest::ConstructDistrict(_) | Quest::TradeRoute)
        {
            trace.push(format!("Quest completed for city-state {}", cs.0));
        }
    }
}
/// Called at the actual contact transition; first encounter is resolved in stable
/// actor order by visibility, never by inspecting undiscovered city-state land.
pub fn on_players_met(rules: &Ruleset, game: &mut Game, a: PlayerId, b: PlayerId) {
    super::record_contact(game, a, b);
    let pair = match (
        game.players.get(a).map(|p| p.kind),
        game.players.get(b).map(|p| p.kind),
    ) {
        (Some(PlayerKind::Major), Some(PlayerKind::CityState)) => Some((a, b)),
        (Some(PlayerKind::CityState), Some(PlayerKind::Major)) => Some((b, a)),
        _ => None,
    };
    let Some((major, cs)) = pair else {
        return;
    };
    if rules.id == crate::content::STOCK_RULESET_ID
        && game
            .players
            .get(a)
            .is_some_and(|p| p.alive && p.met.contains(&b))
        && game
            .players
            .get_mut(b)
            .is_some_and(|p| p.alive && p.met.insert(a))
    {
        crate::research_boosts::mark(game, b, crate::research_boosts::Source::Contacts);
        stock_quests::attempt_issue(rules, game, cs, major);
    }
    if let std::collections::btree_map::Entry::Vacant(e) =
        game.systems.diplomacy.first_meet_envoys.entry(cs)
    {
        e.insert(major);
        grant_envoys(rules, game, major, cs, 1);
    }
}
/// Alcázar defense is independent of current suzerainty after construction.
pub fn special_improvement_defense(game: &Game, plot: PlotId) -> i32 {
    if game
        .board
        .get(plot)
        .and_then(|p| p.improvement.as_ref())
        .is_some_and(|i| !i.pillaged && i.kind == "alcazar")
    {
        4
    } else {
        0
    }
}
pub fn on_great_person_activated(_rules: &Ruleset, game: &mut Game, actor: PlayerId, plot: PlotId) {
    if !has_suzerain_ability(game, actor, SuzerainAbility::VaticanCity) {
        return;
    }
    let religion = game
        .players
        .get(actor)
        .and_then(|p| p.religion)
        .or_else(|| {
            let mut counts: BTreeMap<ReligionId, u32> = BTreeMap::new();
            let mut cities = 0;
            for (_, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
                cities += 1;
                if let Some(r) = crate::religion::majority(c) {
                    *counts.entry(r).or_default() += 1;
                }
            }
            counts
                .into_iter()
                .find(|(_, n)| *n * 2 > cities)
                .map(|(r, _)| r)
        });
    let Some(religion) = religion else {
        return;
    };
    let cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| game.board.distance(plot, c.plot).is_some_and(|d| d <= 10))
        .map(|(id, _)| id)
        .collect();
    for city in cities {
        crate::religion::add_pressure_by(game, actor, city, religion, 400);
    }
}
pub fn validate_citystate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let state = &game.systems.diplomacy;
    let mut active = std::collections::BTreeSet::new();
    for levy in &state.levies {
        if game
            .players
            .get(levy.city_state)
            .is_none_or(|p| p.kind != PlayerKind::CityState)
            || game
                .players
                .get(levy.controller)
                .is_none_or(|p| p.kind != PlayerKind::Major)
            || levy.paid < 0
            || levy.city_state == levy.controller
            || !levy.returned
                && levy.stock_turns_remaining == Some(0)
                && rules.id != crate::content::STOCK_RULESET_ID
        {
            return Err("invalid levy player or payment".into());
        }
        let mut units = std::collections::BTreeSet::new();
        for &id in &levy.units {
            if !units.insert(id) {
                return Err("duplicate unit in levy".into());
            }
            if !levy.returned && game.units.registered_owner(id) == Some(levy.controller) {
                if levy.stock_turns_remaining == Some(0)
                    && game.units.original_owner(id) != Some(levy.city_state)
                {
                    return Err("invalid retained levied unit's original owner".into());
                }
                if !active.insert(id) {
                    return Err("unit appears in two active levies".into());
                }
            }
        }
    }
    for (&cs, &major) in &state.first_meet_envoys {
        if game
            .players
            .get(cs)
            .is_none_or(|p| p.kind != PlayerKind::CityState)
            || game
                .players
                .get(major)
                .is_none_or(|p| p.kind != PlayerKind::Major)
        {
            return Err("invalid first-contact envoy history".into());
        }
    }
    for (&city, players) in &state.free_city_pressure_units {
        let free_city = game
            .cities
            .get(city)
            .and_then(|city| game.players.get(city.owner))
            .is_some_and(|owner| owner.kind == PlayerKind::FreeCities);
        if !free_city && !state.defections.contains_key(&city)
            || players.iter().any(|(&p, &v)| {
                v < 0
                    || game
                        .players
                        .get(p)
                        .is_none_or(|p| p.kind != PlayerKind::Major)
            })
        {
            return Err("invalid free-city pressure history".into());
        }
    }
    for (&city, players) in &state.defection_rejections {
        if !game.cities.contains(city) || players.iter().any(|&p| !game.players.contains(p)) {
            return Err("invalid defection rejection history".into());
        }
    }
    for (&actor, &influence) in &state.envoy_influence {
        if !game.players.contains(actor) || influence < 0 {
            return Err("invalid envoy influence".into());
        }
    }
    for (&actor, milestones) in &state.nihang_training {
        if !game.players.contains(actor)
            || milestones
                .iter()
                .any(|k| !matches!(k.as_str(), "barracks" | "armory" | "military_academy"))
        {
            return Err("invalid Nihang training history".into());
        }
    }
    if state
        .nalanda_technology_granted
        .iter()
        .any(|&p| !game.players.contains(p))
        || state
            .fez_converted
            .iter()
            .any(|&(p, c)| !game.players.contains(p) || !game.cities.contains(c))
    {
        return Err("invalid city-state once-effect history".into());
    }
    Ok(())
}
/// Envoy standings and public identity of a met City-State.
#[derive(Clone, Debug)]
pub struct CityStatePublicView {
    pub identity: CityStateIdentity,
    pub category: CityStateCategory,
    pub envoys: u32,
    pub effective_envoys: u32,
    pub known_rival_envoys: BTreeMap<PlayerId, u32>,
    pub highest_envoys: u32,
    pub tied_leaders: u32,
    pub known_suzerain: Option<PlayerId>,
}
pub(crate) fn observe_city_state(
    game: &Game,
    actor: PlayerId,
    p: &Player,
    cs: PlayerId,
    s: &CityState,
) -> CityStatePublicView {
    let counts: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, _)| (id, effective_envoys(game, id, cs)))
        .collect();
    let highest = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    CityStatePublicView {
        identity: s.identity.clone(),
        category: s.category,
        envoys: p.envoys.get(&cs).copied().unwrap_or(0),
        effective_envoys: effective_envoys(game, actor, cs),
        known_rival_envoys: counts
            .iter()
            .filter(|(id, _)| *id != actor && p.met.contains(id))
            .map(|&(id, n)| (id, n))
            .collect(),
        highest_envoys: highest,
        tied_leaders: counts.iter().filter(|(_, n)| *n == highest).count() as u32,
        known_suzerain: suzerain(game, cs).filter(|&id| id == actor || p.met.contains(&id)),
    }
}

pub fn citystate_building_faith_discount(game: &Game, actor: PlayerId, key: &str) -> i32 {
    if matches!(
        key,
        "ancient_walls" | "medieval_walls" | "renaissance_walls" | "tsikhe"
    ) && has_suzerain_ability(game, actor, SuzerainAbility::Valletta)
    {
        50
    } else {
        0
    }
}
pub fn is_levied_unit(game: &Game, unit: UnitId) -> bool {
    game.systems.diplomacy.levies.iter().any(|l| {
        !l.returned
            && l.units.contains(&unit)
            && game.units.registered_owner(unit) == Some(l.controller)
    })
}
pub fn levied_upgrade_discount(game: &Game, unit: UnitId) -> i32 {
    if is_levied_unit(game, unit)
        && game
            .units
            .get(unit)
            .and_then(|u| game.players.get(u.owner))
            .is_some_and(|p| p.leader == "matthias_corvinus")
    {
        75
    } else {
        0
    }
}
pub fn levied_movement_bonus(game: &Game, unit: UnitId) -> i32 {
    if is_levied_unit(game, unit)
        && game
            .units
            .registered_owner(unit)
            .and_then(|owner| game.players.get(owner))
            .is_some_and(|p| p.leader == "matthias_corvinus")
    {
        2
    } else {
        0
    }
}
pub fn levied_strength_bonus(game: &Game, unit: UnitId) -> i32 {
    if !is_levied_unit(game, unit) {
        return 0;
    }
    let Some(p) = game.units.get(unit).and_then(|u| game.players.get(u.owner)) else {
        return 0;
    };
    let mut bonus = if p.leader == "matthias_corvinus" {
        5
    } else {
        0
    };
    if p.cities
        .iter()
        .filter_map(|&id| game.cities.get(id))
        .flat_map(|c| &c.districts)
        .filter_map(|&id| game.districts.get(id))
        .any(|d| d.building_operational("foreign_ministry"))
    {
        bonus += 4;
    }
    bonus
}
/// Creating or levying an exact unit type can fulfill the recipient's requests.
/// Removed quests cannot be awarded twice.
pub fn on_unit_acquired(rules: &Ruleset, game: &mut Game, actor: PlayerId, kind: &str) {
    let quest = Quest::TrainUnit(kind.into());
    let issuers: Vec<_> = game
        .systems
        .diplomacy
        .city_states
        .iter()
        .filter(|(_, state)| state.quests.get(&actor) == Some(&quest))
        .map(|(&cs, _)| cs)
        .collect();
    for cs in issuers {
        complete_quest(rules, game, cs, actor, &quest);
    }
}

/// Unit-specific base Combat Strength before tactical modifiers.
pub fn unit_melee_override(game: &Game, kind: &str, owner: PlayerId) -> Option<i32> {
    (kind == "nihang").then(|| nihang_strength(game, owner))
}
