//! Contextual, public-Civilopedia-based mechanics. This remains an approximate simulator.
//! Identity checks are confined to catalog installation; gameplay dispatches typed abilities.
use super::{Ability, abilities};
use crate::civilization::is_district;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::rules::{CivilizationKind, LeaderKind};
use crate::{ids::*, model::*, rules::*, yields::Yields};
use serde::{Deserialize, Serialize};

macro_rules! rule_traits {
    ($($variant:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Trait {
            $($variant),+
        }

        const TRAIT_COUNT: usize = [$(stringify!($variant)),+].len();
    };
}

rule_traits! {
    MeijiRestoration,
    GroteRivieren,
    LandDownUnder,
    Amazon,
    GreatNusantara,
    Seowon,
    Observatory,
    Hansa,
    Acropolis,
    SongsOfJeli,
    Mita,
    Mana,
    Mayab,
    IxMutalAjaw,
    GrandTour,
    Iteru,
    NineDragonRiverDelta,
    FreeImperialCities,
    PlatosRepublic,
    FoundingFathers,
    GoldenLiberty,
    Barbarossa,
    KublaiKhan,
    Kupe,
    ExaltedGoddess,
    Yongle,
    LastBestWest,
    BullMoose,
    StrengthInUnity,
    AgeOfSteam,
    QhapaqNan,
    SahelMerchants,
    GrandEmbassy,
    LastProphet,
    FiveSuns,
    EnumaAnuEnlil,
    Taxis,
    FourFacesPeace,
    Nihithaw,
    WorkshopWorld,
    AksumiteLegacy,
    Hallstatt,
    EjercitoPatriota,
    PearlDanube,
    Dharma,
    GrandBarays,
    Nkisi,
    HellenisticFusion,
    Toqui,
    Ortoo,
    Knarr,
    TaSeti,
    GreatTurkishBombard,
    Satrapies,
    MediterraneanColonies,
    CasaIndia,
    RoadsRome,
    MotherRussia,
    ScottishEnlightenment,
    PeopleSteppe,
    TreasureFleet,
    EpicQuest,
    NobelPrize,
    Isibongo,
    RoughRider,
    Emancipation,
    Righteousness,
    Victorious,
    CitadelCivilization,
    GiftsTlatoani,
    NinuIluSirum,
    Magnanimous,
    Porphyrogennetos,
    Metanoia,
    MandateHeaven,
    ThirtySixStratagems,
    Entrapment,
    FavorableTerms,
    MediterraneanBride,
    ArrivalHapi,
    AbuSimbel,
    PaxBritannica,
    DrakeLegacy,
    CourtLove,
    CouncilMinisters,
    FlyingSquadron,
    Magnificences,
    KingEburones,
    GloryWorld,
    SwanKing,
    CampanaAdmirable,
    SurroundedGlory,
    Thermopylae,
    RavenKing,
    Satyagraha,
    Arthashastra,
    DivineWind,
    Bakuhan,
    MonasteriesKing,
    ReligiousConvert,
    NdongoMatamba,
    Hwarang,
    Hangul,
    WorldsEnd,
    Sogolon,
    SwiftHawk,
    MongolHorde,
    RadioOranje,
    ThunderboltNorth,
    VarangianGuard,
    KandakeMeroe,
    GrandVizier,
    Magnificent,
    FallBabylon,
    SwordPersia,
    FounderCarthage,
    LithuanianUnion,
    PortaCerco,
    VeniVidiVici,
    Bannockburn,
    KillerCyrus,
    ElEscorial,
    Enkidu,
    MinervaNorth,
    DriveAggressors,
    Amabutho,
}
pub(crate) fn has(r: &Ruleset, p: &Player, t: Trait) -> bool {
    abilities(r, p).any(|a| matches!(a, Ability::Rule(rule) if *rule == t))
}

/// Resolve the player's ability sources at most once across related checks.
pub(crate) fn trait_check<'a>(r: &'a Ruleset, p: &'a Player) -> impl Fn(Trait) -> bool + 'a {
    let sources = std::cell::LazyCell::new(|| super::ability_sources(r, p));
    move |t| has_in_sources(&sources, t)
}
fn has_in_sources(sources: &[&[Ability]; 2], t: Trait) -> bool {
    sources
        .iter()
        .flat_map(|source| source.iter())
        .any(|ability| matches!(ability, Ability::Rule(rule) if *rule == t))
}

/// Rule membership from the live ability definitions for one yield read.
pub(crate) struct RuleTraits(u128);

impl RuleTraits {
    pub(crate) fn new(rules: &Ruleset, player: &Player) -> Self {
        Self::from_sources(super::ability_sources(rules, player))
    }

    pub(crate) fn from_sources(sources: [&[Ability]; 2]) -> Self {
        let mut bits = 0;
        for source in sources {
            for ability in source {
                if let Ability::Rule(rule) = ability {
                    bits |= Self::bit(*rule);
                }
            }
        }
        Self(bits)
    }

    fn bit(rule: Trait) -> u128 {
        const { assert!(TRAIT_COUNT <= u128::BITS as usize) };
        1 << rule as u32
    }

    #[inline]
    pub(crate) fn contains(&self, rule: Trait) -> bool {
        self.0 & Self::bit(rule) != 0
    }
}

fn y(food: i32, production: i32, gold: i32, science: i32, culture: i32, faith: i32) -> Yields {
    Yields {
        food: food.saturating_mul(100),
        production: production.saturating_mul(100),
        gold: gold.saturating_mul(100),
        science: science.saturating_mul(100),
        culture: culture.saturating_mul(100),
        faith: faith.saturating_mul(100),
    }
}
/// Called once after the base catalog and unique replacements have been installed.
pub fn install(r: &mut Ruleset) {
    super::complete::install(r);
    use Trait::*;
    for (id, traits) in [
        (CivilizationKind::Japan, vec![MeijiRestoration]),
        (CivilizationKind::Netherlands, vec![GroteRivieren]),
        (CivilizationKind::Australia, vec![LandDownUnder]),
        (CivilizationKind::Brazil, vec![Amazon]),
        (CivilizationKind::Indonesia, vec![GreatNusantara]),
        (CivilizationKind::Korea, vec![Seowon]),
        (CivilizationKind::Maya, vec![Mayab, Observatory]),
        (CivilizationKind::Germany, vec![FreeImperialCities, Hansa]),
        (CivilizationKind::Greece, vec![PlatosRepublic, Acropolis]),
        (CivilizationKind::Mali, vec![SongsOfJeli]),
        (CivilizationKind::Inca, vec![Mita]),
        (CivilizationKind::Maori, vec![Mana]),
        (CivilizationKind::France, vec![GrandTour]),
        (CivilizationKind::Egypt, vec![Iteru]),
        (CivilizationKind::Vietnam, vec![NineDragonRiverDelta]),
        (CivilizationKind::America, vec![FoundingFathers]),
        (CivilizationKind::Poland, vec![GoldenLiberty]),
        (CivilizationKind::Georgia, vec![StrengthInUnity]),
    ] {
        if let Some(c) = r.civilizations.get_mut(id) {
            c.abilities.extend(traits.into_iter().map(Ability::Rule));
        }
    }
    for (id, traits) in [
        (LeaderKind::LadySixSky, vec![IxMutalAjaw]),
        (LeaderKind::FrederickBarbarossa, vec![Barbarossa]),
        (LeaderKind::KublaiKhan, vec![KublaiKhan]),
        (LeaderKind::Kupe, vec![Kupe]),
        (LeaderKind::Gitarja, vec![ExaltedGoddess]),
        (LeaderKind::Yongle, vec![Yongle]),
        (LeaderKind::WilfridLaurier, vec![LastBestWest]),
        (LeaderKind::TeddyRoosevelt, vec![BullMoose]),
        (LeaderKind::VictoriaSteam, vec![AgeOfSteam]),
        (LeaderKind::Pachacuti, vec![QhapaqNan]),
        (LeaderKind::MansaMusa, vec![SahelMerchants]),
        (LeaderKind::Peter, vec![GrandEmbassy]),
    ] {
        if let Some(l) = r.leaders.get_mut(id) {
            l.abilities.extend(traits.into_iter().map(Ability::Rule));
        }
    }
    // Only rewrite the trait's own outstanding portions; generic unique-content gaps remain.
    for (id, gap) in [
        (
            CivilizationKind::Korea,
            "Three Kingdoms mine/farm yields and Seowon adjacency implemented; unique placement restrictions remain unsupported",
        ),
        (
            CivilizationKind::Japan,
            "Meiji Restoration implemented within simulator district adjacency rules",
        ),
        (
            CivilizationKind::Australia,
            "Land Down Under: pasture culture bombs unsupported",
        ),
        (
            CivilizationKind::Brazil,
            "Amazon: rainforest appeal and great-person refunds unsupported",
        ),
        (
            CivilizationKind::Indonesia,
            "Great Nusantara: coastal Entertainment Complex amenities unsupported",
        ),
        (
            CivilizationKind::Germany,
            "Free Imperial Cities implemented; Hansa detailed resource/aqueduct adjacency uses bounded simulator features",
        ),
        (
            CivilizationKind::Greece,
            "Plato's Republic implemented; Acropolis adjacency implemented",
        ),
        (
            CivilizationKind::Mali,
            "Songs of the Jeli: Commercial Hub building faith purchases unsupported",
        ),
        (
            CivilizationKind::Inca,
            "Mit'a mountain working/yields implemented; mountain tunnels are a separate infrastructure gap",
        ),
        (
            CivilizationKind::Maori,
            "Mana: ocean start/access, starting technologies and embarkation have bounded simulator support; resource harvesting and Great Writer restrictions implemented; unimproved feature production and civic scaling implemented",
        ),
        (
            CivilizationKind::Maya,
            "Mayab: farm production for Observatory unsupported; housing, farm gold and luxury amenities implemented",
        ),
        (
            CivilizationKind::France,
            "Grand Tour: doubled wonder tourism unsupported",
        ),
        (CivilizationKind::Egypt, "Iteru: flood immunity unsupported"),
        (
            CivilizationKind::Vietnam,
            "Nine Dragon River Delta: district placement restrictions and early Woods planting unsupported",
        ),
        (
            CivilizationKind::America,
            "Founding Fathers: diplomatic favor from wildcard slots unsupported",
        ),
        (
            CivilizationKind::Georgia,
            "Strength in Unity: era dedication effects unsupported",
        ),
    ] {
        if let Some(c) = r.civilizations.get_mut(id)
            && !c.unsupported.is_empty()
        {
            c.unsupported[0] = gap.into();
        }
    }
    // Grote Rivieren now has river-adjacency, completion and production consumers.
    if let Some(c) = r.civilizations.get_mut(CivilizationKind::Netherlands) {
        c.unsupported.retain(|gap| gap != "Grote Rivieren: river Campus/Theater/Industrial adjacency, Harbor culture bomb and flood-defense production");
    }
    for (id, gap) in [
        (
            LeaderKind::LadySixSky,
            "Ix Mutal Ajaw: founding Builder and nearby combat strength unsupported",
        ),
        (
            LeaderKind::FrederickBarbarossa,
            "Holy Roman Emperor: city-state combat strength unsupported",
        ),
        (
            LeaderKind::KublaiKhan,
            "Gerege: first foreign trading-post Eureka/Inspirations unsupported",
        ),
        (
            LeaderKind::Kupe,
            "Kupe's Voyage: ocean placement and balanced-land fallback approximate the official start placement",
        ),
        (
            LeaderKind::Gitarja,
            "Exalted Goddess: naval faith purchases and free religious shore transitions implemented within simulator movement eligibility rules",
        ),
        (
            LeaderKind::WilfridLaurier,
            "Last Best West: tundra/snow placement exceptions unsupported",
        ),
        (
            LeaderKind::TeddyRoosevelt,
            "Antiquities and Parks: natural-wonder adjacency and National Park appeal unsupported",
        ),
        (
            LeaderKind::VictoriaSteam,
            "Age of Steam implemented within simulator city and resource model",
        ),
        (
            LeaderKind::Pachacuti,
            "Qhapaq Nan: mountain tunnels unsupported",
        ),
        (
            LeaderKind::MansaMusa,
            "Sahel Merchants: Golden Age trade capacity unsupported",
        ),
        (
            LeaderKind::Peter,
            "Grand Embassy implemented within simulator technology/civic-count route model",
        ),
    ] {
        if let Some(l) = r.leaders.get_mut(id)
            && !l.unsupported.is_empty()
        {
            l.unsupported[0] = gap.into();
        }
    }
}
fn family(r: &Ruleset, kind: DistrictKind) -> Option<DistrictKind> {
    Some(
        r.unique_districts
            .get(kind)
            .and_then(|u| u.replaces)
            .unwrap_or(kind),
    )
}
/// Final adjacency, including replacement-specific exceptions. `base` is the engine's ordinary adjacency.
pub fn district_adjacency(
    r: &Ruleset,
    g: &Game,
    plot: PlotId,
    kind: DistrictKind,
    base: Yields,
) -> Yields {
    district_adjacency_with_sources(r, g, plot, kind, base, None)
}

/// `base` already includes the ordinary sources. Overrides reuse their relevant amounts.
pub(crate) fn district_adjacency_with_sources(
    r: &Ruleset,
    g: &Game,
    plot: PlotId,
    kind: DistrictKind,
    base: Yields,
    sources: Option<crate::query::district_adjacency::OrdinaryAdjacency>,
) -> Yields {
    let Some(p) = g.board.get(plot) else {
        return base;
    };
    let Some(owner) = p.owner.and_then(|o| g.players.get(o)) else {
        return base;
    };
    let Some(def) = r.districts.get(kind) else {
        return base;
    };
    let has = trait_check(r, owner);
    let fam = family(r, kind);
    let neighbors: Vec<_> = g
        .board
        .neighbors(plot)
        .into_iter()
        .filter_map(|id| g.board.get(id))
        .collect();
    let districts = neighbors.iter().filter(|p| p.district.is_some()).count() as i32;
    let contribution = sources.map_or(0, |s| s.contribution);
    let mut out = base;
    if has(Trait::MeijiRestoration)
        && matches!(
            fam,
            Some(
                DistrictKind::Campus
                    | DistrictKind::HolySite
                    | DistrictKind::Harbor
                    | DistrictKind::CommercialHub
                    | DistrictKind::TheaterSquare
                    | DistrictKind::IndustrialZone
            )
        )
    {
        out += def
            .adjacency
            .scale_percent(sources.map_or(districts * 50, |s| {
                (s.districts_for_major_bonus * 100).saturating_sub(s.district_amount)
            }));
    }
    if has(Trait::GroteRivieren)
        && p.river
        && matches!(
            fam,
            Some(DistrictKind::Campus | DistrictKind::TheaterSquare | DistrictKind::IndustrialZone)
        )
    {
        out += def.adjacency.scale_percent(200);
    }
    if has(Trait::LandDownUnder)
        && matches!(
            fam,
            Some(
                DistrictKind::Campus
                    | DistrictKind::CommercialHub
                    | DistrictKind::HolySite
                    | DistrictKind::TheaterSquare
            )
        )
    {
        out += def
            .adjacency
            .scale_percent(if crate::geography::appeal(r, g, plot) >= 4 {
                300
            } else if crate::geography::appeal(r, g, plot) >= 2 {
                100
            } else {
                0
            });
    }
    if has(Trait::Amazon)
        && matches!(
            fam,
            Some(
                DistrictKind::Campus
                    | DistrictKind::CommercialHub
                    | DistrictKind::HolySite
                    | DistrictKind::TheaterSquare
            )
        )
    {
        let amount = sources.map_or_else(
            || {
                let rainforests = neighbors
                    .iter()
                    .filter(|p| p.feature == Some(Feature::Rainforest))
                    .count() as i32;
                rainforests
                    * if matches!(fam, Some(DistrictKind::Campus | DistrictKind::HolySite)) {
                        50
                    } else {
                        100
                    }
            },
            |s| (s.rainforests * 100).saturating_sub(s.rainforest_amount),
        );
        out += def.adjacency.scale_percent(amount);
    }
    if has(Trait::GreatNusantara)
        && matches!(
            fam,
            Some(
                DistrictKind::Campus
                    | DistrictKind::HolySite
                    | DistrictKind::IndustrialZone
                    | DistrictKind::TheaterSquare
            )
        )
    {
        out += def.adjacency.scale_percent(
            neighbors
                .iter()
                .filter(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
                .count() as i32
                * 50,
        );
    }
    if has(Trait::Seowon) && kind == DistrictKind::Seowon {
        out = y(0, 0, 0, 4 - districts, 0, 0) + def.adjacency.scale_percent(contribution);
        out.science = out.science.max(0);
    }
    if has(Trait::Observatory) && kind == DistrictKind::Observatory {
        let mut amount = districts * 50;
        for n in &neighbors {
            if let Some(i) = &n.improvement
                && !i.pillaged
            {
                amount += match i.kind {
                    ImprovementKind::Plantation => 200,
                    ImprovementKind::Farm => 50,
                    _ => 0,
                };
            }
        }
        out = def
            .adjacency
            .scale_percent(amount.saturating_add(contribution));
    }
    if has(Trait::Acropolis) && kind == DistrictKind::Acropolis {
        out += def.adjacency.scale_percent(
            sources.map_or(districts * 50, |s| {
                (districts * 100).saturating_sub(s.district_amount)
            }) + neighbors
                .iter()
                .filter(|p| p.city.is_some())
                .map(|p| if p.district.is_some() { 100 } else { 200 })
                .sum::<i32>(),
        );
    }
    super::complete::district_adjacency_with_sources(r, g, plot, kind, out, sources, &has)
}

/// Additional tile yields only; never recursively queries tile or city yields.
pub fn contextual_plot_yields(r: &Ruleset, g: &Game, id: PlotId) -> Yields {
    let Some(p) = g.board.get(id) else {
        return Yields::ZERO;
    };
    contextual_plot_yields_with_wonder(r, g, id, p, || {
        crate::geography::natural_wonder_at(g, id).map(|(_, kind)| kind)
    })
}

pub(crate) fn contextual_plot_yields_with_wonder(
    r: &Ruleset,
    g: &Game,
    id: PlotId,
    p: &Plot,
    wonder: impl FnOnce() -> Option<crate::geography::NaturalWonder>,
) -> Yields {
    let Some(owner) = p.owner.and_then(|o| g.players.get(o)) else {
        return Yields::ZERO;
    };
    let traits = RuleTraits::new(r, owner);
    let feature_building_yields =
        crate::ordinary_content::canonical_feature_plot_yields(r, g, id, p, wonder());
    contextual_plot_yields_for(r, g, id, p, owner, &traits, feature_building_yields)
}

pub(crate) fn contextual_plot_yields_for(
    r: &Ruleset,
    g: &Game,
    id: PlotId,
    p: &Plot,
    owner: &Player,
    traits: &RuleTraits,
    feature_building_yields: Yields,
) -> Yields {
    let has = |t: Trait| traits.contains(t);
    let mut out = (infrastructure_improvement_yields(g, id, p) + feature_building_yields)
        + super::complete::plot_yields_for(r, g, id, p, owner, traits);
    let improvement = p.improvement.as_ref().filter(|i| !i.pillaged);
    if has(Trait::SongsOfJeli) && improvement.is_some_and(|i| i.kind == ImprovementKind::Mine) {
        out += y(0, -1, 4, 0, 0, 0);
    }
    if has(Trait::Mita) && p.terrain == Terrain::Mountain {
        let farms = g
            .board
            .neighbors(id)
            .iter()
            .filter(|n| {
                g.board.get(**n).is_some_and(|p| {
                    p.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == ImprovementKind::TerraceFarm && !i.pillaged)
                })
            })
            .count() as i32;
        out += y(
            farms,
            2 + i32::from(g.world.era >= Era::Industrial),
            0,
            0,
            0,
            0,
        );
    }
    if has(Trait::Mana)
        && p.improvement.is_none()
        && p.district.is_none()
        && p.wonder.is_none()
        && matches!(p.feature, Some(Feature::Woods | Feature::Rainforest))
    {
        out += y(
            0,
            1 + i32::from(
                owner
                    .civics
                    .contains(&crate::research::membership::CivicId::Mercantilism),
            ) + 2 * i32::from(
                owner
                    .civics
                    .contains(&crate::research::membership::CivicId::Conservation),
            ),
            0,
            0,
            0,
            0,
        );
    }
    if has(Trait::Seowon)
        && let Some(improvement) = improvement
    {
        let nearby = g
            .board
            .neighbors(id)
            .iter()
            .filter(|n| {
                g.board
                    .get(**n)
                    .and_then(|p| p.district)
                    .and_then(|d| g.districts.get(d))
                    .is_some_and(|d| d.kind == DistrictKind::Seowon && !d.pillaged)
            })
            .count() as i32;
        if nearby > 0 {
            out += match improvement.kind {
                ImprovementKind::Farm => y(nearby, 0, 0, 0, 0, 0),
                ImprovementKind::Mine => y(0, 0, 0, nearby, 0, 0),
                _ => Yields::ZERO,
            };
        }
    }
    if has(Trait::LastBestWest) && p.terrain == Terrain::Tundra {
        out += match improvement.map(|i| i.kind) {
            Some(ImprovementKind::Farm | ImprovementKind::Camp) => y(2, 0, 0, 0, 0, 0),
            Some(ImprovementKind::Mine | ImprovementKind::LumberMill) => y(0, 2, 0, 0, 0, 0),
            _ => Yields::ZERO,
        };
    }
    if has(Trait::BullMoose) && crate::geography::appeal(r, g, id) >= 4 {
        let n: Vec<_> = g
            .board
            .neighbors(id)
            .into_iter()
            .filter_map(|n| g.board.get(n))
            .collect();
        if n.iter().any(|p| p.terrain == Terrain::Mountain)
            || g.board
                .neighbors(id)
                .iter()
                .any(|n| crate::geography::natural_wonder_at(g, *n).is_some())
        {
            out += y(0, 0, 0, 2, 0, 0);
        }
        if n.iter()
            .any(|p| p.feature == Some(Feature::Woods) || p.wonder.is_some())
        {
            out += y(0, 0, 0, 0, 2, 0);
        }
    }
    if has(Trait::AgeOfSteam)
        && p.resource.is_some_and(|key| {
            r.resources
                .get(key)
                .is_some_and(|d| d.class == ResourceClass::Strategic)
        })
    {
        out += y(0, 2, 0, 0, 0, 0);
    }
    out
}
/// Resolve the owner once for the city yields and percentages in one read.
pub(crate) struct CityYieldTraits<'a> {
    pub(super) rules: &'a Ruleset,
    pub(super) game: &'a Game,
    pub(super) id: CityId,
    pub(super) city: &'a City,
    pub(super) owner: &'a Player,
    membership: RuleTraits,
}

impl<'a> CityYieldTraits<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        id: CityId,
        city: &'a City,
    ) -> Option<Self> {
        let owner = game.players.get(city.owner)?;
        Some(Self {
            rules,
            game,
            id,
            city,
            owner,
            membership: RuleTraits::new(rules, owner),
        })
    }

    pub(super) fn from_game(rules: &'a Ruleset, game: &'a Game, id: CityId) -> Option<Self> {
        Self::new(rules, game, id, game.cities.get(id)?)
    }

    pub(super) fn has(&self, trait_kind: Trait) -> bool {
        self.membership.contains(trait_kind)
    }
}

pub(crate) fn city_yields_with_traits(traits: &CityYieldTraits<'_>) -> Yields {
    let CityYieldTraits {
        game: g, city: c, ..
    } = *traits;
    let mut out = super::complete::city_yields_with_traits(traits);
    if traits.has(Trait::SongsOfJeli) {
        let deserts = g
            .board
            .neighbors(c.plot)
            .iter()
            .filter(|id| {
                g.board
                    .get(**id)
                    .is_some_and(|p| p.terrain == Terrain::Desert)
            })
            .count() as i32;
        out += y(deserts, 0, 0, 0, 0, deserts);
    }
    if traits.has(Trait::ExaltedGoddess) && coastal(g, c.plot) {
        out += y(0, 0, 0, 0, 0, 2);
    }
    if traits.has(Trait::Yongle) && c.population >= 10 {
        let n = c.population.min(i32::MAX as u32) as i32;
        out += y(0, 0, n.saturating_mul(2), n, n, 0);
    }
    if traits.has(Trait::NineDragonRiverDelta) {
        for id in &c.districts {
            if let Some(d) = g.districts.get(*id)
                && !d.pillaged
            {
                let n = d.operating_buildings().count() as i32;
                out += match g.board.get(d.plot).and_then(|p| p.feature) {
                    Some(Feature::Woods) => y(0, 0, 0, 0, n, 0),
                    Some(Feature::Rainforest) => y(0, 0, 0, n, 0, 0),
                    Some(Feature::Marsh) => y(0, n, 0, 0, 0, 0),
                    _ => Yields::ZERO,
                };
            }
        }
    }
    out
}

pub fn city_yields(r: &Ruleset, g: &Game, id: CityId) -> Yields {
    CityYieldTraits::from_game(r, g, id)
        .map_or(Yields::ZERO, |traits| city_yields_with_traits(&traits))
}
fn coastal(g: &Game, id: PlotId) -> bool {
    g.board.neighbors(id).iter().any(|n| {
        g.board
            .get(*n)
            .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
    })
}
pub(crate) fn city_yield_percent_with_traits(traits: &CityYieldTraits<'_>) -> i32 {
    let CityYieldTraits {
        game: g,
        id,
        city: c,
        owner: p,
        ..
    } = *traits;
    if traits.has(Trait::IxMutalAjaw) && p.capital != Some(id) {
        return if p
            .capital
            .and_then(|id| g.cities.get(id))
            .and_then(|capital| g.board.distance(capital.plot, c.plot))
            .is_some_and(|d| d <= 6)
        {
            10
        } else {
            -15
        };
    }
    0
}

pub fn city_yield_percent(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    CityYieldTraits::from_game(r, g, id).map_or(0, |traits| city_yield_percent_with_traits(&traits))
}
pub(crate) fn housing_sources(evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>) {
    use crate::query::housing::{HousingEffect, HousingSource};
    let r = evaluation.rules;
    let g = evaluation.game;
    let c = evaluation.city;
    let Some(p) = g.players.get(c.owner) else {
        return;
    };
    super::complete::unique_housing_sources(evaluation);
    if has(r, p, Trait::LandDownUnder) {
        evaluation.add(
            HousingSource::CivilizationTrait(Trait::LandDownUnder),
            HousingEffect::CoastalTrait(3),
        );
    }
    if has(r, p, Trait::Mayab) {
        evaluation.add(
            HousingSource::CivilizationTrait(Trait::Mayab),
            HousingEffect::MayabWaterAdjustment,
        );
        for &id in &c.territory {
            if g.board
                .get(id)
                .and_then(|p| p.improvement.as_ref())
                .is_some_and(|i| i.kind == ImprovementKind::Farm && !i.pillaged)
            {
                evaluation.add(
                    HousingSource::TraitAtPlot(Trait::Mayab, id),
                    HousingEffect::Flat(1),
                );
            }
        }
    }
    if has(r, p, Trait::Kupe) && crate::capital::has_operational_palace(g, evaluation.city_id) {
        evaluation.add(
            HousingSource::CivilizationTrait(Trait::Kupe),
            HousingEffect::Flat(3),
        );
    }
}
pub fn housing(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    crate::query::housing::subset_whole(r, g, id, housing_sources)
}
pub fn amenities(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    let (regular, luxury) = amenity_sources(r, g, id);
    regular + luxury
}
/// Regular Amenities and the Mayab luxury-adjacency grant, respectively.
pub(crate) fn amenity_sources(r: &Ruleset, g: &Game, id: CityId) -> (i32, i32) {
    let Some(c) = g.cities.get(id) else {
        return (0, 0);
    };
    let Some(p) = g.players.get(c.owner) else {
        return (0, 0);
    };
    let regular = super::complete::amenities(r, g, id)
        + i32::from(has(r, p, Trait::Kupe) && crate::capital::has_operational_palace(g, id));
    let luxury = if has(r, p, Trait::Mayab) {
        g.board
            .neighbors(c.plot)
            .iter()
            .filter(|plot| {
                g.board
                    .get(**plot)
                    .and_then(|p| p.resource)
                    .and_then(|k| r.resources.get(k))
                    .is_some_and(|d| d.class == ResourceClass::Luxury)
            })
            .count() as i32
    } else {
        0
    };
    (regular, luxury)
}
pub fn can_work_mountains(r: &Ruleset, p: &Player) -> bool {
    has(r, p, Trait::Mita)
}
pub fn founding_population(r: &Ruleset, p: &Player) -> u32 {
    if has(r, p, Trait::Kupe) && p.capital_identity.is_none() {
        2
    } else {
        1
    }
}
pub fn specialty_district_capacity_bonus(r: &Ruleset, p: &Player) -> u32 {
    u32::from(has(r, p, Trait::FreeImperialCities))
}

pub fn extra_policy_slots(r: &Ruleset, p: &Player) -> [u32; 4] {
    let has = trait_check(r, p);
    [
        u32::from(has(Trait::Barbarossa)),
        u32::from(has(Trait::KublaiKhan)),
        0,
        u32::from(has(Trait::PlatosRepublic)) + u32::from(has(Trait::GoldenLiberty)),
    ]
}
pub fn convert_diplomatic_slots(r: &Ruleset, p: &Player) -> bool {
    has(r, p, Trait::FoundingFathers)
}
pub fn convert_military_slot(r: &Ruleset, p: &Player) -> bool {
    has(r, p, Trait::GoldenLiberty)
}
pub fn contextual_production_percent(
    r: &Ruleset,
    g: &Game,
    id: CityId,
    production: &Production,
) -> i32 {
    let plot = match production {
        Production::District { plot, .. } | Production::Wonder { plot, .. } => Some(*plot),
        _ => None,
    };
    contextual_production_percent_at(r, g, id, production, plot)
}

pub(crate) fn contextual_production_percent_at(
    r: &Ruleset,
    g: &Game,
    id: CityId,
    production: &Production,
    construction_plot: Option<PlotId>,
) -> i32 {
    if matches!(production, Production::Unit(_)) {
        return 0;
    }
    let Some(c) = g.cities.get(id) else { return 0 };
    let Some(p) = g.players.get(c.owner) else {
        return 0;
    };
    let mut out = super::complete::production_percent(r, g, id, production);
    if has(r, p, Trait::SongsOfJeli) && matches!(production, Production::Building(_)) {
        out -= 30;
    }
    out += production_on_river_percent(r, g, p, construction_plot);
    if has(r, p, Trait::GrandTour)
        && let Production::Wonder { kind, .. } = production
        && r.wonders.get(*kind).is_some_and(|d| {
            d.requirements
                .technology
                .as_ref()
                .and_then(|k| r.technologies.get(&(*k).into()))
                .or_else(|| {
                    d.requirements
                        .civic
                        .as_ref()
                        .and_then(|k| r.civics.get(&(*k).into()))
                })
                .is_some_and(|d| {
                    matches!(d.era, Era::Medieval | Era::Renaissance | Era::Industrial)
                })
        })
    {
        out += 20;
    }
    if has(r, p, Trait::StrengthInUnity)
        && let Production::Building(kind) = production
        && r.buildings.get(*kind).is_some_and(|b| b.defense > 0)
    {
        out += 50;
    }
    out
}
pub(crate) fn production_on_river_percent(
    r: &Ruleset,
    g: &Game,
    player: &Player,
    plot: Option<PlotId>,
) -> i32 {
    15 * i32::from(
        has(r, player, Trait::Iteru)
            && plot
                .and_then(|plot| g.board.get(plot))
                .is_some_and(|plot| plot.river),
    )
}

/// Extra route yields requiring origin/destination state. Existing flat trade hook stays separate.
pub fn contextual_trade_yields(
    r: &Ruleset,
    g: &Game,
    origin: CityId,
    destination: CityId,
) -> Yields {
    let Some(a) = g.cities.get(origin) else {
        return Yields::ZERO;
    };
    let Some(b) = g.cities.get(destination) else {
        return Yields::ZERO;
    };
    let Some(p) = g.players.get(a.owner) else {
        return Yields::ZERO;
    };
    let mut out = super::complete::trade_yields(r, g, origin, destination);
    if a.owner == b.owner && has(r, p, Trait::QhapaqNan) {
        out += y(
            a.territory
                .iter()
                .filter(|id| {
                    g.board
                        .get(**id)
                        .is_some_and(|p| p.terrain == Terrain::Mountain)
                })
                .count() as i32,
            0,
            0,
            0,
            0,
            0,
        );
    }
    if a.owner != b.owner && has(r, p, Trait::SahelMerchants) {
        out += y(
            0,
            0,
            a.territory
                .iter()
                .filter(|id| {
                    g.board
                        .get(**id)
                        .is_some_and(|p| p.terrain == Terrain::Desert && !p.hills)
                })
                .count() as i32,
            0,
            0,
            0,
        );
    }
    if a.owner != b.owner
        && has(r, p, Trait::GrandEmbassy)
        && let Some(other) = g.players.get(b.owner)
    {
        let tech = other
            .technologies
            .len()
            .saturating_sub(p.technologies.len()) as i32
            / 3;
        let civic = other.civics.len().saturating_sub(p.civics.len()) as i32 / 3;
        out += y(0, 0, 0, tech, civic, 0);
    }
    out
}

/// Per-yield percentages applied by the city query before additive production-specific bonuses.
pub fn city_yield_percent_by_type(r: &Ruleset, g: &Game, id: CityId) -> Yields {
    CityYieldTraits::from_game(r, g, id).map_or(Yields::ZERO, |traits| {
        city_yield_percent_by_type_with_traits(&traits)
    })
}

pub(crate) fn city_yield_percent_by_type_with_traits(traits: &CityYieldTraits<'_>) -> Yields {
    let CityYieldTraits {
        rules: r,
        game: g,
        city: c,
        ..
    } = *traits;
    let mut out = super::complete::city_percent_with_traits(traits);
    if traits.has(Trait::AgeOfSteam) {
        out.production += 10
            * c.districts
                .iter()
                .filter_map(|id| g.districts.get(*id))
                .filter(|d| !d.pillaged && is_district(r, d.kind, DistrictKind::IndustrialZone))
                .map(|d| d.operating_buildings().count() as i32)
                .sum::<i32>();
    }
    out
}

fn terrain_diversity(g: &Game, owner: PlayerId) -> i32 {
    if let Some(history) = g
        .systems
        .civilization
        .city_terrain
        .get(&owner)
        .filter(|h| !h.is_empty())
    {
        return history.len() as i32;
    }
    let mut seen = Vec::new();
    for (_, c) in g.cities.iter().filter(|(_, c)| c.owner == owner) {
        if let Some(p) = g.board.get(c.plot)
            && matches!(
                p.terrain,
                Terrain::Grassland
                    | Terrain::Plains
                    | Terrain::Desert
                    | Terrain::Tundra
                    | Terrain::Snow
            )
            && !seen.contains(&p.terrain)
        {
            seen.push(p.terrain);
        }
    }
    seen.len() as i32
}
fn infrastructure_improvement_yields(g: &Game, id: PlotId, p: &Plot) -> Yields {
    let mut out = Yields::ZERO;
    if let Some(i) = p.improvement.as_ref().filter(|i| !i.pillaged) {
        match i.kind {
            ImprovementKind::Chemamull => {
                out.culture =
                    (i32::from(crate::geography::appeal_value(g, id).max(0)) * 3 / 4) * 100
            }
            ImprovementKind::OpenAirMuseum => {
                if let Some(owner) = p.owner {
                    out.culture = 200 * terrain_diversity(g, owner);
                }
            }
            _ => {}
        }
    }
    out
}
/// Improvement tourism includes owned unworked tiles, in hundredths.
/// Building-provided tile tourism is evaluated by `ordinary_content::building_tourism`
/// with the installed rules definitions.
pub fn plot_tourism(g: &Game, id: PlotId) -> i32 {
    let Some(p) = g.board.get(id) else { return 0 };
    let Some(owner) = p.owner.and_then(|id| g.players.get(id)) else {
        return 0;
    };
    let mut out = super::complete::improvement_tourism(g, id);
    if let Some(i) = p.improvement.as_ref().filter(|i| !i.pillaged) {
        match i.kind {
            ImprovementKind::Chemamull
                if owner
                    .technologies
                    .contains(&crate::research::membership::TechnologyId::Flight) =>
            {
                out += (i32::from(crate::geography::appeal_value(g, id).max(0)) * 3 / 4) * 100
            }
            ImprovementKind::OpenAirMuseum => out += 200 * terrain_diversity(g, p.owner.unwrap()),
            _ => {}
        }
    }
    out
}
pub fn city_loyalty(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    let Some(c) = g.cities.get(id) else { return 0 };
    super::complete::loyalty(r, g, id)
        + 2 * c
            .territory
            .iter()
            .filter(|id| {
                g.board.get(**id).is_some_and(|p| {
                    p.improvement
                        .as_ref()
                        .is_some_and(|i| !i.pillaged && i.kind == ImprovementKind::OpenAirMuseum)
                })
            })
            .count() as i32
}
/// Placement restrictions beyond the ordinary improvement terrain/prerequisite checks.
pub fn validate_improvement(
    r: &Ruleset,
    g: &Game,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) -> Result<(), String> {
    crate::engine::workers::placement_truth(r, g, actor, plot, kind).map_err(str::to_owned)
}

pub use super::complete::{Event, State, on_event};
