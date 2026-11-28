//! Stock plot improvement identities.
use super::stock_kinds::stock_kind;
#[cfg(test)]
use crate::model::UnitKind;

stock_kind!(
    /// A stock plot improvement.
    ImprovementKind, "improvement" {
        Airstrip = "airstrip",
        Alcazar = "alcazar",
        Batey = "batey",
        CahokiaMounds = "cahokia_mounds",
        Camp = "camp",
        Chateau = "chateau",
        Chemamull = "chemamull",
        CityPark = "city_park",
        ColossalHead = "colossal_head",
        Corporation = "corporation",
        Farm = "farm",
        Feitoria = "feitoria",
        Fishery = "fishery",
        FishingBoats = "fishing_boats",
        Fort = "fort",
        GeothermalPlant = "geothermal_plant",
        GolfCourse = "golf_course",
        GreatWall = "great_wall",
        Hacienda = "hacienda",
        IceHockeyRink = "ice_hockey_rink",
        Industry = "industry",
        Kampung = "kampung",
        Kurgan = "kurgan",
        LumberMill = "lumber_mill",
        Mahavihara = "mahavihara",
        Mekewap = "mekewap",
        Mine = "mine",
        MissileSilo = "missile_silo",
        Mission = "mission",
        Moai = "moai",
        Monastery = "monastery",
        MountainTunnel = "mountain_tunnel",
        NazcaLine = "nazca_line",
        NubianPyramid = "nubian_pyramid",
        OffshoreOilRig = "offshore_oil_rig",
        OffshoreWindFarm = "offshore_wind_farm",
        OilWell = "oil_well",
        OpenAirMuseum = "open_air_museum",
        OutbackStation = "outback_station",
        Pa = "pa",
        Pairidaeza = "pairidaeza",
        Pasture = "pasture",
        Plantation = "plantation",
        Polder = "polder",
        QhapaqNan = "qhapaq_nan",
        Quarry = "quarry",
        RockHewnChurch = "rock_hewn_church",
        RomanFort = "roman_fort",
        SeasideResort = "seaside_resort",
        Seastead = "seastead",
        SkiResort = "ski_resort",
        SolarFarm = "solar_farm",
        Sphinx = "sphinx",
        Stepwell = "stepwell",
        TerraceFarm = "terrace_farm",
        TradingDome = "trading_dome",
        WindFarm = "wind_farm",
        Ziggurat = "ziggurat",
    }
);

pub(crate) type CompiledImprovements =
    super::stock_kinds::KindMap<ImprovementKind, super::ImprovementDef>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ResourceKind;
    use crate::rules::{ImprovementDef, Ruleset};
    use crate::{
        MovementPoints,
        engine::{Command, Simulator, transfer_city},
        ids::{CityId, PlayerId, PlotId, UnitId},
        model::{
            Game, Improvement, PlayerKind, Plot, Terrain, Unit, VictoryConditions, VictoryKind,
        },
        setup::{GameConfig, new_game},
        visibility::refresh_visibility,
        yields::Yields,
    };
    use std::sync::Arc;

    const CUSTOMIZED: ImprovementKind = ImprovementKind::Pasture;

    #[test]
    fn ruleset_preserves_stock_key_order_and_rejects_unknown_keys() {
        let rules = Ruleset::stock();
        assert!(
            rules
                .improvements
                .keys()
                .eq(ImprovementKind::ALL.iter().copied())
        );
        assert_eq!(serde_json::to_string(&CUSTOMIZED).unwrap(), r#""pasture""#);
        let imported: ImprovementKind = serde_json::from_str(r#""pasture""#).unwrap();
        assert_eq!(imported, CUSTOMIZED);
        assert!(serde_json::from_str::<ImprovementKind>(r#""unknown_improvement""#).is_err());
    }

    #[test]
    fn ruleset_imports_legacy_unique_and_resource_improvement_keys() {
        let rules = Ruleset::stock();
        let json = serde_json::to_string(&rules).unwrap();
        let restored: Ruleset = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), json);
        assert_eq!(
            restored.unique_content.improvements[ImprovementKind::Mission].civilization,
            Some(crate::model::CivilizationKind::Spain),
        );
        assert_eq!(
            restored.resources[ResourceKind::Wheat].improvement,
            Some(ImprovementKind::Farm)
        );
        assert_eq!(
            serde_json::to_value(crate::rules::ResourceDef::default()).unwrap()["improvement"],
            ""
        );
    }

    fn fixture() -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
        let mut rules = Ruleset::stock();
        rules.improvements.insert(
            CUSTOMIZED,
            ImprovementDef {
                name: "Customized Improvement".into(),
                yields: Yields {
                    production: 700,
                    ..Yields::ZERO
                },
                ..ImprovementDef::default()
            },
        );
        rules.improvements.remove(ImprovementKind::Fort);
        let rules = Arc::new(rules);
        let game = new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                victory_conditions: VictoryConditions::from_enabled(
                    VictoryKind::ALL
                        .into_iter()
                        .filter(|&kind| kind != VictoryKind::Domination),
                ),
                ..Default::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let actor = sim.game.active_player;
        let found = sim
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| Command::FoundCity {
                settler: option.settler,
                name: option.suggested_name,
            })
            .unwrap();
        sim.execute(actor, found).unwrap();
        let city = sim.game.players.get(actor).unwrap().cities[0];
        let plot = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|&plot| {
                let tile = sim.game.board.get(plot).unwrap();
                tile.city.is_none()
                    && tile.district.is_none()
                    && crate::geography::natural_wonder_at(&sim.game, plot).is_none()
            })
            .unwrap();
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            terrain: Terrain::Grassland,
            ..Default::default()
        };
        let builder = add_builder(&mut sim.game, actor, plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        (sim, actor, city, builder, plot)
    }

    fn add_builder(game: &mut Game, actor: PlayerId, plot: PlotId) -> UnitId {
        let builder = game.units.insert(Unit {
            kind: UnitKind::Builder,
            owner: actor,
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            charges: 3,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().units.push(builder);
        builder
    }

    fn build(builder: UnitId, plot: PlotId, kind: ImprovementKind) -> Command {
        Command::ImproveTile {
            builder,
            plot,
            improvement: kind,
        }
    }

    fn installed(improvement: &Improvement, kind: ImprovementKind, pillaged: bool) {
        assert_eq!(improvement.kind, kind);
        assert_eq!(improvement.pillaged, pillaged);
    }

    fn installed_board(sim: &Simulator, plot: PlotId, kind: ImprovementKind, pillaged: bool) {
        let improvement = sim
            .game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        installed(improvement, kind, pillaged);
    }

    #[test]
    fn capture_and_rebuild_keep_the_previous_owners_fogged_improvement() {
        let (mut sim, actor, city, builder, plot) = fixture();
        sim.execute(actor, build(builder, plot, ImprovementKind::Farm))
            .unwrap();
        installed_board(&sim, plot, ImprovementKind::Farm, false);
        let captor = sim
            .game
            .players
            .iter()
            .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
            .unwrap()
            .0;
        transfer_city(&sim.rules, &mut sim.game, city, captor).unwrap();
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(captor));
        installed_board(&sim, plot, ImprovementKind::Farm, false);
        let far = (0..u32::try_from(sim.game.board.plots.len()).unwrap())
            .map(PlotId)
            .find(|&site| {
                sim.game
                    .board
                    .distance(plot, site)
                    .is_some_and(|distance| distance > 5)
            })
            .unwrap();
        for &id in &sim.game.players.get(actor).unwrap().units {
            sim.game.units.get_mut(id).unwrap().plot = far;
        }
        sim.game.active_player = captor;
        let builder = add_builder(&mut sim.game, captor, plot);
        refresh_visibility(&sim.rules, &mut sim.game);
        let remove = Command::RemoveImprovement { builder };
        let rebuild = build(builder, plot, CUSTOMIZED);
        {
            let mut session = sim.decision_session();
            assert!(
                session
                    .player_view()
                    .unwrap()
                    .worker_options(builder)
                    .contains(&remove)
            );
            session.execute(captor, remove).unwrap();
        }
        sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ONE;
        sim.execute(captor, rebuild).unwrap();
        installed_board(&sim, plot, CUSTOMIZED, false);
        sim.game.active_player = actor;
        let previous_owner = sim.player_view().unwrap();
        assert!(!previous_owner.is_visible(plot));
        let remembered = previous_owner
            .known_plot(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        installed(remembered, ImprovementKind::Farm, false);
    }
}
