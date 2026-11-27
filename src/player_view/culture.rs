use super::PlayerView;
use crate::{
    action_space::{ActionFamily, Availability, Family},
    culture::{
        self, ArtifactChoice, ArtifactProvenance, Command, DecisionChoice, DecisionScope,
        Decisions, PersonKey, PersonLocation, Site,
    },
    engine::{Command as EngineCommand, Obligation},
    ids::{CityId, PlayerId, PlotId, UnitId},
    rock_bands,
    systems::SystemCommand,
};

/// Current public information about a standalone foreign Great Person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleGreatPerson<'g> {
    pub id: u32,
    pub owner: PlayerId,
    pub definition: &'g PersonKey,
    pub hp: i32,
}

impl<'g> PlayerView<'g> {
    /// Standalone foreign Great People on a currently visible plot, in person ID order.
    /// Great Prophets represented by units appear in [`Self::entity_knowledge`].
    pub fn visible_foreign_great_people_at(
        &self,
        plot: PlotId,
    ) -> impl Iterator<Item = VisibleGreatPerson<'g>> + use<'g> {
        let (game, actor) = (self.game, self.actor);
        let people = if self.is_visible(plot) {
            game.systems.culture.people.as_slice()
        } else {
            &[]
        };
        people
            .iter()
            .enumerate()
            .filter_map(move |(index, person)| {
                let (at, _) = person.on_map()?;
                if at != plot || person.owner == actor || person.charges == 0 {
                    return None;
                }
                let id = index as u32;
                Some(VisibleGreatPerson {
                    id,
                    owner: person.owner,
                    definition: &person.definition,
                    hp: culture::standalone_person_hp(game, id),
                })
            })
    }
}

impl PlayerView<'_> {
    pub(crate) fn reserved_great_person_options(&self, class: culture::Class) -> Option<Family> {
        let need = Obligation::GreatPerson(class);
        if !self.obligations().contains(&need) {
            return None;
        }
        let commands: Vec<_> = self
            .culture_options(DecisionScope::Recruitment(class))
            .into_iter()
            .filter(|choice| {
                need.resolves(&EngineCommand::System(SystemCommand::Culture(
                    choice.command.clone(),
                )))
            })
            .map(|choice| choice.command)
            .collect();
        (!commands.is_empty()).then_some(Family {
            choices: ActionFamily::Culture(commands),
            availability: Availability::Known,
            resolves: vec![need],
        })
    }

    /// Great Person classes and owned entities that may have Culture decisions.
    /// Use [`Self::culture_options`] to generate choices for one scope, which
    /// may return an empty list.
    pub fn culture_scopes(&self) -> Vec<DecisionScope> {
        self.culture_decisions()
            .map_or_else(Vec::new, |decisions| decisions.scopes())
    }

    /// Culture decisions for one recruitment class or owned entity.
    /// Discover scopes with [`Self::culture_scopes`].
    pub fn culture_options(&self, scope: DecisionScope) -> Vec<DecisionChoice> {
        self.culture_decisions()
            .map_or_else(Vec::new, |decisions| decisions.options(scope))
    }

    /// Whether the actor can attempt this Culture command using their disclosures.
    pub fn culture_availability(&self, command: &Command) -> Option<Availability> {
        self.culture_decisions()?.availability(command)
    }

    /// Great People belonging to the actor, in person ID order.
    pub fn culture_person_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.culture_decisions()
            .into_iter()
            .flat_map(|decisions| decisions.person_ids())
    }

    /// Current hit points of an owned Great Person on the map.
    pub fn culture_person_hp(&self, person: u32) -> Option<i32> {
        let entry = self.game.systems.culture.people.get(person as usize)?;
        if entry.owner != self.actor {
            return None;
        }
        match entry.location {
            PersonLocation::OnMap { .. } => Some(culture::standalone_person_hp(self.game, person)),
            PersonLocation::Unit(id) => self
                .owned_unit(id)
                .filter(|unit| self.game.board.get(unit.plot).is_some())
                .map(|unit| unit.hp),
            PersonLocation::Unplaced | PersonLocation::Retired => None,
        }
    }

    /// Active Great Works belonging to the actor, in work ID order.
    pub fn culture_work_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.culture_decisions()
            .into_iter()
            .flat_map(|decisions| decisions.work_ids())
    }

    /// Historical provenance of an active artifact belonging to the actor.
    pub fn artifact_provenance(&self, work: u32) -> Option<ArtifactProvenance> {
        culture::owned_work(self.game, self.actor, work)?;
        self.game
            .systems
            .culture
            .artifact_provenance
            .get(&work)
            .copied()
    }

    /// One visible archaeological site revealed by the actor's civics.
    pub fn archaeology_site(&self, plot: PlotId) -> Option<&Site> {
        culture::visible_site(self.game, self.player, plot)
    }

    /// The actor's next Artifact choice, in the Archaeologists' owner-local slot order.
    pub fn pending_artifact_choice(&self) -> Option<ArtifactChoice> {
        culture::pending_artifact_choice(self.game, self.actor)
    }

    /// Selectable origins for the actor's next Artifact choice.
    pub fn artifact_origin_options(&self) -> Option<Family> {
        let need = Obligation::ArtifactOrigin;
        if !self.obligations().contains(&need) {
            return None;
        }
        let choice = self.pending_artifact_choice()?;
        let commands: Vec<_> = self
            .culture_options(DecisionScope::Unit(choice.unit))
            .into_iter()
            .filter_map(|candidate| {
                matches!(candidate.command, Command::ChooseArtifactOrigin { .. })
                    .then_some(candidate.command)
            })
            .collect();
        (!commands.is_empty()).then_some(Family {
            choices: ActionFamily::Culture(commands),
            availability: Availability::Known,
            resolves: vec![need],
        })
    }

    /// The actor's recurring Tourism, in hundredths, before rival modifiers.
    pub fn tourism_per_turn(&self) -> i32 {
        culture::tourism_with_rules(self.rules, self.game, self.actor)
    }

    /// Rock Bands known to belong to the actor, in unit ID order.
    pub fn rock_band_ids(&self) -> impl Iterator<Item = UnitId> + '_ {
        self.rock_band_decisions()
            .into_iter()
            .flat_map(|decisions| decisions.ids())
    }

    /// The state of one owned Rock Band, including applied promotions, level,
    /// Album Sales and previously performed plots.
    pub fn owned_rock_band(&self, unit: UnitId) -> Option<&rock_bands::Band> {
        rock_bands::owned_band(self.game, self.actor, unit).map(|(band, _)| band)
    }

    /// Pending promotions for one owned Rock Band, including while orders are blocked.
    /// See [`Self::rock_band_options`] for currently selectable orders.
    pub fn pending_rock_band_promotion_choices(
        &self,
        unit: UnitId,
    ) -> impl Iterator<Item = rock_bands::Promotion> + '_ {
        self.owned_rock_band(unit)
            .into_iter()
            .flat_map(|band| rock_bands::promotion_choices(self.rules, self.game, band))
    }

    /// Owned cities and Rock Bands that may have Rock Band decisions.
    /// Use [`Self::rock_band_scope_options`] to generate choices for one scope,
    /// which may return an empty list.
    pub fn rock_band_scopes(&self) -> Vec<rock_bands::DecisionScope> {
        self.rock_band_decisions()
            .map_or_else(Vec::new, |decisions| decisions.scopes())
    }

    /// Purchase, naming, promotion and performance choices for one scope from
    /// [`Self::rock_band_scopes`].
    pub fn rock_band_scope_options(&self, scope: rock_bands::DecisionScope) -> Vec<Family> {
        match scope {
            rock_bands::DecisionScope::Purchase(city) => {
                self.rock_band_purchase_options(city).into_iter().collect()
            }
            rock_bands::DecisionScope::Band(unit) => self.rock_band_options(unit),
        }
    }

    /// Naming, promotions and concert options for one owned Rock Band.
    pub fn rock_band_options(&self, band: UnitId) -> Vec<Family> {
        self.rock_band_decisions()
            .map_or_else(Vec::new, |decisions| decisions.options(band))
    }

    /// The naming constraint for a selectable Rock Band purchase in one owned city.
    pub fn rock_band_purchase_options(&self, city: CityId) -> Option<Family> {
        self.rock_band_decisions()?.purchase_options(city)
    }

    /// Whether the actor can attempt this Rock Band command using their disclosures.
    pub fn rock_band_availability(&self, command: &rock_bands::Command) -> Option<Availability> {
        self.rock_band_decisions()?.availability(command)
    }

    fn rock_band_decisions(&self) -> Option<rock_bands::Decisions<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        rock_bands::Decisions::new(
            self.rules,
            self.game,
            self.actor,
            self.has_published_sightings(),
        )
    }

    pub(super) fn culture_decisions(&self) -> Option<Decisions<'_>> {
        if !self.can_offer_unit_orders() {
            return None;
        }
        Decisions::new(
            self.rules,
            self.game,
            self.actor,
            self.has_published_sightings(),
        )
    }
}
