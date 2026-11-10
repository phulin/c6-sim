use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GovernorKind {
    Victor,
    Amani,
    Moksha,
    Magnus,
    Liang,
    Pingala,
    Reyna,
}
impl GovernorKind {
    pub const ALL: [Self; 7] = [
        Self::Victor,
        Self::Amani,
        Self::Moksha,
        Self::Magnus,
        Self::Liang,
        Self::Pingala,
        Self::Reyna,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Victor => "victor",
            Self::Amani => "amani",
            Self::Moksha => "moksha",
            Self::Magnus => "magnus",
            Self::Liang => "liang",
            Self::Pingala => "pingala",
            Self::Reyna => "reyna",
        }
    }
    pub fn establishment(self) -> u32 {
        if self == Self::Victor { 3 } else { 5 }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Promotion {
    GarrisonCommander,
    Emissary,
    GrandInquisitor,
    LayingOnOfHands,
    Provision,
    SurplusLogistics,
    ZoningCommissioner,
    Connoisseur,
    Researcher,
    ForestryManagement,
    Harbormaster,
    TaxCollector,
}
impl Promotion {
    pub const ALL: [Self; 12] = [
        Self::GarrisonCommander,
        Self::Emissary,
        Self::GrandInquisitor,
        Self::LayingOnOfHands,
        Self::Provision,
        Self::SurplusLogistics,
        Self::ZoningCommissioner,
        Self::Connoisseur,
        Self::Researcher,
        Self::ForestryManagement,
        Self::Harbormaster,
        Self::TaxCollector,
    ];
    pub fn kind(self) -> GovernorKind {
        match self {
            Self::GarrisonCommander => GovernorKind::Victor,
            Self::Emissary => GovernorKind::Amani,
            Self::GrandInquisitor | Self::LayingOnOfHands => GovernorKind::Moksha,
            Self::Provision | Self::SurplusLogistics => GovernorKind::Magnus,
            Self::ZoningCommissioner => GovernorKind::Liang,
            Self::Connoisseur | Self::Researcher => GovernorKind::Pingala,
            Self::ForestryManagement | Self::Harbormaster | Self::TaxCollector => {
                GovernorKind::Reyna
            }
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::GarrisonCommander => "garrison_commander",
            Self::Emissary => "emissary",
            Self::GrandInquisitor => "grand_inquisitor",
            Self::LayingOnOfHands => "laying_on_of_hands",
            Self::Provision => "provision",
            Self::SurplusLogistics => "surplus_logistics",
            Self::ZoningCommissioner => "zoning_commissioner",
            Self::Connoisseur => "connoisseur",
            Self::Researcher => "researcher",
            Self::ForestryManagement => "forestry_management",
            Self::Harbormaster => "harbormaster",
            Self::TaxCollector => "tax_collector",
        }
    }
}
pub(super) fn valid_governor_city(
    game: &Game,
    actor: PlayerId,
    kind: GovernorKind,
    city: CityId,
) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("unknown governor city")?;
    if c.owner == actor {
        return Ok(());
    }
    if kind == GovernorKind::Amani
        && game
            .players
            .get(c.owner)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
        && contact(game, actor, c.owner)
        && game
            .players
            .get(actor)
            .unwrap()
            .known_plots
            .get(&c.plot)
            .is_some_and(|p| p.city == Some(city))
        && !crate::systems::is_at_war(game, actor, c.owner)
    {
        Ok(())
    } else {
        Err("governor requires own city or known peaceful city-state for Amani".into())
    }
}
fn free_city(game: &Game, actor: PlayerId, city: CityId) -> bool {
    game.players
        .get(actor)
        .unwrap()
        .governors
        .iter()
        .all(|g| g.city != Some(city))
}
pub(super) fn validate_appointment(
    game: &Game,
    actor: PlayerId,
    kind: GovernorKind,
    city: CityId,
) -> Result<(), String> {
    let p = game.players.get(actor).unwrap();
    valid_governor_city(game, actor, kind, city)?;
    if p.governor_titles == 0
        || p.governors.iter().any(|g| g.kind == kind.key())
        || !free_city(game, actor, city)
    {
        Err("governor already appointed, city occupied, or no title available".into())
    } else {
        Ok(())
    }
}
pub(super) fn validate_assignment(
    game: &Game,
    actor: PlayerId,
    kind: GovernorKind,
    city: Option<CityId>,
) -> Result<(), String> {
    let g = game
        .players
        .get(actor)
        .unwrap()
        .governors
        .iter()
        .find(|g| g.kind == kind.key())
        .ok_or("governor not appointed")?;
    if g.city == city {
        return Err("governor already has this assignment".into());
    }
    if let Some(city) = city {
        valid_governor_city(game, actor, kind, city)?;
        if !free_city(game, actor, city) {
            return Err("another governor already assigned".into());
        }
    }
    Ok(())
}
pub(super) fn validate_promotion(
    game: &Game,
    actor: PlayerId,
    kind: GovernorKind,
    promotion: Promotion,
) -> Result<(), String> {
    let p = game.players.get(actor).unwrap();
    let g = p
        .governors
        .iter()
        .find(|g| g.kind == kind.key())
        .ok_or("governor not appointed")?;
    if p.governor_titles == 0 || promotion.kind() != kind || g.promotions.contains(promotion.key())
    {
        return Err("invalid promotion or no title".into());
    }
    let prerequisite = match promotion {
        Promotion::LayingOnOfHands => Some(Promotion::GrandInquisitor),
        Promotion::TaxCollector => Some(Promotion::Harbormaster),
        _ => None,
    };
    if prerequisite.is_some_and(|p| !g.promotions.contains(p.key())) {
        return Err("promotion prerequisite missing".into());
    }
    Ok(())
}
pub(super) fn assign_governor(
    game: &mut Game,
    actor: PlayerId,
    kind: GovernorKind,
    city: Option<CityId>,
) {
    let p = game.players.get_mut(actor).unwrap();
    let g = p
        .governors
        .iter_mut()
        .find(|g| g.kind == kind.key())
        .unwrap();
    if let Some(old) = g.city.and_then(|id| game.cities.get_mut(id))
        && old.owner == actor
    {
        old.governor = None;
    }
    g.city = city;
    g.established_turn = game.turn.saturating_add(kind.establishment());
    if let Some(c) = city.and_then(|id| game.cities.get_mut(id))
        && c.owner == actor
    {
        c.governor = Some(kind.key().into());
    }
}
pub fn established_governor(game: &Game, city: CityId) -> Option<&Governor> {
    let c = game.cities.get(city)?;
    game.players
        .get(c.owner)?
        .governors
        .iter()
        .find(|g| g.city == Some(city) && g.established_turn <= game.turn)
}
pub fn governor_has(
    game: &Game,
    city: CityId,
    kind: GovernorKind,
    promotion: Option<Promotion>,
) -> bool {
    established_governor(game, city).is_some_and(|g| {
        g.kind == kind.key() && promotion.is_none_or(|p| g.promotions.contains(p.key()))
    })
}
pub fn builder_charges(game: &Game, city: CityId) -> u32 {
    u32::from(governor_has(game, city, GovernorKind::Liang, None))
}
pub fn harvest_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Magnus, None) {
        50
    } else {
        0
    }
}
pub fn settler_consumes_population(game: &Game, city: CityId) -> bool {
    !governor_has(game, city, GovernorKind::Magnus, Some(Promotion::Provision))
}
pub fn production_percent(game: &Game, city: CityId, production: &Production) -> i32 {
    if matches!(production, Production::District { .. })
        && governor_has(
            game,
            city,
            GovernorKind::Liang,
            Some(Promotion::ZoningCommissioner),
        )
    {
        20
    } else {
        0
    }
}
pub fn city_housing(_rules: &Ruleset, _game: &Game, _city: CityId) -> i32 {
    0
}
pub fn city_amenities(_rules: &Ruleset, _game: &Game, _city: CityId) -> i32 {
    0
}
pub fn combat_bonus(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Victor, None) {
        5
    } else {
        0
    }
}
pub fn religious_strength_bonus(game: &Game, city: CityId) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Moksha,
        Some(Promotion::GrandInquisitor),
    ) {
        10
    } else {
        0
    }
}
pub fn religious_pressure_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Moksha, None) {
        200
    } else {
        100
    }
}
pub fn city_yields(_rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    modify_city_yields(game, city, Yields::ZERO)
}
/// Run once after ordinary city yields. Percentage effects include their own flat additions.
pub fn modify_city_yields(game: &Game, city: CityId, mut base: Yields) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return base;
    };
    let Some(p) = game.players.get(c.owner) else {
        return base;
    };
    for (&cs, state) in &game.systems.diplomacy.city_states {
        if crate::systems::is_at_war(game, c.owner, cs) {
            continue;
        }
        let envoys = effective_envoys(game, c.owner, cs);
        if envoys == 0 {
            continue;
        }
        let (district, amount) = match state.category {
            CityStateCategory::Scientific => ("campus", 200),
            CityStateCategory::Cultural => ("theater_square", 200),
            CityStateCategory::Religious => ("holy_site", 200),
            CityStateCategory::Militaristic => ("encampment", 200),
            CityStateCategory::Industrial => ("industrial_zone", 200),
            CityStateCategory::Trade => ("commercial_hub", 400),
        };
        let mut bonus = if p.capital == Some(city) { amount } else { 0 };
        if envoys >= 3
            && c.districts.iter().any(|&id| {
                game.districts
                    .get(id)
                    .is_some_and(|d| d.kind == district && !d.pillaged)
            })
        {
            bonus += amount;
        }
        if envoys >= 6
            && c.districts.iter().any(|&id| {
                game.districts
                    .get(id)
                    .is_some_and(|d| d.kind == district && !d.pillaged)
            })
        {
            bonus += amount;
        }
        match state.category {
            CityStateCategory::Scientific => base.science = base.science.saturating_add(bonus),
            CityStateCategory::Cultural => base.culture = base.culture.saturating_add(bonus),
            CityStateCategory::Religious => base.faith = base.faith.saturating_add(bonus),
            CityStateCategory::Trade => base.gold = base.gold.saturating_add(bonus),
            CityStateCategory::Industrial | CityStateCategory::Militaristic => {
                let eligible = matches!(
                    (&state.category, &c.production),
                    (CityStateCategory::Militaristic, Some(Production::Unit(_)))
                        | (
                            CityStateCategory::Industrial,
                            Some(
                                Production::Building(_)
                                    | Production::District { .. }
                                    | Production::Wonder { .. }
                            )
                        )
                );
                if eligible {
                    base.production = base.production.saturating_add(bonus);
                }
            }
        }
        if suzerain(game, cs) == Some(c.owner) {
            match state.identity.key() {
                "geneva"
                    if !game.diplomacy.relations.iter().any(|(&k, r)| {
                        r.at_war && (k >> 32 == u64::from(c.owner.0) || k as u32 == c.owner.0)
                    }) =>
                {
                    base.science = base.science.saturating_add(percent(base.science, 15))
                }
                "antananarivo" => {
                    let n = game
                        .systems
                        .culture
                        .people
                        .iter()
                        .filter(|p| p.owner == c.owner)
                        .count()
                        .min(15) as i32;
                    base.culture = base.culture.saturating_add(percent(base.culture, n * 2));
                }
                _ => {}
            }
        }
    }
    if let Some(g) = established_governor(game, city) {
        let pop = (c.population.min(i32::MAX as u32 / 100) as i32) * 100;
        match g.kind.as_str() {
            "pingala" => {
                if g.promotions.contains("connoisseur") {
                    base.culture = base.culture.saturating_add(pop);
                }
                if g.promotions.contains("researcher") {
                    base.science = base.science.saturating_add(pop);
                }
                base.culture = base.culture.saturating_add(percent(base.culture, 15));
                base.science = base.science.saturating_add(percent(base.science, 15));
            }
            "magnus" if g.promotions.contains("surplus_logistics") => {
                base.food = base.food.saturating_add(base.food / 5)
            }
            "moksha" => {
                base.faith = base.faith.saturating_add(
                    c.districts
                        .iter()
                        .filter(|&&id| {
                            game.districts.get(id).is_some_and(|d| {
                                !d.pillaged
                                    && !matches!(
                                        d.kind.as_str(),
                                        "city_center"
                                            | "aqueduct"
                                            | "dam"
                                            | "canal"
                                            | "neighborhood"
                                    )
                            })
                        })
                        .count() as i32
                        * 200,
                )
            }
            "reyna" => {
                base.gold = base.gold.saturating_add(
                    game.trade_routes
                        .iter()
                        .filter(|(_, r)| r.owner != c.owner && r.destination == city)
                        .count() as i32
                        * 300,
                );
                if g.promotions.contains("tax_collector") {
                    base.gold = base.gold.saturating_add(pop.saturating_mul(2));
                }
                if g.promotions.contains("forestry_management") {
                    base.gold = base.gold.saturating_add(
                        c.territory
                            .iter()
                            .filter(|&&id| {
                                game.board
                                    .get(id)
                                    .is_some_and(|p| p.feature.is_some() && p.improvement.is_none())
                            })
                            .count() as i32
                            * 200,
                    );
                }
            }
            _ => {}
        }
    }
    base
}

fn percent(value: i32, percentage: i32) -> i32 {
    (i64::from(value) * i64::from(percentage) / 100).clamp(i64::from(i32::MIN), i64::from(i32::MAX))
        as i32
}
/// Extra cultural border growth, excluding the base 100 percent.
pub fn border_growth_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Reyna, None) {
        100
    } else {
        0
    }
}

/// Extra adjacency yields; caller adds this to the ordinary district adjacency.
pub fn adjacency_bonus(game: &Game, city: CityId, kind: &str, base: Yields) -> Yields {
    if matches!(kind, "commercial_hub" | "harbor")
        && governor_has(
            game,
            city,
            GovernorKind::Reyna,
            Some(Promotion::Harbormaster),
        )
    {
        Yields {
            gold: base.gold,
            ..Yields::ZERO
        }
    } else {
        Yields::ZERO
    }
}
