//! Religious decisions over the actor's own state and current contacts.
use super::*;
use crate::{
    action_space::Family,
    query::construction::player::ConstructionView,
    visibility::{self, intelligence::PlayerEntityKnowledge},
};
use apostle_decisions::{
    EVANGELIZE_CHARGES, city_claims_plot, evangelize_category_open, inquisition_charges,
};

const ADDITIONAL_CATEGORIES: [Category; 3] =
    [Category::Founder, Category::Worship, Category::Enhancer];

#[derive(Clone, Copy)]
struct Contact<'a> {
    owner: PlayerId,
    kind: &'a str,
    plot: PlotId,
    hp: i32,
    embarked: bool,
    own: Option<&'a Unit>,
}

impl<'a> Contact<'a> {
    fn from_unit(unit: &'a Unit, actor: PlayerId) -> Self {
        Self {
            owner: unit.owner,
            kind: &unit.kind,
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            own: (unit.owner == actor).then_some(unit),
        }
    }

    fn from_sighting(unit: &'a visibility::intelligence::PublicUnit) -> Self {
        Self {
            owner: unit.owner,
            kind: &unit.kind,
            plot: unit.plot,
            hp: unit.hp,
            embarked: unit.embarked,
            own: None,
        }
    }
}

/// One owned source of optional Religion orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Pantheon,
    Founding(UnitId),
    Unit(UnitId),
    City(CityId),
}

pub(crate) struct Choices<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    knowledge: Option<&'a PlayerEntityKnowledge>,
}

impl<'a> Choices<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        published: bool,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            knowledge: published
                .then(|| game.systems.entity_knowledge.for_player(actor))
                .flatten(),
        }
    }

    pub(crate) fn scopes(&self) -> Vec<Scope> {
        let mut scopes = Vec::new();
        if self.may_select_pantheon() {
            scopes.push(Scope::Pantheon);
        }
        let may_found = founding::can_found(self.rules, self.game, self.actor, self.player);
        let religious_contacts = std::cell::OnceCell::new();
        for &id in &self.player.units {
            let Some(unit) = self.owned_unit(id) else {
                continue;
            };
            if may_found && unit.kind == "great_prophet" {
                scopes.push(Scope::Founding(id));
            }
            if Self::may_offer_religious_unit(unit)
                || promotions::can_condemn_with(self.rules, unit)
                    && religious_contacts
                        .get_or_init(|| self.religious_contact_plots())
                        .contains(&unit.plot)
            {
                scopes.push(Scope::Unit(id));
            }
        }
        for &id in &self.player.cities {
            if self.owned_city(id).is_some_and(|city| {
                if self.rules.id == crate::content::STOCK_RULESET_ID {
                    [PurchaseKind::Missionary, PurchaseKind::Apostle]
                        .into_iter()
                        .any(|kind| {
                            purchase::stock_required_building(self.rules, self.game, city, kind)
                        })
                } else {
                    majority(city).is_some() && holy_site(self.rules, self.game, id)
                }
            }) {
                scopes.push(Scope::City(id));
            }
        }
        scopes.sort_unstable();
        scopes
    }

    fn religious_contact_plots(&self) -> BTreeSet<PlotId> {
        if let Some(knowledge) = self.knowledge {
            return knowledge
                .units
                .current_entries()
                .filter_map(|(_, unit)| {
                    (religious_kind(&unit.kind) && self.player.visible.contains(&unit.plot))
                        .then_some(unit.plot)
                })
                .collect();
        }
        self.game
            .units
            .iter()
            .filter_map(|(id, unit)| {
                (unit.owner != self.actor
                    && religious_kind(&unit.kind)
                    && visibility::unit_visible(self.rules, self.game, self.actor, id))
                .then_some(unit.plot)
            })
            .collect()
    }

    pub(crate) fn unit_options(&self, id: UnitId) -> Vec<Family> {
        let Some(unit) = self.owned_unit(id).filter(|unit| self.may_offer_unit(unit)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut add = |command, conditional| out.push(command_family(command, conditional));
        if unit.kind == "apostle" {
            for promotion in promotion_choices(self.game, id) {
                if promotions::promotion_ready(unit, &promotion) {
                    add(
                        Command::Promote {
                            apostle: id,
                            promotion,
                        },
                        false,
                    );
                }
            }
            if let Some((_, faith, conditional)) = self.founder_apostle(unit) {
                if unit.charges >= EVANGELIZE_CHARGES {
                    for category in ADDITIONAL_CATEGORIES {
                        if evangelize_category_open(faith, category) {
                            for belief in self.beliefs(category) {
                                add(
                                    Command::Evangelize {
                                        apostle: id,
                                        belief: belief.key().into(),
                                    },
                                    conditional,
                                );
                            }
                        }
                    }
                }
            }
            if let Some(conditional) = self.launch_inquisition(unit) {
                add(Command::LaunchInquisition { apostle: id }, conditional);
            }
            if let Some(conditional) = self.convert_barbarians(unit) {
                add(Command::ConvertBarbarians { apostle: id }, conditional);
            }
        }
        if charged_religious_unit(unit) {
            match unit.kind.as_str() {
                "missionary" | "apostle" | "inquisitor" => {
                    if self.rules.id == crate::content::STOCK_RULESET_ID {
                        for kind in [SpreadKind::Spread, SpreadKind::RemoveHeresy] {
                            if let Some((city, conditional)) = self.stock_spread_target(unit, kind)
                            {
                                let command = match kind {
                                    SpreadKind::Spread => Command::Spread { unit: id, city },
                                    SpreadKind::RemoveHeresy => {
                                        Command::RemoveHeresy { unit: id, city }
                                    }
                                };
                                add(command, conditional);
                            }
                        }
                    } else {
                        for (city, owner, plot) in self.visible_cities_near(unit.plot) {
                            let distance = self.game.board.distance(unit.plot, plot);
                            if SpreadKind::Spread.permits(unit, self.actor, owner, distance) {
                                add(Command::Spread { unit: id, city }, false);
                            }
                            if SpreadKind::RemoveHeresy.permits(unit, self.actor, owner, distance) {
                                add(Command::RemoveHeresy { unit: id, city }, false);
                            }
                        }
                    }
                }
                "guru" => {
                    if let Some(conditional) = self.heal(unit) {
                        add(Command::Heal { guru: id }, conditional);
                    }
                }
                _ => {}
            }
        }
        let can_condemn = promotions::can_condemn_with(self.rules, unit);
        let can_attack = theological_attacker_ready(unit);
        if can_condemn || can_attack {
            let plots = if can_attack {
                self.adjacent_and_center(unit.plot)
            } else {
                vec![unit.plot]
            };
            for (target, contact) in self.contacts(&plots) {
                if can_condemn && let Some(conditional) = self.condemn(unit, contact) {
                    add(
                        Command::Condemn {
                            military: id,
                            religious: target,
                        },
                        conditional,
                    );
                }
                if can_attack && self.theological_combat(id, unit, contact) {
                    add(
                        Command::TheologicalCombat {
                            attacker: id,
                            defender: target,
                        },
                        true,
                    );
                }
            }
        }
        out
    }

    pub(crate) fn city_options(
        &self,
        city: CityId,
        construction: &ConstructionView<'_, '_>,
    ) -> Vec<Family> {
        PurchaseKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let conditional = self.purchase(city, kind, construction)?;
                Some(command_family(
                    Command::Purchase {
                        city,
                        kind: kind.key().into(),
                    },
                    conditional,
                ))
            })
            .collect()
    }

    pub(crate) fn pantheon_options(&self, construction: &ConstructionView<'_, '_>) -> Vec<Family> {
        if !self.may_select_pantheon() {
            return Vec::new();
        }
        self.beliefs(Category::Pantheon)
            .filter_map(|belief| {
                let conditional = self.pantheon_deployment(belief, construction)?;
                Some(command_family(
                    Command::SelectPantheon {
                        belief: belief.key().into(),
                    },
                    conditional,
                ))
            })
            .collect()
    }

    pub(crate) fn founding_options(&self, prophet: UnitId) -> Option<Family> {
        let unit = self
            .owned_unit(prophet)
            .filter(|unit| unit.kind == "great_prophet")?;
        if !founding::can_found(self.rules, self.game, self.actor, self.player) {
            return None;
        }
        let mut cities = self.player.cities.clone();
        cities.sort_unstable();
        cities.retain(|&city| {
            self.owned_city(city).is_some_and(|c| {
                founding::on_founding_site(self.rules, self.game, city, c, unit.plot)
            })
        });
        if cities.is_empty() {
            return None;
        }
        let followers: Vec<_> = self
            .beliefs(Category::Follower)
            .map(|belief| belief.key().into())
            .collect();
        let additional_beliefs: Vec<_> = ADDITIONAL_CATEGORIES
            .into_iter()
            .flat_map(|category| self.beliefs(category))
            .map(|belief| belief.key().into())
            .collect();
        if followers.is_empty() || additional_beliefs.is_empty() {
            return None;
        }
        let excluded = self
            .game
            .world
            .religions
            .iter()
            .map(|(_, r)| r.name.clone())
            .collect();
        Some(founding_family(
            prophet,
            cities,
            additional_beliefs,
            followers,
            excluded,
            symbols::available_symbols(self.rules, self.game),
        ))
    }

    pub(crate) fn allows(
        &self,
        command: &Command,
        construction: impl FnOnce() -> ConstructionView<'a, 'a>,
    ) -> bool {
        match command {
            Command::Promote { apostle, promotion } => self
                .owned_unit(*apostle)
                .filter(|unit| unit.kind == "apostle")
                .is_some_and(|unit| {
                    promotions::promotion_available(self.game, *apostle, unit, promotion)
                }),
            Command::ConvertBarbarians { apostle } => self
                .owned_unit(*apostle)
                .is_some_and(|unit| self.convert_barbarians(unit).is_some()),
            Command::Condemn {
                military,
                religious,
            } => self
                .owned_unit(*military)
                .zip(self.contact(*religious))
                .is_some_and(|(unit, contact)| {
                    promotions::can_condemn_with(self.rules, unit)
                        && self.condemn(unit, contact).is_some()
                }),
            Command::SelectPantheon { belief } => {
                self.may_select_pantheon()
                    && BeliefId::from_key(belief).is_some_and(|belief| {
                        available(self.rules, self.game, belief, Category::Pantheon)
                            && self.pantheon_deployment(belief, &construction()).is_some()
                    })
            }
            Command::Found { .. } | Command::FoundWithSymbol { .. } => {
                founding::validate_founding(self.rules, self.game, self.actor, command).is_ok()
            }
            Command::Evangelize { apostle, belief } => self
                .owned_unit(*apostle)
                .filter(|unit| unit.charges >= EVANGELIZE_CHARGES)
                .and_then(|unit| self.founder_apostle(unit))
                .zip(BeliefId::from_key(belief))
                .is_some_and(|((_, faith, _), belief)| {
                    evangelize_category_open(faith, belief.category())
                        && available(self.rules, self.game, belief, belief.category())
                }),
            Command::LaunchInquisition { apostle } => self
                .owned_unit(*apostle)
                .is_some_and(|unit| self.launch_inquisition(unit).is_some()),
            Command::Spread { unit, city } => self.can_spread(*unit, *city, SpreadKind::Spread),
            Command::RemoveHeresy { unit, city } => {
                self.can_spread(*unit, *city, SpreadKind::RemoveHeresy)
            }
            Command::Heal { guru } => self
                .owned_unit(*guru)
                .is_some_and(|unit| self.heal(unit).is_some()),
            Command::TheologicalCombat { attacker, defender } => self
                .owned_unit(*attacker)
                .zip(self.contact(*defender))
                .is_some_and(|(unit, contact)| {
                    theological_attacker_ready(unit)
                        && self.theological_combat(*attacker, unit, contact)
                }),
            Command::Purchase { city, kind } => PurchaseKind::parse(kind)
                .is_some_and(|kind| self.purchase(*city, kind, &construction()).is_some()),
        }
    }

    fn may_select_pantheon(&self) -> bool {
        founding::pantheon_ready(
            self.player,
            pantheon_faith_cost(crate::environment::speed_percent(self.game)),
        )
    }

    fn may_offer_unit(&self, unit: &Unit) -> bool {
        Self::may_offer_religious_unit(unit) || promotions::can_condemn_with(self.rules, unit)
    }

    fn may_offer_religious_unit(unit: &Unit) -> bool {
        unit.kind == "apostle"
            || religious_kind(&unit.kind) && charged_religious_unit(unit)
            || theological_attacker_ready(unit)
    }

    fn owned_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.game
            .units
            .get(id)
            .filter(|u| u.owner == self.actor && u.hp > 0)
    }

    fn owned_city(&self, id: CityId) -> Option<&'a City> {
        self.game
            .cities
            .get(id)
            .filter(|city| city.owner == self.actor)
    }

    fn visible_city(&self, id: CityId) -> Option<(PlayerId, PlotId)> {
        if let Some(city) = self.owned_city(id) {
            return self
                .player
                .visible
                .contains(&city.plot)
                .then_some((city.owner, city.plot));
        }
        if let Some(knowledge) = self.knowledge {
            let city = knowledge.cities.current(id)?;
            return self
                .player
                .visible
                .contains(&city.plot)
                .then_some((city.owner, city.plot));
        }
        let city = self.game.cities.get(id)?;
        self.player
            .visible
            .contains(&city.plot)
            .then_some((city.owner, city.plot))
    }

    fn visible_cities_near(&self, plot: PlotId) -> Vec<(CityId, PlayerId, PlotId)> {
        let plots = self.adjacent_and_center(plot);
        let mut cities = Vec::new();
        if let Some(knowledge) = self.knowledge {
            for &id in &self.player.cities {
                if let Some((owner, plot)) = self
                    .visible_city(id)
                    .filter(|(_, plot)| plots.contains(plot))
                {
                    cities.push((id, owner, plot));
                }
            }
            for plot in plots
                .into_iter()
                .filter(|plot| self.player.visible.contains(plot))
            {
                cities.extend(
                    knowledge
                        .current_cities_at(plot)
                        .map(|(id, city)| (id, city.owner, plot)),
                );
            }
        } else {
            cities.extend(self.game.cities.iter().filter_map(|(id, city)| {
                (plots.contains(&city.plot) && self.player.visible.contains(&city.plot))
                    .then_some((id, city.owner, city.plot))
            }));
        }
        cities.sort_unstable_by_key(|(id, _, _)| *id);
        cities
    }

    fn beliefs(&self, category: Category) -> impl Iterator<Item = BeliefId> + '_ {
        BeliefId::ALL
            .iter()
            .copied()
            .filter(move |&belief| available(self.rules, self.game, belief, category))
    }

    fn pantheon_deployment(
        &self,
        belief: BeliefId,
        construction: &ConstructionView<'_, '_>,
    ) -> Option<bool> {
        match founding::pantheon_reward_kind(belief) {
            Some(kind) => construction.special_deployment(self.player.capital?, kind),
            None => Some(false),
        }
    }

    fn founder_apostle(&self, unit: &Unit) -> Option<(ReligionId, &'a Religion, bool)> {
        if unit.kind != "apostle" {
            return None;
        }
        let id = unit.religion?;
        let faith = self
            .game
            .world
            .religions
            .get(id)
            .filter(|r| r.founder == self.actor)?;
        let territory = self.player.cities.iter().any(|&id| {
            self.owned_city(id)
                .is_some_and(|c| city_claims_plot(c, unit.plot))
        });
        let conditional = match self.player.known_plots.get(&unit.plot) {
            _ if territory => false,
            Some(tile) if tile.owner == Some(self.actor) => false,
            Some(_) => return None,
            None => true,
        };
        Some((id, faith, conditional))
    }

    fn launch_inquisition(&self, unit: &Unit) -> Option<bool> {
        if self.rules.id == crate::content::STOCK_RULESET_ID {
            return apostle_decisions::stock_inquisition_launch(self.game, self.actor, unit)
                .map(|_| false);
        }
        let (religion, _, conditional) = self.founder_apostle(unit)?;
        (unit.charges
            >= inquisition_charges(crate::ordinary_content::active_policy_effects(
                self.rules, self.game, self.actor,
            ))
            && !(self.game.systems.religion.inquisitions.contains(&religion)
                && (self.player.religion == Some(religion)
                    || self.player.cities.iter().any(|&id| {
                        self.owned_city(id)
                            .is_some_and(|c| majority(c) == Some(religion))
                    }))))
        .then_some(conditional)
    }

    fn can_spread(&self, unit: UnitId, city: CityId, kind: SpreadKind) -> bool {
        if self.rules.id == crate::content::STOCK_RULESET_ID {
            return self.owned_unit(unit).is_some_and(|unit| {
                self.stock_spread_target(unit, kind)
                    .is_some_and(|(target, _)| target == city)
            });
        }
        self.owned_unit(unit)
            .zip(self.visible_city(city))
            .is_some_and(|(unit, (owner, plot))| {
                kind.permits(
                    unit,
                    self.actor,
                    owner,
                    self.game.board.distance(unit.plot, plot),
                )
            })
    }

    fn stock_spread_target(&self, unit: &Unit, kind: SpreadKind) -> Option<(CityId, bool)> {
        if !kind.ready(unit) {
            return None;
        }
        let plots = stock_spread_plots(&self.game.board, unit.plot)?;
        let visible = self.visible_cities_near(unit.plot);
        let owned = self
            .player
            .cities
            .iter()
            .filter_map(|&id| self.owned_city(id).map(|city| (id, city.owner, city.plot)));
        let (rank, city) = kind.stock_target(unit, &plots, visible.into_iter().chain(owned))?;
        self.visible_city(city)?;
        let conditional = matches!(kind, SpreadKind::Spread)
            && plots
                .iter()
                .take(rank)
                .skip(1)
                .flatten()
                .any(|plot| !self.player.visible.contains(plot));
        Some((city, conditional))
    }

    fn heal(&self, unit: &Unit) -> Option<bool> {
        if unit.kind != "guru" || !charged_religious_unit(unit) {
            return None;
        }
        let mut conditional = false;
        for (_, target) in self.contacts(&self.adjacent_and_center(unit.plot)) {
            if target.hp >= 100
                || !friendly_religious(self.game, self.actor, target.owner, target.kind)
            {
                continue;
            }
            match target.own {
                Some(own) if own.religion == unit.religion => return Some(false),
                None => conditional = true,
                _ => {}
            }
        }
        conditional.then_some(true)
    }

    fn convert_barbarians(&self, unit: &Unit) -> Option<bool> {
        if unit.kind != "apostle" || !promotions::heathen_conversion_ready(unit) {
            return None;
        }
        let mut conditional = false;
        for (_, target) in self.contacts(&self.adjacent_and_center(unit.plot)) {
            if target.owner != self.actor {
                match self
                    .game
                    .players
                    .get(target.owner)
                    .map(|player| player.kind)
                {
                    Some(PlayerKind::Barbarian) => return Some(false),
                    None => conditional = true,
                    _ => {}
                }
            }
        }
        conditional.then_some(true)
    }

    fn condemn(&self, unit: &Unit, target: Contact<'_>) -> Option<bool> {
        if !promotions::condemn_target(unit, target.owner, target.kind, target.plot)
            || !self.player.visible.contains(&target.plot)
        {
            return None;
        }
        if self.game.players.get(target.owner).is_none() {
            return Some(true);
        }
        if crate::query::at_war(self.game, self.actor, target.owner) {
            return Some(false);
        }
        self.game
            .world
            .religions
            .ids()
            .any(|id| crate::congress::can_condemn_at_peace(self.game, self.actor, id))
            .then_some(true)
    }

    fn theological_combat(&self, id: UnitId, unit: &Unit, target: Contact<'_>) -> bool {
        target.owner != self.actor
            && self.player.visible.contains(&target.plot)
            && !crate::diplomacy::alliance_no_religious_pressure(
                self.game,
                self.actor,
                target.owner,
            )
            && !self
                .game
                .board
                .get(target.plot)
                .is_some_and(|tile| theological_sanctuary(self.rules, self.game, self.actor, tile))
            && theological_engagement(
                unit,
                target.owner,
                target.kind,
                target.hp,
                target.embarked,
                || {
                    crate::query::movement::borrowed_direct_terrain_price(
                        self.rules,
                        self.game,
                        self.actor,
                        id,
                        target.plot,
                    )
                },
            )
    }

    fn purchase(
        &self,
        city: CityId,
        kind: PurchaseKind,
        construction: &ConstructionView<'_, '_>,
    ) -> Option<bool> {
        let c = self.owned_city(city)?;
        purchase::live_quote(self.rules, self.game, city, c, self.player.faith, kind).ok()?;
        if self.rules.id == crate::content::STOCK_RULESET_ID {
            // The stock purchase preview leaves placement to command validation.
            return Some(false);
        }
        if kind == PurchaseKind::WarriorMonk {
            return construction.special_deployment(city, kind.key());
        }
        let occupants = self.contacts(&[c.plot]);
        purchase::center_slot_open(occupants.into_iter().map(|(_, target)| target.kind))
            .then_some(!self.player.visible.contains(&c.plot))
    }

    fn adjacent_and_center(&self, plot: PlotId) -> Vec<PlotId> {
        let mut plots = self.game.board.geometry().neighbors(plot);
        plots.push(plot);
        plots
    }

    fn contact(&self, id: UnitId) -> Option<Contact<'a>> {
        if let Some(knowledge) = self.knowledge {
            let unit = knowledge.units.current(id)?;
            return self
                .player
                .visible
                .contains(&unit.plot)
                .then(|| Contact::from_sighting(unit));
        }
        let unit = self.game.units.get(id)?;
        (unit.owner != self.actor
            && visibility::unit_visible(self.rules, self.game, self.actor, id))
        .then(|| Contact::from_unit(unit, self.actor))
    }

    fn contacts(&self, plots: &[PlotId]) -> Vec<(UnitId, Contact<'a>)> {
        let mut contacts = Vec::new();
        if let Some(knowledge) = self.knowledge {
            contacts.extend(self.player.units.iter().filter_map(|&id| {
                let unit = self.game.units.get(id)?;
                (unit.owner == self.actor && plots.contains(&unit.plot))
                    .then(|| (id, Contact::from_unit(unit, self.actor)))
            }));
            for &plot in plots
                .iter()
                .filter(|plot| self.player.visible.contains(plot))
            {
                contacts.extend(
                    knowledge
                        .current_units_at(plot)
                        .map(|(id, u)| (id, Contact::from_sighting(u))),
                );
            }
        } else {
            contacts.extend(
                self.game
                    .units
                    .iter()
                    .filter(|&(id, unit)| {
                        plots.contains(&unit.plot)
                            && visibility::unit_visible(self.rules, self.game, self.actor, id)
                    })
                    .map(|(id, unit)| (id, Contact::from_unit(unit, self.actor))),
            );
        }
        contacts.sort_unstable_by_key(|(id, _)| *id);
        contacts
    }
}

fn command_family(command: Command, conditional: bool) -> crate::action_space::Family {
    use crate::action_space::{ActionFamily, Availability, Family};
    let availability = if conditional {
        let reason = match command {
            Command::Purchase { .. } => {
                "Deployment depends on unseen terrain, ownership or occupancy"
            }
            _ => "Requires undiscovered occupancy, ownership, or foreign religious identity",
        };
        Availability::Conditional {
            reason: reason.into(),
        }
    } else {
        Availability::Known
    };
    Family {
        availability,
        resolves: Vec::new(),
        choices: ActionFamily::Religion(vec![command]),
    }
}

fn founding_family(
    prophet: UnitId,
    cities: Vec<CityId>,
    additional_beliefs: Vec<String>,
    followers: Vec<String>,
    excluded: Vec<String>,
    symbols: Vec<ReligionSymbol>,
) -> crate::action_space::Family {
    use crate::action_space::{
        ActionFamily, Availability, Family, NameConstraint, ReligionFoundingOptions,
    };
    let mut suggested_name = "Religion".to_string();
    let mut suffix = 1;
    while excluded.contains(&suggested_name) {
        suffix += 1;
        suggested_name = format!("Religion {suffix}");
    }
    Family {
        availability: Availability::Known,
        resolves: Vec::new(),
        choices: ActionFamily::FoundReligion(ReligionFoundingOptions {
            prophet,
            cities,
            additional_beliefs,
            followers,
            symbols,
            name: NameConstraint {
                max_bytes: 80,
                excluded,
            },
            suggested_name,
        }),
    }
}
