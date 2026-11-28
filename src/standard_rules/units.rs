//! Public GS unit costs, stats, unlocks and ordinary upgrade chains.
use crate::model::ResourceKind;
use crate::{
    civilization::{ContentKind, UniqueContent},
    model::Era,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    npc::{BARBARIAN_HORSE_ARCHER, BARBARIAN_HORSEMAN},
    rules::{Domain, Requirements, Ruleset, UnitAcquisition, UnitClass, UnitDef},
    unit_auras::{
        STOCK_DRONE_SIEGE_STRENGTH, STOCK_SIEGE_SUPPORT_RADIUS, STOCK_SIEGE_SUPPORT_RANGE,
    },
};
type Row = (
    &'static str,
    &'static str,
    UnitClass,
    Domain,
    i32,
    i32,
    i32,
    i32,
    i32,
    i32,
    i32,
    u32,
    &'static str,
    &'static str,
    Option<ResourceKind>,
    &'static str,
);
#[rustfmt::skip]
const UNITS: &[Row] = &[
    ("settler", "Settler", UnitClass::Civilian, Domain::Land, 80, 320, 0, 2, 0, 0, 0, 0, "", "", None, ""),
    ("builder", "Builder", UnitClass::Civilian, Domain::Land, 50, 200, 0, 2, 0, 0, 0, 0, "", "", None, ""),
    ("trader", "Trader", UnitClass::Civilian, Domain::Land, 40, 160, 0, 2, 0, 0, 0, 0, "", "foreign_trade", None, ""),
    ("scout", "Scout", UnitClass::Recon, Domain::Land, 30, 120, 0, 3, 10, 0, 0, 0, "", "", None, "skirmisher"),
    ("warrior", "Warrior", UnitClass::Melee, Domain::Land, 40, 160, 0, 2, 20, 0, 0, 0, "", "", None, "swordsman"),
    ("slinger", "Slinger", UnitClass::Ranged, Domain::Land, 35, 140, 0, 2, 5, 15, 0, 1, "", "", None, "archer"),
    ("spearman", "Spearman", UnitClass::AntiCavalry, Domain::Land, 65, 260, 1, 2, 25, 0, 0, 0, "bronze_working", "", None, "pikeman"),
    ("archer", "Archer", UnitClass::Ranged, Domain::Land, 60, 240, 1, 2, 15, 25, 0, 2, "archery", "", None, "crossbowman"),
    ("heavy_chariot", "Heavy Chariot", UnitClass::HeavyCavalry, Domain::Land, 65, 260, 1, 2, 28, 0, 0, 0, "wheel", "", None, "knight"),
    (BARBARIAN_HORSEMAN, "Barbarian Horseman", UnitClass::LightCavalry, Domain::Land, 40, 160, 1, 3, 20, 0, 0, 0, "", "", None, ""),
    (BARBARIAN_HORSE_ARCHER, "Barbarian Horse Archer", UnitClass::Ranged, Domain::Land, 35, 140, 1, 3, 10, 15, 0, 1, "", "", None, ""),
    ("swordsman", "Swordsman", UnitClass::Melee, Domain::Land, 90, 360, 2, 2, 35, 0, 0, 0, "iron_working", "", Some(ResourceKind::Iron), "man_at_arms"),
    ("horseman", "Horseman", UnitClass::LightCavalry, Domain::Land, 80, 320, 2, 4, 36, 0, 0, 0, "horseback_riding", "", Some(ResourceKind::Horses), "courser"),
    ("catapult", "Catapult", UnitClass::Siege, Domain::Land, 120, 480, 2, 2, 25, 0, 35, 2, "engineering", "", None, "trebuchet"),
    ("battering_ram", "Battering Ram", UnitClass::Support, Domain::Land, 65, 260, 1, 2, 0, 0, 0, 0, "masonry", "", None, "siege_tower"),
    ("siege_tower", "Siege Tower", UnitClass::Support, Domain::Land, 100, 400, 2, 2, 0, 0, 0, 0, "machinery", "", None, "medic"),
    ("crossbowman", "Crossbowman", UnitClass::Ranged, Domain::Land, 180, 720, 3, 2, 30, 40, 0, 2, "machinery", "", None, "field_cannon"),
    ("knight", "Knight", UnitClass::HeavyCavalry, Domain::Land, 220, 880, 4, 4, 50, 0, 0, 0, "stirrups", "", Some(ResourceKind::Iron), "cuirassier"),
    ("pikeman", "Pikeman", UnitClass::AntiCavalry, Domain::Land, 180, 720, 2, 2, 45, 0, 0, 0, "military_tactics", "", None, "pike_and_shot"),
    ("musketman", "Musketman", UnitClass::Melee, Domain::Land, 240, 960, 4, 2, 55, 0, 0, 0, "gunpowder", "", Some(ResourceKind::Niter), "line_infantry"),
    ("bombard", "Bombard", UnitClass::Siege, Domain::Land, 280, 1120, 4, 2, 45, 0, 55, 2, "metal_casting", "", Some(ResourceKind::Niter), "artillery"),
    ("field_cannon", "Field Cannon", UnitClass::Ranged, Domain::Land, 330, 1320, 5, 2, 50, 60, 0, 2, "ballistics", "", None, "machine_gun"),
    ("cavalry", "Cavalry", UnitClass::LightCavalry, Domain::Land, 330, 1320, 5, 5, 62, 0, 0, 0, "military_science", "", Some(ResourceKind::Horses), "helicopter"),
    ("ranger", "Ranger", UnitClass::Recon, Domain::Land, 380, 1520, 5, 3, 45, 60, 0, 1, "rifling", "", None, "spec_ops"),
    ("infantry", "Infantry", UnitClass::Melee, Domain::Land, 430, 1720, 6, 2, 75, 0, 0, 0, "replaceable_parts", "", Some(ResourceKind::Oil), "mechanized_infantry"),
    ("tank", "Tank", UnitClass::HeavyCavalry, Domain::Land, 480, 1920, 6, 4, 85, 0, 0, 0, "combustion", "", Some(ResourceKind::Oil), "modern_armor"),
    ("artillery", "Artillery", UnitClass::Siege, Domain::Land, 430, 1720, 6, 2, 60, 0, 80, 2, "steel", "", Some(ResourceKind::Oil), "rocket_artillery"),
    ("anti_tank_crew", "AT Crew", UnitClass::AntiCavalry, Domain::Land, 400, 1600, 4, 2, 75, 0, 0, 0, "chemistry", "", None, "modern_at"),
    ("modern_at", "Modern AT", UnitClass::AntiCavalry, Domain::Land, 580, 2320, 8, 3, 85, 0, 0, 0, "composites", "", None, ""),
    ("machine_gun", "Machine Gun", UnitClass::Ranged, Domain::Land, 540, 2160, 6, 2, 70, 85, 0, 2, "advanced_ballistics", "", None, ""),
    ("helicopter", "Helicopter", UnitClass::LightCavalry, Domain::Land, 600, 2400, 7, 4, 86, 0, 0, 0, "synthetic_materials", "", Some(ResourceKind::Aluminum), ""),
    ("mechanized_infantry", "Mechanized Infantry", UnitClass::Melee, Domain::Land, 650, 2600, 8, 3, 85, 0, 0, 0, "satellites", "", Some(ResourceKind::Oil), ""),
    ("modern_armor", "Modern Armor", UnitClass::HeavyCavalry, Domain::Land, 680, 2720, 8, 4, 95, 0, 0, 0, "composites", "", Some(ResourceKind::Oil), ""),
    ("rocket_artillery", "Rocket Artillery", UnitClass::Siege, Domain::Land, 680, 2720, 8, 3, 70, 0, 100, 3, "guidance_systems", "", Some(ResourceKind::Oil), ""),
    ("galley", "Galley", UnitClass::NavalMelee, Domain::Sea, 65, 260, 1, 3, 30, 0, 0, 0, "sailing", "", None, "caravel"),
    ("quadrireme", "Quadrireme", UnitClass::NavalRanged, Domain::Sea, 120, 480, 2, 3, 20, 25, 0, 1, "shipbuilding", "", None, "frigate"),
    ("caravel", "Caravel", UnitClass::NavalMelee, Domain::Sea, 240, 960, 4, 4, 55, 0, 0, 0, "cartography", "", None, "ironclad"),
    ("frigate", "Frigate", UnitClass::NavalRanged, Domain::Sea, 280, 1120, 5, 4, 45, 55, 0, 2, "square_rigging", "", Some(ResourceKind::Niter), "battleship"),
    ("privateer", "Privateer", UnitClass::NavalRaider, Domain::Sea, 280, 1120, 4, 4, 40, 50, 0, 2, "", "mercantilism", None, "submarine"),
    ("ironclad", "Ironclad", UnitClass::NavalMelee, Domain::Sea, 380, 1520, 5, 5, 70, 0, 0, 0, "steam_power", "", Some(ResourceKind::Coal), "destroyer"),
    ("battleship", "Battleship", UnitClass::NavalRanged, Domain::Sea, 430, 1720, 6, 5, 60, 70, 0, 3, "refining", "", Some(ResourceKind::Coal), "missile_cruiser"),
    ("submarine", "Submarine", UnitClass::NavalRaider, Domain::Sea, 480, 1920, 6, 3, 65, 75, 0, 2, "electricity", "", Some(ResourceKind::Oil), "nuclear_submarine"),
    ("destroyer", "Destroyer", UnitClass::NavalMelee, Domain::Sea, 540, 2160, 7, 4, 85, 0, 0, 0, "combined_arms", "", Some(ResourceKind::Oil), ""),
    ("nuclear_submarine", "Nuclear Submarine", UnitClass::NavalRaider, Domain::Sea, 680, 2720, 8, 4, 80, 85, 0, 2, "telecommunications", "", None, ""),
    ("missile_cruiser", "Missile Cruiser", UnitClass::NavalRanged, Domain::Sea, 680, 2720, 8, 5, 75, 90, 0, 3, "lasers", "", Some(ResourceKind::Oil), ""),
    ("aircraft_carrier", "Aircraft Carrier", UnitClass::NavalCarrier, Domain::Sea, 540, 2160, 7, 3, 65, 0, 0, 0, "combined_arms", "", None, ""),
    ("biplane", "Biplane", UnitClass::AirFighter, Domain::Air, 430, 1720, 6, 6, 80, 75, 0, 4, "flight", "", Some(ResourceKind::Oil), "fighter"),
    ("fighter", "Fighter", UnitClass::AirFighter, Domain::Air, 520, 2080, 7, 8, 100, 100, 0, 5, "advanced_flight", "", Some(ResourceKind::Aluminum), "jet_fighter"),
    ("bomber", "Bomber", UnitClass::AirBomber, Domain::Air, 560, 2240, 7, 10, 85, 0, 110, 10, "advanced_flight", "", Some(ResourceKind::Aluminum), "jet_bomber"),
    ("jet_fighter", "Jet Fighter", UnitClass::AirFighter, Domain::Air, 650, 2600, 8, 10, 110, 110, 0, 6, "lasers", "", Some(ResourceKind::Aluminum), ""),
    ("jet_bomber", "Jet Bomber", UnitClass::AirBomber, Domain::Air, 700, 2800, 8, 15, 90, 0, 120, 15, "stealth_technology", "", Some(ResourceKind::Aluminum), ""),
    ("observation_balloon", "Observation Balloon", UnitClass::Support, Domain::Land, 240, 960, 2, 2, 0, 0, 0, 0, "flight", "", None, "drone"),
    ("drone", "Drone", UnitClass::Support, Domain::Land, 420, 1680, 3, 3, 0, 0, 0, 0, "computers", "", None, ""),
    ("military_engineer", "Military Engineer", UnitClass::Support, Domain::Land, 170, 680, 2, 2, 0, 0, 0, 0, "military_engineering", "", None, ""),
    ("medic", "Medic", UnitClass::Support, Domain::Land, 370, 1480, 5, 2, 0, 0, 0, 0, "sanitation", "", None, "supply_convoy"),
    ("supply_convoy", "Supply Convoy", UnitClass::Support, Domain::Land, 450, 1800, 2, 4, 0, 0, 0, 0, "combustion", "", None, ""),
    ("anti_air_gun", "Anti-Air Gun", UnitClass::Support, Domain::Land, 455, 1820, 2, 2, 0, 0, 0, 1, "advanced_ballistics", "", None, "mobile_sam"),
    ("mobile_sam", "Mobile SAM", UnitClass::Support, Domain::Land, 590, 2360, 4, 3, 0, 0, 0, 1, "guidance_systems", "", None, ""),
    ("skirmisher", "Skirmisher", UnitClass::Recon, Domain::Land, 150, 600, 2, 3, 20, 30, 0, 1, "machinery", "", None, "ranger"),
    ("courser", "Courser", UnitClass::LightCavalry, Domain::Land, 200, 800, 3, 5, 46, 0, 0, 0, "castles", "", Some(ResourceKind::Horses), "cavalry"),
    ("cuirassier", "Cuirassier", UnitClass::HeavyCavalry, Domain::Land, 330, 1320, 5, 4, 64, 0, 0, 0, "ballistics", "", Some(ResourceKind::Iron), "tank"),
    ("pike_and_shot", "Pike and Shot", UnitClass::AntiCavalry, Domain::Land, 250, 1000, 4, 2, 55, 0, 0, 0, "metal_casting", "", None, "anti_tank_crew"),
    ("spec_ops", "Spec Ops", UnitClass::Recon, Domain::Land, 520, 2080, 7, 3, 60, 65, 0, 2, "plastics", "", None, ""),
    ("man_at_arms", "Man-At-Arms", UnitClass::Melee, Domain::Land, 160, 640, 3, 2, 45, 0, 0, 0, "apprenticeship", "", Some(ResourceKind::Iron), "musketman"),
    ("trebuchet", "Trebuchet", UnitClass::Siege, Domain::Land, 200, 800, 3, 2, 35, 0, 45, 2, "military_engineering", "", None, "bombard"),
    ("line_infantry", "Line Infantry", UnitClass::Melee, Domain::Land, 360, 1440, 5, 2, 65, 0, 0, 0, "military_science", "", Some(ResourceKind::Niter), "infantry"),
    ("giant_death_robot", "Giant Death Robot", UnitClass::GiantDeathRobot, Domain::Land, 1500, 6000, 15, 5, 130, 120, 0, 3, "robotics", "", Some(ResourceKind::Uranium), ""),
];
fn key(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.into())
}
pub(super) fn install(rules: &mut Ruleset) {
    for &(
        id,
        name,
        class,
        domain,
        cost,
        gold_cost,
        maintenance,
        movement,
        melee,
        ranged,
        bombard,
        range,
        technology,
        civic,
        resource,
        upgrade,
    ) in UNITS
    {
        let outpost_unit = matches!(id, BARBARIAN_HORSEMAN | BARBARIAN_HORSE_ARCHER);
        let era = rules
            .technologies
            .get(technology)
            .or_else(|| rules.civics.get(civic))
            .map_or(Era::Ancient, |r| r.era);
        assert!(
            !rules.units.contains_key(id),
            "ordinary unit already defined before standard installation: {id}"
        );
        rules.units.insert(
            id.into(),
            UnitDef {
                can_alert: !matches!(
                    class,
                    UnitClass::Civilian
                        | UnitClass::Religious
                        | UnitClass::Support
                        | UnitClass::AirBomber
                ),
                can_fortify: matches!(
                    class,
                    UnitClass::Melee
                        | UnitClass::Ranged
                        | UnitClass::AntiCavalry
                        | UnitClass::Recon
                        | UnitClass::Siege
                ),
                worker: crate::rules::WorkerCapabilities {
                    remove_improvements: false,
                    repair: matches!(id, "builder" | "military_engineer"),
                    clear_features: if matches!(id, "builder" | "military_engineer") {
                        vec![
                            crate::model::Feature::Woods,
                            crate::model::Feature::Rainforest,
                            crate::model::Feature::Marsh,
                        ]
                    } else {
                        Vec::new()
                    },
                    clean_fallout: matches!(id, "builder" | "military_engineer"),
                    survives_last_charge: false,
                },
                can_paradrop: id == "spec_ops",
                can_fight_while_embarked: id == "giant_death_robot",
                attack_modes: {
                    let mut modes =
                        crate::rules::ordinary_attack_modes(class, melee, ranged, bombard);
                    if id == "giant_death_robot" {
                        modes.push(crate::rules::AttackMode::Melee);
                    }
                    modes
                },
                start_movement_bonus: (id == "heavy_chariot").then_some(
                    crate::rules::StartMovementBonus {
                        condition: crate::rules::StartMovementCondition::OpenTerrain,
                        amount: 1,
                    },
                ),
                support_modifier: match id {
                    "medic" | "supply_convoy" => {
                        let mut operations = vec![Operation::Add(Value::Healing(20))];
                        if id == "supply_convoy" {
                            operations.push(Operation::Add(Value::StartMovement(1)));
                        }
                        Some(Rule {
                            recipient: RecipientKind::Unit,
                            conditions: vec![
                                RecipientCondition::SameOwner,
                                RecipientCondition::WithinRadius(1),
                            ],
                            operations,
                        })
                    }
                    "observation_balloon" | "drone" => {
                        let mut operations =
                            vec![Operation::Add(Value::SiegeRange(STOCK_SIEGE_SUPPORT_RANGE))];
                        if id == "drone" {
                            operations.push(Operation::Add(Value::SiegeStrength(
                                STOCK_DRONE_SIEGE_STRENGTH,
                            )));
                        }
                        Some(Rule {
                            recipient: RecipientKind::Unit,
                            conditions: vec![
                                RecipientCondition::SameOwner,
                                RecipientCondition::UnitClass(UnitClass::Siege),
                                RecipientCondition::WithinRadius(STOCK_SIEGE_SUPPORT_RADIUS),
                            ],
                            operations,
                        })
                    }
                    _ => None,
                },
                name: name.into(),
                era,
                class,
                domain,
                cost: cost * 100,
                gold_cost: gold_cost * 100,
                maintenance: maintenance * 100,
                movement,
                sight: match id {
                    "settler" => 3,
                    "biplane" | "fighter" | "bomber" => 4,
                    "jet_fighter" | "jet_bomber" => 5,
                    _ => 2,
                },
                melee,
                ranged,
                bombard,
                range,
                acquisition: if outpost_unit {
                    UnitAcquisition::GrantedOnly
                } else {
                    UnitAcquisition::Trainable
                },
                charges: match id {
                    "builder" => 3,
                    "military_engineer" => 2,
                    _ => 0,
                },
                can_found: id == "settler",
                can_improve: id == "builder",
                can_harvest_resources: matches!(id, "builder" | "military_engineer"),
                can_remove_improvements: matches!(id, "builder" | "military_engineer"),
                can_trade: id == "trader",
                upgrades_to: key(upgrade),
                required_local_building: (id == "military_engineer")
                    .then(|| crate::model::BuildingKind::Armory),
                requirements: Requirements {
                    technology: key(technology),
                    civic: key(civic),
                    resource,
                },
                ..UnitDef::default()
            },
        );
        if outpost_unit {
            rules.unique_content.items.insert(
                id.into(),
                UniqueContent {
                    constructible: false,
                    kind: ContentKind::Unit,
                    civilization: None,
                    leader: None,
                    replaces: None,
                },
            );
        }
    }
    // Public per-unit infobox cutoffs; absent entries remain unconfirmed.
    for (kind, technology) in [
        ("slinger", "machinery"),
        ("warrior", "gunpowder"),
        ("spearman", "metal_casting"),
        ("swordsman", "replaceable_parts"),
        ("horseman", "synthetic_materials"),
        ("heavy_chariot", "combustion"),
        ("archer", "ballistics"),
        ("catapult", "steel"),
        ("crossbowman", "advanced_ballistics"),
        ("knight", "composites"),
        ("pikeman", "composites"),
        ("musketman", "advanced_ballistics"),
        ("bombard", "guidance_systems"),
        ("field_cannon", "telecommunications"),
        ("infantry", "satellites"),
        ("galley", "steam_power"),
        ("quadrireme", "steel"),
        ("caravel", "combined_arms"),
        ("frigate", "lasers"),
        ("privateer", "lasers"),
        ("courser", "synthetic_materials"),
        ("cuirassier", "combustion"),
        ("pike_and_shot", "combined_arms"),
        ("man_at_arms", "gunpowder"),
        ("trebuchet", "steel"),
        ("line_infantry", "replaceable_parts"),
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_technology = Some(technology.into());
    }
    for (kind, civic) in [
        ("battering_ram", "civil_engineering"),
        ("siege_tower", "civil_engineering"),
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_civic = Some(civic.into());
    }
}
