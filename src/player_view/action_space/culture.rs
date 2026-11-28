use super::{ActionSpace, PlayerView};
#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    action_space::{ActionFamily, Availability},
    culture::{Command, DecisionScope},
    engine::Obligation,
    rock_bands,
};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    if let Some(decisions) = view.culture_decisions() {
        out.families.extend(view.artifact_origin_options());
        let mut known = Vec::new();
        let mut conditional = Vec::new();
        let mut conditional_availability = None;
        for scope in decisions.scopes() {
            if let DecisionScope::Recruitment(class) = scope
                && view.obligations().contains(&Obligation::GreatPerson(class))
            {
                out.families
                    .extend(view.reserved_great_person_options(class));
                continue;
            }
            for choice in decisions.options(scope) {
                if matches!(choice.command, Command::ChooseArtifactOrigin { .. }) {
                    continue;
                } else if choice.availability == Availability::Known {
                    known.push(choice.command);
                } else {
                    conditional.push(choice.command);
                    conditional_availability = Some(choice.availability);
                }
            }
        }
        if !known.is_empty() {
            known.sort_by_key(culture_stage);
            out.push(ActionFamily::Culture(known), Availability::Known, vec![]);
        }
        if let Some(availability) = conditional_availability {
            conditional.sort_by_key(culture_stage);
            out.push(ActionFamily::Culture(conditional), availability, vec![]);
        }
    }

    let mut promotions = Vec::new();
    let mut concerts = Vec::new();
    for scope in view.rock_band_scopes() {
        for family in view.rock_band_scope_options(scope) {
            if let ActionFamily::RockBand(commands) = family.choices {
                if family.availability == Availability::Known {
                    promotions.extend(commands);
                } else {
                    concerts.extend(commands);
                }
            } else {
                out.families.push(family);
            }
        }
    }
    if !promotions.is_empty() {
        out.push(
            ActionFamily::RockBand(promotions),
            Availability::Known,
            vec![],
        );
    }
    if !concerts.is_empty() {
        out.push(
            ActionFamily::RockBand(concerts),
            rock_bands::concert_availability(),
            vec![],
        );
    }
}

// Keep purchases and product placements grouped across cities while preserving
// each scope's order within its stage.
fn culture_stage(command: &Command) -> u8 {
    match command {
        Command::Pass { .. } | Command::Recruit { .. } => 0,
        Command::PurchaseNaturalist { .. } => 1,
        Command::PlaceProduct { .. } => 2,
        Command::MovePerson { .. }
        | Command::SkipPerson { .. }
        | Command::SleepPerson { .. }
        | Command::WakePerson { .. }
        | Command::DisbandPerson { .. }
        | Command::TransferPerson { .. }
        | Command::Activate { .. }
        | Command::CreateCorporation { .. } => 3,
        Command::MoveWork { .. } | Command::SwapWorks { .. } => 4,
        Command::Excavate { .. }
        | Command::Dig { .. }
        | Command::ChooseArtifactOrigin { .. }
        | Command::FoundPark { .. }
        | Command::BuildIndustry { .. } => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command as EngineCommand, MovementPoints,
        culture::Class,
        ids::PlayerId,
        model::Unit,
        rock_bands::{Band, Command as BandCommand, Promotion},
        rules::Ruleset,
        setup::{GameConfig, new_game},
        systems::SystemCommand,
    };

    #[test]
    fn complete_culture_keeps_name_domains_and_rock_band_staging() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let foreign = PlayerId(1);
        crate::culture::earn_person_points(&rules, &mut game, actor, Class::Writer, 100_000);
        let player = game.players.get_mut(actor).unwrap();
        player.met.insert(foreign);
        let plot = game.units.get(player.units[0]).unwrap().plot;
        let known = player.known_plots.get_mut(&plot).unwrap();
        known.owner = Some(foreign);
        known.wonder = Some(crate::model::WonderKind::Pyramids);
        let mut make_band = |offered| {
            let unit = crate::lifecycle::insert_unit(
                &mut game,
                Unit {
                    owner: actor,
                    kind: UnitKind::RockBand,
                    plot,
                    hp: 100,
                    movement: MovementPoints::ONE,
                    ..Default::default()
                },
            );
            game.systems.culture.rock_bands.bands.insert(
                unit,
                Band {
                    owner: actor,
                    name: "The Comets".into(),
                    level: 1,
                    album_sales: 0,
                    promotions: Default::default(),
                    offered,
                    performed: Default::default(),
                },
            );
            unit
        };
        let concert = make_band(Vec::new());
        let promotion = make_band(vec![Promotion::GlamRock]);
        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..ActionSpace::default()
        };
        add(&view, &mut space);
        let families: Vec<_> = space
            .families
            .iter()
            .filter(|family| {
                matches!(
                    family.choices,
                    ActionFamily::Culture(_)
                        | ActionFamily::RockBandName(_)
                        | ActionFamily::RockBand(_)
                )
            })
            .collect();
        assert!(matches!(
            families.as_slice(),
            [culture, first_name, second_name, promote, perform]
            if matches!(&culture.choices, ActionFamily::Culture(commands)
                if commands.contains(&Command::Pass { class: Class::Writer }))
                && matches!(&first_name.choices, ActionFamily::RockBandName(options)
                    if options.unit == concert)
                && matches!(&second_name.choices, ActionFamily::RockBandName(options)
                    if options.unit == promotion)
                && matches!(&promote.choices, ActionFamily::RockBand(commands)
                    if *commands == [BandCommand::Promote { unit: promotion, promotion: Promotion::GlamRock }])
                && matches!(&perform.choices, ActionFamily::RockBand(commands)
                    if *commands == [BandCommand::Concert { unit: concert }, BandCommand::Concert { unit: promotion }])
                && perform.availability == rock_bands::concert_availability()
        ));
        for (name, allowed) in [
            ("é".repeat(80), true),
            ("é".repeat(81), false),
            ("a\nb".into(), false),
        ] {
            let cmd = EngineCommand::System(SystemCommand::RockBand(BandCommand::Name {
                unit: concert,
                name,
            }));
            assert_eq!(space.contains(&cmd), allowed);
            assert_eq!(view.allows(&cmd).unwrap(), allowed);
        }
    }
}
