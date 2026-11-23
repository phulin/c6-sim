use super::{ActionSpace, PlayerView};
use crate::{
    action_space::{ActionFamily, Availability},
    engine::Command,
    systems::SystemCommand,
};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let mut cities: Vec<_> = view.owned_cities().map(|(id, _)| id).collect();
    cities.sort_unstable();
    let commands: Vec<_> = cities
        .into_iter()
        .flat_map(|city| view.city_economy_options(city))
        .filter_map(|command| match command {
            Command::System(SystemCommand::CityEconomy(command)) => Some(command),
            _ => None,
        })
        .collect();
    if !commands.is_empty() {
        out.push(
            ActionFamily::CityEconomy(commands),
            Availability::Known,
            vec![],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        city_economy::Command as CityOrder,
        model::{City, District},
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn complete_city_economy_keeps_exact_specialists() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let plot = game
            .units
            .get(game.players.get(actor).unwrap().units[0])
            .unwrap()
            .plot;
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: actor,
                plot,
                population: 3,
                territory: [plot].into(),
                ..Default::default()
            },
        );
        let district = game.districts.insert(District {
            city,
            plot,
            kind: "campus".into(),
            buildings: ["library".into()].into(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);

        let view = PlayerView::new(&rules, &game).unwrap();
        let mut space = ActionSpace {
            obligations: view.obligations().to_vec(),
            ..ActionSpace::default()
        };
        add(&view, &mut space);
        let specialists = |count| {
            Command::System(SystemCommand::CityEconomy(CityOrder::AssignSpecialists {
                city,
                district,
                count,
            }))
        };
        for (count, available) in [(0, true), (1, true), (2, false)] {
            let command = specialists(count);
            assert_eq!(space.contains(&command), available);
            assert_eq!(view.allows(&command).unwrap(), available);
        }
        let typed: Vec<_> = view
            .city_economy_options(city)
            .into_iter()
            .filter(|order| matches!(order, Command::System(SystemCommand::CityEconomy(_))))
            .collect();
        assert_eq!(
            space
                .representative_commands()
                .into_iter()
                .filter(|order| matches!(order, Command::System(SystemCommand::CityEconomy(_))))
                .collect::<Vec<_>>(),
            typed
        );
    }
}
