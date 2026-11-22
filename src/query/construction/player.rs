//! Borrowed construction queries over one player's disclosed facts.
use super::*;
use crate::production::{QueueEdit, can_swap_active, check_append, check_direct_selection};
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstructionMethod {
    Select,
    Append,
    Purchase(Currency),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstructionCategory {
    Units,
    Buildings,
    Projects,
    Districts,
    Wonders,
    Repairs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstructionChoice {
    pub availability: Availability,
    pub purchase_cost: Option<i32>,
}

/// Constructed by the decision session. Queries reveal only the requested
/// item's order admission and price in a city belonging to the actor.
pub(crate) struct ConstructionView<'a, 'r> {
    quotes: PurchaseQuotes<'r>,
    actor: &'r Player,
    catalog: Option<&'a ConstructionCatalog<'a, 'r>>,
    luxury_player: OnceCell<Player>,
    trader_capacity: OnceCell<bool>,
    district_pricing: OnceCell<Option<crate::district_pricing::Context>>,
    empire_districts: OnceCell<Vec<(DistrictId, DistrictFacts<'r>)>>,
    own_placed_wonders: OnceCell<BTreeMap<&'r str, CityId>>,
    occupants_at: Option<&'a dyn Fn(PlotId) -> Vec<UnitId>>,
    own_units_by_plot: OnceCell<BTreeMap<PlotId, Vec<UnitId>>>,
    fallback_units_by_plot: OnceCell<BTreeMap<PlotId, Vec<UnitId>>>,
    people_by_plot: OnceCell<BTreeMap<PlotId, Vec<GreatPersonOccupant>>>,
    occupants: RefCell<BTreeMap<PlotId, Vec<DeploymentOccupant>>>,
}

impl<'a, 'r: 'a> ConstructionView<'a, 'r> {
    pub(crate) fn new(
        rules: &'r Ruleset,
        game: &'r Game,
        actor: PlayerId,
        catalog: Option<&'a ConstructionCatalog<'a, 'r>>,
    ) -> Option<Self> {
        Some(Self {
            quotes: PurchaseQuotes::new(rules, game, actor),
            actor: game.players.get(actor)?,
            catalog,
            luxury_player: OnceCell::new(),
            trader_capacity: OnceCell::new(),
            district_pricing: OnceCell::new(),
            empire_districts: OnceCell::new(),
            own_placed_wonders: OnceCell::new(),
            occupants_at: None,
            own_units_by_plot: OnceCell::new(),
            fallback_units_by_plot: OnceCell::new(),
            people_by_plot: OnceCell::new(),
            occupants: RefCell::new(BTreeMap::new()),
        })
    }

    /// Current, disclosed foreign occupants supplied by a decision session's
    /// plot index. Owned units are resolved from the actor's roster.
    pub(crate) fn with_occupants(
        mut self,
        occupants_at: &'a dyn Fn(PlotId) -> Vec<UnitId>,
    ) -> Self {
        self.occupants_at = Some(occupants_at);
        self
    }

    pub(crate) fn assess(
        &self,
        city: CityId,
        item: &Production,
        method: ConstructionMethod,
    ) -> Result<ConstructionChoice, String> {
        let local = self.city(city)?;
        let content = self.content_for(item);
        local.assess(&content, item, method)
    }

    pub(crate) fn assess_queue_edit(
        &self,
        city: CityId,
        edit: &QueueEdit,
    ) -> Result<ConstructionChoice, String> {
        if let QueueEdit::Append { item } = edit {
            return self.assess(city, item, ConstructionMethod::Append);
        }
        let local = self.city(city)?;
        let c = local.city;
        let queue = &c.production_bank.queue;
        let get = |index| {
            queue
                .get(usize::from(index))
                .ok_or("production queue index out of bounds")
        };
        let item = match *edit {
            QueueEdit::Append { .. } => unreachable!(),
            QueueEdit::RemoveActive if c.production.is_none() => {
                return Err("no active production order".into());
            }
            QueueEdit::RemoveActive => None,
            QueueEdit::Remove { index } => {
                get(index)?;
                None
            }
            QueueEdit::Move { from, to } => {
                if from == to {
                    return Err("production queue position is unchanged".into());
                }
                get(from)?;
                get(to)?;
                None
            }
            QueueEdit::SwapActive { index } => {
                let item = get(index)?;
                if !can_swap_active(self.quotes.rules, c, item) {
                    return Err("active production order cannot be swapped with this order".into());
                }
                Some(item)
            }
            QueueEdit::Retry => {
                if c.production.is_some() {
                    return Err("no waiting production queue head".into());
                }
                Some(queue.first().ok_or("no waiting production queue head")?)
            }
        };
        if let Some(item) = item {
            let method = if matches!(item, Production::Unit(_)) {
                AcquisitionMethod::QueuePromotion
            } else {
                AcquisitionMethod::Selection
            };
            // Retrying and swapping preserve the distinction between admission
            // of a unit queue head and resumption of other investments.
            let choice = local.assess_order(&self.content_for(item), item, method)?;
            return match choice.availability {
                Availability::Known => Ok(choice),
                Availability::Conditional { reason } | Availability::Unconfirmed { reason } => {
                    Err(reason)
                }
            };
        }
        Ok(ConstructionChoice {
            availability: Availability::Known,
            purchase_cost: None,
        })
    }

    pub(crate) fn candidates(
        &self,
        city: CityId,
        category: ConstructionCategory,
        method: ConstructionMethod,
    ) -> Result<Vec<(Production, ConstructionChoice)>, String> {
        let local = self.city(city)?;
        let rules = self.quotes.rules;
        let player = self.player_with_luxuries_if(self.category_needs_luxuries(category));
        let content = ContentAccess::indexed(rules, player);
        if matches!(
            category,
            ConstructionCategory::Districts
                | ConstructionCategory::Wonders
                | ConstructionCategory::Repairs
        ) {
            return Ok(local.spatial_candidates(&content, category, method));
        }
        if matches!(method, ConstructionMethod::Purchase(_))
            && category == ConstructionCategory::Projects
        {
            return Ok(Vec::new());
        }
        Ok(
            non_spatial_catalog(rules, Some(&content), self.catalog, Some(category))
                .filter_map(|(item, _)| {
                    let assessment = local.assess(&content, &item, method).ok()?;
                    Some((item, assessment))
                })
                .collect(),
        )
    }

    fn city(&self, id: CityId) -> Result<CityConstruction<'_, 'a, 'r>, String> {
        if !self.actor.alive {
            return Err("player is not alive".into());
        }
        let game = self.quotes.game;
        let city = game
            .cities
            .get(id)
            .filter(|city| city.owner == self.quotes.actor)
            .ok_or("city is not owned by this player")?;
        let districts = self.catalog.map(ConstructionCatalog::districts);
        let city_id = id;
        let own_districts: BTreeMap<_, _> = city
            .districts
            .iter()
            .filter_map(|id| {
                let district_id = *id;
                let district = game
                    .districts
                    .get(district_id)
                    .filter(|district| district.city == city_id)?;
                Some((
                    district_id,
                    DistrictFacts::from_installed(district, true, districts),
                ))
            })
            .collect();
        let contaminated = own_districts
            .values()
            .map(|d| d.plot)
            .filter(|&plot| self.fallout(plot))
            .collect();
        Ok(CityConstruction {
            view: self,
            id,
            city,
            quotes: CityPurchaseQuotes::new(&self.quotes, id, city),
            map: PlacementMap {
                geometry: game.board.geometry(),
                tiles: Tiles::Known {
                    plots: &self.actor.known_plots,
                    visible: &self.actor.visible,
                    discovered: &self.actor.discovered,
                },
                districts: own_districts,
                natural_wonders: BTreeSet::new(),
                continents: &game.systems.geography.continents,
                contaminated,
                coastal_flood: CoastalFlood::Game(game),
                river_edges: Cow::Borrowed(&game.board.river_edges),
                rivers: OnceCell::new(),
            },
        })
    }

    fn fallout(&self, plot: PlotId) -> bool {
        let game = self.quotes.game;
        self.actor.visible.contains(&plot)
            && (game
                .systems
                .air
                .fallout
                .get(&plot)
                .is_some_and(|&until| until > game.turn)
                || game
                    .systems
                    .environment
                    .hazards
                    .get(&plot)
                    .is_some_and(|h| h.fallout_until > game.turn))
    }

    fn luxury_requirement(&self, requirements: &crate::rules::Requirements) -> bool {
        requirements
            .resource
            .as_ref()
            .and_then(|key| self.quotes.rules.resources.get(key))
            .is_some_and(|resource| resource.class == crate::rules::ResourceClass::Luxury)
    }

    fn content_for(&self, item: &Production) -> ContentAccess<'_> {
        let rules = self.quotes.rules;
        let needs_luxuries = match item {
            Production::Unit(order) => {
                let mut visited = BTreeSet::new();
                let mut kind = order.as_str();
                loop {
                    let Some(def) = rules.units.get(kind).filter(|_| visited.insert(kind)) else {
                        break false;
                    };
                    if self.luxury_requirement(&def.requirements) {
                        break true;
                    }
                    let Some(base) = def.upgrades_to.as_deref() else {
                        break false;
                    };
                    kind =
                        civilization::replacement_for(rules, self.actor, ContentKind::Unit, base);
                }
            }
            Production::Building(key) => rules
                .buildings
                .get(key)
                .is_some_and(|def| self.luxury_requirement(&def.requirements)),
            Production::Project(key) => rules
                .projects
                .get(key)
                .is_some_and(|def| self.luxury_requirement(&def.requirements)),
            Production::District { kind, .. } => rules
                .districts
                .get(kind)
                .is_some_and(|def| self.luxury_requirement(&def.requirements)),
            Production::Wonder { kind, .. } => {
                rules
                    .wonders
                    .get(kind)
                    .is_some_and(|def| self.luxury_requirement(&def.requirements))
                    || crate::canals::is_panama(rules, kind)
                        && rules.districts.values().any(|def| {
                            def.naval_passage && self.luxury_requirement(&def.requirements)
                        })
            }
            Production::Repair(_) => false,
        };
        ContentAccess::new(rules, self.player_with_luxuries_if(needs_luxuries))
    }

    fn category_needs_luxuries(&self, category: ConstructionCategory) -> bool {
        let rules = self.quotes.rules;
        match category {
            ConstructionCategory::Units => rules
                .units
                .values()
                .any(|d| self.luxury_requirement(&d.requirements)),
            ConstructionCategory::Buildings => rules
                .buildings
                .values()
                .any(|d| self.luxury_requirement(&d.requirements)),
            ConstructionCategory::Projects => rules
                .projects
                .values()
                .any(|d| self.luxury_requirement(&d.requirements)),
            ConstructionCategory::Districts => rules
                .districts
                .values()
                .any(|d| self.luxury_requirement(&d.requirements)),
            ConstructionCategory::Wonders => {
                rules
                    .wonders
                    .values()
                    .any(|d| self.luxury_requirement(&d.requirements))
                    || rules
                        .districts
                        .values()
                        .any(|d| d.naval_passage && self.luxury_requirement(&d.requirements))
            }
            ConstructionCategory::Repairs => false,
        }
    }

    fn player_with_luxuries_if(&self, needed: bool) -> &Player {
        if !needed {
            return self.actor;
        }
        self.luxury_player.get_or_init(|| {
            let mut player = self.actor.clone();
            let rules = self.quotes.rules;
            player.resources.retain(|key, _| {
                !rules
                    .resources
                    .get(key)
                    .is_some_and(|r| r.class == crate::rules::ResourceClass::Luxury)
            });
            player
                .resources
                .extend(crate::resources::luxury_availability(
                    rules,
                    self.quotes.game,
                    self.quotes.actor,
                ));
            player
        })
    }

    fn units_by_plot(&self, units: impl Iterator<Item = UnitId>) -> BTreeMap<PlotId, Vec<UnitId>> {
        let mut by_plot = BTreeMap::<_, Vec<_>>::new();
        for id in units {
            if let Some(unit) = self.quotes.game.units.get(id) {
                by_plot.entry(unit.plot).or_default().push(id);
            }
        }
        by_plot
    }

    fn collect_occupants(&self, plot: PlotId) -> Vec<DeploymentOccupant> {
        let (rules, game, actor) = (self.quotes.rules, self.quotes.game, self.quotes.actor);
        let own_units = self.own_units_by_plot.get_or_init(|| {
            self.units_by_plot(
                self.actor
                    .units
                    .iter()
                    .copied()
                    .filter(|id| game.units.get(*id).is_some_and(|u| u.owner == actor)),
            )
        });
        let foreign = if !self.actor.visible.contains(&plot) {
            Vec::new()
        } else if let Some(at) = self.occupants_at {
            at(plot)
        } else {
            self.fallback_units_by_plot
                .get_or_init(|| {
                    self.units_by_plot(game.units.iter().filter_map(|(id, unit)| {
                        (unit.owner != actor
                            && crate::visibility::unit_visible(rules, game, actor, id))
                        .then_some(id)
                    }))
                })
                .get(&plot)
                .cloned()
                .unwrap_or_default()
        };
        let people = self.people_by_plot.get_or_init(|| {
            let mut by_plot = BTreeMap::<_, Vec<_>>::new();
            for person in great_person_occupants(game, |plot| self.actor.visible.contains(&plot)) {
                by_plot.entry(person.plot).or_default().push(person);
            }
            by_plot
        });
        deployment_occupants(
            rules,
            own_units
                .get(&plot)
                .into_iter()
                .flatten()
                .copied()
                .chain(foreign)
                .filter_map(|id| {
                    let u = game.units.get(id).filter(|u| u.plot == plot)?;
                    Some((u.owner, u.plot, u.kind.as_str(), u.embarked))
                }),
            people.get(&plot).into_iter().flatten().copied(),
            |plot| {
                self.disclosed_wonder_site(plot).is_some_and(|site| {
                    site.status == ConstructionStatus::Complete
                        && crate::bridges::is_bridge(rules, &site.kind)
                        && matches!(site.layout, WonderLayout::Bridge { .. })
                        && self.actor.known_plots.get(&plot).is_some_and(|p| {
                            p.wonder.as_ref() == Some(&site.kind) && p.terrain == TileTerrain::Coast
                        })
                })
            },
        )
    }

    fn empire_districts(&self) -> &[(DistrictId, DistrictFacts<'r>)] {
        self.empire_districts.get_or_init(|| {
            let (rules, game) = (self.quotes.rules, self.quotes.game);
            self.actor
                .cities
                .iter()
                .copied()
                .filter_map(|id| {
                    game.cities
                        .get(id)
                        .filter(|c| c.owner == self.quotes.actor)
                        .map(|c| (id, c))
                })
                .flat_map(|(city, c)| {
                    c.districts.iter().filter_map(move |&id| {
                        let d = game.districts.get(id).filter(|d| d.city == city)?;
                        (crate::ordinary_content::government_plaza_district(rules, &d.kind)
                            || crate::ordinary_content::diplomatic_quarter_district(rules, &d.kind))
                        .then(|| (id, DistrictFacts::from_district(d, true)))
                    })
                })
                .collect()
        })
    }

    fn own_placed_wonder(&self, kind: &str) -> Option<CityId> {
        self.own_placed_wonders
            .get_or_init(|| {
                self.quotes
                    .game
                    .world
                    .wonder_sites
                    .values()
                    .filter_map(|site| {
                        (site.status == ConstructionStatus::Placed
                            && self.actor.cities.contains(&site.city))
                        .then_some((site.kind.as_str(), site.city))
                    })
                    .collect()
            })
            .get(kind)
            .copied()
    }

    fn disclosed_wonder_site(&self, plot: PlotId) -> Option<&'r crate::model::WonderSite> {
        let site = self.quotes.game.world.wonder_sites.get(&plot)?;
        (self.actor.visible.contains(&plot) || self.actor.cities.contains(&site.city))
            .then_some(site)
    }

    fn with_occupants_at<T>(
        &self,
        plot: PlotId,
        query: impl FnOnce(&[DeploymentOccupant]) -> T,
    ) -> T {
        let mut occupants = self.occupants.borrow_mut();
        query(
            occupants
                .entry(plot)
                .or_insert_with(|| self.collect_occupants(plot)),
        )
    }
}

struct CityConstruction<'v, 'a, 'r> {
    view: &'v ConstructionView<'a, 'r>,
    id: CityId,
    city: &'r City,
    quotes: CityPurchaseQuotes<'v, 'r>,
    map: PlacementMap<'r>,
}

impl CityConstruction<'_, '_, '_> {
    fn assess(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        method: ConstructionMethod,
    ) -> Result<ConstructionChoice, String> {
        let shop_method = match method {
            ConstructionMethod::Select => {
                if self.city.production.as_ref() == Some(item) {
                    return Err("production already selected".into());
                }
                check_direct_selection(content.rules, self.city, item)?;
                AcquisitionMethod::Selection
            }
            ConstructionMethod::Append => {
                check_append(content.rules, self.city, item)?;
                if spatial_site(item).is_some()
                    || (self.city.production.is_none()
                        && self.city.production_bank.queue.is_empty())
                {
                    AcquisitionMethod::Selection
                } else {
                    AcquisitionMethod::Queue
                }
            }
            ConstructionMethod::Purchase(currency) => AcquisitionMethod::Purchase {
                faith: currency == Currency::Faith,
            },
        };
        self.assess_order(content, item, shop_method)
    }

    fn assess_order(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        method: AcquisitionMethod,
    ) -> Result<ConstructionChoice, String> {
        let rules = content.rules;
        let game = self.view.quotes.game;
        if !crate::congress::production_allowed(rules, game, item) {
            return Err("production blocked by world congress".into());
        }
        let currency = match method {
            AcquisitionMethod::Purchase { faith } => Some(if faith {
                Currency::Faith
            } else {
                Currency::Gold
            }),
            _ => None,
        };
        let speed_percent = self.view.quotes.speed;
        let successors = if let Production::Unit(order) = item
            && checks_unit_supersession(self.city, item, method)
        {
            unit_economy::fundable_training_successors(
                content,
                order,
                unit_economy::adapter::acquisition_retained_percent(game, self.id),
                speed_percent,
                self.quotes.has_military_academy(),
            )
        } else {
            Vec::new()
        };
        let successor_items: Vec<_> = successors.iter().cloned().map(Production::Unit).collect();
        let orders = || std::iter::once(item).chain(&successor_items);
        let order_facts = city_order_facts(
            &self.view.quotes,
            self.id,
            Some(&self.quotes),
            orders(),
            currency.map_or(QuoteCurrencies::Neither, QuoteCurrencies::Only),
        );
        let mut facts = ConstructionFacts::default();
        if orders().any(|item| matches!(item, Production::Unit(order) if rules.units.get(order.as_str()).is_some_and(|u| u.can_trade))) {
            let actor = self.view.quotes.actor;
            facts.trader_capacity_available = Some(*self.view.trader_capacity.get_or_init(|| {
                owned_trader_count(rules, game, actor) < trade_capacity(rules, game, actor)
            }));
        }
        let mut order_facts = order_facts;
        let spatial_map = spatial_site(item)
            .map(|plot| self.spatial_facts(item, plot, currency, &mut facts, &mut order_facts));
        let context = ConstructionContext {
            content,
            city_id: self.id,
            city: self.city,
            city_facts: &order_facts,
            facts: &facts,
            map: spatial_map.as_ref().unwrap_or(&self.map),
            expedition_destination: expedition_destination(game),
            speed_percent,
            fundable_successors: Some(&successors),
            district_discovery: None,
        };
        let assessment = eligibility(&context, item, method, None)?;
        self.finish_assessment(item, currency, &context, assessment)
    }

    fn finish_assessment(
        &self,
        item: &Production,
        currency: Option<Currency>,
        context: &ConstructionContext<'_>,
        assessment: AcquisitionAssessment,
    ) -> Result<ConstructionChoice, String> {
        let mut uncertain = assessment.uncertain;
        let mut purchase_cost = None;
        if let Some(currency) = currency {
            let faith = currency == Currency::Faith;
            let budget = if faith {
                self.view.actor.faith
            } else {
                self.view.actor.gold
            };
            purchase_cost = if let Some(plan) = assessment.district_purchase {
                Some(plan.currency_cost)
            } else {
                item_key(item)
                    .and_then(|key| context.city_facts.prices.get(&key))
                    .and_then(|prices| if faith { prices.faith } else { prices.gold })
            };
            if purchase_cost.is_some_and(|cost| cost > budget) {
                return Err("insufficient funds".into());
            }
            if let Production::Unit(order) = item {
                require(
                    self.deployment(order.as_str(), context.map),
                    "unit deployment depends on stale or unknown plots",
                    &mut uncertain,
                )?;
            }
        }
        let availability = match uncertain {
            Some(reason) if spatial_site(item).is_some() => Availability::Unconfirmed { reason },
            Some(reason) => Availability::Conditional { reason },
            None if assessment.dam_river_unconfirmed => Availability::Conditional {
                reason: "Dam river availability depends on unexplored or fogged banks".into(),
            },
            None => Availability::Known,
        };
        Ok(ConstructionChoice {
            availability,
            purchase_cost,
        })
    }

    fn deployment(&self, key: &str, map: &PlacementMap<'_>) -> Check {
        let (rules, game) = (self.view.quotes.rules, self.view.quotes.game);
        if rules
            .units
            .get(key)
            .is_some_and(|def| def.domain == Domain::Air)
        {
            let placements = crate::air::recruitment_slots(
                rules,
                game,
                self.id,
                |base| crate::air::occupancy(game, base),
                None,
            );
            return map.any(placements.map(|(_, plot)| plot), |plot| {
                self.view.with_occupants_at(plot, |occupants| {
                    air_deployment_slot(self.city.owner, plot, map.tile(plot), occupants)
                })
            });
        }
        map.any(
            deployment_candidates(rules, self.city, key, map, true),
            |plot| {
                self.view.with_occupants_at(plot, |occupants| {
                    deployment_slot(rules, self.city, key, map, occupants, plot)
                })
            },
        )
    }

    fn spatial_facts(
        &self,
        item: &Production,
        plot: PlotId,
        currency: Option<Currency>,
        facts: &mut ConstructionFacts,
        order_facts: &mut CityConstructionFacts,
    ) -> PlacementMap<'_> {
        let (rules, game, actor) = (
            self.view.quotes.rules,
            self.view.quotes.game,
            self.city.owner,
        );
        let geometry = self.map.geometry;
        let player = self.view.actor;
        let neighbors = geometry.neighbors(plot);
        let is_panama =
            matches!(item, Production::Wonder {kind, ..} if crate::canals::is_panama(rules, kind));
        let relevant_plots =
            std::iter::once(plot).chain(neighbors.iter().copied().filter(|_| is_panama));
        facts.start_era = game.world.start_era;
        let mut natural_wonders = BTreeSet::new();
        let mut contaminated = self.map.contaminated.clone();
        let geography = &game.systems.geography;
        for site in relevant_plots {
            if let Some(current) = self.view.disclosed_wonder_site(site) {
                facts.wonder_sites.insert(site, current.clone());
            }
            if self.city.territory.contains(&site) && crate::culture::protected_plot(game, site) {
                facts.protected_plots.insert(site);
            }
            if self.view.fallout(site) {
                contaminated.insert(site);
            }
            if player.discovered.contains(&site)
                && geography.knowledge.get(&actor).is_some_and(|known| {
                    known.wonders.iter().any(|id| {
                        geography
                            .wonders
                            .get(id)
                            .is_some_and(|w| w.tiles.contains(&site))
                    })
                })
            {
                natural_wonders.insert(site);
            }
        }
        facts.protected_features = crate::congress::ClearableFeature::ALL
            .into_iter()
            .filter(|feature| !crate::congress::feature_clear_allowed(game, feature.feature()))
            .collect();
        let mut districts = self.map.districts.clone();
        order_facts.extra_specialty_districts = extra_specialty_districts(game, self.id);
        if let Production::Wonder { kind, .. } = item {
            facts.completed_wonders_known = true;
            if game.world.wonders.contains_key(kind)
                || game
                    .systems
                    .ordinary_content
                    .completed_wonder_grants
                    .contains(kind)
            {
                facts.completed_wonders.insert(kind.clone());
            }
            if let Some(city) = self.view.own_placed_wonder(kind) {
                facts.own_wonders_in_progress.insert(kind.clone(), city);
            }
            if let Some(resources) = game
                .systems
                .culture
                .people_effects
                .revealed_resources
                .get(&actor)
            {
                facts.revealed_resources.clone_from(resources);
            }
            facts.original_capital_continent =
                crate::geography::original_capital_continent(game, actor);
            for neighbor in neighbors {
                if let Some((id, d)) = self.visible_district_at(neighbor) {
                    districts.entry(id).or_insert(d);
                }
            }
        }
        let mut river_edges = Cow::Borrowed(self.map.river_edges.as_ref());
        if let Production::District { kind, .. } = item {
            if crate::ordinary_content::government_plaza_district(rules, kind)
                || crate::ordinary_content::diplomatic_quarter_district(rules, kind)
            {
                districts.extend(self.view.empire_districts().iter().copied());
            }
            if kind == "dam" {
                let mut edges = BTreeSet::new();
                self.chart_river_from(plot, &mut edges);
                let banks: BTreeSet<_> = edges.iter().flat_map(|&(a, b)| [a, b]).collect();
                for bank in banks {
                    if let Some((id, district)) = self.visible_district_at(bank).filter(|(_, d)| {
                        d.kind == "dam" && d.construction == ConstructionStatus::Complete
                    }) {
                        districts.entry(id).or_insert(district);
                        self.chart_river_from(bank, &mut edges);
                    }
                }
                river_edges = Cow::Owned(edges);
            }
            if currency.is_some() {
                let terms = district_purchase_terms(rules, game, self.id);
                if terms.is_some_and(|terms| currency == Some(terms.currency)) {
                    facts.district_pricing = self
                        .view
                        .district_pricing
                        .get_or_init(|| crate::district_pricing::context(rules, game, actor))
                        .clone();
                }
                order_facts.district_purchase = terms;
            }
        }
        PlacementMap {
            geometry,
            tiles: self.map.tiles,
            districts,
            natural_wonders,
            continents: self.map.continents,
            contaminated,
            coastal_flood: CoastalFlood::Game(game),
            river_edges,
            rivers: OnceCell::new(),
        }
    }

    fn visible_district_at(&self, plot: PlotId) -> Option<(DistrictId, DistrictFacts<'_>)> {
        let id = self.map.tile(plot)?.district?;
        let district = self
            .view
            .quotes
            .game
            .districts
            .get(id)
            .filter(|d| d.plot == plot)?;
        Some((id, DistrictFacts::from_district(district, false)))
    }

    fn chart_river_from(&self, plot: PlotId, edges: &mut BTreeSet<RiverEdge>) {
        let geometry = self.map.geometry;
        let charted = |&(a, b): &RiverEdge| self.map.river_edge(a, b) == Check::Yes;
        let mut queue: Vec<_> = geometry
            .neighbors(plot)
            .into_iter()
            .map(|other| (plot.min(other), plot.max(other)))
            .filter(charted)
            .filter(|edge| edges.insert(*edge))
            .collect();
        while let Some(edge) = queue.pop() {
            queue.extend(
                edges_sharing_river_vertex(geometry, edge)
                    .filter(charted)
                    .filter(|edge| edges.insert(*edge)),
            );
        }
    }

    fn spatial_candidates(
        &self,
        content: &ContentAccess<'_>,
        category: ConstructionCategory,
        method: ConstructionMethod,
    ) -> Vec<(Production, ConstructionChoice)> {
        let rules = content.rules;
        let mut out = Vec::new();
        let mut consider = |item| {
            if let Ok(choice) = self.assess(content, &item, method) {
                out.push((item, choice));
            }
        };
        match category {
            ConstructionCategory::Repairs => {
                if matches!(method, ConstructionMethod::Purchase(_)) {
                    return out;
                }
                for (&id, district) in &self.map.districts {
                    if district.pillaged {
                        consider(Production::Repair(crate::tactics::RepairTarget::District(
                            id,
                        )));
                    }
                }
                for (&id, district) in &self.map.districts {
                    if let Some(buildings) = district.buildings {
                        for building in buildings.pillaged() {
                            consider(Production::Repair(crate::tactics::RepairTarget::Building {
                                district: id,
                                building: building.clone(),
                            }));
                        }
                    }
                }
            }
            ConstructionCategory::Districts => {
                let terms = if let ConstructionMethod::Purchase(currency) = method {
                    district_purchase_terms(rules, self.view.quotes.game, self.id)
                        .filter(|terms| terms.currency == currency)
                } else {
                    None
                };
                if matches!(method, ConstructionMethod::Purchase(_)) && terms.is_none() {
                    return out;
                }
                let kinds = rules
                    .districts
                    .iter()
                    .filter(|(kind, def)| {
                        kind.as_str() != "city_center"
                            && district_unlock(content, kind, &def.requirements).is_ok()
                    })
                    .collect::<Vec<_>>();
                for &plot in &self.city.territory {
                    for &(kind, district) in &kinds {
                        if !district.naval_passage {
                            consider(Production::District {
                                kind: kind.into(),
                                plot,
                                layout: DistrictLayout::SinglePlot,
                            });
                        } else if let Some(placed) = self
                            .map
                            .districts
                            .values()
                            .find(|d| d.plot == plot && d.kind == kind)
                        {
                            consider(Production::District {
                                kind: kind.into(),
                                plot,
                                layout: placed.layout.clone(),
                            });
                        } else if let Some(pairs) = crate::canals::ordinary_port_pairs(
                            self.map.geometry,
                            plot,
                            None,
                            |id| self.map.tile(id).cloned(),
                        ) {
                            for ports in pairs {
                                consider(Production::District {
                                    kind: kind.into(),
                                    plot,
                                    layout: DistrictLayout::NavalPassage { ports },
                                });
                            }
                        }
                    }
                }
            }
            ConstructionCategory::Wonders => {
                if matches!(method, ConstructionMethod::Purchase(_)) {
                    return out;
                }
                let game = self.view.quotes.game;
                let kinds = rules
                    .wonders
                    .iter()
                    .filter(|(kind, def)| {
                        !game.world.wonders.contains_key(*kind)
                            && !game
                                .systems
                                .ordinary_content
                                .completed_wonder_grants
                                .contains(*kind)
                            && game.world.start_era.allows_wonder(rules, def)
                            && super::super::requirements_met(content.player, &def.requirements)
                    })
                    .collect::<Vec<_>>();
                for &plot in &self.city.territory {
                    for &(kind, _) in &kinds {
                        if crate::canals::is_panama(rules, kind) {
                            let item = Production::Wonder {
                                kind: kind.clone(),
                                plot,
                                layout: WonderLayout::SinglePlot,
                            };
                            let mut facts = ConstructionFacts::default();
                            let mut order_facts = CityConstructionFacts::default();
                            let map =
                                self.spatial_facts(&item, plot, None, &mut facts, &mut order_facts);
                            let context = ConstructionContext {
                                content,
                                city_id: self.id,
                                city: self.city,
                                city_facts: &order_facts,
                                facts: &facts,
                                map: &map,
                                expedition_destination: ExpeditionDestination::STANDARD,
                                speed_percent: self.view.quotes.speed,
                                fundable_successors: None,
                                district_discovery: None,
                            };
                            for plan in canal_plans(&context, plot).0 {
                                consider(Production::Wonder {
                                    kind: kind.clone(),
                                    plot,
                                    layout: WonderLayout::Canal(plan),
                                });
                            }
                        } else if crate::bridges::is_bridge(rules, kind) {
                            if let Some(site) = self.view.disclosed_wonder_site(plot) {
                                consider(Production::Wonder {
                                    kind: kind.clone(),
                                    plot,
                                    layout: site.layout.clone(),
                                });
                            } else {
                                let axes = crate::bridges::axes(self.map.geometry, plot, |id| {
                                    self.map.tile(id).cloned()
                                })
                                .unwrap_or_else(|| vec![0, 1, 2]);
                                for axis in axes {
                                    consider(Production::Wonder {
                                        kind: kind.clone(),
                                        plot,
                                        layout: WonderLayout::Bridge { axis },
                                    });
                                }
                            }
                        } else {
                            consider(Production::Wonder {
                                kind: kind.clone(),
                                plot,
                                layout: WonderLayout::SinglePlot,
                            });
                        }
                    }
                }
            }
            _ => unreachable!("nonspatial construction category"),
        }
        out
    }
}
