//! Borrowed construction queries over one player's disclosed facts.
use super::*;
use crate::civilization::ReplacementIndex;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::WonderKind;
use crate::production::{
    QueueEdit, can_swap_active, check_append, check_direct_selection,
    explicit_wonder_plot_occupied, placed_wonder_order, stock_spatial_order,
    valid_wonder_footprint,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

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
        .and_then(|key| rules.resources.get(*key))
        .is_some_and(|resource| resource.class == crate::rules::ResourceClass::Luxury)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstructionChoice {
    pub availability: Availability,
    pub purchase_cost: Option<i32>,
}

#[derive(Clone, Copy)]
enum FundedPurchase<'a> {
    Nonspatial {
        cost: i32,
        deployment: Option<&'a OnceCell<Check>>,
    },
    District(DistrictPurchaseQuote),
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
    trader_capacity: OnceCell<TraderRecruitmentCapacity>,
    district_pricing: OnceCell<Option<crate::district_pricing::Context>>,
    empire_districts: OnceCell<DistrictFactMap<'r>>,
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
    pub(crate) fn special_deployment(&self, city: CityId, key: UnitKind) -> Option<bool> {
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
            district_facts: OnceCell::new(),
            wonder_facts: OnceCell::new(),
            spatial_city_facts: OnceCell::new(),
            district_purchase_facts: OnceCell::new(),
            spatial_plots: RefCell::new(BTreeMap::new()),
            wonder_neighborhoods: RefCell::new(BTreeMap::new()),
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
                let mut kind = order.kind;
                loop {
                    let Some(def) = rules.units.get(kind).filter(|_| visited.insert(kind)) else {
                        break false;
                    };
                    if luxury_requirement(rules, &def.requirements) {
                        break true;
                    }
                    let Some(base) = def.upgrades_to else {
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
                .get(*key)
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
            .map(|(_, u)| (u.owner, u.plot, u.kind, u.embarked, u.hp));
        let from_unit = |id| {
            let u = game.units.get(id).filter(|u| u.plot == plot)?;
            Some((u.owner, u.plot, u.kind, u.embarked, u.hp))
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

    fn empire_districts(&self) -> &DistrictFactMap<'r> {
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

    fn own_wonders_in_progress(&self) -> &BTreeMap<WonderKind, BTreeSet<CityId>> {
        self.own_wonders_in_progress.get_or_init(|| {
            own_wonders_in_progress(self.quotes.rules, self.quotes.game, self.quotes.actor)
        })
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

type SpatialAdmission = Result<(AcquisitionAssessment, Option<DistrictId>), String>;

struct WonderNeighborhood<'a> {
    plots: Vec<PlotId>,
    districts: DistrictFactMap<'a>,
    canal_sides: OnceCell<Vec<(PlotId, DisclosedPlotFacts<'a>)>>,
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
    district_facts: OnceCell<ConstructionFacts>,
    wonder_facts: OnceCell<ConstructionFacts>,
    spatial_city_facts: OnceCell<CityConstructionFacts>,
    district_purchase_facts: OnceCell<CityConstructionFacts>,
    spatial_plots: RefCell<BTreeMap<PlotId, DisclosedPlotFacts<'a>>>,
    wonder_neighborhoods: RefCell<BTreeMap<PlotId, Rc<WonderNeighborhood<'a>>>>,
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
                districts: PlacementDistricts::owned(districts),
                natural_wonders: PlacementStorage::default(),
                continents: &game.systems.geography.continents,
                known_fallout: PlacementStorage::Owned(known_fallout),
                candidate: None,
                canal_sides: &[],
                game,
            }
        })
    }

    pub(crate) fn purchase_deployment_blocked(&self, item: &Production) -> bool {
        let Production::Unit(order) = item else {
            return false;
        };
        self.unit_purchase_deployment_blocked(order.kind)
    }

    fn unit_purchase_deployment_blocked(&self, key: UnitKind) -> bool {
        let (rules, game, actor) = (
            self.view.quotes.rules,
            self.view.quotes.game,
            self.city.owner,
        );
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
            self.visit_purchase_choices(
                &content,
                category,
                requested,
                false,
                |item, mut choices| {
                    if let Some(choice) = choices[index].take() {
                        candidates.push((item, choice));
                    }
                },
            );
        } else {
            self.visit_category_items(
                &content,
                category,
                method == ConstructionMethod::Append,
                |item| {
                    if let Ok(choice) = self.assess(&content, &item, method) {
                        candidates.push((item, choice));
                    }
                },
            );
        }
        candidates
    }

    pub(crate) fn purchase_candidates(
        &self,
        category: ConstructionCategory,
        content: &ContentAccess<'_>,
    ) -> Vec<(Production, Currency)> {
        let mut purchases = Vec::new();
        self.visit_purchase_choices(content, category, [true, true], true, |item, choices| {
            let confirmed = choices.map(|choice| {
                choice.is_some_and(|choice| {
                    !matches!(choice.availability, Availability::Unconfirmed { .. })
                })
            });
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
        screen_deployment: bool,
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
        let mut visit_funded =
            |item, costs: [Option<i32>; 2], deployment: Option<&OnceCell<Check>>| {
                let choices = std::array::from_fn(|index| {
                    let cost = costs[index]?;
                    let method = AcquisitionMethod::Purchase { faith: index == 1 };
                    self.assess_order(
                        content,
                        &item,
                        method,
                        Some(FundedPurchase::Nonspatial { cost, deployment }),
                        None,
                    )
                    .ok()
                });
                visit(item, choices);
            };
        match category {
            ConstructionCategory::Units => {
                let mut visit_unit = |kind: UnitKind, definition: &UnitDef| {
                    if matches!(
                        definition.acquisition,
                        UnitAcquisition::Specialized | UnitAcquisition::GrantedOnly
                    ) || requires_separate_unit_recruitment(kind, definition)
                    {
                        return;
                    }
                    let terms: [_; 2] = std::array::from_fn(|index| {
                        requested[index]
                            .then(|| self.quotes.unit_terms(kind, Some(definition), index == 1))
                            .flatten()
                    });
                    if terms.iter().all(Option::is_none) {
                        return;
                    }
                    let deployment = OnceCell::new();
                    let mut funded = [
                        UnitFormation::Single,
                        UnitFormation::CorpsOrFleet,
                        UnitFormation::ArmyOrArmada,
                    ]
                    .into_iter()
                    .filter_map(|formation| {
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
                            return None;
                        }
                        let order = UnitOrder::new(kind, formation);
                        let costs = std::array::from_fn(|index| {
                            terms[index]
                                .as_ref()
                                .map(|terms| terms.cost(&order, self.view.quotes.speed))
                                .filter(|&cost| can_afford(index, cost))
                        });
                        costs.iter().any(Option::is_some).then_some((order, costs))
                    });
                    let Some(first) = funded.next() else {
                        return;
                    };
                    if screen_deployment && self.unit_purchase_deployment_blocked(kind) {
                        return;
                    }
                    for (order, costs) in std::iter::once(first).chain(funded) {
                        visit_funded(Production::Unit(order), costs, Some(&deployment));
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
                            .then(|| self.quotes.building_cost(kind, definition, index == 1))
                            .flatten()
                            .filter(|&cost| can_afford(index, cost))
                    });
                    if costs.iter().any(Option::is_some) {
                        visit_funded(Production::Building(kind), costs, None);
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
                            visit_building(key, definition);
                        }
                    }
                }
            }
            ConstructionCategory::Districts => {
                let Some(terms) = self.district_purchase_facts().district_purchase else {
                    return;
                };
                let index = usize::from(terms.currency == Currency::Faith);
                if requested[index] {
                    self.visit_district_items(content, Some(terms), |item, quote| {
                        let mut choices = [None, None];
                        choices[index] = self
                            .assess_order(
                                content,
                                &item,
                                AcquisitionMethod::Purchase { faith: index == 1 },
                                quote.map(FundedPurchase::District),
                                None,
                            )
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
            self.visit_category_items(&content, category, true, |item| {
                let placement = OnceCell::new();
                visit(&item, &|method| {
                    self.assess_with_placement(&content, &item, method, Some(&placement))
                        .ok()
                });
            });
        }
    }

    fn visit_category_items(
        &self,
        content: &ContentAccess<'_>,
        category: ConstructionCategory,
        include_append: bool,
        visit: impl FnMut(Production),
    ) {
        match category {
            ConstructionCategory::Districts
            | ConstructionCategory::Wonders
            | ConstructionCategory::Repairs => {
                self.visit_spatial_items(content, category, include_append, visit)
            }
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
        self.assess_with_placement(content, item, method, None)
    }

    fn assess_with_placement(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        method: ConstructionMethod,
        placement: Option<&OnceCell<SpatialAdmission>>,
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
        // An Append redirected to a placed wonder has a different footprint.
        let placement = placement.filter(|_| assessed_item == item);
        self.assess_order(content, assessed_item, shop_method, None, placement)
    }

    fn assess_order(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        method: AcquisitionMethod,
        funded: Option<FundedPurchase<'_>>,
        placement: Option<&OnceCell<SpatialAdmission>>,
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
        if let Some(plot) = spatial_site(item) {
            let quote = match funded {
                Some(FundedPurchase::District(quote)) => Some(quote),
                _ => None,
            };
            let pricing_currency = currency.filter(|_| quote.is_none());
            return self.with_spatial_context(content, item, plot, pricing_currency, |context| {
                let placement_method = if currency.is_some() {
                    AcquisitionMethod::Selection
                } else {
                    method
                };
                let admit = || match item {
                    Production::District { kind, layout, .. } => district_order_placement(
                        context,
                        *kind,
                        plot,
                        layout,
                        matches!(placement_method, AcquisitionMethod::Production),
                    ),
                    _ => eligibility(context, item, placement_method)
                        .map(|assessment| (assessment, None)),
                };
                let (mut assessment, placed) = if let Some(placement) = placement {
                    placement.get_or_init(admit).clone()?
                } else {
                    admit()?
                };
                if let Some(currency) = currency {
                    let Production::District { kind, .. } = item else {
                        return Err("item cannot be purchased".into());
                    };
                    assessment.district_purchase = Some(match quote {
                        Some(quote) => quote.at_site(plot, placed),
                        None => assess_district_purchase(context, *kind, plot, placed, currency)?,
                    });
                }
                self.finish_assessment(item, currency, context, assessment, funded)
            });
        }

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
                prequoted: match funded {
                    Some(FundedPurchase::Nonspatial { cost, .. }) => Some(cost),
                    _ => None,
                },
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
                power_project_available: |key: ProjectKind| {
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
                        .get(order.kind)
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
        if matches!(item, Production::Building(kind) if *kind == BuildingKind::FloodBarrier)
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
        let context = ConstructionContext {
            catalog: self.view.catalog.as_ref(),
            content,
            city_id: self.id,
            city: self.city,
            city_facts: &order_facts,
            facts: &facts,
            district_pricing: None,
            map: self.map(),
            expedition_destination: expedition_destination(game),
            speed_percent,
            fundable_successors: Some(&successors),
        };
        let mut assessment = eligibility(&context, item, method)?;
        if disclosed_uncertainty.is_some() {
            assessment.uncertain = disclosed_uncertainty;
        }
        self.finish_assessment(item, currency, &context, assessment, funded)
    }

    fn finish_assessment(
        &self,
        item: &Production,
        currency: Option<Currency>,
        context: &ConstructionContext<'_>,
        assessment: AcquisitionAssessment,
        funded: Option<FundedPurchase<'_>>,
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
            if funded.is_none()
                && purchase_cost
                    .is_some_and(|cost| !can_afford_purchase(self.view.actor, currency, cost))
            {
                return Err("insufficient funds".into());
            }
            // Stock surface-unit purchase previews skip the command's deployment check.
            if let Production::Unit(order) = item
                && !uses_stock_surface_recruitment(context.content.rules, order.kind)
            {
                let deployment = || self.deployment(order.kind, context.map);
                let admitted = match funded {
                    Some(FundedPurchase::Nonspatial {
                        deployment: Some(cached),
                        ..
                    }) => *cached.get_or_init(deployment),
                    _ => deployment(),
                };
                require(
                    admitted,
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

    fn deployment(&self, key: UnitKind, map: &PlacementMap<'_>) -> Check {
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

    fn district_facts(&self) -> &ConstructionFacts {
        self.district_facts.get_or_init(|| {
            let game = self.view.quotes.game;
            ConstructionFacts {
                start_era: game.world.start_era,
                protected_features: crate::congress::ClearableFeature::ALL
                    .into_iter()
                    .filter(|feature| {
                        !crate::congress::feature_clear_allowed(game, feature.feature())
                    })
                    .collect(),
                ..Default::default()
            }
        })
    }

    fn wonder_facts(&self) -> &ConstructionFacts {
        self.wonder_facts.get_or_init(|| {
            let game = self.view.quotes.game;
            let actor = self.city.owner;
            ConstructionFacts {
                completed_wonders_known: true,
                completed_wonders: self.view.completed_wonders().clone(),
                own_wonders_in_progress: self
                    .view
                    .own_wonders_in_progress()
                    .iter()
                    .filter_map(|(&kind, cities)| {
                        Some((kind, wonder_commitment_city(cities, self.id)?))
                    })
                    .collect(),
                revealed_resources: game
                    .systems
                    .culture
                    .people_effects
                    .revealed_resources
                    .get(&actor)
                    .cloned()
                    .unwrap_or_default(),
                original_capital_continent: crate::geography::original_capital_continent(
                    game, actor,
                ),
                start_era: self.district_facts().start_era,
                protected_features: self.district_facts().protected_features.clone(),
                ..Default::default()
            }
        })
    }

    fn spatial_city_facts(&self) -> &CityConstructionFacts {
        self.spatial_city_facts
            .get_or_init(|| CityConstructionFacts {
                extra_specialty_districts: extra_specialty_districts(
                    self.view.quotes.game,
                    self.id,
                ),
                ..Default::default()
            })
    }

    fn district_purchase_facts(&self) -> &CityConstructionFacts {
        self.district_purchase_facts
            .get_or_init(|| CityConstructionFacts {
                extra_specialty_districts: self.spatial_city_facts().extra_specialty_districts,
                district_purchase: district_purchase_terms(
                    self.view.quotes.rules,
                    self.view.quotes.game,
                    self.id,
                ),
                ..Default::default()
            })
    }

    fn spatial_plot(&self, plot: PlotId) -> DisclosedPlotFacts<'a> {
        *self
            .spatial_plots
            .borrow_mut()
            .entry(plot)
            .or_insert_with(|| {
                let game = self.view.quotes.game;
                let geography = &game.systems.geography;
                let player = self.view.actor;
                DisclosedPlotFacts {
                    wonder_site: self.view.disclosed_wonder_site(plot),
                    protected: self.city.territory.contains(&plot)
                        && crate::culture::protected_plot(game, plot),
                    fallout: self.view.fallout(plot),
                    natural_wonder: player.discovered.contains(&plot)
                        && geography
                            .knowledge
                            .get(&self.city.owner)
                            .is_some_and(|known| {
                                known.wonders.iter().any(|id| {
                                    geography
                                        .wonders
                                        .get(id)
                                        .is_some_and(|wonder| wonder.tiles.contains(&plot))
                                })
                            }),
                }
            })
    }

    fn wonder_neighborhood(&self, plot: PlotId) -> Rc<WonderNeighborhood<'a>> {
        self.wonder_neighborhoods
            .borrow_mut()
            .entry(plot)
            .or_insert_with(|| {
                let plots = self.map().geometry.neighbors(plot);
                let districts = plots
                    .iter()
                    .filter_map(|&neighbor| {
                        let id = self.map().tile(neighbor)?.district?;
                        let district = self.view.quotes.game.districts.get(id)?;
                        Some((id, DistrictFacts::from_district(district, false)))
                    })
                    .collect();
                Rc::new(WonderNeighborhood {
                    plots,
                    districts,
                    canal_sides: OnceCell::new(),
                })
            })
            .clone()
    }

    fn with_spatial_context<T>(
        &self,
        content: &ContentAccess<'_>,
        item: &Production,
        plot: PlotId,
        currency: Option<Currency>,
        use_context: impl FnOnce(&ConstructionContext<'_>) -> T,
    ) -> T {
        let rules = content.rules;
        let base = self.map();
        let neighborhood =
            matches!(item, Production::Wonder { .. }).then(|| self.wonder_neighborhood(plot));
        let mut canal_sides = &[][..];
        let mut additional = None;
        let mut city_facts = self.spatial_city_facts();
        let mut pricing = None;
        let facts = match item {
            Production::Wonder { kind, .. } => {
                let neighborhood = neighborhood.as_deref().expect("wonder neighborhood");
                additional = Some(&neighborhood.districts);
                if wonder_definition(rules, self.view.catalog.as_ref(), kind)
                    .is_some_and(WonderDef::has_canal_layout)
                {
                    canal_sides = neighborhood.canal_sides.get_or_init(|| {
                        neighborhood
                            .plots
                            .iter()
                            .map(|&side| (side, self.spatial_plot(side)))
                            .collect()
                    });
                }
                self.wonder_facts()
            }
            Production::District { kind, .. } => {
                if crate::ordinary_content::government_plaza_district(rules, *kind)
                    || crate::ordinary_content::diplomatic_quarter_district(rules, *kind)
                {
                    additional = Some(self.view.empire_districts());
                }
                if currency.is_some() {
                    city_facts = self.district_purchase_facts();
                    if city_facts
                        .district_purchase
                        .is_some_and(|terms| currency == Some(terms.currency))
                    {
                        pricing = self
                            .view
                            .district_pricing
                            .get_or_init(|| {
                                crate::district_pricing::context(rules, base.game, self.city.owner)
                            })
                            .as_ref();
                    }
                }
                self.district_facts()
            }
            _ => unreachable!("spatial construction order"),
        };
        let map = PlacementMap {
            districts: PlacementDistricts {
                city: PlacementStorage::Borrowed(&base.districts.city),
                additional,
            },
            natural_wonders: PlacementStorage::Borrowed(&base.natural_wonders),
            known_fallout: PlacementStorage::Borrowed(&base.known_fallout),
            candidate: Some((plot, self.spatial_plot(plot))),
            canal_sides,
            ..*base
        };
        use_context(&ConstructionContext {
            catalog: self.view.catalog.as_ref(),
            content,
            city_id: self.id,
            city: self.city,
            city_facts,
            facts,
            district_pricing: pricing,
            map: &map,
            expedition_destination: expedition_destination(base.game),
            speed_percent: self.view.quotes.speed,
            fundable_successors: None,
        })
    }

    fn visit_district_items(
        &self,
        content: &ContentAccess<'_>,
        purchase: Option<DistrictPurchaseTerms>,
        mut visit: impl FnMut(Production, Option<DistrictPurchaseQuote>),
    ) {
        let rules = content.rules;
        let game = self.view.quotes.game;
        let pricing =
            match purchase {
                Some(terms) => {
                    let Some(pricing) = self.view.district_pricing.get_or_init(|| {
                        crate::district_pricing::context(rules, game, self.city.owner)
                    }) else {
                        return;
                    };
                    Some((pricing, terms))
                }
                None => None,
            };
        let with_quote = |kind, district| {
            let quote = if let Some((pricing, terms)) = pricing {
                let quote = district_purchase_quote(
                    rules,
                    pricing,
                    game.world.start_era,
                    kind,
                    terms,
                    terms.currency,
                )
                .ok()?;
                if !can_afford_purchase(self.view.actor, terms.currency, quote.currency_cost) {
                    return None;
                }
                Some(quote)
            } else {
                None
            };
            Some((kind, district, quote))
        };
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
                .filter_map(|(kind, def, _)| with_quote(kind, def))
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
                .filter_map(|(kind, def)| with_quote(DistrictKind::from(kind), def))
                .collect()
        };
        if kinds.is_empty() {
            return;
        }
        let map = self.map();
        let anchors = game
            .bookkeeping
            .construction_plots(game, self.id)
            .expect("owned city exists");
        let placed: BTreeSet<_> = map
            .districts
            .values()
            .filter(|d| {
                d.construction == ConstructionStatus::Placed
                    && self.city.territory.contains(&d.plot)
            })
            .map(|d| (d.plot, d.kind))
            .collect();
        let mut plots: Vec<_> = anchors.district.ids().collect();
        if !placed.is_empty() {
            plots.extend(placed.iter().map(|&(plot, _)| plot));
            plots.sort_unstable();
            plots.dedup();
        }
        for plot in plots {
            let tile = map.tile(plot);
            let new_site =
                anchors.district.contains(plot) && self.view.disclosed_wonder_site(plot).is_none();
            for &(kind, district, quote) in &kinds {
                if !(new_site
                    && tile.is_none_or(|tile| district_coast_matches(tile, district.coastal)))
                    && !placed.contains(&(plot, kind))
                {
                    continue;
                }
                if !district.naval_passage {
                    visit(
                        Production::District {
                            kind,
                            plot,
                            layout: DistrictLayout::SinglePlot,
                        },
                        quote,
                    );
                } else if let Some(placed) = map
                    .districts
                    .values()
                    .find(|d| d.plot == plot && d.kind == kind)
                {
                    visit(
                        Production::District {
                            kind,
                            plot,
                            layout: placed.layout.clone(),
                        },
                        quote,
                    );
                } else if let Some(pairs) =
                    crate::canals::ordinary_port_pairs(map.geometry, plot, None, |id| {
                        map.tile(id).cloned()
                    })
                {
                    for ports in pairs {
                        visit(
                            Production::District {
                                kind,
                                plot,
                                layout: DistrictLayout::NavalPassage { ports },
                            },
                            quote,
                        );
                    }
                }
            }
        }
    }

    fn visit_spatial_items(
        &self,
        content: &ContentAccess<'_>,
        category: ConstructionCategory,
        include_append: bool,
        mut visit: impl FnMut(Production),
    ) {
        let rules = content.rules;
        let map = self.map();
        let game = self.view.quotes.game;
        let construction_plots = || {
            game.bookkeeping
                .construction_plots(game, self.id)
                .expect("owned city exists")
        };
        match category {
            ConstructionCategory::Repairs => {
                for (&id, district) in map.districts.iter() {
                    if district.pillaged {
                        visit(Production::Repair(crate::tactics::RepairTarget::District(
                            id,
                        )));
                    }
                }
                for (&id, district) in map.districts.iter() {
                    if let Some(buildings) = district.buildings {
                        for building in buildings.pillaged() {
                            visit(Production::Repair(crate::tactics::RepairTarget::Building {
                                district: id,
                                building: building.clone(),
                            }));
                        }
                    }
                }
                for plot in crate::production::pillaged_wonder_plots(game, self.id) {
                    visit(Production::Repair(crate::tactics::RepairTarget::Wonder(
                        plot,
                    )));
                }
            }
            ConstructionCategory::Districts => {
                self.visit_district_items(content, None, |item, _| visit(item));
            }
            ConstructionCategory::Wonders => {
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
                        .filter(|(kind, def)| {
                            !completed.contains(kind)
                                && start_era.allows_wonder(rules, def)
                                && super::super::requirements_met(content.player, &def.requirements)
                        })
                        .collect()
                };
                if kinds.is_empty() {
                    return;
                }
                // Append can resolve another requested anchor to the same kind's
                // placed commitment. Such requests still need their original layout.
                let redirected: BTreeSet<_> = include_append
                    .then(|| self.city.production_bank.investments.iter())
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| match &entry.item {
                        Production::Wonder { kind, .. } => Some(*kind),
                        _ => None,
                    })
                    .collect();
                let anchors = construction_plots();
                let plots: Vec<_> = if redirected.is_empty() {
                    anchors.wonder.ids().collect()
                } else {
                    self.city.territory.iter().copied().collect()
                };
                for plot in plots {
                    let tile = map.tile(plot);
                    let open = anchors.wonder.contains(plot);
                    let site = self.view.disclosed_wonder_site(plot);
                    for (kind, def) in &kinds {
                        if !redirected.contains(kind)
                            && !(open
                                && match site {
                                    Some(site) => {
                                        site.city == self.id
                                            && site.kind == *kind
                                            && site.status == ConstructionStatus::Placed
                                    }
                                    None => tile.is_none_or(|tile| {
                                        open_site_terrain(
                                            tile,
                                            def.placement.contains(&WonderPlacement::Mountain),
                                        ) && def.placement.iter().all(|placement| {
                                            wonder_tile_requirement(tile, placement) != Some(false)
                                        })
                                    }),
                                })
                        {
                            continue;
                        }
                        if def.has_canal_layout() {
                            let item = Production::Wonder {
                                kind: *kind,
                                plot,
                                layout: WonderLayout::SinglePlot,
                            };
                            let plans =
                                self.with_spatial_context(content, &item, plot, None, |context| {
                                    canal_plans(context, plot).0
                                });
                            for plan in plans {
                                visit(Production::Wonder {
                                    kind: *kind,
                                    plot,
                                    layout: WonderLayout::Canal(plan),
                                });
                            }
                        } else if def.has_bridge_layout() {
                            if let Some(site) = site {
                                visit(Production::Wonder {
                                    kind: *kind,
                                    plot,
                                    layout: site.layout.clone(),
                                });
                            } else {
                                let placement = map.bridge_axes(*kind, plot);
                                let mut axes = placement.possible;
                                if *kind == WonderKind::GoldenGateBridge {
                                    // Stock placement chooses a plot. Keep one layout for the
                                    // serialized command, preferring a disclosed valid pair.
                                    if !placement.certain.is_empty() {
                                        axes = placement.certain;
                                    }
                                    axes.truncate(1);
                                }
                                for axis in axes {
                                    visit(Production::Wonder {
                                        kind: *kind,
                                        plot,
                                        layout: WonderLayout::Bridge { axis },
                                    });
                                }
                            }
                        } else {
                            visit(Production::Wonder {
                                kind: *kind,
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
    use crate::model::ResourceKind;
    use crate::research::membership::CivicId;
    use crate::research::membership::TechnologyId;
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
        player.technologies.insert(TechnologyId::Writing);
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
        game.cities.get_mut(city_a).unwrap().production =
            Some(Production::Unit(UnitKind::Scout.into()));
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

    fn construction_offer(
        sim: &Simulator,
        city: CityId,
        item: &Production,
        method: ConstructionMethod,
    ) -> Option<Availability> {
        sim.player_view()
            .unwrap()
            .construction_candidates(city, category(item), method)
            .unwrap()
            .into_iter()
            .find(|(order, _)| order == item)
            .map(|(_, quote)| quote.availability)
    }

    #[test]
    fn developed_city_spatial_listing_matches_separate_methods() {
        use crate::diplomacy::{GovernorKind, Promotion};

        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let geometry = sim.game.board.geometry();
        let center = sim.game.cities.get(city).unwrap().plot;
        let plots: Vec<_> = sim
            .game
            .board
            .ids()
            .filter(|&plot| {
                geometry
                    .distance(center, plot)
                    .is_some_and(|distance| (1..=3).contains(&distance))
            })
            .collect();
        let developed = [
            DistrictKind::Aqueduct,
            DistrictKind::EntertainmentComplex,
            DistrictKind::TheaterSquare,
            DistrictKind::Encampment,
        ];
        let city_state = sim.game.cities.get_mut(city).unwrap();
        city_state.population = 22;
        city_state.territory.extend(plots.iter().copied());
        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold.set_cents(1_000_000);
        player.faith = crate::religion::FaithBalance::from_hundredths(1_000_000);
        for (index, plot) in plots.iter().copied().enumerate() {
            let district = developed.get(index).map(|&kind| {
                let id = sim.game.districts.insert(District {
                    city,
                    plot,
                    kind,
                    construction: ConstructionStatus::Complete,
                    ..Default::default()
                });
                city_state.districts.push(id);
                id
            });
            let tile = Plot {
                district,
                owner: Some(actor),
                terrain: TileTerrain::Grassland,
                ..Default::default()
            };
            *sim.game.board.get_mut(plot).unwrap() = tile.clone();
            player.discovered.insert(plot);
            player.visible.insert(plot);
            player.known_plots.insert(plot, tile);
        }
        let rules = Arc::make_mut(&mut sim.rules);
        for kind in [
            DistrictKind::Campus,
            DistrictKind::HolySite,
            DistrictKind::CommercialHub,
        ] {
            rules.districts.get_mut(kind).unwrap().requirements = Requirements::default();
        }
        for kind in [
            WonderKind::HangingGardens,
            WonderKind::Oracle,
            WonderKind::Pyramids,
        ] {
            let wonder = rules.wonders.get_mut(kind).unwrap();
            wonder.requirements = Requirements::default();
            wonder.placement.clear();
        }

        let methods = [
            ConstructionMethod::Select,
            ConstructionMethod::Append,
            ConstructionMethod::Purchase(Currency::Gold),
            ConstructionMethod::Purchase(Currency::Faith),
        ];
        for (governor, promotion, purchase_index) in [
            (GovernorKind::Reyna, Promotion::Contractor, 2),
            (GovernorKind::Moksha, Promotion::DivineArchitect, 3),
        ] {
            sim.game.players.get_mut(actor).unwrap().governors = vec![Governor {
                city: Some(city),
                promotions: [promotion].into(),
                established_turn: sim.game.turn,
                ..Governor::new(governor)
            }];
            let session = sim.decision_session();
            let view = session.player_view().unwrap().construction();
            let city = view.city(city).unwrap();
            let mut district_choices = std::array::from_fn::<_, 4, _>(|_| Vec::new());
            let mut wonder_choices = std::array::from_fn::<_, 4, _>(|_| Vec::new());
            let mut baseline_maps = 0;
            city.visit_candidates(|item, assess| {
                let choices = match item {
                    Production::District { .. } => &mut district_choices,
                    Production::Wonder { .. } => &mut wonder_choices,
                    _ => return,
                };
                for (index, method) in methods.into_iter().enumerate() {
                    if index < 2 || matches!(item, Production::District { .. }) {
                        baseline_maps += 1;
                        if let Some(choice) = assess(method) {
                            choices[index].push((item.clone(), choice));
                        }
                    }
                }
            });
            assert!(district_choices[0].len() > 20);
            assert!(wonder_choices[0].len() > 20);
            assert!(!district_choices[purchase_index].is_empty());
            assert!(district_choices[5 - purchase_index].is_empty());
            assert!(
                district_choices[purchase_index]
                    .iter()
                    .all(|(_, choice)| choice.purchase_cost.is_some())
            );
            assert_eq!(city.map().districts.city.len(), developed.len() + 1);
            assert_eq!(
                city.spatial_plots.borrow().len(),
                plots.len() - developed.len()
            );
            eprintln!(
                "developed city governor {governor:?}: {baseline_maps} previous district map clones, {} district records per clone, {} shared plot facts",
                city.map().districts.city.len(),
                city.spatial_plots.borrow().len()
            );
            for (category, choices) in [
                (ConstructionCategory::Districts, district_choices),
                (ConstructionCategory::Wonders, wonder_choices),
            ] {
                for (method, expected) in methods.into_iter().zip(choices) {
                    assert_eq!(city.candidates(category, method), expected);
                }
            }
        }
    }

    #[test]
    fn district_purchase_funding_uses_current_quote_for_new_and_placed_sites() {
        use crate::diplomacy::{GovernorKind, Promotion};

        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.governors.push(Governor {
            city: Some(city),
            promotions: [Promotion::Contractor].into(),
            established_turn: sim.game.turn,
            ..Governor::new(GovernorKind::Reyna)
        });
        sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Reyna);
        crate::district_pricing::refresh(&sim.rules, &mut sim.game, actor);
        let category = ConstructionCategory::Districts;
        let method = ConstructionMethod::Purchase(Currency::Gold);
        let plot = PlotId(12);
        let item = Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: DistrictLayout::SinglePlot,
        };
        let cost = truth_district_purchase_cost(&sim.rules, &sim.game, city, &item, Currency::Gold)
            .unwrap();
        assert!(cost > 0);
        let listing = |sim: &Simulator, gold: i32| {
            let view = sim.player_view().unwrap();
            let construction = view.construction();
            let local = construction.city(city).unwrap();
            let candidate = local
                .candidates(category, method)
                .into_iter()
                .find(|(candidate, _)| candidate == &item)
                .map(|(_, choice)| choice.purchase_cost.unwrap());
            if gold == 0 {
                assert!(local.spatial_plots.borrow().is_empty());
            }
            candidate
        };
        for placed in [false, true] {
            if placed {
                let id = sim.game.districts.insert(District {
                    city,
                    plot,
                    kind: DistrictKind::Campus,
                    construction: ConstructionStatus::Placed,
                    construction_cost: 100,
                    ..Default::default()
                });
                sim.game.cities.get_mut(city).unwrap().districts.push(id);
                sim.game.board.get_mut(plot).unwrap().district = Some(id);
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .known_plots
                    .get_mut(&plot)
                    .unwrap()
                    .district = Some(id);
            }
            for (gold, expected) in [(0, None), (cost - 1, None), (cost, Some(cost))] {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .gold
                    .set_cents(gold);
                assert_eq!(
                    listing(&sim, gold),
                    expected,
                    "placed={placed}, gold={gold}"
                );
            }
        }
    }

    #[test]
    fn district_anchor_mask_tracks_visible_changes_and_retains_placed_districts() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let plot = PlotId(12);
        let item = Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: DistrictLayout::SinglePlot,
        };
        let select =
            |sim: &Simulator| construction_offer(sim, city, &item, ConstructionMethod::Select);
        assert_eq!(select(&sim), Some(Availability::Known));

        let district = sim.game.districts.insert(District {
            city,
            plot,
            kind: DistrictKind::Campus,
            construction: ConstructionStatus::Placed,
            pillaged: true,
            ..District::default()
        });
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.district = Some(district);
        tile.terrain = TileTerrain::Mountain;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.known_plots.insert(plot, tile.clone());
        assert_eq!(select(&sim), Some(Availability::Known));
        sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
        assert_eq!(select(&sim), None);
        let repair = Production::Repair(crate::tactics::RepairTarget::District(district));
        assert_eq!(
            construction_offer(&sim, city, &repair, ConstructionMethod::Select),
            Some(Availability::Known),
        );

        sim.game.districts.remove(district).unwrap();
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .retain(|&id| id != district);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&plot);
        assert!(matches!(
            select(&sim),
            Some(Availability::Unconfirmed { .. })
        ));
        assert!(
            truth_can_place_district(&sim.rules, &sim.game, city, plot, DistrictKind::Campus)
                .is_err()
        );
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .remove(&plot);
        assert_eq!(select(&sim), None);
    }

    #[test]
    fn wonder_anchor_mask_keeps_fogged_sites_and_committed_append_requests() {
        let (mut sim, [city, _], other_city) = fixture();
        let actor = sim.game.active_player;
        let plot = PlotId(12);
        let center = sim.game.cities.get(city).unwrap().plot;
        let kind = WonderKind::HangingGardens;
        let order = |plot| Production::Wonder {
            kind,
            plot,
            layout: WonderLayout::SinglePlot,
        };
        let item = order(plot);
        let alias = order(center);
        let district = Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: DistrictLayout::SinglePlot,
        };
        Arc::make_mut(&mut sim.rules).wonders.insert(
            kind,
            WonderDef {
                cost: 60,
                placement: vec![WonderPlacement::Land, WonderPlacement::Flat],
                ..WonderDef::default()
            },
        );
        let select =
            |sim: &Simulator| construction_offer(sim, city, &item, ConstructionMethod::Select);
        let district_offer =
            |sim: &Simulator| construction_offer(sim, city, &district, ConstructionMethod::Select);
        let append =
            |sim: &Simulator| construction_offer(sim, city, &alias, ConstructionMethod::Append);
        assert_eq!(select(&sim), Some(Availability::Known));
        assert_eq!(append(&sim), None);
        assert_eq!(district_offer(&sim), Some(Availability::Known));

        sim.game.world.wonder_sites.insert(
            plot,
            WonderSite {
                city: other_city,
                kind,
                layout: WonderLayout::SinglePlot,
                status: ConstructionStatus::Placed,
                admitted_feature: None,
            },
        );
        assert_eq!(select(&sim), None);
        assert_eq!(district_offer(&sim), None);
        assert!(truth_wonder_placement(&sim.rules, &sim.game, city, kind, plot).is_err());
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&plot);
        assert!(matches!(
            select(&sim),
            Some(Availability::Unconfirmed { .. })
        ));
        assert!(matches!(
            district_offer(&sim),
            Some(Availability::Unconfirmed { .. })
        ));

        sim.game.world.wonder_sites.get_mut(&plot).unwrap().city = city;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.visible.insert(plot);
        player.known_plots.get_mut(&plot).unwrap().hills = true;
        sim.game.board.get_mut(plot).unwrap().hills = true;
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .investments
            .push(crate::production::ProductionInvestment {
                item: item.clone(),
                invested: crate::production::ProductionWork::ZERO,
                completion_overflow: None,
                upfront_resources: BTreeMap::new(),
                pending_unit_carbon_payer: None,
                started_turn: sim.game.turn,
            });
        assert_eq!(select(&sim), Some(Availability::Known));
        assert_eq!(append(&sim), Some(Availability::Known));
        assert_eq!(district_offer(&sim), None);

        let saved = serde_json::to_string(&sim.game).unwrap();
        assert!(!saved.contains("construction_plots"));
        sim.game = serde_json::from_str(&saved).unwrap();
        assert_eq!(serde_json::to_string(&sim.game).unwrap(), saved);
        assert_eq!(select(&sim), Some(Availability::Known));
        assert_eq!(append(&sim), Some(Availability::Known));
    }

    #[test]
    fn stock_water_construction_uses_uncharted_connections_without_revealing_plots() {
        for wonder in [
            Some(WonderKind::HueyTeocalli),
            None,
            Some(WonderKind::KilwaKisiwani),
        ] {
            let (mut sim, [city, _], _) = fixture();
            let actor = sim.game.active_player;
            let center = sim.game.cities.get(city).unwrap().plot;
            let site = PlotId(12);
            let first_water = if wonder == Some(WonderKind::HueyTeocalli) {
                site.0
            } else {
                13
            };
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
            player.technologies.extend([
                TechnologyId::MilitaryTactics,
                TechnologyId::Engineering,
                TechnologyId::Machinery,
            ]);
            player.visible = [center, site].into_iter().collect();
            player.discovered.clone_from(&player.visible);
            player.known_plots = [center, site]
                .into_iter()
                .map(|plot| (plot, sim.game.board.get(plot).unwrap().clone()))
                .collect::<BTreeMap<_, _>>()
                .into();
            let item = if wonder.is_none() {
                Production::District {
                    kind: DistrictKind::Aqueduct,
                    plot: site,
                    layout: DistrictLayout::SinglePlot,
                }
            } else {
                Production::Wonder {
                    kind: wonder.unwrap(),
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
                let eligible = lake != (wonder == Some(WonderKind::KilwaKisiwani));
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
                    "{wonder:?}, Lake {lake}"
                );
                assert_eq!(
                    view.allows(&command).unwrap(),
                    eligible,
                    "{wonder:?}, Lake {lake}"
                );
                assert_eq!(
                    sim.validate(actor, &command).is_ok(),
                    eligible,
                    "{wonder:?}, Lake {lake}"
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
        for kind in [UnitKind::Builder, UnitKind::Warrior] {
            let unit = sim.game.units.insert(Unit {
                owner: actor,
                plot: center,
                kind,
                hp: 100,
                ..Unit::default()
            });
            sim.game.players.get_mut(actor).unwrap().units.push(unit);
        }

        let builder = Production::Unit(UnitKind::Builder.into());
        let scout = Production::Unit(UnitKind::Scout.into());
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
    fn npc_unit_purchase_checks_funding_before_deployment_and_keeps_zero_price() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let center = sim.game.cities.get(city).unwrap().plot;
        let rules = Arc::make_mut(&mut sim.rules);
        let warrior = rules.units[UnitKind::Warrior].clone();
        rules.units = Default::default();
        rules.units.insert(UnitKind::Warrior, warrior);
        sim.game.systems.environment.speed_percent = 67;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold.set_cents(0);
        player.faith = 1.into();
        let view = sim.player_view().unwrap();
        let construction = view.construction();
        let local = construction.city(city).unwrap();
        let category = ConstructionCategory::Units;
        assert!(
            local
                .purchase_candidates(category, &construction.content_for_category(category))
                .is_empty()
        );
        assert!(local.stock_purchase_sites.borrow().is_empty());

        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::Warrior)
            .unwrap()
            .gold_cost = 1;
        let order = Production::Unit(UnitKind::Warrior.into());
        let purchase = crate::engine::Command::Purchase {
            city,
            item: order.clone(),
            currency: Currency::Gold,
        };
        let view = sim.player_view().unwrap();
        assert!(view.npc_construction_orders().contains(&purchase));

        sim.game.units.insert(Unit {
            owner: actor,
            plot: center,
            kind: UnitKind::Warrior,
            hp: 100,
            ..Unit::default()
        });
        let view = sim.player_view().unwrap();
        let construction = view.construction();
        let local = construction.city(city).unwrap();
        assert!(
            local
                .purchase_candidates(category, &construction.content_for_category(category))
                .is_empty()
        );
        assert_eq!(local.stock_purchase_sites.borrow().len(), 1);

        let quotes = local.candidates(category, ConstructionMethod::Purchase(Currency::Gold));
        assert!(
            quotes
                .iter()
                .any(|(item, choice)| item == &order && choice.purchase_cost == Some(0))
        );
    }

    #[test]
    fn stock_purchase_deployment_ignores_undisclosed_occupants() {
        let (mut sim, [city, _], foreign) = fixture();
        let actor = sim.game.active_player;
        let other = sim.game.cities.get(foreign).unwrap().owner;
        let center = sim.game.cities.get(city).unwrap().plot;
        let scout = Production::Unit(UnitKind::Scout.into());
        let command = crate::engine::Command::Purchase {
            city,
            item: scout.clone(),
            currency: Currency::Gold,
        };
        let occupant = sim.game.units.insert(Unit {
            owner: other,
            plot: center,
            kind: UnitKind::Warrior,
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

        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .insert(center);
        sim.game.units.get_mut(occupant).unwrap().hp = 0;
        assert!(
            sim.player_view()
                .unwrap()
                .purchase_deployment_blocked(city, &scout)
        );
        assert!(sim.validate(actor, &command).is_err());

        let foreign_center = sim.game.cities.get(foreign).unwrap().plot;
        sim.game.units.get_mut(occupant).unwrap().plot = foreign_center;
        assert!(
            !sim.player_view()
                .unwrap()
                .purchase_deployment_blocked(city, &scout)
        );
        sim.validate(actor, &command).unwrap();
    }

    #[test]
    fn construction_categories_share_identity_with_separate_luxury_projections() {
        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let player = sim.game.players.get(actor).unwrap();
        let rules = Arc::make_mut(&mut sim.rules);
        let mut luxury = rules.resources[ResourceKind::Silk].clone();
        luxury.reveal_technology = None;
        rules.resources.insert(ResourceKind::Silk, luxury);
        let mut scout = rules.units[UnitKind::Scout].clone();
        scout.requirements.resource = Some(ResourceKind::Silk);
        rules.units.insert(UnitKind::Ranger, scout);
        rules.unique_content.items.insert(
            UnitKind::Ranger,
            civilization::UniqueContent {
                constructible: true,
                kind: ContentKind::Unit,
                civilization: player.major_civilization(),
                leader: player.leader,
                replaces: Some(UnitKind::Scout),
            },
        );
        let plot = sim.game.cities.get(city).unwrap().plot;
        sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Silk);
        let check_projection = |view: ConstructionView<'_, '_>| {
            assert!(!view.replacements.is_initialized());
            let plain = view.content_for_category(ConstructionCategory::Repairs);
            assert!(view.luxury_player.get().is_none());
            assert!(!plain.player.resources.contains_key(ResourceKind::Silk));
            assert!(!view.replacements.is_initialized());

            let candidates = view
                .city(city)
                .unwrap()
                .candidates(ConstructionCategory::Units, ConstructionMethod::Select);
            assert!(candidates.iter().any(|(item, _)| {
                matches!(item, Production::Unit(order) if order.kind == UnitKind::Ranger)
            }));
            assert_eq!(view.replacements.is_initialized(), view.catalog.is_none());
            assert_eq!(
                plain.replacement_for(ContentKind::Unit, UnitKind::Scout),
                UnitKind::Ranger
            );
            assert!(view.replacements.is_initialized());

            let units = view.content_for_category(ConstructionCategory::Units);
            assert_eq!(units.player.resources.get(ResourceKind::Silk), Some(&1));
            assert_eq!(
                units.replacement_for(ContentKind::Unit, UnitKind::Scout),
                UnitKind::Ranger
            );
            let plain = view.content_for_category(ConstructionCategory::Repairs);
            assert!(!plain.player.resources.contains_key(ResourceKind::Silk));
            assert_eq!(
                plain.replacement_for(ContentKind::Unit, UnitKind::Scout),
                UnitKind::Ranger
            );
        };
        check_projection(ConstructionView::new(&sim.rules, &sim.game, actor, None).unwrap());
        let session = sim.decision_session();
        check_projection(session.player_view().unwrap().construction());
    }

    #[test]
    fn compiled_nonunit_requirements_match_standalone_options_and_admission() {
        use crate::engine::Command;

        let (mut sim, [city, _], _) = fixture();
        let actor = sim.game.active_player;
        let key = ProjectKind::HarborShipping;
        let building = BuildingKind::Workshop;
        let civic_key = CivicId::FutureCivic;
        let requirements = Requirements {
            technology: Some(TechnologyId::Pottery),
            civic: Some(civic_key),
            resource: Some(ResourceKind::Iron),
        };
        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .civics
            .insert(civic_key.into(), ResearchDef::default());
        rules.buildings.insert(
            building,
            BuildingDef {
                district: DistrictKind::CityCenter,
                cost: 60,
                gold_cost: 60,
                requirements: requirements.clone(),
                ..BuildingDef::default()
            },
        );
        rules.projects.insert(
            key,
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
            WonderKind::HangingGardens,
            WonderDef {
                cost: 60,
                requirements,
                ..WonderDef::default()
            },
        );
        let items = [
            Production::Building(building),
            Production::Project(key),
            Production::District {
                kind: DistrictKind::Aerodrome,
                plot: PlotId(12),
                layout: DistrictLayout::SinglePlot,
            },
            Production::Wonder {
                kind: WonderKind::HangingGardens,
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
                player.technologies.insert(TechnologyId::Pottery);
            } else {
                player.technologies.remove(&TechnologyId::Pottery);
            }
            if civic {
                player.civics.insert(civic_key);
            } else {
                player.civics.remove(&civic_key);
            }
            player.resources.insert(ResourceKind::Iron, iron);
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
        buildings.install(building);
        buildings.set_pillaged(building, true);
        let repair =
            Production::Repair(crate::tactics::RepairTarget::Building { district, building });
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
                    matches!(item, Production::Unit(order) if order.kind == UnitKind::Scout)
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
    fn building_purchase_candidates_share_prerequisites_across_cities() {
        let (mut sim, [city_a, city_b], _) = fixture();
        let actor = sim.game.active_player;
        let rules = Arc::make_mut(&mut sim.rules);
        let mut luxury = rules.resources[ResourceKind::Silk].clone();
        luxury.reveal_technology = None;
        rules.resources.insert(ResourceKind::Silk, luxury);
        rules
            .buildings
            .get_mut(BuildingKind::Monument)
            .unwrap()
            .requirements
            .resource = Some(ResourceKind::Silk);

        let city = sim.game.cities.get(city_a).unwrap();
        let plot = city.plot;
        sim.game
            .districts
            .get_mut(city.districts[0])
            .unwrap()
            .buildings
            .install(BuildingKind::Monument);
        let monument = (Production::Building(BuildingKind::Monument), Currency::Gold);

        for connected in [false, true] {
            sim.game.board.get_mut(plot).unwrap().resource =
                connected.then_some(ResourceKind::Silk);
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
        player.technologies.insert(TechnologyId::Buttress);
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
}
