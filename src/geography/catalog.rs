//! Immutable ordinary Gathering Storm/New Frontier natural-wonder definitions.
use crate::yields::Yields;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NaturalWonder {
    BermudaTriangle,
    ChocolateHills,
    CliffsOfDover,
    CraterLake,
    DeadSea,
    DelicateArch,
    EyeOfTheSahara,
    Eyjafjallajokull,
    FountainOfYouth,
    GalapagosIslands,
    GiantsCauseway,
    Gobustan,
    GreatBarrierReef,
    HaLongBay,
    IkKil,
    LakeRetba,
    Lysefjord,
    MatoTipila,
    Matterhorn,
    MountEverest,
    MountKilimanjaro,
    MountRoraima,
    MountVesuvius,
    Paititi,
    Pamukkale,
    Pantanal,
    Piopiotahi,
    SaharaElBeyda,
    TorresDelPaine,
    TsingyDeBemaraha,
    UbsunurHollow,
    Uluru,
    Yosemite,
    ZhangyeDanxia,
}

impl NaturalWonder {
    pub(crate) fn as_str(self) -> &'static str {
        definition(self).key
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        natural_wonder_defs()
            .iter()
            .find(|definition| definition.key == key)
            .map(|definition| definition.kind)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Habitat {
    Land,
    Desert,
    Tundra,
    Coast,
    Ocean,
    InlandLake,
    CoastalLand,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Single,
    Pair,
    Triangle,
    LineThree,
    Diamond,
}
impl Shape {
    pub fn offsets(self) -> &'static [(i32, i32)] {
        match self {
            Self::Single => &[(0, 0)],
            Self::Pair => &[(0, 0), (1, 0)],
            Self::Triangle => &[(0, 0), (1, 0), (0, 1)],
            Self::LineThree => &[(0, 0), (1, 0), (2, 0)],
            Self::Diamond => &[(0, 0), (1, 0), (0, 1), (1, 1)],
        }
    }
}
#[derive(Clone, Debug)]
pub struct NaturalWonderDef {
    pub kind: NaturalWonder,
    pub key: &'static str,
    pub shape: Shape,
    pub habitat: Habitat,
    pub passable: bool,
    pub yields: Yields,
    pub adjacent_yields: Yields,
    pub adjacent_appeal: i16,
    pub freshwater: bool,
    pub mountain: bool,
}
fn y(v: [i32; 6]) -> Yields {
    Yields {
        food: v[0] * 100,
        production: v[1] * 100,
        gold: v[2] * 100,
        science: v[3] * 100,
        culture: v[4] * 100,
        faith: v[5] * 100,
    }
}
fn build_defs() -> Vec<NaturalWonderDef> {
    use Habitat::*;
    use NaturalWonder::*;
    use Shape::*;
    // Fixed arrays are Food, Production, Gold, Science, Culture, Faith.
    let rows = [
        (
            BermudaTriangle,
            "bermuda_triangle",
            Triangle,
            Ocean,
            true,
            [0, 0, 0, 0, 0, 0],
            [0, 0, 0, 5, 0, 0],
        ),
        (
            ChocolateHills,
            "chocolate_hills",
            Diamond,
            Land,
            true,
            [1, 2, 0, 1, 0, 0],
            [0; 6],
        ),
        (
            CliffsOfDover,
            "cliffs_of_dover",
            Pair,
            CoastalLand,
            true,
            [2, 0, 3, 0, 3, 0],
            [0; 6],
        ),
        (
            CraterLake,
            "crater_lake",
            Single,
            InlandLake,
            true,
            [0, 0, 0, 1, 0, 5],
            [0; 6],
        ),
        (
            DeadSea,
            "dead_sea",
            Pair,
            InlandLake,
            true,
            [0, 0, 0, 0, 2, 2],
            [0; 6],
        ),
        (
            DelicateArch,
            "delicate_arch",
            Single,
            Desert,
            false,
            [0; 6],
            [0, 0, 1, 0, 0, 2],
        ),
        (
            EyeOfTheSahara,
            "eye_of_the_sahara",
            Triangle,
            Desert,
            true,
            [0, 2, 0, 1, 0, 0],
            [0; 6],
        ),
        (
            Eyjafjallajokull,
            "eyjafjallajokull",
            Pair,
            Tundra,
            false,
            [0; 6],
            [1, 0, 0, 0, 1, 0],
        ),
        (
            FountainOfYouth,
            "fountain_of_youth",
            Single,
            Land,
            true,
            [0, 0, 0, 4, 0, 4],
            [0; 6],
        ),
        (
            GalapagosIslands,
            "galapagos_islands",
            Pair,
            Coast,
            false,
            [0; 6],
            [0, 0, 0, 2, 0, 0],
        ),
        (
            GiantsCauseway,
            "giants_causeway",
            Pair,
            CoastalLand,
            false,
            [0; 6],
            [0, 0, 0, 0, 1, 0],
        ),
        (
            Gobustan,
            "gobustan",
            Triangle,
            Land,
            true,
            [0, 1, 0, 0, 3, 0],
            [0; 6],
        ),
        (
            GreatBarrierReef,
            "great_barrier_reef",
            Pair,
            Coast,
            true,
            [3, 0, 0, 2, 0, 0],
            [0; 6],
        ),
        (
            HaLongBay,
            "ha_long_bay",
            Pair,
            Coast,
            true,
            [1, 1, 0, 0, 2, 0],
            [0; 6],
        ),
        (IkKil, "ik_kil", Single, Land, false, [0; 6], [0; 6]),
        (
            LakeRetba,
            "lake_retba",
            Pair,
            InlandLake,
            true,
            [0, 1, 2, 0, 2, 0],
            [0; 6],
        ),
        (
            Lysefjord,
            "lysefjord",
            Triangle,
            CoastalLand,
            false,
            [0; 6],
            [0, 1, 0, 0, 0, 0],
        ),
        (
            MatoTipila,
            "mato_tipila",
            Single,
            Land,
            false,
            [0; 6],
            [0, 1, 0, 0, 0, 1],
        ),
        (
            Matterhorn,
            "matterhorn",
            Single,
            Land,
            false,
            [0; 6],
            [0, 0, 0, 0, 1, 0],
        ),
        (
            MountEverest,
            "mount_everest",
            Triangle,
            Land,
            false,
            [0; 6],
            [0, 0, 0, 0, 0, 1],
        ),
        (
            MountKilimanjaro,
            "mount_kilimanjaro",
            Single,
            Land,
            false,
            [0; 6],
            [2, 0, 0, 0, 0, 0],
        ),
        (
            MountRoraima,
            "mount_roraima",
            Diamond,
            Land,
            false,
            [0; 6],
            [0, 0, 0, 1, 0, 1],
        ),
        (
            MountVesuvius,
            "mount_vesuvius",
            Single,
            Land,
            false,
            [0; 6],
            [0, 1, 0, 0, 0, 0],
        ),
        (
            Paititi,
            "paititi",
            Triangle,
            Land,
            false,
            [0; 6],
            [0, 0, 3, 0, 2, 0],
        ),
        (Pamukkale, "pamukkale", Pair, Land, false, [0; 6], [0; 6]),
        (
            Pantanal,
            "pantanal",
            Diamond,
            Land,
            true,
            [2, 0, 0, 0, 2, 0],
            [0; 6],
        ),
        (
            Piopiotahi,
            "piopiotahi",
            Triangle,
            CoastalLand,
            false,
            [0; 6],
            [0, 0, 1, 0, 1, 0],
        ),
        (
            SaharaElBeyda,
            "sahara_el_beyda",
            Diamond,
            Desert,
            true,
            [0, 0, 4, 1, 1, 0],
            [0; 6],
        ),
        (
            TorresDelPaine,
            "torres_del_paine",
            Pair,
            Land,
            false,
            [0; 6],
            [0; 6],
        ),
        (
            TsingyDeBemaraha,
            "tsingy_de_bemaraha",
            Single,
            Land,
            false,
            [0; 6],
            [0, 0, 0, 1, 1, 0],
        ),
        (
            UbsunurHollow,
            "ubsunur_hollow",
            Diamond,
            Tundra,
            true,
            [1, 1, 0, 0, 0, 2],
            [0; 6],
        ),
        (
            Uluru,
            "uluru",
            Single,
            Desert,
            false,
            [0; 6],
            [0, 0, 0, 0, 2, 2],
        ),
        (
            Yosemite,
            "yosemite",
            Pair,
            Land,
            false,
            [0; 6],
            [1, 0, 1, 1, 0, 0],
        ),
        (
            ZhangyeDanxia,
            "zhangye_danxia",
            LineThree,
            Land,
            false,
            [0; 6],
            [0; 6],
        ),
    ];
    rows.into_iter()
        .map(
            |(kind, key, shape, habitat, passable, tile, adj)| NaturalWonderDef {
                kind,
                key,
                shape,
                habitat,
                passable,
                yields: y(tile),
                adjacent_yields: y(adj),
                adjacent_appeal: if matches!(kind, CliffsOfDover | Uluru) {
                    4
                } else {
                    2
                },
                freshwater: matches!(kind, CraterLake | FountainOfYouth | Pamukkale | IkKil),
                mountain: matches!(
                    kind,
                    Matterhorn
                        | MountEverest
                        | MountKilimanjaro
                        | MountRoraima
                        | MountVesuvius
                        | Eyjafjallajokull
                        | TorresDelPaine
                        | Yosemite
                        | ZhangyeDanxia
                ),
            },
        )
        .collect()
}
pub fn natural_wonder_defs() -> &'static [NaturalWonderDef] {
    static CATALOG: std::sync::OnceLock<Vec<NaturalWonderDef>> = std::sync::OnceLock::new();
    CATALOG.get_or_init(build_defs).as_slice()
}
pub fn definition(kind: NaturalWonder) -> &'static NaturalWonderDef {
    natural_wonder_defs()
        .iter()
        .find(|d| d.kind == kind)
        .expect("complete catalog")
}
impl NaturalWonderDef {
    pub fn source_url(&self) -> String {
        use NaturalWonder::*;
        let slug = match self.kind {
            ChocolateHills => "chocolatehills",
            CliffsOfDover => "cliffs_dover",
            GalapagosIslands => "galapagos",
            GreatBarrierReef => "barrier_reef",
            IkKil => "ikkil",
            Lysefjord => "lysefjorden",
            MatoTipila => "devilstower",
            MountEverest => "everest",
            MountKilimanjaro => "kilimanjaro",
            MountRoraima => "roraima",
            MountVesuvius => "vesuvius",
            SaharaElBeyda => "whitedesert",
            TsingyDeBemaraha => "tsingy",
            _ => self.key,
        };
        format!("https://www.civilopedia.net/en-US/gathering-storm/features/feature_{slug}/")
    }
}
