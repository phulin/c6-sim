//! Stock unit identities and compiled recruitment rules.
use super::{
    Ruleset, UnitAcquisition, UnitDef,
    compiled_construction::{CompiledConstruction, ResearchCompletions, ResearchPrerequisites},
    stock_kinds::{KindMap, stock_kind},
};
use crate::{
    civilization::{self, UniqueContent},
    model::Player,
    research::membership::TechnologyId,
};

stock_kind!(
    /// A stock unit definition. Unit instances have a separate UnitId.
    UnitKind, "unit" {
        AircraftCarrier = "aircraft_carrier",
        AntiAirGun = "anti_air_gun",
        AntiTankCrew = "anti_tank_crew",
        Apostle = "apostle",
        Archaeologist = "archaeologist",
        Archer = "archer",
        Artillery = "artillery",
        BarbarianHorseArcher = "barbarian_horse_archer",
        BarbarianHorseman = "barbarian_horseman",
        BarbaryCorsair = "barbary_corsair",
        BatteringRam = "battering_ram",
        Battleship = "battleship",
        Berserker = "berserker",
        Biplane = "biplane",
        Bireme = "bireme",
        BlackArmy = "black_army",
        Bombard = "bombard",
        Bomber = "bomber",
        Builder = "builder",
        Caravel = "caravel",
        Carolean = "carolean",
        Catapult = "catapult",
        Cavalry = "cavalry",
        ComandanteGeneral = "comandante_general",
        Conquistador = "conquistador",
        Cossack = "cossack",
        Courser = "courser",
        Crossbowman = "crossbowman",
        CrouchingTiger = "crouching_tiger",
        Cuirassier = "cuirassier",
        DeZevenProvincien = "de_zeven_provincien",
        Destroyer = "destroyer",
        Digger = "digger",
        Domrey = "domrey",
        Dromon = "dromon",
        Drone = "drone",
        EagleWarrior = "eagle_warrior",
        FieldCannon = "field_cannon",
        Fighter = "fighter",
        Frigate = "frigate",
        Gaesatae = "gaesatae",
        Galley = "galley",
        GardeImperiale = "garde_imperiale",
        GiantDeathRobot = "giant_death_robot",
        GreatAdmiral = "great_admiral",
        GreatArtist = "great_artist",
        GreatEngineer = "great_engineer",
        GreatGeneral = "great_general",
        GreatMerchant = "great_merchant",
        GreatMusician = "great_musician",
        GreatProphet = "great_prophet",
        GreatScientist = "great_scientist",
        GreatWriter = "great_writer",
        Guru = "guru",
        HeavyChariot = "heavy_chariot",
        Helicopter = "helicopter",
        Hetairoi = "hetairoi",
        Highlander = "highlander",
        Hoplite = "hoplite",
        Horseman = "horseman",
        Hulche = "hulche",
        Huszar = "huszar",
        Hwacha = "hwacha",
        Hypaspist = "hypaspist",
        Immortal = "immortal",
        Impi = "impi",
        Infantry = "infantry",
        Inquisitor = "inquisitor",
        Ironclad = "ironclad",
        Janissary = "janissary",
        JetBomber = "jet_bomber",
        JetFighter = "jet_fighter",
        Jong = "jong",
        Keshig = "keshig",
        Khevsur = "khevsur",
        Knight = "knight",
        Legion = "legion",
        LineInfantry = "line_infantry",
        Llanero = "llanero",
        MachineGun = "machine_gun",
        MalonRaider = "malon_raider",
        Mamluk = "mamluk",
        ManAtArms = "man_at_arms",
        MandekaluCavalry = "mandekalu_cavalry",
        MaryannuChariotArcher = "maryannu_chariot_archer",
        MechanizedInfantry = "mechanized_infantry",
        Medic = "medic",
        MilitaryEngineer = "military_engineer",
        MinasGeraes = "minas_geraes",
        MissileCruiser = "missile_cruiser",
        Missionary = "missionary",
        MobileSam = "mobile_sam",
        ModernArmor = "modern_armor",
        ModernAt = "modern_at",
        Mountie = "mountie",
        Musketman = "musketman",
        Naturalist = "naturalist",
        Nau = "nau",
        NgaoMbeba = "ngao_mbeba",
        Nihang = "nihang",
        NuclearSubmarine = "nuclear_submarine",
        ObservationBalloon = "observation_balloon",
        Okihtcitaw = "okihtcitaw",
        OromoCavalry = "oromo_cavalry",
        P51Mustang = "p51_mustang",
        PikeAndShot = "pike_and_shot",
        Pikeman = "pikeman",
        PitatiArcher = "pitati_archer",
        Privateer = "privateer",
        Quadrireme = "quadrireme",
        Ranger = "ranger",
        Redcoat = "redcoat",
        RockBand = "rock_band",
        RocketArtillery = "rocket_artillery",
        RoughRider = "rough_rider",
        SabumKibittum = "sabum_kibittum",
        SakaHorseArcher = "saka_horse_archer",
        Samurai = "samurai",
        Scout = "scout",
        SeaDog = "sea_dog",
        Settler = "settler",
        SiegeTower = "siege_tower",
        Skirmisher = "skirmisher",
        Slinger = "slinger",
        Spearman = "spearman",
        SpecOps = "spec_ops",
        Spy = "spy",
        Submarine = "submarine",
        SupplyConvoy = "supply_convoy",
        Swordsman = "swordsman",
        Tagma = "tagma",
        Tank = "tank",
        Toa = "toa",
        Trader = "trader",
        Trebuchet = "trebuchet",
        UBoat = "u_boat",
        Varu = "varu",
        VikingLongship = "viking_longship",
        VoiChien = "voi_chien",
        WarCart = "war_cart",
        Warakaq = "warakaq",
        Warrior = "warrior",
        WarriorMonk = "warrior_monk",
        WingedHussar = "winged_hussar",
    }
);

impl Default for UnitKind {
    fn default() -> Self {
        Self::Warrior
    }
}

/// Unit definitions stored in lexical stock-key order.
pub type UnitCatalog = KindMap<UnitKind, UnitDef>;

pub(crate) struct CompiledUnits<'r> {
    entries: KindMap<UnitKind, UnitType<'r>>,
    research: Vec<Vec<UnitResearch>>,
    strategic_research: Vec<(UnitKind, TechnologyId)>,
    missing_bases: KindMap<UnitKind, Vec<UnitReplacement<'r>>>,
}

pub(crate) fn strategic_research_technology(unit: &UnitDef) -> Option<TechnologyId> {
    if unit.acquisition == UnitAcquisition::Trainable && unit.resource_cost.is_some() {
        unit.requirements.technology
    } else {
        None
    }
}

pub(crate) struct UnitType<'r> {
    pub(crate) definition: &'r UnitDef,
    pub(super) resource: Option<crate::model::ResourceKind>,
    research_group: usize,
    unique: Option<&'r UniqueContent>,
    replacements: Vec<UnitReplacement<'r>>,
}

type UnitReplacement<'r> = (UnitKind, &'r UniqueContent);

pub(crate) struct CompiledUnitAccess<'a, 'r, 'p> {
    units: &'a CompiledUnits<'r>,
    player: &'p Player,
    research: ResearchCompletions<'p>,
}

impl<'r> CompiledUnitAccess<'_, 'r, '_> {
    pub(crate) fn entry_for(&self, kind: UnitKind) -> Option<(UnitKind, &UnitType<'r>)> {
        self.units.get(kind).map(|entry| (kind, entry))
    }

    pub(crate) fn upgrade(&self, entry: &UnitType<'_>) -> Option<(UnitKind, &UnitType<'r>)> {
        let base = entry.definition.upgrades_to?;
        let target = match self.units.get(base) {
            Some(entry) => entry.replacement_for(base, self.player),
            None => first_replacement(self.units.missing_bases.get(base)?, self.player)?.0,
        };
        self.entry_for(target)
    }

    pub(crate) fn research_status(&self, id: UnitKind, entry: &UnitType<'_>) -> (bool, bool) {
        let group = &self.units.research[id.index() / u64::BITS as usize][entry.research_group];
        (
            group.unlock.met(&self.research),
            group.obsolete.any_completed(&self.research),
        )
    }

    pub(crate) fn available_to_owner(&self, id: UnitKind, entry: &UnitType<'_>) -> bool {
        entry.available_to(id, self.player)
    }

    pub(crate) fn resource_requirement_met(&self, entry: &UnitType<'_>) -> bool {
        entry
            .resource
            .is_none_or(|kind| crate::query::has_resource(self.player, kind))
    }
}

fn first_replacement<'a, 'r>(
    replacements: &'a [UnitReplacement<'r>],
    player: &Player,
) -> Option<&'a UnitReplacement<'r>> {
    // The first owned replacement in lexical order wins, even if it has no definition.
    replacements
        .iter()
        .find(|(_, unique)| civilization::owns(player, unique))
}

// Within each consecutive block of 64 dense IDs, definitions with the same
// research requirements share one test. Bit order preserves catalog order.
struct UnitResearch {
    unlock: ResearchPrerequisites,
    obsolete: ResearchPrerequisites,
    mask: u64,
}

impl<'r> CompiledUnits<'r> {
    pub(super) fn new(rules: &'r Ruleset, construction: &CompiledConstruction<'r>) -> Self {
        let mut research: Vec<Vec<UnitResearch>> =
            (0..UnitKind::ALL.len().div_ceil(u64::BITS as usize))
                .map(|_| Vec::new())
                .collect();
        let mut entries = KindMap::new();
        let mut strategic_research = Vec::new();
        for (kind, definition) in rules.units.iter() {
            if let Some(technology) = strategic_research_technology(definition) {
                strategic_research.push((kind, technology));
            }
            let block = &mut research[kind.index() / u64::BITS as usize];
            let bit = kind.index() % u64::BITS as usize;
            let unlock = construction.compile_research(
                definition.requirements.technology,
                definition.requirements.civic,
            );
            let obsolete = construction.compile_research(
                definition.obsolete_technology,
                definition.obsolete_civic,
            );
            let mask = 1 << bit;
            let research_group = if let Some(index) = block
                .iter()
                .position(|group| group.unlock == unlock && group.obsolete == obsolete)
            {
                block[index].mask |= mask;
                index
            } else {
                let index = block.len();
                block.push(UnitResearch {
                    unlock,
                    obsolete,
                    mask,
                });
                index
            };
            entries.insert(
                kind,
                UnitType {
                    definition,
                    resource: definition.requirements.resource,
                    research_group,
                    unique: None,
                    replacements: Vec::new(),
                },
            );
        }
        let mut missing_bases = KindMap::new();
        for (kind, unique) in rules.unique_content.items.iter() {
            if let Some(entry) = entries.get_mut(kind) {
                entry.unique = Some(unique);
            }
            if let Some(base) = unique.replaces {
                if let Some(entry) = entries.get_mut(base) {
                    entry.replacements.push((kind, unique));
                } else {
                    missing_bases
                        .get_or_insert_with(base, Vec::new)
                        .push((kind, unique));
                }
            }
        }
        Self {
            entries,
            research,
            strategic_research,
            missing_bases,
        }
    }

    pub(super) fn access<'a, 'p>(
        &'a self,
        player: &'p Player,
        construction: &'a CompiledConstruction<'r>,
    ) -> CompiledUnitAccess<'a, 'r, 'p> {
        CompiledUnitAccess {
            units: self,
            player,
            research: construction.research_completions(player),
        }
    }

    pub(crate) fn get(&self, id: UnitKind) -> Option<&UnitType<'r>> {
        self.entries.get(id)
    }

    pub(crate) fn strategic_research_sources(&self) -> &[(UnitKind, TechnologyId)] {
        &self.strategic_research
    }

    pub(super) fn eligible_with_research<'a>(
        &'a self,
        research: &'a ResearchCompletions<'_>,
    ) -> impl Iterator<Item = UnitKind> + 'a {
        self.research
            .iter()
            .enumerate()
            .flat_map(move |(block, groups)| {
                let mut available = 0_u64;
                for group in groups {
                    if group.unlock.met(research) && !group.obsolete.any_completed(research) {
                        available |= group.mask;
                    }
                }
                std::iter::from_fn(move || {
                    if available == 0 {
                        return None;
                    }
                    let index = block * u64::BITS as usize + available.trailing_zeros() as usize;
                    available &= available - 1;
                    Some(UnitKind::ALL[index])
                })
            })
    }
}

impl UnitType<'_> {
    pub(crate) fn available_to(&self, id: UnitKind, player: &Player) -> bool {
        self.unique
            .is_none_or(|unique| unique.constructible && civilization::owns(player, unique))
            && self.replacement_for(id, player) == id
    }

    fn replacement_for(&self, id: UnitKind, player: &Player) -> UnitKind {
        first_replacement(&self.replacements, player).map_or(id, |(replacement, _)| *replacement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn stock_keys_preserve_lexical_order_and_round_trip() {
        let rules = Ruleset::stock();
        for pair in UnitKind::ALL.windows(2) {
            assert!(pair[0].as_str() < pair[1].as_str());
        }
        for kind in rules.units.keys() {
            let wire = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<UnitKind>(&wire).unwrap(), kind);
        }

        let named: BTreeMap<_, _> = rules
            .units
            .iter()
            .map(|(kind, def)| (kind.as_str(), def))
            .collect();
        let wire = serde_json::to_string(&named).unwrap();
        assert_eq!(serde_json::to_string(&rules.units).unwrap(), wire);
        let loaded: UnitCatalog = serde_json::from_str(&wire).unwrap();
        assert_eq!(serde_json::to_string(&loaded).unwrap(), wire);
        assert!(serde_json::from_str::<UnitKind>(r#""invented_unit""#).is_err());
    }

    #[test]
    fn kind_keeps_its_definition_across_partial_rulesets() {
        let first = UnitCatalog::from([
            (UnitKind::Scout, UnitDef::default()),
            (
                UnitKind::Warrior,
                UnitDef {
                    cost: 70,
                    ..UnitDef::default()
                },
            ),
        ]);
        let second = UnitCatalog::from([
            (
                UnitKind::Warrior,
                UnitDef {
                    cost: 90,
                    ..UnitDef::default()
                },
            ),
            (UnitKind::WarriorMonk, UnitDef::default()),
        ]);
        assert_eq!(first[UnitKind::Warrior].cost, 70);
        assert_eq!(second[UnitKind::Warrior].cost, 90);
        assert!(second.get(UnitKind::Scout).is_none());
    }
}
