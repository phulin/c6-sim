//! Public GS unit costs, stats, unlocks and ordinary upgrade chains.
use crate::model::ResourceKind;
use crate::research::membership::{CivicId, TechnologyId};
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
    Option<TechnologyId>,
    Option<CivicId>,
    Option<ResourceKind>,
    &'static str,
);
#[rustfmt::skip]
const UNITS: &[Row] = &[
    ("settler", "Settler", UnitClass::Civilian, Domain::Land, 80, 320, 0, 2, 0, 0, 0, 0, None, None, None, ""),
    ("builder", "Builder", UnitClass::Civilian, Domain::Land, 50, 200, 0, 2, 0, 0, 0, 0, None, None, None, ""),
    ("trader", "Trader", UnitClass::Civilian, Domain::Land, 40, 160, 0, 2, 0, 0, 0, 0, None, Some(CivicId::ForeignTrade), None, ""),
    ("scout", "Scout", UnitClass::Recon, Domain::Land, 30, 120, 0, 3, 10, 0, 0, 0, None, None, None, "skirmisher"),
    ("warrior", "Warrior", UnitClass::Melee, Domain::Land, 40, 160, 0, 2, 20, 0, 0, 0, None, None, None, "swordsman"),
    ("slinger", "Slinger", UnitClass::Ranged, Domain::Land, 35, 140, 0, 2, 5, 15, 0, 1, None, None, None, "archer"),
    ("spearman", "Spearman", UnitClass::AntiCavalry, Domain::Land, 65, 260, 1, 2, 25, 0, 0, 0, Some(TechnologyId::BronzeWorking), None, None, "pikeman"),
    ("archer", "Archer", UnitClass::Ranged, Domain::Land, 60, 240, 1, 2, 15, 25, 0, 2, Some(TechnologyId::Archery), None, None, "crossbowman"),
    ("heavy_chariot", "Heavy Chariot", UnitClass::HeavyCavalry, Domain::Land, 65, 260, 1, 2, 28, 0, 0, 0, Some(TechnologyId::Wheel), None, None, "knight"),
    (BARBARIAN_HORSEMAN, "Barbarian Horseman", UnitClass::LightCavalry, Domain::Land, 40, 160, 1, 3, 20, 0, 0, 0, None, None, None, ""),
    (BARBARIAN_HORSE_ARCHER, "Barbarian Horse Archer", UnitClass::Ranged, Domain::Land, 35, 140, 1, 3, 10, 15, 0, 1, None, None, None, ""),
    ("swordsman", "Swordsman", UnitClass::Melee, Domain::Land, 90, 360, 2, 2, 35, 0, 0, 0, Some(TechnologyId::IronWorking), None, Some(ResourceKind::Iron), "man_at_arms"),
    ("horseman", "Horseman", UnitClass::LightCavalry, Domain::Land, 80, 320, 2, 4, 36, 0, 0, 0, Some(TechnologyId::HorsebackRiding), None, Some(ResourceKind::Horses), "courser"),
    ("catapult", "Catapult", UnitClass::Siege, Domain::Land, 120, 480, 2, 2, 25, 0, 35, 2, Some(TechnologyId::Engineering), None, None, "trebuchet"),
    ("battering_ram", "Battering Ram", UnitClass::Support, Domain::Land, 65, 260, 1, 2, 0, 0, 0, 0, Some(TechnologyId::Masonry), None, None, "siege_tower"),
    ("siege_tower", "Siege Tower", UnitClass::Support, Domain::Land, 100, 400, 2, 2, 0, 0, 0, 0, Some(TechnologyId::Machinery), None, None, "medic"),
    ("crossbowman", "Crossbowman", UnitClass::Ranged, Domain::Land, 180, 720, 3, 2, 30, 40, 0, 2, Some(TechnologyId::Machinery), None, None, "field_cannon"),
    ("knight", "Knight", UnitClass::HeavyCavalry, Domain::Land, 220, 880, 4, 4, 50, 0, 0, 0, Some(TechnologyId::Stirrups), None, Some(ResourceKind::Iron), "cuirassier"),
    ("pikeman", "Pikeman", UnitClass::AntiCavalry, Domain::Land, 180, 720, 2, 2, 45, 0, 0, 0, Some(TechnologyId::MilitaryTactics), None, None, "pike_and_shot"),
    ("musketman", "Musketman", UnitClass::Melee, Domain::Land, 240, 960, 4, 2, 55, 0, 0, 0, Some(TechnologyId::Gunpowder), None, Some(ResourceKind::Niter), "line_infantry"),
    ("bombard", "Bombard", UnitClass::Siege, Domain::Land, 280, 1120, 4, 2, 45, 0, 55, 2, Some(TechnologyId::MetalCasting), None, Some(ResourceKind::Niter), "artillery"),
    ("field_cannon", "Field Cannon", UnitClass::Ranged, Domain::Land, 330, 1320, 5, 2, 50, 60, 0, 2, Some(TechnologyId::Ballistics), None, None, "machine_gun"),
    ("cavalry", "Cavalry", UnitClass::LightCavalry, Domain::Land, 330, 1320, 5, 5, 62, 0, 0, 0, Some(TechnologyId::MilitaryScience), None, Some(ResourceKind::Horses), "helicopter"),
    ("ranger", "Ranger", UnitClass::Recon, Domain::Land, 380, 1520, 5, 3, 45, 60, 0, 1, Some(TechnologyId::Rifling), None, None, "spec_ops"),
    ("infantry", "Infantry", UnitClass::Melee, Domain::Land, 430, 1720, 6, 2, 75, 0, 0, 0, Some(TechnologyId::ReplaceableParts), None, Some(ResourceKind::Oil), "mechanized_infantry"),
    ("tank", "Tank", UnitClass::HeavyCavalry, Domain::Land, 480, 1920, 6, 4, 85, 0, 0, 0, Some(TechnologyId::Combustion), None, Some(ResourceKind::Oil), "modern_armor"),
    ("artillery", "Artillery", UnitClass::Siege, Domain::Land, 430, 1720, 6, 2, 60, 0, 80, 2, Some(TechnologyId::Steel), None, Some(ResourceKind::Oil), "rocket_artillery"),
    ("anti_tank_crew", "AT Crew", UnitClass::AntiCavalry, Domain::Land, 400, 1600, 4, 2, 75, 0, 0, 0, Some(TechnologyId::Chemistry), None, None, "modern_at"),
    ("modern_at", "Modern AT", UnitClass::AntiCavalry, Domain::Land, 580, 2320, 8, 3, 85, 0, 0, 0, Some(TechnologyId::Composites), None, None, ""),
    ("machine_gun", "Machine Gun", UnitClass::Ranged, Domain::Land, 540, 2160, 6, 2, 70, 85, 0, 2, Some(TechnologyId::AdvancedBallistics), None, None, ""),
    ("helicopter", "Helicopter", UnitClass::LightCavalry, Domain::Land, 600, 2400, 7, 4, 86, 0, 0, 0, Some(TechnologyId::SyntheticMaterials), None, Some(ResourceKind::Aluminum), ""),
    ("mechanized_infantry", "Mechanized Infantry", UnitClass::Melee, Domain::Land, 650, 2600, 8, 3, 85, 0, 0, 0, Some(TechnologyId::Satellites), None, Some(ResourceKind::Oil), ""),
    ("modern_armor", "Modern Armor", UnitClass::HeavyCavalry, Domain::Land, 680, 2720, 8, 4, 95, 0, 0, 0, Some(TechnologyId::Composites), None, Some(ResourceKind::Oil), ""),
    ("rocket_artillery", "Rocket Artillery", UnitClass::Siege, Domain::Land, 680, 2720, 8, 3, 70, 0, 100, 3, Some(TechnologyId::GuidanceSystems), None, Some(ResourceKind::Oil), ""),
    ("galley", "Galley", UnitClass::NavalMelee, Domain::Sea, 65, 260, 1, 3, 30, 0, 0, 0, Some(TechnologyId::Sailing), None, None, "caravel"),
    ("quadrireme", "Quadrireme", UnitClass::NavalRanged, Domain::Sea, 120, 480, 2, 3, 20, 25, 0, 1, Some(TechnologyId::Shipbuilding), None, None, "frigate"),
    ("caravel", "Caravel", UnitClass::NavalMelee, Domain::Sea, 240, 960, 4, 4, 55, 0, 0, 0, Some(TechnologyId::Cartography), None, None, "ironclad"),
    ("frigate", "Frigate", UnitClass::NavalRanged, Domain::Sea, 280, 1120, 5, 4, 45, 55, 0, 2, Some(TechnologyId::SquareRigging), None, Some(ResourceKind::Niter), "battleship"),
    ("privateer", "Privateer", UnitClass::NavalRaider, Domain::Sea, 280, 1120, 4, 4, 40, 50, 0, 2, None, Some(CivicId::Mercantilism), None, "submarine"),
    ("ironclad", "Ironclad", UnitClass::NavalMelee, Domain::Sea, 380, 1520, 5, 5, 70, 0, 0, 0, Some(TechnologyId::SteamPower), None, Some(ResourceKind::Coal), "destroyer"),
    ("battleship", "Battleship", UnitClass::NavalRanged, Domain::Sea, 430, 1720, 6, 5, 60, 70, 0, 3, Some(TechnologyId::Refining), None, Some(ResourceKind::Coal), "missile_cruiser"),
    ("submarine", "Submarine", UnitClass::NavalRaider, Domain::Sea, 480, 1920, 6, 3, 65, 75, 0, 2, Some(TechnologyId::Electricity), None, Some(ResourceKind::Oil), "nuclear_submarine"),
    ("destroyer", "Destroyer", UnitClass::NavalMelee, Domain::Sea, 540, 2160, 7, 4, 85, 0, 0, 0, Some(TechnologyId::CombinedArms), None, Some(ResourceKind::Oil), ""),
    ("nuclear_submarine", "Nuclear Submarine", UnitClass::NavalRaider, Domain::Sea, 680, 2720, 8, 4, 80, 85, 0, 2, Some(TechnologyId::Telecommunications), None, None, ""),
    ("missile_cruiser", "Missile Cruiser", UnitClass::NavalRanged, Domain::Sea, 680, 2720, 8, 5, 75, 90, 0, 3, Some(TechnologyId::Lasers), None, Some(ResourceKind::Oil), ""),
    ("aircraft_carrier", "Aircraft Carrier", UnitClass::NavalCarrier, Domain::Sea, 540, 2160, 7, 3, 65, 0, 0, 0, Some(TechnologyId::CombinedArms), None, None, ""),
    ("biplane", "Biplane", UnitClass::AirFighter, Domain::Air, 430, 1720, 6, 6, 80, 75, 0, 4, Some(TechnologyId::Flight), None, Some(ResourceKind::Oil), "fighter"),
    ("fighter", "Fighter", UnitClass::AirFighter, Domain::Air, 520, 2080, 7, 8, 100, 100, 0, 5, Some(TechnologyId::AdvancedFlight), None, Some(ResourceKind::Aluminum), "jet_fighter"),
    ("bomber", "Bomber", UnitClass::AirBomber, Domain::Air, 560, 2240, 7, 10, 85, 0, 110, 10, Some(TechnologyId::AdvancedFlight), None, Some(ResourceKind::Aluminum), "jet_bomber"),
    ("jet_fighter", "Jet Fighter", UnitClass::AirFighter, Domain::Air, 650, 2600, 8, 10, 110, 110, 0, 6, Some(TechnologyId::Lasers), None, Some(ResourceKind::Aluminum), ""),
    ("jet_bomber", "Jet Bomber", UnitClass::AirBomber, Domain::Air, 700, 2800, 8, 15, 90, 0, 120, 15, Some(TechnologyId::StealthTechnology), None, Some(ResourceKind::Aluminum), ""),
    ("observation_balloon", "Observation Balloon", UnitClass::Support, Domain::Land, 240, 960, 2, 2, 0, 0, 0, 0, Some(TechnologyId::Flight), None, None, "drone"),
    ("drone", "Drone", UnitClass::Support, Domain::Land, 420, 1680, 3, 3, 0, 0, 0, 0, Some(TechnologyId::Computers), None, None, ""),
    ("military_engineer", "Military Engineer", UnitClass::Support, Domain::Land, 170, 680, 2, 2, 0, 0, 0, 0, Some(TechnologyId::MilitaryEngineering), None, None, ""),
    ("medic", "Medic", UnitClass::Support, Domain::Land, 370, 1480, 5, 2, 0, 0, 0, 0, Some(TechnologyId::Sanitation), None, None, "supply_convoy"),
    ("supply_convoy", "Supply Convoy", UnitClass::Support, Domain::Land, 450, 1800, 2, 4, 0, 0, 0, 0, Some(TechnologyId::Combustion), None, None, ""),
    ("anti_air_gun", "Anti-Air Gun", UnitClass::Support, Domain::Land, 455, 1820, 2, 2, 0, 0, 0, 1, Some(TechnologyId::AdvancedBallistics), None, None, "mobile_sam"),
    ("mobile_sam", "Mobile SAM", UnitClass::Support, Domain::Land, 590, 2360, 4, 3, 0, 0, 0, 1, Some(TechnologyId::GuidanceSystems), None, None, ""),
    ("skirmisher", "Skirmisher", UnitClass::Recon, Domain::Land, 150, 600, 2, 3, 20, 30, 0, 1, Some(TechnologyId::Machinery), None, None, "ranger"),
    ("courser", "Courser", UnitClass::LightCavalry, Domain::Land, 200, 800, 3, 5, 46, 0, 0, 0, Some(TechnologyId::Castles), None, Some(ResourceKind::Horses), "cavalry"),
    ("cuirassier", "Cuirassier", UnitClass::HeavyCavalry, Domain::Land, 330, 1320, 5, 4, 64, 0, 0, 0, Some(TechnologyId::Ballistics), None, Some(ResourceKind::Iron), "tank"),
    ("pike_and_shot", "Pike and Shot", UnitClass::AntiCavalry, Domain::Land, 250, 1000, 4, 2, 55, 0, 0, 0, Some(TechnologyId::MetalCasting), None, None, "anti_tank_crew"),
    ("spec_ops", "Spec Ops", UnitClass::Recon, Domain::Land, 520, 2080, 7, 3, 60, 65, 0, 2, Some(TechnologyId::Plastics), None, None, ""),
    ("man_at_arms", "Man-At-Arms", UnitClass::Melee, Domain::Land, 160, 640, 3, 2, 45, 0, 0, 0, Some(TechnologyId::Apprenticeship), None, Some(ResourceKind::Iron), "musketman"),
    ("trebuchet", "Trebuchet", UnitClass::Siege, Domain::Land, 200, 800, 3, 2, 35, 0, 45, 2, Some(TechnologyId::MilitaryEngineering), None, None, "bombard"),
    ("line_infantry", "Line Infantry", UnitClass::Melee, Domain::Land, 360, 1440, 5, 2, 65, 0, 0, 0, Some(TechnologyId::MilitaryScience), None, Some(ResourceKind::Niter), "infantry"),
    ("giant_death_robot", "Giant Death Robot", UnitClass::GiantDeathRobot, Domain::Land, 1500, 6000, 15, 5, 130, 120, 0, 3, Some(TechnologyId::Robotics), None, Some(ResourceKind::Uranium), ""),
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
        let era = technology
            .and_then(|id| rules.technologies.get(&id.into()))
            .or_else(|| civic.and_then(|id| rules.civics.get(&id.into())))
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
                    technology,
                    civic,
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
        ("slinger", TechnologyId::Machinery),
        ("warrior", TechnologyId::Gunpowder),
        ("spearman", TechnologyId::MetalCasting),
        ("swordsman", TechnologyId::ReplaceableParts),
        ("horseman", TechnologyId::SyntheticMaterials),
        ("heavy_chariot", TechnologyId::Combustion),
        ("archer", TechnologyId::Ballistics),
        ("catapult", TechnologyId::Steel),
        ("crossbowman", TechnologyId::AdvancedBallistics),
        ("knight", TechnologyId::Composites),
        ("pikeman", TechnologyId::Composites),
        ("musketman", TechnologyId::AdvancedBallistics),
        ("bombard", TechnologyId::GuidanceSystems),
        ("field_cannon", TechnologyId::Telecommunications),
        ("infantry", TechnologyId::Satellites),
        ("galley", TechnologyId::SteamPower),
        ("quadrireme", TechnologyId::Steel),
        ("caravel", TechnologyId::CombinedArms),
        ("frigate", TechnologyId::Lasers),
        ("privateer", TechnologyId::Lasers),
        ("courser", TechnologyId::SyntheticMaterials),
        ("cuirassier", TechnologyId::Combustion),
        ("pike_and_shot", TechnologyId::CombinedArms),
        ("man_at_arms", TechnologyId::Gunpowder),
        ("trebuchet", TechnologyId::Steel),
        ("line_infantry", TechnologyId::ReplaceableParts),
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_technology = Some(technology);
    }
    for (kind, civic) in [
        ("battering_ram", CivicId::CivilEngineering),
        ("siege_tower", CivicId::CivilEngineering),
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_civic = Some(civic);
    }
}
