//! Stock policy definitions and sparse player loadouts.
use super::{
    DecisionRules, PolicyDef,
    compiled_construction::{CompiledConstruction, Prerequisites, ResearchCompletions},
    stock_kinds::{KindMap, stock_kind},
};
use crate::{
    model::Player,
    research::membership::{CivicId, Domains, TechnologyId},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeSet, fmt, ops::Index, slice, sync::Arc};

stock_kind!(
    /// A stock policy card.
    PolicyKind, "policy" {
        Aesthetics = "aesthetics",
        AfterActionReports = "after_action_reports",
        Agoge = "agoge",
        AutomatedWorkforce = "automated_workforce",
        Bastions = "bastions",
        Caravansaries = "caravansaries",
        CharismaticLeader = "charismatic_leader",
        Chivalry = "chivalry",
        CivilPrestige = "civil_prestige",
        CollectiveActivism = "collective_activism",
        Collectivism = "collectivism",
        Collectivization = "collectivization",
        ColonialOffices = "colonial_offices",
        ColonialTaxes = "colonial_taxes",
        Colonization = "colonization",
        CommunicationsOffice = "communications_office",
        Conscription = "conscription",
        Containment = "containment",
        Corvee = "corvee",
        Craftsmen = "craftsmen",
        Cryptography = "cryptography",
        CultureIndustry = "culture_industry",
        CyberWarfare = "cyber_warfare",
        Decentralization = "decentralization",
        DefenseOfMotherland = "defense_of_motherland",
        DespoticPaternalism = "despotic_paternalism",
        DiplomaticLeague = "diplomatic_league",
        Discipline = "discipline",
        DisinformationCampaign = "disinformation_campaign",
        DrillManuals = "drill_manuals",
        Ecommerce = "ecommerce",
        EconomicUnion = "economic_union",
        EliteForces = "elite_forces",
        EquestrianOrders = "equestrian_orders",
        ExodusOfTheEvangelists = "exodus_of_the_evangelists",
        Expropriation = "expropriation",
        FeudalContract = "feudal_contract",
        FinestHour = "finest_hour",
        FiveYearPlan = "five_year_plan",
        FlowerPower = "flower_power",
        ForceModernization = "force_modernization",
        FreeEnquiry = "free_enquiry",
        FreeMarket = "free_market",
        Frescoes = "frescoes",
        FutureCounterCulture = "future_counter_culture",
        FutureCounterDiplomatic = "future_counter_diplomatic",
        FutureCounterDomination = "future_counter_domination",
        FutureCounterScience = "future_counter_science",
        FutureVictoryCulture = "future_victory_culture",
        FutureVictoryDiplomatic = "future_victory_diplomatic",
        FutureVictoryDomination = "future_victory_domination",
        FutureVictoryScience = "future_victory_science",
        GodKing = "god_king",
        GothicArchitecture = "gothic_architecture",
        GovAutocracy = "gov_autocracy",
        GovClassicalRepublic = "gov_classical_republic",
        GovCommunism = "gov_communism",
        GovDemocracy = "gov_democracy",
        GovFascism = "gov_fascism",
        GovMerchantRepublic = "gov_merchant_republic",
        GovMonarchy = "gov_monarchy",
        GovOligarchy = "gov_oligarchy",
        GovTheocracy = "gov_theocracy",
        GrandArmee = "grand_armee",
        GrandOpera = "grand_opera",
        GrandeArmee = "grande_armee",
        GunboatDiplomacy = "gunboat_diplomacy",
        HeartbeatOfSteam = "heartbeat_of_steam",
        HeritageTourism = "heritage_tourism",
        Ilkum = "ilkum",
        Inquisition = "inquisition",
        Inspiration = "inspiration",
        Insulae = "insulae",
        IntegratedSpaceCell = "integrated_space_cell",
        InternationalSpaceAgency = "international_space_agency",
        InternationalWaters = "international_waters",
        Invention = "invention",
        Isolationism = "isolationism",
        LaissezFaire = "laissez_faire",
        LandSurveyors = "land_surveyors",
        LettersOfMarque = "letters_of_marque",
        LeveeEnMasse = "levee_en_masse",
        Liberalism = "liberalism",
        LightningWarfare = "lightning_warfare",
        Limes = "limes",
        Limitanei = "limitanei",
        LiteraryTradition = "literary_tradition",
        Logistics = "logistics",
        Machiavellianism = "machiavellianism",
        MandalaState = "mandala_state",
        Maneuver = "maneuver",
        MaritimeIndustries = "maritime_industries",
        MarketEconomy = "market_economy",
        MartialLaw = "martial_law",
        MedinaQuarter = "medina_quarter",
        MerchantConfederation = "merchant_confederation",
        Meritocracy = "meritocracy",
        MilitaryFirst = "military_first",
        MilitaryIndustrialComplex = "military_industrial_complex",
        MilitaryOrganization = "military_organization",
        MilitaryResearch = "military_research",
        Monasticism = "monasticism",
        Monumentality = "monumentality",
        MusicCensorship = "music_censorship",
        NationalIdentity = "national_identity",
        NativeConquest = "native_conquest",
        NaturalPhilosophy = "natural_philosophy",
        NavalInfrastructure = "naval_infrastructure",
        Navigation = "navigation",
        NewDeal = "new_deal",
        NobelPrize = "nobel_prize",
        NuclearEspionage = "nuclear_espionage",
        OnlineCommunities = "online_communities",
        PopularFront = "popular_front",
        PraetorianGuard = "praetorian_guard",
        Praetorium = "praetorium",
        PressGangs = "press_gangs",
        ProfessionalArmy = "professional_army",
        Propaganda = "propaganda",
        PublicTransport = "public_transport",
        PublicWorks = "public_works",
        Raid = "raid",
        Raj = "raj",
        Rationalism = "rationalism",
        ReformTheCoinage = "reform_the_coinage",
        ReligiousOrders = "religious_orders",
        ResourceManagement = "resource_management",
        Retainers = "retainers",
        Retinues = "retinues",
        Revelation = "revelation",
        RobberBarons = "robber_barons",
        RogueState = "rogue_state",
        Sakdina = "sakdina",
        Samoderzhaviye = "samoderzhaviye",
        SatelliteBroadcasts = "satellite_broadcasts",
        Scripture = "scripture",
        SecondStrikeCapability = "second_strike_capability",
        Serfdom = "serfdom",
        Simultaneum = "simultaneum",
        SkyAndStars = "sky_and_stars",
        Skyscrapers = "skyscrapers",
        SoftTargets = "soft_targets",
        Soldarity = "soldarity",
        SportsMedia = "sports_media",
        StrategicAirForce = "strategic_air_force",
        Strategos = "strategos",
        Survey = "survey",
        Symphonies = "symphonies",
        ThirdAlternative = "third_alternative",
        ToArms = "to_arms",
        TotalWar = "total_war",
        TownCharters = "town_charters",
        TradeConfederation = "trade_confederation",
        TravelingMerchants = "traveling_merchants",
        TriangularTrade = "triangular_trade",
        TwilightValor = "twilight_valor",
        UrbanPlanning = "urban_planning",
        Veterancy = "veterancy",
        WarsOfReligion = "wars_of_religion",
        WishYouWereHere = "wish_you_were_here",
        Wisselbanken = "wisselbanken",
    }
);

/// Policy definitions in lexical stock order, with the same keyed map on the wire.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct PolicyCatalog {
    definitions: KindMap<PolicyKind, PolicyDef>,
    #[serde(skip)]
    research_hints: Option<Arc<KindMap<PolicyKind, PolicyResearchHints>>>,
}

#[derive(Clone, Copy, Debug)]
struct PolicyResearchHints {
    technology: Option<TechnologyId>,
    civic: Option<CivicId>,
}

impl PolicyCatalog {
    pub(crate) fn build_research_hints(&mut self, domains: &Domains) {
        self.research_hints = Some(Arc::new(
            self.iter()
                .map(|(kind, definition)| {
                    (
                        kind,
                        PolicyResearchHints {
                            technology: definition
                                .requirements
                                .technology
                                .as_ref()
                                .and_then(|key| domains.technologies.id(key)),
                            civic: definition
                                .requirements
                                .civic
                                .as_ref()
                                .and_then(|key| domains.civics.id(key)),
                        },
                    )
                })
                .collect(),
        ));
    }

    pub(crate) fn requirements_met(
        &self,
        kind: PolicyKind,
        definition: &PolicyDef,
        player: &Player,
    ) -> bool {
        let requirements = &definition.requirements;
        let Some(hints) = &self.research_hints else {
            return crate::query::requirements_met(player, requirements);
        };
        let hints = hints[kind];
        requirements.technology.as_deref().is_none_or(|key| {
            player
                .technologies
                .contains_with_hint(hints.technology, key)
        }) && requirements
            .civic
            .as_deref()
            .is_none_or(|key| player.civics.contains_with_hint(hints.civic, key))
            && requirements
                .resource
                .is_none_or(|key| crate::query::has_resource(player, key))
    }

    pub(crate) fn successor_civic_completed(&self, kind: PolicyKind, player: &Player) -> bool {
        self.get(kind).is_some_and(|successor| {
            successor.requirements.civic.as_deref().is_some_and(|key| {
                let hint = self
                    .research_hints
                    .as_ref()
                    .and_then(|hints| hints[kind].civic);
                player.civics.contains_with_hint(hint, key)
            })
        })
    }

    pub fn get(&self, kind: PolicyKind) -> Option<&PolicyDef> {
        self.definitions.get(kind)
    }

    pub fn get_mut(&mut self, kind: PolicyKind) -> Option<&mut PolicyDef> {
        self.research_hints = None;
        self.definitions.get_mut(kind)
    }

    pub fn contains_key(&self, kind: PolicyKind) -> bool {
        self.definitions.contains_key(kind)
    }

    pub fn insert(&mut self, kind: PolicyKind, definition: PolicyDef) -> Option<PolicyDef> {
        self.research_hints = None;
        self.definitions.insert(kind, definition)
    }

    pub fn remove(&mut self, kind: PolicyKind) -> Option<PolicyDef> {
        self.research_hints = None;
        self.definitions.remove(kind)
    }

    pub fn retain(&mut self, keep: impl FnMut(PolicyKind, &mut PolicyDef) -> bool) {
        self.research_hints = None;
        self.definitions.retain(keep);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (PolicyKind, &PolicyDef)> + Clone {
        self.definitions.iter()
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = PolicyKind> + Clone + '_ {
        self.definitions.keys()
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &PolicyDef> + Clone {
        self.definitions.values()
    }

    pub fn len(&self) -> usize {
        self.definitions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }
}

impl Index<PolicyKind> for PolicyCatalog {
    type Output = PolicyDef;

    fn index(&self, kind: PolicyKind) -> &Self::Output {
        &self.definitions[kind]
    }
}

impl<const N: usize> From<[(PolicyKind, PolicyDef); N]> for PolicyCatalog {
    fn from(entries: [(PolicyKind, PolicyDef); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl FromIterator<(PolicyKind, PolicyDef)> for PolicyCatalog {
    fn from_iter<T: IntoIterator<Item = (PolicyKind, PolicyDef)>>(entries: T) -> Self {
        Self {
            definitions: entries.into_iter().collect(),
            research_hints: None,
        }
    }
}

/// Policy prerequisites indexed by stock identity.
pub(super) struct CompiledPolicies<'r> {
    catalog: &'r PolicyCatalog,
    prerequisites: KindMap<PolicyKind, Prerequisites<'r>>,
}

impl<'r> CompiledPolicies<'r> {
    pub(super) fn new(catalog: &'r PolicyCatalog, construction: &CompiledConstruction<'r>) -> Self {
        Self {
            catalog,
            prerequisites: catalog
                .iter()
                .map(|(kind, definition)| (kind, construction.compile(&definition.requirements)))
                .collect(),
        }
    }
}

pub(crate) struct PolicyPrerequisites<'a> {
    rules: &'a DecisionRules<'a>,
    player: &'a Player,
    research: ResearchCompletions<'a>,
}

impl<'a> DecisionRules<'a> {
    pub(crate) fn policy_prerequisites(
        &'a self,
        catalog: &PolicyCatalog,
        player: &'a Player,
    ) -> Option<PolicyPrerequisites<'a>> {
        std::ptr::eq(self.policies.catalog, catalog).then(|| PolicyPrerequisites {
            rules: self,
            player,
            research: self.construction.research_completions(player),
        })
    }
}

impl PolicyPrerequisites<'_> {
    pub(crate) fn requirements_met(&self, kind: PolicyKind) -> bool {
        self.rules.construction.requirements_met(
            &self.rules.policies.prerequisites[kind],
            self.player,
            &self.research,
        )
    }

    pub(crate) fn obsolete(&self, successors: &[PolicyKind]) -> bool {
        successors.iter().any(|&successor| {
            self.rules
                .policies
                .prerequisites
                .get(successor)
                .is_some_and(|prerequisites| prerequisites.required_civic_completed(&self.research))
        })
    }
}

/// Installed cards in lexical stock order with optional physical slot assignments.
#[derive(Clone, Default)]
pub struct InstalledPolicies {
    ids: Vec<PolicyKind>,
    layout: Option<Box<PolicyLayout>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct PolicyLayout {
    /// Military, Economic, Diplomatic, and Wildcard positions with trailing vacancies omitted.
    slots: PolicySlots,
    #[serde(default)]
    effects_detached: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unassigned_active: Vec<PolicyKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buffered_slots: Option<PolicySlots>,
}

type PolicySlots = [Vec<Option<PolicyKind>>; 4];

impl InstalledPolicies {
    pub fn contains(&self, kind: PolicyKind) -> bool {
        self.ids.binary_search(&kind).is_ok()
    }

    pub fn insert(&mut self, kind: PolicyKind) -> bool {
        let Err(index) = self.ids.binary_search(&kind) else {
            return false;
        };
        self.ids.insert(index, kind);
        self.layout = None;
        true
    }

    pub fn remove(&mut self, kind: PolicyKind) -> bool {
        let Ok(index) = self.ids.binary_search(&kind) else {
            return false;
        };
        self.ids.remove(index);
        self.layout = None;
        true
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.layout = None;
    }

    pub fn retain(&mut self, mut keep: impl FnMut(PolicyKind) -> bool) {
        let original_len = self.ids.len();
        self.ids.retain(|&kind| keep(kind));
        if self.ids.len() != original_len {
            self.layout = None;
        }
    }

    /// Remove policy flags and vacate their positions, preserving all other slot assignments.
    pub(crate) fn retire(&mut self, retired: &BTreeSet<PolicyKind>) -> bool {
        let original_len = self.ids.len();
        self.ids.retain(|kind| !retired.contains(kind));
        let slotted = self.ids.len() != original_len;
        if let Some(layout) = self.layout.as_mut() {
            let original_active = layout.unassigned_active.len();
            layout
                .unassigned_active
                .retain(|kind| !retired.contains(kind));
            if let Some(buffered) = layout.buffered_slots.as_mut() {
                let removed_buffered = vacate_slots(buffered, retired);
                if slotted || layout.unassigned_active.len() != original_active || removed_buffered
                {
                    *self = Self::buffer_slots(
                        std::mem::take(buffered),
                        std::mem::take(&mut layout.unassigned_active),
                    );
                }
            } else if slotted {
                vacate_slots(&mut layout.slots, retired);
                trim_slots(&mut layout.slots);
            }
        }
        slotted
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn iter(&self) -> std::iter::Copied<slice::Iter<'_, PolicyKind>> {
        self.ids.iter().copied()
    }

    pub fn first(&self) -> Option<PolicyKind> {
        self.ids.first().copied()
    }

    pub(crate) fn from_slots(
        mut slots: PolicySlots,
        effects_detached: bool,
        mut unassigned_active: Vec<PolicyKind>,
    ) -> Self {
        let mut installed: Self = slots.iter().flatten().flatten().copied().collect();
        trim_slots(&mut slots);
        unassigned_active.sort_unstable();
        installed.layout = Some(Box::new(PolicyLayout {
            slots,
            effects_detached,
            unassigned_active,
            buffered_slots: None,
        }));
        installed
    }

    pub(crate) fn buffer_slots(buffered: PolicySlots, unassigned_active: Vec<PolicyKind>) -> Self {
        if buffered.iter().flatten().all(Option::is_none) && unassigned_active.is_empty() {
            return Self::default();
        }
        let mut installed = Self::from_slots(Default::default(), false, unassigned_active);
        installed.layout.as_mut().unwrap().buffered_slots = Some(buffered);
        installed
    }

    pub(crate) fn buffered_slots(&self) -> Option<&PolicySlots> {
        self.layout.as_ref()?.buffered_slots.as_ref()
    }

    pub(crate) fn slotted_keys(&self) -> Option<&PolicySlots> {
        Some(&self.layout.as_ref()?.slots)
    }

    pub(crate) fn unassigned_active(&self) -> &[PolicyKind] {
        self.layout
            .as_ref()
            .map_or(&[], |layout| layout.unassigned_active.as_slice())
    }

    pub(crate) fn has_unassigned_active(&self, kind: PolicyKind) -> bool {
        self.unassigned_active().binary_search(&kind).is_ok()
    }

    pub(crate) fn fits_slots(&self, capacity: [u32; 4]) -> bool {
        self.layout.as_ref().is_none_or(|layout| {
            layout
                .slots
                .iter()
                .zip(capacity)
                .all(|(group, capacity)| group.len() <= capacity as usize)
        })
    }

    pub(crate) fn effects_detached(&self) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|layout| layout.effects_detached)
    }

    /// Yield installed definitions in lexical order, skipping absent definitions.
    pub(crate) fn definitions<'a>(
        &'a self,
        catalog: &'a PolicyCatalog,
    ) -> impl Iterator<Item = (PolicyKind, &'a PolicyDef)> + 'a {
        self.iter()
            .filter_map(|kind| catalog.get(kind).map(|definition| (kind, definition)))
    }
}

fn vacate_slots(slots: &mut PolicySlots, retired: &BTreeSet<PolicyKind>) -> bool {
    let mut removed = false;
    for card in slots.iter_mut().flatten() {
        if card.is_some_and(|kind| retired.contains(&kind)) {
            *card = None;
            removed = true;
        }
    }
    removed
}

fn trim_slots(slots: &mut PolicySlots) {
    for group in slots {
        while group.last() == Some(&None) {
            group.pop();
        }
    }
}

impl<'a> IntoIterator for &'a InstalledPolicies {
    type Item = PolicyKind;
    type IntoIter = std::iter::Copied<slice::Iter<'a, PolicyKind>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl fmt::Debug for InstalledPolicies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(layout) = &self.layout {
            return layout.fmt(f);
        }
        f.debug_set().entries(self).finish()
    }
}

impl PartialEq for InstalledPolicies {
    fn eq(&self, other: &Self) -> bool {
        // Membership equality ignores slot layout.
        self.ids == other.ids
    }
}

impl Eq for InstalledPolicies {}

impl From<BTreeSet<PolicyKind>> for InstalledPolicies {
    fn from(kinds: BTreeSet<PolicyKind>) -> Self {
        Self {
            ids: kinds.into_iter().collect(),
            ..Self::default()
        }
    }
}

impl<const N: usize> From<[PolicyKind; N]> for InstalledPolicies {
    fn from(kinds: [PolicyKind; N]) -> Self {
        kinds.into_iter().collect()
    }
}

impl FromIterator<PolicyKind> for InstalledPolicies {
    fn from_iter<T: IntoIterator<Item = PolicyKind>>(kinds: T) -> Self {
        let mut ids: Vec<_> = kinds.into_iter().collect();
        ids.sort_unstable();
        ids.dedup();
        Self {
            ids,
            ..Self::default()
        }
    }
}

impl Extend<PolicyKind> for InstalledPolicies {
    fn extend<T: IntoIterator<Item = PolicyKind>>(&mut self, kinds: T) {
        for kind in kinds {
            self.insert(kind);
        }
    }
}

impl Serialize for InstalledPolicies {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(layout) = &self.layout {
            return layout.serialize(serializer);
        }
        self.ids.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for InstalledPolicies {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Keys(Vec<PolicyKind>),
            Slotted(PolicyLayout),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Keys(kinds) => Ok(kinds.into_iter().collect()),
            Wire::Slotted(PolicyLayout {
                slots,
                effects_detached,
                unassigned_active,
                buffered_slots,
            }) => {
                let assigned = slots.iter().flatten().flatten();
                if assigned.clone().collect::<BTreeSet<_>>().len() != assigned.count() {
                    return Err(serde::de::Error::custom("a policy occupies multiple slots"));
                }
                let unique_active = unassigned_active.iter().collect::<BTreeSet<_>>();
                if unique_active.len() != unassigned_active.len()
                    || slots
                        .iter()
                        .flatten()
                        .flatten()
                        .any(|kind| unique_active.contains(kind))
                {
                    return Err(serde::de::Error::custom("duplicate active policy"));
                }
                let mut installed = Self::from_slots(slots, effects_detached, unassigned_active);
                installed.layout.as_mut().unwrap().buffered_slots = buffered_slots;
                Ok(installed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn policy_catalog_and_loadouts_preserve_stock_keys_on_the_wire() {
        use PolicyKind::*;

        let rules = Ruleset::stock();
        assert!(rules.policies.keys().eq(PolicyKind::ALL.iter().copied()));
        let json = serde_json::to_string(&rules.policies).unwrap();
        let installed: PolicyCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&installed).unwrap(), json);
        assert!(serde_json::from_str::<PolicyCatalog>(r#"{"custom_policy":{}}"#).is_err());
        assert!(serde_json::from_str::<InstalledPolicies>(r#"["custom_policy"]"#).is_err());

        let from_old_list: InstalledPolicies =
            serde_json::from_str(r#"["urban_planning","discipline"]"#).unwrap();
        assert!(from_old_list.iter().eq([Discipline, UrbanPlanning]));
        assert_eq!(
            serde_json::to_string(&from_old_list).unwrap(),
            r#"["discipline","urban_planning"]"#,
        );
        let slots = r#"{"slots":[["discipline"],[null,"urban_planning"],[],[]],"effects_detached":true,"unassigned_active":["survey"]}"#;
        let mut slotted: InstalledPolicies = serde_json::from_str(slots).unwrap();
        assert_eq!(serde_json::to_string(&slotted).unwrap(), slots);
        assert!(slotted.has_unassigned_active(Survey));
        assert!(slotted.retire(&BTreeSet::from([Discipline, Survey])));
        assert_eq!(
            serde_json::to_string(&slotted).unwrap(),
            r#"{"slots":[[],[null,"urban_planning"],[],[]],"effects_detached":true}"#,
        );
        let buffered = r#"{"slots":[[],[],[],[]],"effects_detached":false,"buffered_slots":[["discipline"],["urban_planning"],[],[]]}"#;
        let buffered_loadout: InstalledPolicies = serde_json::from_str(buffered).unwrap();
        assert_eq!(serde_json::to_string(&buffered_loadout).unwrap(), buffered);
    }

    #[test]
    fn stock_research_hints_follow_policy_ids_across_shifted_rules_and_saves() {
        use crate::research::planning::Compiled;

        let stock = Ruleset::stock();
        let mut authored = stock.clone();
        let domains = Domains::new(&stock);
        let original = domains.civics.id("code_of_laws").unwrap();
        authored
            .civics
            .insert("aaa_authored".into(), Default::default());
        let shifted = Domains::new(&authored);
        let collision = shifted
            .civics
            .entries()
            .find_map(|(id, key)| (id == original).then_some(key.clone()))
            .unwrap();
        assert_ne!(collision, "code_of_laws");

        let mut game = new_game(&stock, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let check = |rules: &Ruleset, game: &crate::model::Game, completed| {
            let player = game.players.get(actor).unwrap();
            let id = PolicyKind::Discipline;
            let definition = rules.policies.get(id).unwrap();
            assert_eq!(
                rules.policies.research_hints.as_ref().unwrap()[id].civic,
                Some(original)
            );
            assert_eq!(
                rules.policies.requirements_met(id, definition, player),
                completed
            );
            assert_eq!(
                rules
                    .policies
                    .successor_civic_completed(PolicyKind::Discipline, player),
                completed
            );
            assert_eq!(
                crate::ordinary_content::policy_allowed(rules, game, actor, PolicyKind::Discipline)
                    .is_ok(),
                completed,
            );
        };
        Compiled::new(&stock, &game).bind_membership(&mut game);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("code_of_laws".into());
        check(&stock, &game, true);

        let research = Compiled::new(&authored, &game);
        research.bind_membership(&mut game);
        let player = game.players.get_mut(actor).unwrap();
        player.civics.clear();
        player.civics.insert(collision);
        check(&authored, &game, false);
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("code_of_laws".into());
        check(&authored, &game, true);

        authored.civics.remove("code_of_laws");
        Compiled::new(&authored, &game).bind_membership(&mut game);
        check(&authored, &game, true);
        let mut loaded = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        check(&authored, &loaded, true);
        Compiled::new(&authored, &loaded).bind_membership(&mut loaded);
        check(&authored, &loaded, true);
    }
}
