//! Borrowed construction queries over one player's disclosed facts.
use super::*;
use crate::civilization::ReplacementIndex;
use crate::model::DistrictKind;
use crate::production::{
    QueueEdit, can_swap_active, check_append, check_direct_selection,
    explicit_wonder_plot_occupied, placed_wonder_order, stock_spatial_order,
    valid_wonder_footprint,
};
use std::cell::{Cell, RefCell};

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

impl ConstructionCategory {
    // Declaration order also indexes the compiled category flags.
    pub(crate) const ALL: [Self; 6] = [
        Self::Units,
        Self::Buildings,
        Self::Projects,
        Self::Districts,
        Self::Wonders,
        Self::Repairs,
    ];

    pub(crate) fn needs_luxuries(self, rules: &Ruleset) -> bool {
        let needs_luxury = |requirements| luxury_requirement(rules, requirements);
        match self {
            Self::Units => rules.units.values().any(|d| needs_luxury(&d.requirements)),
            Self::Buildings => rules
                .buildings
                .values()
                .any(|d| needs_luxury(&d.requirements)),
            Self::Projects => rules
                .projects
                .values()
                .any(|d| needs_luxury(&d.requirements)),
            Self::Districts => rules
                .districts
                .values()
                .any(|d| needs_luxury(&d.requirements)),
            Self::Wonders => {
                rules
                    .wonders
                    .values()
                    .any(|d| needs_luxury(&d.requirements))
                    || rules
                        .districts
                        .values()
                        .any(|d| d.naval_passage && needs_luxury(&d.requirements))
            }
            Self::Repairs => false,
        }
    }
}

fn luxury_requirement(rules: &Ruleset, requirements: &crate::rules::Requirements) -> bool {
    requirements
        .resource
        .as_ref()
        .and_then(|key| rules.resources.get(key))
        .is_some_and(|resource| resource.class == crate::rules::ResourceClass::Luxury)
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
    published_sightings: bool,
    actor: &'r Player,
    catalog: Option<ConstructionCatalog<'a, 'r>>,
    replacements: ReplacementIndex<'r>,
    luxury_player: OnceCell<Player>,
    trader_capacity: OnceCell<TraderRecruitmentCapacity<'r>>,
    district_pricing: OnceCell<Option<crate::district_pricing::Context>>,
    empire_districts: OnceCell<Vec<(DistrictId, DistrictFacts<'r>)>>,
    completed_wonders: OnceCell<BTreeSet<WonderKind>>,
    own_wonders_in_progress: OnceCell<BTreeMap<WonderKind, BTreeSet<CityId>>>,
    own_units_by_plot: OnceCell<BTreeMap<PlotId, Vec<UnitId>>>,
    fallback_units_by_plot: OnceCell<BTreeMap<PlotId, Vec<UnitId>>>,
    people_by_plot: OnceCell<BTreeMap<PlotId, Vec<GreatPersonOccupant>>>,
    occupants: RefCell<BTreeMap<PlotId, Vec<DeploymentOccupant>>>,
}

impl<'a, 'r: 'a> ConstructionView<'a, 'r> {
    pub(crate) fn great_person_deployment(
        &self,
        city: CityId,
        admiral: bool,
        source: Option<PlotId>,
    ) -> Option<bool> {
        let city = self.city(city).ok()?;
        GreatPersonPlacement::candidate_availability(GreatPersonPlacement::candidate_checks(
            city.map(),
            self.quotes.rules,
            city.city,
            admiral,
            source,
            |plot| {
                self.with_special_occupants_at(plot, |occupants| {
                    deployment_occupancy_blocks(
                        occupants,
                        OccupancyLayer::Civilian,
                        city.city.owner,
                        plot,
                        !admiral,
                        source.is_none(),
                    )
                })
            },
        ))
    }

    pub(crate) fn new(
        rules: &'r Ruleset,
        game: &'r Game,
        actor: PlayerId,
        compiled: Option<&'a crate::rules::DecisionRules<'r>>,
    ) -> Option<Self> {
        let actor_player = game.players.get(actor)?;
        Some(Self {
            quotes: PurchaseQuotes::new(rules, game, actor),
            published_sightings: false,
            actor: actor_player,
            catalog: compiled.map(|rules| ConstructionCatalog::new(rules).for_actor(actor)),
            replacements: ReplacementIndex::new(rules, actor_player),
            luxury_player: OnceCell::new(),
            trader_capacity: OnceCell::new(),
            district_pricing: OnceCell::new(),
            empire_districts: OnceCell::new(),
            completed_wonders: OnceCell::new(),
            own_wonders_in_progress: OnceCell::new(),
            own_units_by_plot: OnceCell::new(),
            fallback_units_by_plot: OnceCell::new(),
            people_by_plot: OnceCell::new(),
            occupants: RefCell::new(BTreeMap::new()),
        })
    }

    pub(crate) fn with_published_sightings(mut self, published: bool) -> Self {
        self.published_sightings = published;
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

    /// Deployment for grants and specialized purchases outside ordinary recruitment.
    /// Some(false) indicates a known slot and Some(true) a possible slot under fog.
    pub(crate) fn special_deployment(&self, city: CityId, key: &str) -> Option<bool> {
        let local = self.city(city).ok()?;
        let (rules, game) = (self.quotes.rules, self.quotes.game);
        let definition = rules.units.get(key)?;
        let map = local.map();
        let available = if definition.domain == Domain::Air {
            let access = crate::air::BaseAccessIndex::new(rules, game, self.quotes.actor);
            let plots = crate::air::recruitment_slots(
                rules,
                game,
                city,
                |base| crate::air::occupancy(game, base),
                Some(&access),
            )
            .map(|(_, plot)| plot);
            map.any(plots, |plot| {
                self.with_special_occupants_at(plot, |occupants| {
                    air_deployment_slot(local.city.owner, plot, map.tile(plot), occupants)
                })
            })
        } else {
            map.any(
                deployment_candidates(rules, local.city, key, map, false),
                |plot| {
                    if definition.domain == Domain::Land
                        && self
                            .actor
                            .known_plots
                            .get(&plot)
                            .is_some_and(|p| !land_deployment_terrain(p))
                    {
                        return Check::No;
                    }
                    self.with_special_occupants_at(plot, |occupants| {
                        deployment_slot(rules, local.city, key, map, occupants, plot)
                    })
                },
            )
        };
        match available {
            Check::Yes => Some(false),
            Check::Unknown => Some(true),
            Check::No => None,
        }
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
                (!stock_spatial_order(self.quotes.rules, item)).then_some(item)
            }
            QueueEdit::Retry => {
                if c.production.is_some() {
                    return Err("no waiting production queue head".into());
                }
                let entry = queue.entry(0).ok_or("no waiting production queue head")?;
                if explicit_wonder_plot_occupied(self.quotes.game, city, entry) {
                    return Err("explicit wonder plot already contains the placed wonder".into());
                }
                Some(entry.item())
            }
        };
        if let Some(item) = item {
            let choice = local.assess_order(
                &self.content_for(item),
                item,
                AcquisitionMethod::QueuePromotion,
                None,
            )?;
            return match choice.availability {
                Availability::Known => Ok(choice),
                Availability::Conditional { ref reason }
                    if matches!(
                        reason.as_str(),
                        DAM_RIVER_UNCONFIRMED | LAKE_BOUNDARY_UNCONFIRMED
                    ) =>
                {
                    Ok(ConstructionChoice {
                        availability: Availability::Known,
                        purchase_cost: None,
                    })
                }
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

    pub(crate) fn city(&self, id: CityId) -> Result<CityConstruction<'_, 'a, 'r>, String> {
        if !self.actor.alive {
            return Err("player is not alive".into());
        }
        let game = self.quotes.game;
        let city = game
            .cities
            .get(id)
            .filter(|city| city.owner == self.quotes.actor)
            .ok_or("city is not owned by this player")?;
        Ok(CityConstruction {
            view: self,
            id,
            city,
            quotes: CityPurchaseQuotes::new(&self.quotes, id, city),
            air_training: OnceCell::new(),
            flood_barrier_lowlands: OnceCell::new(),
            formation_gates: FormationCityGates::default(),
            stock_purchase_sites: RefCell::new(Vec::new()),
            map: OnceCell::new(),
        })
    }

    fn fallout(&self, plot: PlotId) -> bool {
        self.actor.visible.contains(&plot) && crate::air::fallout_at(self.quotes.game, plot)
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
                    if luxury_requirement(rules, &def.requirements) {
                        break true;
                    }
                    let Some(base) = def.upgrades_to.as_deref() else {
                        break false;
                    };
                    kind =
                        civilization::replacement_for(rules, self.actor, ContentKind::Unit, base);
                }
            }
            Production::Building(key) => building_definition(rules, self.catalog.as_ref(), key)
                .is_some_and(|def| luxury_requirement(rules, &def.requirements)),
            Production::Project(key) => rules
                .projects
                .get(key.as_str())
                .is_some_and(|def| luxury_requirement(rules, &def.requirements)),
            Production::District { kind, .. } => {
                district_definition(rules, self.catalog.as_ref(), kind)
                    .is_some_and(|def| luxury_requirement(rules, &def.requirements))
            }
            Production::Wonder { kind, .. } => {
                wonder_definition(rules, self.catalog.as_ref(), kind).is_some_and(|def| {
                    luxury_requirement(rules, &def.requirements)
                        || def.has_canal_layout()
                            && rules.districts.values().any(|district| {
                                district.naval_passage
                                    && luxury_requirement(rules, &district.requirements)
                            })
                })
            }
            Production::Repair(_) => false,
        };
        ContentAccess::new(rules, self.player_with_luxuries_if(needs_luxuries))
    }

    pub(crate) fn content_for_category(&self, category: ConstructionCategory) -> ContentAccess<'_> {
        let needs_luxuries = self.catalog.as_ref().map_or_else(
            || category.needs_luxuries(self.quotes.rules),
            |catalog| catalog.category_needs_luxuries(category),
        );
        ContentAccess::with_replacements(
            self.quotes.rules,
            self.player_with_luxuries_if(needs_luxuries),
            &self.replacements,
        )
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

    fn collect_occupants(
        &self,
        plot: PlotId,
        knowledge: Option<&crate::visibility::intelligence::PlayerEntityKnowledge>,
    ) -> Vec<DeploymentOccupant> {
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
        let visible = self.actor.visible.contains(&plot);
        let foreign = knowledge
            .filter(|_| visible)
            .into_iter()
            .flat_map(|known| known.current_units_at(plot))
            .map(|(_, u)| (u.owner, u.plot, u.kind.as_str(), u.embarked, u.hp));
        let from_unit = |id| {
            let u = game.units.get(id).filter(|u| u.plot == plot)?;
            Some((u.owner, u.plot, u.kind.as_str(), u.embarked, u.hp))
        };
        // Authored games can arrive here before their first publication.
        let fallback = (knowledge.is_none() && visible)
            .then(|| {
                self.fallback_units_by_plot
                    .get_or_init(|| {
                        self.units_by_plot(game.units.iter().filter_map(|(id, unit)| {
                            (unit.owner != actor
                                && crate::visibility::unit_visible(rules, game, actor, id))
                            .then_some(id)
                        }))
                    })
                    .get(&plot)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter_map(from_unit)
            })
            .into_iter()
            .flatten();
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
                .filter_map(from_unit)
                .chain(foreign)
                .chain(fallback),
            people.get(&plot).into_iter().flatten().copied(),
            |plot| {
                self.disclosed_wonder_site(plot).is_some_and(|site| {
                    site.status == ConstructionStatus::Complete
                        && wonder_definition(rules, self.catalog.as_ref(), &site.kind)
                            .is_some_and(WonderDef::has_bridge_layout)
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
                        (crate::ordinary_content::government_plaza_district(rules, d.kind)
                            || crate::ordinary_content::diplomatic_quarter_district(rules, d.kind))
                        .then(|| (id, DistrictFacts::from_district(d, true)))
                    })
                })
                .collect()
        })
    }

    fn completed_wonders(&self) -> &BTreeSet<WonderKind> {
        self.completed_wonders
            .get_or_init(|| completed_wonders(self.quotes.game))
    }

    fn own_wonder_in_progress(&self, kind: &WonderKind, city: CityId) -> Option<CityId> {
        self.own_wonders_in_progress
            .get_or_init(|| {
                own_wonders_in_progress(self.quotes.rules, self.quotes.game, self.quotes.actor)
            })
            .get(kind)
            .and_then(|cities| wonder_commitment_city(cities, city))
    }

    fn disclosed_wonder_site(&self, plot: PlotId) -> Option<&'r crate::model::WonderSite> {
        let site = self.quotes.game.world.wonder_sites.get(&plot)?;
        (self.actor.visible.contains(&plot) || self.actor.cities.contains(&site.city))
            .then_some(site)
    }

    fn with_special_occupants_at<T>(
        &self,
        plot: PlotId,
        read: impl FnOnce(&[DeploymentOccupant]) -> T,
    ) -> T {
        if self.published_sightings {
            self.with_occupants_at(plot, read)
        } else {
            read(&self.collect_occupants(plot, None))
        }
    }

    fn with_occupants_at<T>(
        &self,
        plot: PlotId,
        query: impl FnOnce(&[DeploymentOccupant]) -> T,
    ) -> T {
        let mut occupants = self.occupants.borrow_mut();
        query(occupants.entry(plot).or_insert_with(|| {
            let knowledge = self
                .quotes
                .game
                .systems
                .entity_knowledge
                .for_player(self.quotes.actor);
            self.collect_occupants(plot, knowledge)
        }))
    }
}

pub(crate) struct CityConstruction<'v, 'a, 'r> {
    view: &'v ConstructionView<'a, 'r>,
    id: CityId,
    city: &'r City,
    quotes: CityPurchaseQuotes<'v, 'r>,
    map: OnceCell<PlacementMap<'a>>,
    air_training: OnceCell<Result<Check, &'static str>>,
    flood_barrier_lowlands: OnceCell<Check>,
    formation_gates: FormationCityGates,
    stock_purchase_sites: RefCell<Vec<(StockPurchaseUnit, bool)>>,
}

impl<'a, 'r: 'a> CityConstruction<'_, 'a, 'r> {
    // Unit and building quotes can be screened before collecting placement facts.
    fn map(&self) -> &PlacementMap<'a> {
        self.map.get_or_init(|| {
            let view = self.view;
            let game = view.quotes.game;
            let districts: BTreeMap<_, _> = self
                .city
                .districts
                .iter()
                .filter_map(|&id| {
                    let district = game
                        .districts
                        .get(id)
                        .filter(|district| district.city == self.id)?;
                    Some((id, DistrictFacts::from_district(district, true)))
                })
                .collect();
            let known_fallout = districts
                .values()
                .map(|district| district.plot)
                .filter(|&plot| view.fallout(plot))
                .collect();
            PlacementMap {
                geometry: game.board.geometry(),
                resources: view.catalog.as_ref().map(ConstructionCatalog::resources),
                tiles: Tiles::Known {
                    plots: &view.actor.known_plots,
                    visible: &view.actor.visible,
                    discovered: &view.actor.discovered,
                },
                districts,
                natural_wonders: BTreeSet::new(),
                continents: &game.systems.geography.continents,
                known_fallout,
                game,
            }
        })
    }

    pub(crate) fn purchase_deployment_blocked(&self, item: &Production) -> bool {
        let Production::Unit(order) = item else {
            return false;
        };
        let (rules, game, actor) = (
            self.view.quotes.rules,
            self.view.quotes.game,
            self.city.owner,
        );
        let key = order.as_str();
        if !uses_stock_surface_recruitment(rules, key) {
            return false;
        }
        let definition = &rules.units[key];
        let unit = StockPurchaseUnit::new(key, definition);
        let mut sites = self.stock_purchase_sites.borrow_mut();
        if let Some((_, available)) = sites.iter().find(|(cached, _)| *cached == unit) {
            return !available;
        }
        let unit_visible = |id| crate::visibility::unit_visible(rules, game, actor, id);
        let available = stock_purchase_site_available(
            game,
            self.city,
            unit,
            || stock_naval_city_access(rules, self.city, self.map()) != Check::No,
            |plot| {
                stock_recruitment_slot_free_with(
                    rules,
                    game,
                    plot,
                    definition,
                    unit_visible,
                    |owner, plot| owner == actor || self.view.actor.visible.contains(&plot),
                )
            },
            |plot| stock_enemy_occupies(rules, game, actor, plot, unit_visible),
        );
        sites.push((unit, available));
        !available
    }

    pub(crate) fn candidates(
        &self,
        category: ConstructionCategory,
        method: ConstructionMethod,
    ) -> Vec<(Production, ConstructionChoice)> {
        let mut candidates = Vec::new();
        let content = self.view.content_for_category(category);
        if let ConstructionMethod::Purchase(currency) = method {
            let index = usize::from(currency == Currency::Faith);
            let mut requested = [false; 2];
            requested[index] = true;
            self.visit_purchase_choices(&content, category, requested, |item, mut choices| {
                if let Some(choice) = choices[index].take() {
                    candidates.push((item, choice));
                }
            });
        } else {
            self.visit_category_items(&content, category, |item| {
                if let Ok(choice) = self.assess(&content, &item, method) {
                    candidates.push((item, choice));
                }
            });
        }
        candidates
    }

    pub(crate) fn purchase_candidates(
        &self,
        category: ConstructionCategory,
        content: &ContentAccess<'_>,
    ) -> Vec<(Production, Currency)> {
        let mut purchases = Vec::new();
        self.visit_purchase_choices(content, category, [true, true], |item, choices| {
            let confirmed = choices.map(|choice| {
                choice.is_some_and(|choice| {
                    !matches!(choice.availability, Availability::Unconfirmed { .. })
                })
            });
            if confirmed != [false, false] && self.purchase_deployment_blocked(&item) {
                return;
            }
            match confirmed {
                [true, true] => {
                    purchases.push((item.clone(), Currency::Gold));
                    purchases.push((item, Currency::Faith));
                }
                [true, false] => purchases.push((item, Currency::Gold)),
                [false, true] => purchases.push((item, Currency::Faith)),
                [false, false] => {}
            }
        });
        // Nonspatial definitions are already in item order. Sort district plots
        // by item while preserving the authored order of layout variants.
        if category == ConstructionCategory::Districts {
            purchases.sort_by(|(left, _), (right, _)| match (left, right) {
                (
                    Production::District {
                        kind: left,
                        plot: x,
                        ..
                    },
                    Production::District {
                        kind: right,
                        plot: y,
                        ..
                    },
                ) => (x, left).cmp(&(y, right)),
                _ => unreachable!("purchases share their construction category"),
            });
        }
        purchases
    }

    fn visit_purchase_choices(
        &self,
        content: &ContentAccess<'_>,
        category: ConstructionCategory,
        requested: [bool; 2],
        mut visit: impl FnMut(Production, [Option<ConstructionChoice>; 2]),
    ) {
        let rules = content.rules;
        let catalog = self.view.catalog.as_ref();
        let can_afford = |index: usize, cost: i32| {
            can_afford_purchase(
                self.view.actor,
                [Currency::Gold, Currency::Faith][index],
                cost,
            )
        };
        let mut visit_funded = |item, costs: [Option<i32>; 2]| {
            let choices = std::array::from_fn(|index| {
                let cost = costs[index].filter(|&cost| can_afford(index, cost))?;
                let method = AcquisitionMethod::Purchase { faith: index == 1 };
                self.assess_order(content, &item, method, Some(cost)).ok()
            });
            visit(item, choices);
        };
        match category {
            ConstructionCategory::Units => {
                let mut visit_unit = |kind: UnitKind, definition: &UnitDef| {
                    if matches!(
                        definition.acquisition,
                        UnitAcquisition::Specialized | UnitAcquisition::GrantedOnly
                    ) || requires_separate_unit_recruitment(kind.as_str(), definition)
                    {
                        return;
                    }
                    let terms: [_; 2] = std::array::from_fn(|index| {
                        requested[index]
                            .then(|| {
                                self.quotes
                                    .unit_terms(kind.as_str(), Some(definition), index == 1)
                            })
                            .flatten()
                    });
                    if terms.iter().all(Option::is_none) {
                        return;
                    }
                    let mut order = UnitOrder::new(kind, UnitFormation::Single);
                    for formation in [
                        UnitFormation::Single,
                        UnitFormation::CorpsOrFleet,
                        UnitFormation::ArmyOrArmada,
                    ] {
                        if formation != UnitFormation::Single
                            && (!crate::formation_production::eligible(definition)
                                || self
                                    .formation_gates
                                    .check(
                                        rules,
                                        self.view.quotes.game,
                                        self.id,
                                        definition.domain,
                                        formation,
                                    )
                                    .is_err())
                        {
                            continue;
                        }
                        order.formation = formation;
                        let costs = std::array::from_fn(|index| {
                            terms[index]
                                .as_ref()
                                .map(|terms| terms.cost(&order, self.view.quotes.speed))
                        });
                        if costs
                            .iter()
                            .enumerate()
                            .any(|(index, cost)| cost.is_some_and(|cost| can_afford(index, cost)))
                        {
                            visit_funded(Production::Unit(order.clone()), costs);
                        }
                    }
                };
                if let Some(catalog) = catalog {
                    for (kind, definition) in catalog.eligible_units(content.player) {
                        visit_unit(kind, definition);
                    }
                } else {
                    for (kind, definition) in eligible_unit_definitions(content, None) {
                        visit_unit(kind, definition);
                    }
                }
            }
            ConstructionCategory::Buildings => {
                let mut visit_building = |kind: BuildingKind, definition: &BuildingDef| {
                    let costs = std::array::from_fn(|index| {
                        requested[index]
                            .then(|| {
                                self.quotes
                                    .building_cost(kind.as_str(), definition, index == 1)
                            })
                            .flatten()
                    });
                    if costs
                        .iter()
                        .enumerate()
                        .any(|(index, cost)| cost.is_some_and(|cost| can_afford(index, cost)))
                    {
                        visit_funded(Production::Building(kind), costs);
                    }
                };
                if let Some(catalog) = catalog {
                    for (kind, definition) in catalog.eligible_building_definitions(content.player)
                    {
                        visit_building(kind, definition);
                    }
                } else {
                    for (key, definition) in rules.buildings.iter() {
                        if super::super::requirements_met(content.player, &definition.requirements)
                        {
                            visit_building(key.as_str().into(), definition);
                        }
                    }
                }
            }
            ConstructionCategory::Districts => {
                let Some(terms) = district_purchase_terms(rules, self.view.quotes.game, self.id)
                else {
                    return;
                };
                let index = usize::from(terms.currency == Currency::Faith);
                if requested[index] {
                    self.visit_spatial_items(content, category, |item| {
                        let mut choices = [None, None];
                        choices[index] = self
                            .assess(content, &item, ConstructionMethod::Purchase(terms.currency))
                            .ok();
                        visit(item, choices);
                    });
                }
            }
            ConstructionCategory::Projects
            | ConstructionCategory::Wonders
            | ConstructionCategory::Repairs => {}
        }
    }

    /// Visit each authored or spatial item once, using the same category access
    /// for all acquisition methods. The catalog order is the advertisement order.
    pub(crate) fn visit_candidates(
        &self,
        mut visit: impl FnMut(&Production, &dyn Fn(ConstructionMethod) -> Option<ConstructionChoice>),
    ) {
        for category in ConstructionCategory::ALL {
            let content = self.view.content_for_category(category);
            self.visit_category_items(&content, category, |item| {
                visit(&item, &|method| self.assess(&content, &item, method).ok());
            });
        }
    }

    fn visit_category_items(
        &self,
        content: &ContentAccess<'_>,
        category: ConstructionCategory,
        visit: impl FnMut(Production),
    ) {
        match category {
            ConstructionCategory::Districts
            | ConstructionCategory::Wonders
            | ConstructionCategory::Repairs => self.visit_spatial_items(content, category, visit),
            _ => non_spatial_candidates(
                content.rules,
                content,
                self.view.catalog.as_ref(),
                Some(category),
            )
            .for_each(visit),
        }
    }

    /// An admitted Selection can also start as an Append if the queue admits it.
    /// Both methods use the same acquisition checks when production and queue are empty.
    pub(crate) fn selected_item_can_start_as_append(&self, item: &Production) -> bool {
        self.city.production.is_none()
            && self.city.production_bank.queue.is_empty()
            && check_append(self.view.quotes.rules, self.city, item).is_ok()
    }

    fn assess(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        method: ConstructionMethod,
    ) -> Result<ConstructionChoice, String> {
        let mut assessed_item = item;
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
                if stock_spatial_order(content.rules, item)
                    && let Some(prior) = placed_wonder_order(self.city, item)
                {
                    if prior != item
                        && !valid_wonder_footprint(content.rules, self.view.quotes.game, item)
                    {
                        return Err("invalid queued wonder footprint".into());
                    }
                    assessed_item = prior;
                }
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
        self.assess_order(content, assessed_item, shop_method, None)
    }

    fn assess_order(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        method: AcquisitionMethod,
        prequoted: Option<i32>,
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
                self.view
                    .catalog
                    .as_ref()
                    .map(|catalog| catalog.unit_access(content.player))
                    .as_ref(),
                order,
                self.quotes
                    .resource_terms(needs_seaport_resource_fact(rules, order)),
                speed_percent,
            )
        } else {
            Vec::new()
        };
        let successor_items: Vec<_> = successors.iter().cloned().map(Production::Unit).collect();
        let orders = || std::iter::once(item).chain(&successor_items);
        let river_unconfirmed = Cell::new(false);
        let fallout_unconfirmed = Cell::new(false);
        let mut order_facts = city_order_facts(
            &self.view.quotes,
            self.id,
            Some(&self.quotes),
            orders(),
            self.view.catalog.as_ref(),
            currency.map_or(QuoteCurrencies::Neither, |currency| QuoteCurrencies::Only {
                currency,
                prequoted,
            }),
            OrderChecks {
                formation_gates: &self.formation_gates,
                air_training: || self.air_training().map(|_| ()),
                has_lowlands: || self.flood_barrier_lowlands() != Check::No,
                has_river: |plot| {
                    self.view.actor.known_plots.get(&plot).map_or_else(
                        || {
                            river_unconfirmed.set(true);
                            true
                        },
                        |tile| tile.river,
                    )
                },
                power_project_available: |key: &str| {
                    let known = crate::environment::project_allowed_with_fallout(
                        game,
                        self.id,
                        key,
                        |plot| {
                            if self.map().tile(plot).is_none() {
                                fallout_unconfirmed.set(true);
                                return true;
                            }
                            self.view.fallout(plot)
                        },
                    );
                    if known {
                        fallout_unconfirmed.set(false);
                    }
                    known || fallout_unconfirmed.get()
                },
            },
        );
        let mut disclosed_uncertainty = if river_unconfirmed.get() {
            Some("City Center river information unavailable".into())
        } else if fallout_unconfirmed.get() {
            Some("reactor fallout conditions are not currently visible".into())
        } else {
            None
        };
        if self.air_training.get() == Some(&Ok(Check::Unknown)) {
            for unit in orders().filter_map(|item| match item {
                Production::Unit(order)
                    if rules
                        .units
                        .get(order.as_str())
                        .is_some_and(|def| def.domain == Domain::Air) =>
                {
                    Some(order)
                }
                _ => None,
            }) {
                if order_facts
                    .unit_recruitment
                    .get(unit)
                    .is_some_and(Result::is_ok)
                {
                    order_facts.unit_recruitment.remove(unit);
                    if matches!(item, Production::Unit(selected) if unit == selected) {
                        disclosed_uncertainty =
                            Some("Aerodrome training conditions are not currently visible".into());
                    }
                }
            }
        }
        if matches!(item, Production::Building(kind) if kind.as_str() == "flood_barrier")
            && self.flood_barrier_lowlands.get() == Some(&Check::Unknown)
        {
            disclosed_uncertainty =
                Some("Coastal Lowland territory is not currently visible".into());
        }
        let mut facts = ConstructionFacts::default();
        let mut trade_orders = orders()
            .filter_map(|item| trade_capable_order(rules, item))
            .peekable();
        if trade_orders.peek().is_some() {
            let capacity = self.view.trader_capacity.get_or_init(|| {
                TraderRecruitmentCapacity::new(self.view.quotes.rules, game, self.view.quotes.actor)
            });
            facts.available_trade_recruitment.extend(
                trade_orders
                    .filter(|kind| capacity.is_available(self.id, kind))
                    .cloned(),
            );
        }
        let spatial_map = spatial_site(item)
            .map(|plot| self.spatial_facts(item, plot, currency, &mut facts, &mut order_facts));
        let context = ConstructionContext {
            catalog: self.view.catalog.as_ref(),
            content,
            city_id: self.id,
            city: self.city,
            city_facts: &order_facts,
            facts: &facts,
            map: spatial_map.as_ref().unwrap_or_else(|| self.map()),
            expedition_destination: expedition_destination(game),
            speed_percent,
            fundable_successors: Some(&successors),
        };
        let mut assessment = eligibility(&context, item, method)?;
        if disclosed_uncertainty.is_some() {
            assessment.uncertain = disclosed_uncertainty;
        }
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
            purchase_cost = if let Some(plan) = assessment.district_purchase {
                Some(plan.currency_cost)
            } else {
                item_key(item)
                    .and_then(|key| context.city_facts.prices.get(&key))
                    .and_then(|prices| if faith { prices.faith } else { prices.gold })
            };
            if purchase_cost
                .is_some_and(|cost| !can_afford_purchase(self.view.actor, currency, cost))
            {
                return Err("insufficient funds".into());
            }
            // Stock surface-unit purchase previews skip the command's deployment check.
            if let Production::Unit(order) = item
                && !uses_stock_surface_recruitment(context.content.rules, order.as_str())
            {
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
                reason: DAM_RIVER_UNCONFIRMED.into(),
            },
            None if assessment.lake_boundary_unconfirmed => Availability::Conditional {
                reason: LAKE_BOUNDARY_UNCONFIRMED.into(),
            },
            None => Availability::Known,
        };
        Ok(ConstructionChoice {
            availability,
            purchase_cost,
        })
    }

    fn air_training(&self) -> Result<Check, &'static str> {
        *self.air_training.get_or_init(|| {
            let (base, plot, capacity) = self
                .aerodrome()
                .ok_or("aircraft training requires an operational Aerodrome in this city")?;
            if self.map().tile(plot).is_none() {
                return Ok(Check::Unknown);
            }
            if self.view.fallout(plot) {
                return Err("the Aerodrome is contaminated by fallout");
            }
            if self.enemy_controls_airbase(plot) {
                return Err("the Aerodrome is occupied by an enemy combat unit");
            }
            if self.owned_aircraft_at(base) >= capacity {
                return Err("the Aerodrome has no free aircraft slots");
            }
            Ok(Check::Yes)
        })
    }

    fn aerodrome(&self) -> Option<(crate::air::Base, PlotId, usize)> {
        let game = self.view.quotes.game;
        let map = self.map();
        let id = self.city.districts.iter().copied().find(|id| {
            map.districts.get(id).is_some_and(|d| {
                d.kind == DistrictKind::Aerodrome && d.construction == ConstructionStatus::Complete
            })
        })?;
        let base = crate::air::Base::Aerodrome(id);
        let (_, plot, capacity) = crate::air::base_info(self.view.quotes.rules, game, base)?;
        Some((base, plot, capacity))
    }

    fn owned_aircraft_at(&self, base: crate::air::Base) -> usize {
        let game = self.view.quotes.game;
        {
            return crate::air::occupancy(game, base);
        }
    }

    fn enemy_controls_airbase(&self, plot: PlotId) -> bool {
        self.view.with_occupants_at(plot, |occupants| {
            occupants.iter().any(|occupant| {
                occupant.blocks_airbase
                    && crate::systems::is_at_war(
                        self.view.quotes.game,
                        self.city.owner,
                        occupant.owner,
                    )
            })
        })
    }

    fn flood_barrier_lowlands(&self) -> Check {
        *self.flood_barrier_lowlands.get_or_init(|| {
            let hazards = &self.view.quotes.game.systems.environment.hazards;
            let map = self.map();
            map.any(self.city.territory.iter().copied(), |plot| {
                if map.tile(plot).is_none() {
                    Check::Unknown
                } else {
                    Check::from(
                        hazards
                            .get(&plot)
                            .is_some_and(|h| h.lowland.is_some() && !h.submerged),
                    )
                }
            })
        })
    }

    fn deployment(&self, key: &str, map: &PlacementMap<'_>) -> Check {
        let rules = self.view.quotes.rules;
        if rules
            .units
            .get(key)
            .is_some_and(|def| def.domain == Domain::Air)
        {
            let Some(aerodrome) = self.aerodrome() else {
                return Check::No;
            };
            let city_center = (crate::air::Base::City(self.id), self.city.plot, 1);
            return [aerodrome, city_center].into_iter().fold(
                Check::No,
                |available, (base, plot, capacity)| {
                    if self.owned_aircraft_at(base) >= capacity
                        || self.view.fallout(plot) && base == aerodrome.0
                    {
                        return available;
                    }
                    available.or(self.view.with_occupants_at(plot, |occupants| {
                        air_deployment_slot(self.city.owner, plot, map.tile(plot), occupants)
                    }))
                },
            );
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
        let map = self.map();
        let geometry = map.geometry;
        let player = self.view.actor;
        let neighbors = geometry.neighbors(plot);
        let is_panama = matches!(item, Production::Wonder {kind, ..}
                if wonder_definition(rules, self.view.catalog.as_ref(), kind)
                    .is_some_and(WonderDef::has_canal_layout));
        let relevant_plots =
            std::iter::once(plot).chain(neighbors.iter().copied().filter(|_| is_panama));
        facts.start_era = game.world.start_era;
        let mut natural_wonders = BTreeSet::new();
        let mut known_fallout = map.known_fallout.clone();
        let geography = &game.systems.geography;
        for site in relevant_plots {
            if let Some(current) = self.view.disclosed_wonder_site(site) {
                facts.wonder_sites.insert(site, current.clone());
            }
            if self.city.territory.contains(&site) && crate::culture::protected_plot(game, site) {
                facts.protected_plots.insert(site);
            }
            if self.view.fallout(site) {
                known_fallout.insert(site);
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
        let mut districts = map.districts.clone();
        order_facts.extra_specialty_districts = extra_specialty_districts(game, self.id);
        if let Production::Wonder { kind, .. } = item {
            let kind = wonder_fact_kind(game, Cow::Borrowed(kind));
            facts.completed_wonders_known = true;
            if let Some(city) = self.view.own_wonder_in_progress(kind.as_ref(), self.id) {
                facts
                    .own_wonders_in_progress
                    .insert(kind.as_ref().clone(), city);
            }
            if self.view.completed_wonders().contains(kind.as_ref()) {
                facts.completed_wonders.insert(kind.into_owned());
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
        if let Production::District { kind, .. } = item {
            if crate::ordinary_content::government_plaza_district(rules, *kind)
                || crate::ordinary_content::diplomatic_quarter_district(rules, *kind)
            {
                districts.extend(self.view.empire_districts().iter().copied());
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
            tiles: map.tiles,
            resources: map.resources,
            districts,
            natural_wonders,
            continents: map.continents,
            known_fallout,
            game,
        }
    }

    fn visible_district_at(&self, plot: PlotId) -> Option<(DistrictId, DistrictFacts<'_>)> {
        let id = self.map().tile(plot)?.district?;
        let district = self
            .view
            .quotes
            .game
            .districts
            .get(id)
            .filter(|d| d.plot == plot)?;
        Some((id, DistrictFacts::from_district(district, false)))
    }

    fn visit_spatial_items(
        &self,
        content: &ContentAccess<'_>,
        category: ConstructionCategory,
        mut visit: impl FnMut(Production),
    ) {
        let rules = content.rules;
        let map = self.map();
        match category {
            ConstructionCategory::Repairs => {
                for (&id, district) in &map.districts {
                    if district.pillaged {
                        visit(Production::Repair(crate::tactics::RepairTarget::District(
                            id,
                        )));
                    }
                }
                for (&id, district) in &map.districts {
                    if let Some(buildings) = district.buildings {
                        for building in buildings.pillaged() {
                            visit(Production::Repair(crate::tactics::RepairTarget::Building {
                                district: id,
                                building: building.clone(),
                            }));
                        }
                    }
                }
                let game = self.view.quotes.game;
                for plot in crate::production::pillaged_wonder_plots(game, self.id) {
                    visit(Production::Repair(crate::tactics::RepairTarget::Wonder(
                        plot,
                    )));
                }
            }
            ConstructionCategory::Districts => {
                let kinds: Vec<_> = if let Some(catalog) = &self.view.catalog {
                    catalog
                        .districts()
                        .filter(|(kind, _, requirements)| {
                            if *kind == DistrictKind::CityCenter {
                                return false;
                            }
                            let availability = catalog
                                .infrastructure()
                                .district_availability(content.player, kind);
                            district_unlock(content, *kind, requirements, availability).is_ok()
                        })
                        .map(|(kind, def, _)| (kind, def))
                        .collect()
                } else {
                    rules
                        .districts
                        .iter()
                        .filter(|(kind, def)| {
                            *kind != DistrictKind::CityCenter
                                && district_unlock(
                                    content,
                                    *kind,
                                    &AcquisitionPrerequisites::Named(&def.requirements),
                                    None,
                                )
                                .is_ok()
                        })
                        .map(|(kind, def)| (DistrictKind::from(kind), def))
                        .collect()
                };
                for &plot in &self.city.territory {
                    for (kind, district) in &kinds {
                        if !district.naval_passage {
                            visit(Production::District {
                                kind: kind.clone(),
                                plot,
                                layout: DistrictLayout::SinglePlot,
                            });
                        } else if let Some(placed) = map
                            .districts
                            .values()
                            .find(|d| d.plot == plot && d.kind == *kind)
                        {
                            visit(Production::District {
                                kind: kind.clone(),
                                plot,
                                layout: placed.layout.clone(),
                            });
                        } else if let Some(pairs) =
                            crate::canals::ordinary_port_pairs(map.geometry, plot, None, |id| {
                                map.tile(id).cloned()
                            })
                        {
                            for ports in pairs {
                                visit(Production::District {
                                    kind: kind.clone(),
                                    plot,
                                    layout: DistrictLayout::NavalPassage { ports },
                                });
                            }
                        }
                    }
                }
            }
            ConstructionCategory::Wonders => {
                let game = self.view.quotes.game;
                let completed = self.view.completed_wonders();
                let start_era = game.world.start_era;
                let kinds: Vec<_> = if let Some(catalog) = &self.view.catalog {
                    catalog
                        .wonders()
                        .filter(|(kind, wonder)| {
                            !completed.contains(kind)
                                && start_era.allows_wonder_era(wonder.era)
                                && wonder.requirements.met(content.player)
                        })
                        .map(|(kind, wonder)| (kind, wonder.definition))
                        .collect()
                } else {
                    rules
                        .wonders
                        .iter()
                        .map(|(key, def)| (WonderKind::from(key), def))
                        .filter(|(kind, def)| {
                            !completed.contains(kind)
                                && start_era.allows_wonder(rules, def)
                                && super::super::requirements_met(content.player, &def.requirements)
                        })
                        .collect()
                };
                for &plot in &self.city.territory {
                    for (kind, def) in &kinds {
                        if def.has_canal_layout() {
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
                                catalog: self.view.catalog.as_ref(),
                                content,
                                city_id: self.id,
                                city: self.city,
                                city_facts: &order_facts,
                                facts: &facts,
                                map: &map,
                                expedition_destination: ExpeditionDestination::STANDARD,
                                speed_percent: self.view.quotes.speed,
                                fundable_successors: None,
                            };
                            for plan in canal_plans(&context, plot).0 {
                                visit(Production::Wonder {
                                    kind: kind.clone(),
                                    plot,
                                    layout: WonderLayout::Canal(plan),
                                });
                            }
                        } else if def.has_bridge_layout() {
                            if let Some(site) = self.view.disclosed_wonder_site(plot) {
                                visit(Production::Wonder {
                                    kind: kind.clone(),
                                    plot,
                                    layout: site.layout.clone(),
                                });
                            } else {
                                let placement = map.bridge_axes(kind, plot);
                                let mut axes = placement.possible;
                                if kind == "golden_gate_bridge" {
                                    // Stock placement chooses a plot. Keep one layout for the
                                    // serialized command, preferring a disclosed valid pair.
                                    if !placement.certain.is_empty() {
                                        axes = placement.certain;
                                    }
                                    axes.truncate(1);
                                }
                                for axis in axes {
                                    visit(Production::Wonder {
                                        kind: kind.clone(),
                                        plot,
                                        layout: WonderLayout::Bridge { axis },
                                    });
                                }
                            }
                        } else {
                            visit(Production::Wonder {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Simulator,
        setup::{GameConfig, new_game},
    };

    fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId, site: PlotId) -> CityId {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 3,
            name: format!("City {}", plot.0),
            territory: [plot, site].into_iter().collect(),
            ..City::default()
        });
        let district = game.districts.insert(District {
            city,
            plot,
            kind: DistrictKind::CityCenter,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let player = game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.gold.set_cents(100_000);
        player.technologies.insert("writing".into());
        for (at, city, district) in [(plot, Some(city), Some(district)), (site, None, None)] {
            let tile = Plot {
                owner: Some(owner),
                city,
                district,
                terrain: TileTerrain::Grassland,
                ..Plot::default()
            };
            *game.board.get_mut(at).unwrap() = tile.clone();
            player.discovered.insert(at);
            player.visible.insert(at);
            player.known_plots.insert(at, tile);
        }
        city
    }

    fn fixture() -> (Simulator, [CityId; 2], CityId) {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let other = game.players.iter().find(|(id, _)| *id != actor).unwrap().0;
        let city_a = add_city(&mut game, actor, PlotId(11), PlotId(12));
        let city_b = add_city(&mut game, actor, PlotId(24), PlotId(25));
        let city_c = add_city(&mut game, other, PlotId(33), PlotId(34));
        game.cities.get_mut(city_a).unwrap().production = Some(Production::Unit("scout".into()));
        (Simulator { rules, game }, [city_a, city_b], city_c)
    }

    fn category(item: &Production) -> ConstructionCategory {
        match item {
            Production::Unit(_) => ConstructionCategory::Units,
            Production::Building(_) => ConstructionCategory::Buildings,
            Production::Project(_) => ConstructionCategory::Projects,
            Production::District { .. } => ConstructionCategory::Districts,
            Production::Wonder { .. } => ConstructionCategory::Wonders,
            Production::Repair(_) => ConstructionCategory::Repairs,
        }
    }

    #[test]
    fn building_replacement_admission_preserves_named_rejection_order() {
        use crate::civilization::UniqueContent;

        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let player = sim.game.players.get(actor).unwrap();
        let civilization = player.civilization.to_string();
        let leader = player.leader.to_string();
        let rules = Arc::make_mut(&mut sim.rules);
        let key = "authored_monument";
        rules
            .buildings
            .insert(key.into(), rules.buildings["monument"].clone());
        rules
            .buildings
            .get_mut("monument")
            .unwrap()
            .requirements
            .technology = Some("authored_unlock".into());
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                kind: ContentKind::Building,
                civilization: Some(civilization),
                leader: Some(leader),
                replaces: Some("monument".into()),
                constructible: true,
            },
        );

        let assess = |view: ConstructionView<'_, '_>| {
            let check = |key: &str| {
                view.assess(
                    city,
                    &Production::Building(key.into()),
                    ConstructionMethod::Select,
                )
                .map(|_| ())
            };
            assert_eq!(check("unknown_building"), Err("unknown building".into()));
            assert_eq!(
                check("monument"),
                Err("building unavailable to this civilization".into())
            );
            assert_eq!(check(key), Ok(()));
        };
        assess(ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap());
        assess(sim.decision_session().player_view().unwrap().construction());
    }

    #[test]
    fn wonder_admission_rebinds_keys_and_keeps_rival_commitments_private() {
        use crate::rules::compiled_wonders::WonderTypeNames;

        let (mut sim, [city, sibling], rival) = fixture();
        let actor = sim.game.active_player;
        let key = "authored_wonder";
        let mut old_rules = Ruleset::default();
        old_rules.wonders.insert(key.into(), WonderDef::default());
        let old_names = WonderTypeNames::new(&old_rules);
        let mut foreign: WonderKind = key.into();
        foreign.bind(&old_names);

        let rules = Arc::make_mut(&mut sim.rules);
        rules.wonders.extend(old_rules.wonders);
        rules
            .wonders
            .insert("aaa_wonder".into(), WonderDef::default());
        sim.game.bind_wonder_types(rules);
        let installed = sim.game.systems.wonder_types.as_ref().unwrap().clone();
        assert_ne!(installed.resolve(key), old_names.resolve(key));

        let order = |kind, plot| Production::Wonder {
            kind,
            plot: PlotId(plot),
            layout: WonderLayout::SinglePlot,
        };
        let requested = order(key.into(), 12);
        let check = |sim: &mut Simulator, expected: Result<(), &str>| {
            let expected = expected.map_err(str::to_owned);
            assert_eq!(
                truth_can_acquire(
                    &sim.rules,
                    &sim.game,
                    city,
                    &requested,
                    AcquisitionMethod::Selection
                ),
                expected,
            );
            let assess = |view: ConstructionView<'_, '_>| {
                assert_eq!(
                    view.assess(city, &requested, ConstructionMethod::Select)
                        .map(|choice| assert_eq!(choice.availability, Availability::Known)),
                    expected,
                );
            };
            assess(ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap());
            assess(sim.decision_session().player_view().unwrap().construction());
        };

        sim.game.cities.get_mut(rival).unwrap().production = Some(order(foreign.clone(), 34));
        check(&mut sim, Ok(()));

        sim.game.cities.get_mut(sibling).unwrap().production = Some(order(foreign.clone(), 25));
        let facts = placement_facts(&sim.rules, &sim.game, actor, city);
        let (committed, witness) = facts.own_wonders_in_progress.get_key_value(key).unwrap();
        assert!(committed.is_bound_to(&installed));
        assert_eq!(*witness, sibling);
        check(&mut sim, Err("another city already started this wonder"));

        sim.game.world.wonders.insert(foreign, rival);
        check(&mut sim, Err("wonder already completed"));

        sim.game.world.wonders.clear();
        sim.game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .insert(key.into());
        let facts = placement_facts(&sim.rules, &sim.game, actor, city);
        assert!(
            facts
                .completed_wonders
                .get(key)
                .unwrap()
                .is_bound_to(&installed)
        );
        let wire = serde_json::to_value(&facts).unwrap();
        assert_eq!(wire["completed_wonders"], serde_json::json!([key]));
        assert_eq!(
            wire["own_wonders_in_progress"][key],
            serde_json::json!(sibling)
        );
        let restored: ConstructionFacts = serde_json::from_value(wire).unwrap();
        assert_eq!(restored.completed_wonders, facts.completed_wonders);
        assert_eq!(
            restored.own_wonders_in_progress,
            facts.own_wonders_in_progress
        );
        check(&mut sim, Err("wonder already completed"));
    }

    #[test]
    fn construction_candidates_agree_with_individual_assessments() {
        let (sim, cities, _) = fixture();
        let view = sim.player_view().unwrap();
        for city in cities {
            for category in [
                ConstructionCategory::Units,
                ConstructionCategory::Buildings,
                ConstructionCategory::Projects,
                ConstructionCategory::Districts,
                ConstructionCategory::Wonders,
                ConstructionCategory::Repairs,
            ] {
                for method in [
                    ConstructionMethod::Select,
                    ConstructionMethod::Purchase(Currency::Gold),
                    ConstructionMethod::Purchase(Currency::Faith),
                ] {
                    let actual = view
                        .construction_candidates(city, category, method)
                        .unwrap();
                    if category == ConstructionCategory::Units
                        && method == ConstructionMethod::Select
                    {
                        assert!(!actual.is_empty());
                    }
                    for (item, choice) in actual {
                        assert_eq!(self::category(&item), category);
                        assert_eq!(view.assess_construction(city, &item, method), Ok(choice));
                    }
                }
            }
        }
    }

    #[test]
    fn stock_water_construction_uses_uncharted_connections_without_revealing_plots() {
        for key in [
            "huey_teocalli",
            DistrictKind::Aqueduct.as_str(),
            "kilwa_kisiwani",
        ] {
            let (mut sim, [city, _], _) = fixture();
            let actor = sim.game.active_player;
            let center = sim.game.cities.get(city).unwrap().plot;
            let site = PlotId(12);
            let first_water = if key == "huey_teocalli" { site.0 } else { 13 };
            let extending_water = PlotId(first_water + 9);
            sim.game.board.clear_rivers();
            sim.game.systems.geography = Default::default();
            for tile in &mut sim.game.board.plots {
                tile.terrain = TileTerrain::Grassland;
                tile.feature = None;
                tile.resource = None;
                tile.hills = false;
            }
            for index in first_water..extending_water.0 {
                sim.game.board.get_mut(PlotId(index)).unwrap().terrain = TileTerrain::Coast;
            }
            let player = sim.game.players.get_mut(actor).unwrap();
            player
                .technologies
                .extend(["military_tactics", "engineering", "machinery"].map(str::to_owned));
            player.visible = [center, site].into_iter().collect();
            player.discovered.clone_from(&player.visible);
            player.known_plots = [center, site]
                .into_iter()
                .map(|plot| (plot, sim.game.board.get(plot).unwrap().clone()))
                .collect::<BTreeMap<_, _>>()
                .into();
            let item = if key == DistrictKind::Aqueduct.as_str() {
                Production::District {
                    kind: DistrictKind::Aqueduct,
                    plot: site,
                    layout: DistrictLayout::SinglePlot,
                }
            } else {
                Production::Wonder {
                    kind: key.into(),
                    plot: site,
                    layout: WonderLayout::SinglePlot,
                }
            };
            let command = crate::engine::Command::SetProduction {
                city,
                production: item.clone(),
            };
            let category = category(&item);
            for lake in [true, false] {
                if !lake {
                    let tile = sim.game.board.get_mut(extending_water).unwrap();
                    tile.terrain = TileTerrain::Ocean;
                    tile.feature = Some(Feature::Ice);
                }
                let eligible = lake != (key == "kilwa_kisiwani");
                let view = sim.player_view().unwrap();
                assert!(!view.is_visible(extending_water));
                assert!(view.known_plot(extending_water).is_none());
                assert!(view.known_plot(PlotId(13)).is_none());
                let choices = view
                    .construction_candidates(city, category, ConstructionMethod::Select)
                    .unwrap();
                assert_eq!(
                    choices
                        .iter()
                        .find(|(candidate, _)| candidate == &item)
                        .map(|(_, choice)| &choice.availability),
                    eligible.then_some(&Availability::Known),
                    "{key}, Lake {lake}"
                );
                assert_eq!(
                    view.allows(&command).unwrap(),
                    eligible,
                    "{key}, Lake {lake}"
                );
                assert_eq!(
                    sim.validate(actor, &command).is_ok(),
                    eligible,
                    "{key}, Lake {lake}"
                );
            }
        }
    }

    #[test]
    fn stock_purchase_deployment_screens_policies_without_changing_quotes() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let center = sim.game.cities.get(city).unwrap().plot;
        let encampment = PlotId(12);
        let district = sim.game.districts.insert(District {
            city,
            plot: encampment,
            kind: DistrictKind::Encampment,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        for kind in ["builder", "warrior"] {
            let unit = sim.game.units.insert(Unit {
                owner: actor,
                plot: center,
                kind: kind.into(),
                hp: 100,
                ..Unit::default()
            });
            sim.game.players.get_mut(actor).unwrap().units.push(unit);
        }

        let builder = Production::Unit("builder".into());
        let scout = Production::Unit("scout".into());
        let purchase = |item: &Production| crate::engine::Command::Purchase {
            city,
            item: item.clone(),
            currency: Currency::Gold,
        };
        let view = sim.player_view().unwrap();
        assert!(view.allows(&purchase(&builder)).unwrap());
        assert!(sim.validate(actor, &purchase(&builder)).is_err());
        assert!(view.purchase_deployment_blocked(city, &builder));
        assert!(!view.purchase_deployment_blocked(city, &scout));
        sim.validate(actor, &purchase(&scout)).unwrap();
        let npc = view.npc_construction_orders();
        assert!(!npc.contains(&purchase(&builder)));
        assert!(npc.contains(&purchase(&scout)));

        sim.game.districts.get_mut(district).unwrap().pillaged = true;
        let view = sim.player_view().unwrap();
        assert!(view.allows(&purchase(&scout)).unwrap());
        assert!(view.purchase_deployment_blocked(city, &scout));
        assert!(sim.validate(actor, &purchase(&scout)).is_err());
        assert!(!view.npc_construction_orders().contains(&purchase(&scout)));
    }

    #[test]
    fn stock_purchase_deployment_ignores_undisclosed_occupants() {
        let (mut sim, [city, _], foreign) = fixture();
        let actor = sim.game.active_player;
        let other = sim.game.cities.get(foreign).unwrap().owner;
        let center = sim.game.cities.get(city).unwrap().plot;
        let scout = Production::Unit("scout".into());
        let command = crate::engine::Command::Purchase {
            city,
            item: scout.clone(),
            currency: Currency::Gold,
        };
        let occupant = sim.game.units.insert(Unit {
            owner: other,
            plot: center,
            kind: "warrior".into(),
            hp: 100,
            ..Unit::default()
        });
        sim.game
            .players
            .get_mut(other)
            .unwrap()
            .units
            .push(occupant);
        assert!(
            sim.player_view()
                .unwrap()
                .purchase_deployment_blocked(city, &scout)
        );
        assert!(sim.validate(actor, &command).is_err());

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&center);
        assert!(
            !sim.player_view()
                .unwrap()
                .purchase_deployment_blocked(city, &scout)
        );
        assert!(sim.validate(actor, &command).is_err());
    }

    #[test]
    fn construction_categories_share_identity_with_separate_luxury_projections() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let player = sim.game.players.get(actor).unwrap();
        let rules = Arc::make_mut(&mut sim.rules);
        let mut luxury = rules.resources["silk"].clone();
        luxury.reveal_technology = None;
        rules.resources.insert("test_luxury".into(), luxury);
        let mut scout = rules.units["scout"].clone();
        scout.requirements.resource = Some("test_luxury".into());
        rules.units.insert("authored_scout".into(), scout);
        rules.unique_content.insert(
            "authored_scout".into(),
            civilization::UniqueContent {
                constructible: true,
                kind: ContentKind::Unit,
                civilization: Some(player.civilization.to_string()),
                leader: Some(player.leader.to_string()),
                replaces: Some("scout".into()),
            },
        );
        let plot = sim.game.cities.get(city).unwrap().plot;
        sim.game.board.get_mut(plot).unwrap().resource = Some("test_luxury".into());
        let check_projection = |view: ConstructionView<'_, '_>| {
            assert!(!view.replacements.is_initialized());
            let plain = view.content_for_category(ConstructionCategory::Repairs);
            assert!(view.luxury_player.get().is_none());
            assert!(!plain.player.resources.contains_key("test_luxury"));
            assert!(!view.replacements.is_initialized());

            let candidates = view
                .city(city)
                .unwrap()
                .candidates(ConstructionCategory::Units, ConstructionMethod::Select);
            assert!(candidates.iter().any(|(item, _)| {
                matches!(item, Production::Unit(order) if order.as_str() == "authored_scout")
            }));
            assert_eq!(view.replacements.is_initialized(), view.catalog.is_none());
            assert_eq!(
                plain.replacement_for(ContentKind::Unit, "scout"),
                "authored_scout"
            );
            assert!(view.replacements.is_initialized());

            let units = view.content_for_category(ConstructionCategory::Units);
            assert_eq!(units.player.resources.get("test_luxury"), Some(&1));
            assert_eq!(
                units.replacement_for(ContentKind::Unit, "scout"),
                "authored_scout"
            );
            let plain = view.content_for_category(ConstructionCategory::Repairs);
            assert!(!plain.player.resources.contains_key("test_luxury"));
            assert_eq!(
                plain.replacement_for(ContentKind::Unit, "scout"),
                "authored_scout"
            );
        };
        check_projection(ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap());
        let session = sim.decision_session();
        check_projection(session.player_view().unwrap().construction());
    }

    #[test]
    fn compiled_construction_categories_match_authored_luxury_requirements() {
        use ConstructionCategory::{Buildings, Districts, Projects, Units, Wonders};

        let check = |sim: &mut Simulator, expected: &[ConstructionCategory]| {
            let actor = sim.game.active_player;
            let fallback = ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap();
            for category in ConstructionCategory::ALL {
                assert_eq!(
                    category.needs_luxuries(fallback.quotes.rules),
                    expected.contains(&category),
                    "authored {category:?}",
                );
            }
            let session = sim.decision_session();
            let compiled = session.player_view().unwrap().construction();
            let catalog = compiled.catalog.as_ref().expect("compiled decision rules");
            for category in ConstructionCategory::ALL {
                assert_eq!(
                    catalog.category_needs_luxuries(category),
                    expected.contains(&category),
                    "compiled {category:?}",
                );
            }
        };

        let (mut sim, _, _) = fixture();
        check(&mut sim, &[]);

        let rules = Arc::make_mut(&mut sim.rules);
        let luxury = || Some("silk".into());
        rules.units.get_mut("scout").unwrap().requirements.resource = luxury();
        rules
            .buildings
            .get_mut("monument")
            .unwrap()
            .requirements
            .resource = luxury();
        rules
            .projects
            .values_mut()
            .next()
            .unwrap()
            .requirements
            .resource = luxury();
        rules
            .districts
            .get_mut(DistrictKind::Campus)
            .unwrap()
            .requirements
            .resource = luxury();
        check(&mut sim, &[Units, Buildings, Projects, Districts]);

        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .districts
            .get_mut(DistrictKind::Campus)
            .unwrap()
            .requirements
            .resource = Some("iron".into());
        rules
            .districts
            .get_mut(DistrictKind::Canal)
            .unwrap()
            .requirements
            .resource = luxury();
        check(&mut sim, &[Units, Buildings, Projects, Districts, Wonders]);

        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .districts
            .get_mut(DistrictKind::Canal)
            .unwrap()
            .requirements
            .resource = Some("unknown".into());
        rules
            .wonders
            .values_mut()
            .next()
            .unwrap()
            .requirements
            .resource = luxury();
        check(&mut sim, &[Units, Buildings, Projects, Wonders]);
    }

    #[test]
    fn compiled_nonunit_requirements_match_standalone_options_and_admission() {
        use crate::engine::Command;

        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let key = "authored_research_gate";
        let civic_key = "authored_civic";
        let requirements = Requirements {
            technology: Some("legacy_technology".into()),
            civic: Some(civic_key.into()),
            resource: Some("iron".into()),
        };
        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .civics
            .insert(civic_key.into(), ResearchDef::default());
        rules.buildings.insert(
            key.into(),
            BuildingDef {
                district: DistrictKind::CityCenter,
                cost: 60,
                gold_cost: 60,
                requirements: requirements.clone(),
                ..BuildingDef::default()
            },
        );
        rules.projects.insert(
            key.into(),
            ProjectDef {
                cost: 60,
                requirements: requirements.clone(),
                ..ProjectDef::default()
            },
        );
        rules.districts.insert(
            DistrictKind::Aerodrome,
            DistrictDef {
                cost: 60,
                requirements: requirements.clone(),
                ..DistrictDef::default()
            },
        );
        rules.wonders.insert(
            key.into(),
            WonderDef {
                cost: 60,
                requirements,
                ..WonderDef::default()
            },
        );
        let items = [
            Production::Building(key.into()),
            Production::Project(key.into()),
            Production::District {
                kind: DistrictKind::Aerodrome,
                plot: PlotId(12),
                layout: DistrictLayout::SinglePlot,
            },
            Production::Wonder {
                kind: key.into(),
                plot: PlotId(12),
                layout: WonderLayout::SinglePlot,
            },
        ];

        for (technology, civic, iron) in [
            (true, true, 1),
            (false, true, 1),
            (true, false, 1),
            (true, true, 0),
        ] {
            let player = sim.game.players.get_mut(actor).unwrap();
            if technology {
                player.technologies.insert("legacy_technology".into());
            } else {
                player.technologies.remove("legacy_technology");
            }
            if civic {
                player.civics.insert(civic_key.into());
            } else {
                player.civics.remove(civic_key);
            }
            player.resources.insert("iron".into(), iron);
            let available = technology && civic && iron > 0;

            // The wire round trip provides standalone named research and item keys.
            let wire = serde_json::to_vec(&sim.game).unwrap();
            let standalone = Simulator {
                rules: sim.rules.clone(),
                game: serde_json::from_slice(&wire).unwrap(),
            };
            let named = standalone.player_view().unwrap();
            let session = sim.decision_session();
            let managed = session.player_view().unwrap();
            for item in &items {
                let category = category(item);
                let method = ConstructionMethod::Select;
                let candidates = managed
                    .construction_candidates(city, category, method)
                    .unwrap();
                assert_eq!(
                    candidates,
                    named
                        .construction_candidates(city, category, method)
                        .unwrap(),
                );
                assert_eq!(
                    candidates.iter().any(|(candidate, _)| candidate == item),
                    available,
                    "{item:?}",
                );
                let standalone_result = named.construction().assess(city, item, method);
                let managed_result = managed.construction().assess(city, item, method);
                assert_eq!(managed_result, standalone_result);
                if !available {
                    let reason = if matches!(item, Production::District { .. }) {
                        "district prerequisites unmet"
                    } else {
                        "acquisition prerequisites unmet"
                    };
                    assert_eq!(managed_result.unwrap_err(), reason);
                }
            }
            assert!(
                managed
                    .construction_candidates(
                        city,
                        ConstructionCategory::Districts,
                        ConstructionMethod::Select,
                    )
                    .unwrap()
                    .iter()
                    .any(|(item, _)| matches!(item, Production::District { kind, .. } if *kind == DistrictKind::Campus))
            );
            drop(session);

            let building = &items[0];
            let commands = [
                Command::Purchase {
                    city,
                    item: building.clone(),
                    currency: Currency::Gold,
                },
                Command::EditProductionQueue {
                    city,
                    edit: QueueEdit::Append {
                        item: items[1].clone(),
                    },
                },
            ];
            for command in commands {
                let mut direct = Simulator {
                    rules: standalone.rules.clone(),
                    game: standalone.game.clone(),
                };
                let mut managed = Simulator {
                    rules: sim.rules.clone(),
                    game: sim.game.clone(),
                };
                let result = direct.execute(actor, command.clone()).map(|_| ());
                assert_eq!(result.is_ok(), available, "{command:?}, {result:?}");
                assert_eq!(
                    managed
                        .decision_session()
                        .execute(actor, command)
                        .map(|_| ()),
                    result,
                );
            }
        }

        let district = sim.game.cities.get(city).unwrap().districts[0];
        let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
        buildings.install(key.into());
        buildings.set_pillaged(key, true);
        let repair = Production::Repair(crate::tactics::RepairTarget::Building {
            district,
            building: key.into(),
        });
        let check_repair = |view: ConstructionView<'_, '_>| {
            assert_eq!(
                view.assess(city, &repair, ConstructionMethod::Select)
                    .unwrap()
                    .availability,
                Availability::Known,
            );
        };
        // The final case above has both research prerequisites and no Iron.
        check_repair(ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap());
        check_repair(sim.decision_session().player_view().unwrap().construction());

        sim.game.world.start_era = crate::setup::StartEra::Medieval;
        let check_expired_wonder = |view: ConstructionView<'_, '_>| {
            assert!(
                !view
                    .city(city)
                    .unwrap()
                    .candidates(ConstructionCategory::Wonders, ConstructionMethod::Select)
                    .iter()
                    .any(|(item, _)| item == &items[3])
            );
            assert_eq!(
                view.assess(city, &items[3], ConstructionMethod::Select)
                    .unwrap_err(),
                "wonder unavailable for the selected Start Era",
            );
        };
        check_expired_wonder(ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap());
        check_expired_wonder(sim.decision_session().player_view().unwrap().construction());
    }

    #[test]
    fn purchase_candidates_match_unfiltered_assessments_at_currency_boundaries() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let rules = Arc::make_mut(&mut sim.rules);
        let builder = rules.units.get_mut("builder").unwrap();
        builder.gold_cost = 50;
        builder.faith_cost = 10;
        rules.buildings.get_mut("monument").unwrap().gold_cost = 1;
        sim.game.systems.environment.speed_percent = 50;

        let builder = Production::Unit("builder".into());
        let monument = Production::Building("monument".into());
        let gold_quote =
            crate::query::purchase_cost(&sim.rules, &sim.game, actor, city, &builder, false)
                .unwrap();
        let gold_required = (gold_quote / 100 + i32::from(gold_quote % 100 != 0)) * 100;
        let faith_required =
            crate::query::purchase_cost(&sim.rules, &sim.game, actor, city, &builder, true)
                .unwrap();
        assert!(gold_required > 0 && faith_required > 0);
        for (gold, faith) in [
            (0, 0),
            (gold_required - 1, faith_required - 1),
            (gold_required, faith_required - 1),
            (gold_required - 1, faith_required),
            (gold_required, faith_required),
        ] {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(gold);
            player.faith = faith.into();
            let view = ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap();
            let local = view.city(city).unwrap();
            for currency in [Currency::Gold, Currency::Faith] {
                let method = ConstructionMethod::Purchase(currency);
                for kind in [ConstructionCategory::Units, ConstructionCategory::Buildings] {
                    let mut expected = Vec::new();
                    local.visit_candidates(|item, assess| {
                        if category(item) == kind
                            && let Some(choice) = assess(method)
                        {
                            expected.push((item.clone(), choice));
                        }
                    });
                    let actual = local.candidates(kind, method);
                    assert_eq!(actual, expected, "{gold} Gold, {faith} Faith, {currency:?}");
                    let combined =
                        local.purchase_candidates(kind, &view.content_for_category(kind));
                    assert_eq!(
                        combined
                            .iter()
                            .filter(|(_, allowed)| *allowed == currency)
                            .map(|(item, _)| item)
                            .collect::<Vec<_>>(),
                        actual
                            .iter()
                            .filter(|(_, choice)| {
                                !matches!(choice.availability, Availability::Unconfirmed { .. })
                            })
                            .map(|(item, _)| item)
                            .collect::<Vec<_>>()
                    );
                    if kind == ConstructionCategory::Units
                        && gold >= gold_required
                        && faith >= faith_required
                    {
                        let gold_index = combined
                            .iter()
                            .position(|(item, currency)| {
                                item == &builder && *currency == Currency::Gold
                            })
                            .unwrap();
                        assert_eq!(combined[gold_index + 1], (builder.clone(), Currency::Faith));
                    }
                    let offers = |item| actual.iter().any(|(order, _)| order == item);
                    if kind == ConstructionCategory::Units {
                        assert_eq!(
                            offers(&builder),
                            match currency {
                                Currency::Gold => gold >= gold_required,
                                Currency::Faith => faith >= faith_required,
                            }
                        );
                    } else if currency == Currency::Gold {
                        assert!(actual.iter().any(|(item, choice)| {
                            item == &monument && choice.purchase_cost == Some(0)
                        }));
                    }
                }
            }
        }
    }

    #[test]
    fn compiled_purchases_derive_city_facts_for_funded_quotes_without_named_replacements() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        sim.game.players.get_mut(actor).unwrap().gold.set_cents(0);
        let orders = |sim: &mut Simulator, funded| {
            let session = sim.decision_session();
            let view = session.player_view().unwrap().construction();
            let local = view.city(city).unwrap();
            let quotes = local.candidates(
                ConstructionCategory::Units,
                ConstructionMethod::Purchase(Currency::Gold),
            );
            assert_eq!(local.map.get().is_some(), funded);
            assert!(!view.replacements.is_initialized());
            assert_eq!(
                quotes.iter().any(|(item, _)| {
                    matches!(item, Production::Unit(order) if order.as_str() == "scout")
                }),
                funded
            );
        };
        orders(&mut sim, false);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .gold
            .set_cents(100_000);
        orders(&mut sim, true);
    }

    #[test]
    fn purchase_candidates_omit_units_requiring_separate_acquisition() {
        {
            let (mut sim, [city, _], _) = fixture();
            let rules = Arc::make_mut(&mut sim.rules);
            let scout = rules.units.get_mut("scout").unwrap();
            scout.acquisition = UnitAcquisition::Specialized;
            let slinger = rules.units.get_mut("slinger").unwrap();
            slinger.acquisition = UnitAcquisition::GrantedOnly;
            let warrior = rules.units.get_mut("warrior").unwrap();
            warrior.class = UnitClass::Religious;
            let session = sim.decision_session();
            let view = session.player_view().unwrap().construction();
            let local = view.city(city).unwrap();
            let category = ConstructionCategory::Units;
            let offers = local.purchase_candidates(category, &view.content_for_category(category));
            let cases = [
                ("scout", "unit requires its specialized acquisition action"),
                (
                    "slinger",
                    "unit requires its explicit grant or recruitment action",
                ),
                (
                    "warrior",
                    "religious units require explicit faith purchase or great person recruitment",
                ),
            ];
            for (kind, reason) in cases {
                let item = Production::Unit(kind.into());
                assert!(!offers.iter().any(|(offered, _)| offered == &item));
                for currency in [Currency::Gold, Currency::Faith] {
                    let method = ConstructionMethod::Purchase(currency);
                    assert_eq!(view.assess(city, &item, method).unwrap_err(), reason);
                    assert!(
                        !local
                            .candidates(category, method)
                            .iter()
                            .any(|(offered, _)| offered == &item)
                    );
                }
            }
        }
    }

    #[test]
    fn building_purchase_candidates_share_prerequisites_across_cities() {
        let (mut sim, [city_a, city_b], _) = fixture();
        let actor = sim.game.active_player;
        let rules = Arc::make_mut(&mut sim.rules);
        let mut luxury = rules.resources["silk"].clone();
        luxury.reveal_technology = None;
        rules.resources.insert("test_luxury".into(), luxury);
        rules
            .buildings
            .get_mut("monument")
            .unwrap()
            .requirements
            .resource = Some("test_luxury".into());

        let city = sim.game.cities.get(city_a).unwrap();
        let plot = city.plot;
        sim.game
            .districts
            .get_mut(city.districts[0])
            .unwrap()
            .buildings
            .install("monument".into());
        let monument = (Production::Building("monument".into()), Currency::Gold);

        for connected in [false, true] {
            sim.game.board.get_mut(plot).unwrap().resource =
                connected.then(|| "test_luxury".into());
            let cases = [(city_a, false), (city_b, connected)];
            let offers = |view: &ConstructionView<'_, '_>, city| {
                let category = ConstructionCategory::Buildings;
                view.city(city)
                    .unwrap()
                    .purchase_candidates(category, &view.content_for_category(category))
            };
            let authored = ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap();
            let expected = cases.map(|(city, _)| offers(&authored, city));
            let session = sim.decision_session();
            let compiled = session.player_view().unwrap().construction();
            for ((city, expected_offer), authored_offers) in cases.into_iter().zip(expected) {
                let actual = offers(&compiled, city);
                assert_eq!(actual, authored_offers);
                assert_eq!(actual.contains(&monument), expected_offer);
            }
        }
    }

    #[test]
    fn purchase_candidates_preserve_formation_and_currency_order() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut("slinger")
            .unwrap()
            .faith_cost = 30;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.faith = 100_000.into();
        player.civics.insert("nationalism".into());
        player.civics.insert("mobilization".into());

        for has_academy in [false, true] {
            if has_academy {
                let center = sim.game.cities.get(city).unwrap().districts[0];
                sim.game
                    .districts
                    .get_mut(center)
                    .unwrap()
                    .buildings
                    .install("military_academy".into());
            }

            let session = sim.decision_session();
            let player = session.player_view().unwrap();
            let view = player.construction();
            let local = view.city(city).unwrap();
            let content = view.content_for_category(ConstructionCategory::Units);
            let actual = local.purchase_candidates(ConstructionCategory::Units, &content);

            let mut expected = Vec::new();
            local.visit_candidates(|item, assess| {
                if matches!(item, Production::Unit(_)) {
                    for currency in [Currency::Gold, Currency::Faith] {
                        if assess(ConstructionMethod::Purchase(currency)).is_some_and(|choice| {
                            !matches!(choice.availability, Availability::Unconfirmed { .. })
                        }) {
                            expected.push((item.clone(), currency));
                        }
                    }
                }
            });
            assert_eq!(actual, expected);
            let offered: Vec<_> = actual
                .iter()
                .filter_map(|(item, currency)| match item {
                    Production::Unit(order) if order.as_str() == "slinger" => {
                        Some((order.formation, *currency))
                    }
                    _ => None,
                })
                .collect();
            let formations = [
                UnitFormation::Single,
                UnitFormation::CorpsOrFleet,
                UnitFormation::ArmyOrArmada,
            ];
            let expected: Vec<_> = formations
                .into_iter()
                .take(if has_academy { 3 } else { 1 })
                .flat_map(|formation| {
                    [Currency::Gold, Currency::Faith].map(|currency| (formation, currency))
                })
                .collect();
            assert_eq!(offered, expected);
        }
    }

    #[test]
    fn borrowed_dam_assessment_ignores_uncharted_tributaries() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let site = PlotId(12);
        let hex = sim.game.board.geometry().hex(site).unwrap();
        let neighbor = |side| sim.game.board.geometry().id_at(hex.neighbor(side)).unwrap();
        let left = neighbor(3);
        let right = neighbor(4);
        let tributary = neighbor(5);
        sim.game.board.clear_rivers();
        sim.game.systems.geography.river_names.clear();
        assert!(sim.game.board.set_river(site, left, true));
        assert!(sim.game.board.set_river(site, right, true));
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.insert("buttress".into());
        for plot in [site, left, right] {
            let tile = Plot {
                owner: Some(actor),
                terrain: TileTerrain::Grassland,
                feature: Some(Feature::Floodplains),
                river: true,
                ..Plot::default()
            };
            player.known_plots.insert(plot, tile);
            player.discovered.insert(plot);
            player.visible.insert(plot);
        }
        player.known_plots.remove(&tributary);
        player.discovered.remove(&tributary);
        player.visible.remove(&tributary);
        let item = Production::District {
            kind: DistrictKind::Dam,
            plot: site,
            layout: DistrictLayout::SinglePlot,
        };
        let rules = &sim.rules;
        let assessment = |game: &Game| {
            let view = ConstructionView::new(rules, game, actor, None).unwrap();
            let actual = view
                .assess(city, &item, ConstructionMethod::Select)
                .unwrap();
            assert!(
                view.city(city)
                    .unwrap()
                    .candidates(ConstructionCategory::Districts, ConstructionMethod::Select)
                    .contains(&(item.clone(), actual.clone()))
            );
            actual.availability
        };
        assert!(matches!(
            assessment(&sim.game),
            Availability::Conditional { .. }
        ));
        assert!(sim.game.board.set_river(site, tributary, true));
        assert!(matches!(
            assessment(&sim.game),
            Availability::Conditional { .. }
        ));
    }

    #[test]
    fn borrowed_construction_distinguishes_ownership_denial_and_fog() {
        let (mut sim, [city, _], foreign) = fixture();
        let rules = Arc::clone(&sim.rules);
        let actor = sim.game.active_player;
        let site = PlotId(12);
        let item = Production::District {
            kind: DistrictKind::Campus,
            plot: site,
            layout: DistrictLayout::SinglePlot,
        };
        let method = ConstructionMethod::Select;
        let before = ConstructionView::new(&rules, &sim.game, actor, None).unwrap();
        assert_eq!(
            before.assess(city, &item, method).unwrap().availability,
            Availability::Known
        );
        assert_eq!(
            before.assess(foreign, &item, method),
            before.assess(CityId(u32::MAX), &item, method)
        );
        assert!(
            before
                .assess(
                    city,
                    &Production::Building("invented_building".into()),
                    method
                )
                .is_err()
        );
        let purchase = before
            .assess(
                city,
                &Production::Building("monument".into()),
                ConstructionMethod::Purchase(Currency::Gold),
            )
            .unwrap();
        assert_eq!(
            purchase.purchase_cost,
            purchase_cost(
                &rules,
                &sim.game,
                actor,
                city,
                &Production::Building("monument".into()),
                false
            )
        );
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&site);
        let hidden = |game: &Game| {
            ConstructionView::new(&rules, game, actor, None)
                .unwrap()
                .assess(city, &item, method)
        };
        let expected = hidden(&sim.game).unwrap();
        assert!(matches!(
            expected.availability,
            Availability::Unconfirmed { .. }
        ));
        sim.game.board.get_mut(site).unwrap().terrain = TileTerrain::Mountain;
        assert_eq!(hidden(&sim.game), Ok(expected));
    }
}
