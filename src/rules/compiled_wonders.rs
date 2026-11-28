//! Stock world wonder identities and the compiled world wonder table.
use super::{
    Ruleset, WonderDef,
    compiled_construction::{CompiledConstruction, Prerequisites},
    stock_kinds::{KindMap, stock_kind},
};
use crate::{model::Era, setup::start_era::wonder_era};

stock_kind!(
    /// A stock world wonder.
    WonderKind, "wonder" {
        Alhambra = "alhambra",
        AmundsenScottResearchStation = "amundsen_scott_research_station",
        AngkorWat = "angkor_wat",
        Apadana = "apadana",
        BigBen = "big_ben",
        Biosphere = "biosphere",
        BolshoiTheatre = "bolshoi_theatre",
        Broadway = "broadway",
        CasaDeContratacion = "casa_de_contratacion",
        ChichenItza = "chichen_itza",
        Colosseum = "colosseum",
        Colossus = "colossus",
        CristoRedentor = "cristo_redentor",
        EiffelTower = "eiffel_tower",
        EstadioDoMaracana = "estadio_do_maracana",
        Etemenanki = "etemenanki",
        ForbiddenCity = "forbidden_city",
        GoldenGateBridge = "golden_gate_bridge",
        GreatBath = "great_bath",
        GreatLibrary = "great_library",
        GreatLighthouse = "great_lighthouse",
        GreatZimbabwe = "great_zimbabwe",
        HagiaSophia = "hagia_sophia",
        HangingGardens = "hanging_gardens",
        Hermitage = "hermitage",
        HueyTeocalli = "huey_teocalli",
        JebelBarkal = "jebel_barkal",
        KilwaKisiwani = "kilwa_kisiwani",
        KotokuIn = "kotoku_in",
        MachuPicchu = "machu_picchu",
        MahabodhiTemple = "mahabodhi_temple",
        MausoleumAtHalicarnassus = "mausoleum_at_halicarnassus",
        MeenakshiTemple = "meenakshi_temple",
        MontStMichel = "mont_st_michel",
        Oracle = "oracle",
        Orszaghaz = "orszaghaz",
        OxfordUniversity = "oxford_university",
        PanamaCanal = "panama_canal",
        Petra = "petra",
        PotalaPalace = "potala_palace",
        Pyramids = "pyramids",
        RuhrValley = "ruhr_valley",
        StBasilsCathedral = "st_basils_cathedral",
        StatueOfLiberty = "statue_of_liberty",
        StatueOfZeus = "statue_of_zeus",
        Stonehenge = "stonehenge",
        SydneyOperaHouse = "sydney_opera_house",
        TajMahal = "taj_mahal",
        TempleOfArtemis = "temple_of_artemis",
        TerracottaArmy = "terracotta_army",
        TorreDeBelem = "torre_de_belem",
        UniversityOfSankore = "university_of_sankore",
        VenetianArsenal = "venetian_arsenal",
    }
);

pub(crate) struct CompiledWonders<'r> {
    entries: KindMap<WonderKind, WonderType<'r>>,
}

pub(super) struct WonderType<'r> {
    pub(super) definition: &'r WonderDef,
    pub(super) requirements: Prerequisites<'r>,
    pub(super) era: Era,
}

impl<'r> CompiledWonders<'r> {
    pub(super) fn new(rules: &'r Ruleset, construction: &CompiledConstruction<'r>) -> Self {
        Self {
            entries: rules
                .wonders
                .iter()
                .map(|(kind, definition)| {
                    (
                        kind,
                        WonderType {
                            definition,
                            requirements: construction.compile(&definition.requirements),
                            era: wonder_era(rules, definition),
                        },
                    )
                })
                .collect(),
        }
    }

    pub(super) fn entry_for(&self, kind: WonderKind) -> Option<&WonderType<'r>> {
        self.entries.get(kind)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (WonderKind, &WonderType<'r>)> {
        self.entries.iter()
    }
}
