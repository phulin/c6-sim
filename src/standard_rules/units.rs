//! Public GS unit costs, stats, unlocks and ordinary upgrade chains.
use crate::model::ResourceKind;
use crate::research::membership::{CivicId, TechnologyId};
use crate::model::UnitKind;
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
    UnitKind,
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
    Option<UnitKind>,
);
#[rustfmt::skip]
const UNITS: &[Row] = &[
    (UnitKind::Settler, "Settler", UnitClass::Civilian, Domain::Land, 80, 320, 0, 2, 0, 0, 0, 0, None, None, None, None),
    (UnitKind::Builder, "Builder", UnitClass::Civilian, Domain::Land, 50, 200, 0, 2, 0, 0, 0, 0, None, None, None, None),
    (UnitKind::Trader, "Trader", UnitClass::Civilian, Domain::Land, 40, 160, 0, 2, 0, 0, 0, 0, None, Some(CivicId::ForeignTrade), None, None),
    (UnitKind::Scout, "Scout", UnitClass::Recon, Domain::Land, 30, 120, 0, 3, 10, 0, 0, 0, None, None, None, Some(UnitKind::Skirmisher)),
    (UnitKind::Warrior, "Warrior", UnitClass::Melee, Domain::Land, 40, 160, 0, 2, 20, 0, 0, 0, None, None, None, Some(UnitKind::Swordsman)),
    (UnitKind::Slinger, "Slinger", UnitClass::Ranged, Domain::Land, 35, 140, 0, 2, 5, 15, 0, 1, None, None, None, Some(UnitKind::Archer)),
    (UnitKind::Spearman, "Spearman", UnitClass::AntiCavalry, Domain::Land, 65, 260, 1, 2, 25, 0, 0, 0, Some(TechnologyId::BronzeWorking), None, None, Some(UnitKind::Pikeman)),
    (UnitKind::Archer, "Archer", UnitClass::Ranged, Domain::Land, 60, 240, 1, 2, 15, 25, 0, 2, Some(TechnologyId::Archery), None, None, Some(UnitKind::Crossbowman)),
    (UnitKind::HeavyChariot, "Heavy Chariot", UnitClass::HeavyCavalry, Domain::Land, 65, 260, 1, 2, 28, 0, 0, 0, Some(TechnologyId::Wheel), None, None, Some(UnitKind::Knight)),
    (BARBARIAN_HORSEMAN, "Barbarian Horseman", UnitClass::LightCavalry, Domain::Land, 40, 160, 1, 3, 20, 0, 0, 0, None, None, None, None),
    (BARBARIAN_HORSE_ARCHER, "Barbarian Horse Archer", UnitClass::Ranged, Domain::Land, 35, 140, 1, 3, 10, 15, 0, 1, None, None, None, None),
    (UnitKind::Swordsman, "Swordsman", UnitClass::Melee, Domain::Land, 90, 360, 2, 2, 35, 0, 0, 0, Some(TechnologyId::IronWorking), None, Some(ResourceKind::Iron), Some(UnitKind::ManAtArms)),
    (UnitKind::Horseman, "Horseman", UnitClass::LightCavalry, Domain::Land, 80, 320, 2, 4, 36, 0, 0, 0, Some(TechnologyId::HorsebackRiding), None, Some(ResourceKind::Horses), Some(UnitKind::Courser)),
    (UnitKind::Catapult, "Catapult", UnitClass::Siege, Domain::Land, 120, 480, 2, 2, 25, 0, 35, 2, Some(TechnologyId::Engineering), None, None, Some(UnitKind::Trebuchet)),
    (UnitKind::BatteringRam, "Battering Ram", UnitClass::Support, Domain::Land, 65, 260, 1, 2, 0, 0, 0, 0, Some(TechnologyId::Masonry), None, None, Some(UnitKind::SiegeTower)),
    (UnitKind::SiegeTower, "Siege Tower", UnitClass::Support, Domain::Land, 100, 400, 2, 2, 0, 0, 0, 0, Some(TechnologyId::Machinery), None, None, Some(UnitKind::Medic)),
    (UnitKind::Crossbowman, "Crossbowman", UnitClass::Ranged, Domain::Land, 180, 720, 3, 2, 30, 40, 0, 2, Some(TechnologyId::Machinery), None, None, Some(UnitKind::FieldCannon)),
    (UnitKind::Knight, "Knight", UnitClass::HeavyCavalry, Domain::Land, 220, 880, 4, 4, 50, 0, 0, 0, Some(TechnologyId::Stirrups), None, Some(ResourceKind::Iron), Some(UnitKind::Cuirassier)),
    (UnitKind::Pikeman, "Pikeman", UnitClass::AntiCavalry, Domain::Land, 180, 720, 2, 2, 45, 0, 0, 0, Some(TechnologyId::MilitaryTactics), None, None, Some(UnitKind::PikeAndShot)),
    (UnitKind::Musketman, "Musketman", UnitClass::Melee, Domain::Land, 240, 960, 4, 2, 55, 0, 0, 0, Some(TechnologyId::Gunpowder), None, Some(ResourceKind::Niter), Some(UnitKind::LineInfantry)),
    (UnitKind::Bombard, "Bombard", UnitClass::Siege, Domain::Land, 280, 1120, 4, 2, 45, 0, 55, 2, Some(TechnologyId::MetalCasting), None, Some(ResourceKind::Niter), Some(UnitKind::Artillery)),
    (UnitKind::FieldCannon, "Field Cannon", UnitClass::Ranged, Domain::Land, 330, 1320, 5, 2, 50, 60, 0, 2, Some(TechnologyId::Ballistics), None, None, Some(UnitKind::MachineGun)),
    (UnitKind::Cavalry, "Cavalry", UnitClass::LightCavalry, Domain::Land, 330, 1320, 5, 5, 62, 0, 0, 0, Some(TechnologyId::MilitaryScience), None, Some(ResourceKind::Horses), Some(UnitKind::Helicopter)),
    (UnitKind::Ranger, "Ranger", UnitClass::Recon, Domain::Land, 380, 1520, 5, 3, 45, 60, 0, 1, Some(TechnologyId::Rifling), None, None, Some(UnitKind::SpecOps)),
    (UnitKind::Infantry, "Infantry", UnitClass::Melee, Domain::Land, 430, 1720, 6, 2, 75, 0, 0, 0, Some(TechnologyId::ReplaceableParts), None, Some(ResourceKind::Oil), Some(UnitKind::MechanizedInfantry)),
    (UnitKind::Tank, "Tank", UnitClass::HeavyCavalry, Domain::Land, 480, 1920, 6, 4, 85, 0, 0, 0, Some(TechnologyId::Combustion), None, Some(ResourceKind::Oil), Some(UnitKind::ModernArmor)),
    (UnitKind::Artillery, "Artillery", UnitClass::Siege, Domain::Land, 430, 1720, 6, 2, 60, 0, 80, 2, Some(TechnologyId::Steel), None, Some(ResourceKind::Oil), Some(UnitKind::RocketArtillery)),
    (UnitKind::AntiTankCrew, "AT Crew", UnitClass::AntiCavalry, Domain::Land, 400, 1600, 4, 2, 75, 0, 0, 0, Some(TechnologyId::Chemistry), None, None, Some(UnitKind::ModernAt)),
    (UnitKind::ModernAt, "Modern AT", UnitClass::AntiCavalry, Domain::Land, 580, 2320, 8, 3, 85, 0, 0, 0, Some(TechnologyId::Composites), None, None, None),
    (UnitKind::MachineGun, "Machine Gun", UnitClass::Ranged, Domain::Land, 540, 2160, 6, 2, 70, 85, 0, 2, Some(TechnologyId::AdvancedBallistics), None, None, None),
    (UnitKind::Helicopter, "Helicopter", UnitClass::LightCavalry, Domain::Land, 600, 2400, 7, 4, 86, 0, 0, 0, Some(TechnologyId::SyntheticMaterials), None, Some(ResourceKind::Aluminum), None),
    (UnitKind::MechanizedInfantry, "Mechanized Infantry", UnitClass::Melee, Domain::Land, 650, 2600, 8, 3, 85, 0, 0, 0, Some(TechnologyId::Satellites), None, Some(ResourceKind::Oil), None),
    (UnitKind::ModernArmor, "Modern Armor", UnitClass::HeavyCavalry, Domain::Land, 680, 2720, 8, 4, 95, 0, 0, 0, Some(TechnologyId::Composites), None, Some(ResourceKind::Oil), None),
    (UnitKind::RocketArtillery, "Rocket Artillery", UnitClass::Siege, Domain::Land, 680, 2720, 8, 3, 70, 0, 100, 3, Some(TechnologyId::GuidanceSystems), None, Some(ResourceKind::Oil), None),
    (UnitKind::Galley, "Galley", UnitClass::NavalMelee, Domain::Sea, 65, 260, 1, 3, 30, 0, 0, 0, Some(TechnologyId::Sailing), None, None, Some(UnitKind::Caravel)),
    (UnitKind::Quadrireme, "Quadrireme", UnitClass::NavalRanged, Domain::Sea, 120, 480, 2, 3, 20, 25, 0, 1, Some(TechnologyId::Shipbuilding), None, None, Some(UnitKind::Frigate)),
    (UnitKind::Caravel, "Caravel", UnitClass::NavalMelee, Domain::Sea, 240, 960, 4, 4, 55, 0, 0, 0, Some(TechnologyId::Cartography), None, None, Some(UnitKind::Ironclad)),
    (UnitKind::Frigate, "Frigate", UnitClass::NavalRanged, Domain::Sea, 280, 1120, 5, 4, 45, 55, 0, 2, Some(TechnologyId::SquareRigging), None, Some(ResourceKind::Niter), Some(UnitKind::Battleship)),
    (UnitKind::Privateer, "Privateer", UnitClass::NavalRaider, Domain::Sea, 280, 1120, 4, 4, 40, 50, 0, 2, None, Some(CivicId::Mercantilism), None, Some(UnitKind::Submarine)),
    (UnitKind::Ironclad, "Ironclad", UnitClass::NavalMelee, Domain::Sea, 380, 1520, 5, 5, 70, 0, 0, 0, Some(TechnologyId::SteamPower), None, Some(ResourceKind::Coal), Some(UnitKind::Destroyer)),
    (UnitKind::Battleship, "Battleship", UnitClass::NavalRanged, Domain::Sea, 430, 1720, 6, 5, 60, 70, 0, 3, Some(TechnologyId::Refining), None, Some(ResourceKind::Coal), Some(UnitKind::MissileCruiser)),
    (UnitKind::Submarine, "Submarine", UnitClass::NavalRaider, Domain::Sea, 480, 1920, 6, 3, 65, 75, 0, 2, Some(TechnologyId::Electricity), None, Some(ResourceKind::Oil), Some(UnitKind::NuclearSubmarine)),
    (UnitKind::Destroyer, "Destroyer", UnitClass::NavalMelee, Domain::Sea, 540, 2160, 7, 4, 85, 0, 0, 0, Some(TechnologyId::CombinedArms), None, Some(ResourceKind::Oil), None),
    (UnitKind::NuclearSubmarine, "Nuclear Submarine", UnitClass::NavalRaider, Domain::Sea, 680, 2720, 8, 4, 80, 85, 0, 2, Some(TechnologyId::Telecommunications), None, None, None),
    (UnitKind::MissileCruiser, "Missile Cruiser", UnitClass::NavalRanged, Domain::Sea, 680, 2720, 8, 5, 75, 90, 0, 3, Some(TechnologyId::Lasers), None, Some(ResourceKind::Oil), None),
    (UnitKind::AircraftCarrier, "Aircraft Carrier", UnitClass::NavalCarrier, Domain::Sea, 540, 2160, 7, 3, 65, 0, 0, 0, Some(TechnologyId::CombinedArms), None, None, None),
    (UnitKind::Biplane, "Biplane", UnitClass::AirFighter, Domain::Air, 430, 1720, 6, 6, 80, 75, 0, 4, Some(TechnologyId::Flight), None, Some(ResourceKind::Oil), Some(UnitKind::Fighter)),
    (UnitKind::Fighter, "Fighter", UnitClass::AirFighter, Domain::Air, 520, 2080, 7, 8, 100, 100, 0, 5, Some(TechnologyId::AdvancedFlight), None, Some(ResourceKind::Aluminum), Some(UnitKind::JetFighter)),
    (UnitKind::Bomber, "Bomber", UnitClass::AirBomber, Domain::Air, 560, 2240, 7, 10, 85, 0, 110, 10, Some(TechnologyId::AdvancedFlight), None, Some(ResourceKind::Aluminum), Some(UnitKind::JetBomber)),
    (UnitKind::JetFighter, "Jet Fighter", UnitClass::AirFighter, Domain::Air, 650, 2600, 8, 10, 110, 110, 0, 6, Some(TechnologyId::Lasers), None, Some(ResourceKind::Aluminum), None),
    (UnitKind::JetBomber, "Jet Bomber", UnitClass::AirBomber, Domain::Air, 700, 2800, 8, 15, 90, 0, 120, 15, Some(TechnologyId::StealthTechnology), None, Some(ResourceKind::Aluminum), None),
    (UnitKind::ObservationBalloon, "Observation Balloon", UnitClass::Support, Domain::Land, 240, 960, 2, 2, 0, 0, 0, 0, Some(TechnologyId::Flight), None, None, Some(UnitKind::Drone)),
    (UnitKind::Drone, "Drone", UnitClass::Support, Domain::Land, 420, 1680, 3, 3, 0, 0, 0, 0, Some(TechnologyId::Computers), None, None, None),
    (UnitKind::MilitaryEngineer, "Military Engineer", UnitClass::Support, Domain::Land, 170, 680, 2, 2, 0, 0, 0, 0, Some(TechnologyId::MilitaryEngineering), None, None, None),
    (UnitKind::Medic, "Medic", UnitClass::Support, Domain::Land, 370, 1480, 5, 2, 0, 0, 0, 0, Some(TechnologyId::Sanitation), None, None, Some(UnitKind::SupplyConvoy)),
    (UnitKind::SupplyConvoy, "Supply Convoy", UnitClass::Support, Domain::Land, 450, 1800, 2, 4, 0, 0, 0, 0, Some(TechnologyId::Combustion), None, None, None),
    (UnitKind::AntiAirGun, "Anti-Air Gun", UnitClass::Support, Domain::Land, 455, 1820, 2, 2, 0, 0, 0, 1, Some(TechnologyId::AdvancedBallistics), None, None, Some(UnitKind::MobileSam)),
    (UnitKind::MobileSam, "Mobile SAM", UnitClass::Support, Domain::Land, 590, 2360, 4, 3, 0, 0, 0, 1, Some(TechnologyId::GuidanceSystems), None, None, None),
    (UnitKind::Skirmisher, "Skirmisher", UnitClass::Recon, Domain::Land, 150, 600, 2, 3, 20, 30, 0, 1, Some(TechnologyId::Machinery), None, None, Some(UnitKind::Ranger)),
    (UnitKind::Courser, "Courser", UnitClass::LightCavalry, Domain::Land, 200, 800, 3, 5, 46, 0, 0, 0, Some(TechnologyId::Castles), None, Some(ResourceKind::Horses), Some(UnitKind::Cavalry)),
    (UnitKind::Cuirassier, "Cuirassier", UnitClass::HeavyCavalry, Domain::Land, 330, 1320, 5, 4, 64, 0, 0, 0, Some(TechnologyId::Ballistics), None, Some(ResourceKind::Iron), Some(UnitKind::Tank)),
    (UnitKind::PikeAndShot, "Pike and Shot", UnitClass::AntiCavalry, Domain::Land, 250, 1000, 4, 2, 55, 0, 0, 0, Some(TechnologyId::MetalCasting), None, None, Some(UnitKind::AntiTankCrew)),
    (UnitKind::SpecOps, "Spec Ops", UnitClass::Recon, Domain::Land, 520, 2080, 7, 3, 60, 65, 0, 2, Some(TechnologyId::Plastics), None, None, None),
    (UnitKind::ManAtArms, "Man-At-Arms", UnitClass::Melee, Domain::Land, 160, 640, 3, 2, 45, 0, 0, 0, Some(TechnologyId::Apprenticeship), None, Some(ResourceKind::Iron), Some(UnitKind::Musketman)),
    (UnitKind::Trebuchet, "Trebuchet", UnitClass::Siege, Domain::Land, 200, 800, 3, 2, 35, 0, 45, 2, Some(TechnologyId::MilitaryEngineering), None, None, Some(UnitKind::Bombard)),
    (UnitKind::LineInfantry, "Line Infantry", UnitClass::Melee, Domain::Land, 360, 1440, 5, 2, 65, 0, 0, 0, Some(TechnologyId::MilitaryScience), None, Some(ResourceKind::Niter), Some(UnitKind::Infantry)),
    (UnitKind::GiantDeathRobot, "Giant Death Robot", UnitClass::GiantDeathRobot, Domain::Land, 1500, 6000, 15, 5, 130, 120, 0, 3, Some(TechnologyId::Robotics), None, Some(ResourceKind::Uranium), None),
];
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
            id,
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
                    repair: matches!(id, UnitKind::Builder | UnitKind::MilitaryEngineer),
                    clear_features: if matches!(id, UnitKind::Builder | UnitKind::MilitaryEngineer)
                    {
                        vec![
                            crate::model::Feature::Woods,
                            crate::model::Feature::Rainforest,
                            crate::model::Feature::Marsh,
                        ]
                    } else {
                        Vec::new()
                    },
                    clean_fallout: matches!(id, UnitKind::Builder | UnitKind::MilitaryEngineer),
                    survives_last_charge: false,
                },
                can_paradrop: id == UnitKind::SpecOps,
                can_fight_while_embarked: id == UnitKind::GiantDeathRobot,
                attack_modes: {
                    let mut modes =
                        crate::rules::ordinary_attack_modes(class, melee, ranged, bombard);
                    if id == UnitKind::GiantDeathRobot {
                        modes.push(crate::rules::AttackMode::Melee);
                    }
                    modes
                },
                start_movement_bonus: (id == UnitKind::HeavyChariot).then_some(
                    crate::rules::StartMovementBonus {
                        condition: crate::rules::StartMovementCondition::OpenTerrain,
                        amount: 1,
                    },
                ),
                support_modifier: match id {
                    UnitKind::Medic | UnitKind::SupplyConvoy => {
                        let mut operations = vec![Operation::Add(Value::Healing(20))];
                        if id == UnitKind::SupplyConvoy {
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
                    UnitKind::ObservationBalloon | UnitKind::Drone => {
                        let mut operations =
                            vec![Operation::Add(Value::SiegeRange(STOCK_SIEGE_SUPPORT_RANGE))];
                        if id == UnitKind::Drone {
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
                    UnitKind::Settler => 3,
                    UnitKind::Biplane | UnitKind::Fighter | UnitKind::Bomber => 4,
                    UnitKind::JetFighter | UnitKind::JetBomber => 5,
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
                    UnitKind::Builder => 3,
                    UnitKind::MilitaryEngineer => 2,
                    _ => 0,
                },
                can_found: id == UnitKind::Settler,
                can_improve: id == UnitKind::Builder,
                can_harvest_resources: matches!(id, UnitKind::Builder | UnitKind::MilitaryEngineer),
                can_remove_improvements: matches!(
                    id,
                    UnitKind::Builder | UnitKind::MilitaryEngineer
                ),
                can_trade: id == UnitKind::Trader,
                upgrades_to: upgrade,
                required_local_building: (id == UnitKind::MilitaryEngineer)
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
                id,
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
        (UnitKind::Slinger, TechnologyId::Machinery),
        (UnitKind::Warrior, TechnologyId::Gunpowder),
        (UnitKind::Spearman, TechnologyId::MetalCasting),
        (UnitKind::Swordsman, TechnologyId::ReplaceableParts),
        (UnitKind::Horseman, TechnologyId::SyntheticMaterials),
        (UnitKind::HeavyChariot, TechnologyId::Combustion),
        (UnitKind::Archer, TechnologyId::Ballistics),
        (UnitKind::Catapult, TechnologyId::Steel),
        (UnitKind::Crossbowman, TechnologyId::AdvancedBallistics),
        (UnitKind::Knight, TechnologyId::Composites),
        (UnitKind::Pikeman, TechnologyId::Composites),
        (UnitKind::Musketman, TechnologyId::AdvancedBallistics),
        (UnitKind::Bombard, TechnologyId::GuidanceSystems),
        (UnitKind::FieldCannon, TechnologyId::Telecommunications),
        (UnitKind::Infantry, TechnologyId::Satellites),
        (UnitKind::Galley, TechnologyId::SteamPower),
        (UnitKind::Quadrireme, TechnologyId::Steel),
        (UnitKind::Caravel, TechnologyId::CombinedArms),
        (UnitKind::Frigate, TechnologyId::Lasers),
        (UnitKind::Privateer, TechnologyId::Lasers),
        (UnitKind::Courser, TechnologyId::SyntheticMaterials),
        (UnitKind::Cuirassier, TechnologyId::Combustion),
        (UnitKind::PikeAndShot, TechnologyId::CombinedArms),
        (UnitKind::ManAtArms, TechnologyId::Gunpowder),
        (UnitKind::Trebuchet, TechnologyId::Steel),
        (UnitKind::LineInfantry, TechnologyId::ReplaceableParts),
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_technology = Some(technology);
    }
    for (kind, civic) in [
        (UnitKind::BatteringRam, CivicId::CivilEngineering),
        (UnitKind::SiegeTower, CivicId::CivilEngineering),
    ] {
        rules.units.get_mut(kind).unwrap().obsolete_civic = Some(civic);
    }
}
