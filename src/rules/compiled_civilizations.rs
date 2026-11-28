//! Stock civilization and leader identities.
use super::stock_kinds::{KindMap, stock_kind};
use crate::civilization::{CivilizationDef, LeaderDef};

stock_kind!(
    /// A stock civilization.
    CivilizationKind, "civilization" {
        America = "america",
        Arabia = "arabia",
        Australia = "australia",
        Aztec = "aztec",
        Babylon = "babylon",
        Brazil = "brazil",
        Byzantium = "byzantium",
        Canada = "canada",
        China = "china",
        Cree = "cree",
        Egypt = "egypt",
        England = "england",
        Ethiopia = "ethiopia",
        France = "france",
        Gaul = "gaul",
        Georgia = "georgia",
        Germany = "germany",
        GranColombia = "gran_colombia",
        Greece = "greece",
        Hungary = "hungary",
        Inca = "inca",
        India = "india",
        Indonesia = "indonesia",
        Japan = "japan",
        Khmer = "khmer",
        Kongo = "kongo",
        Korea = "korea",
        Macedon = "macedon",
        Mali = "mali",
        Maori = "maori",
        Mapuche = "mapuche",
        Maya = "maya",
        Mongolia = "mongolia",
        Netherlands = "netherlands",
        Norway = "norway",
        Nubia = "nubia",
        Ottoman = "ottoman",
        Persia = "persia",
        Phoenicia = "phoenicia",
        Poland = "poland",
        Portugal = "portugal",
        Rome = "rome",
        Russia = "russia",
        Scotland = "scotland",
        Scythia = "scythia",
        Spain = "spain",
        Sumeria = "sumeria",
        Sweden = "sweden",
        Vietnam = "vietnam",
        Zulu = "zulu",
    }
);

stock_kind!(
    /// A stock leader.
    LeaderKind, "leader" {
        AbrahamLincoln = "abraham_lincoln",
        Alexander = "alexander",
        Amanitore = "amanitore",
        Ambiorix = "ambiorix",
        BaTrieu = "ba_trieu",
        BasilIi = "basil_ii",
        CatherineDeMedici = "catherine_de_medici",
        Chandragupta = "chandragupta",
        Cleopatra = "cleopatra",
        Cyrus = "cyrus",
        Dido = "dido",
        Eleanor = "eleanor",
        ElizabethI = "elizabeth_i",
        FrederickBarbarossa = "frederick_barbarossa",
        Gandhi = "gandhi",
        GenghisKhan = "genghis_khan",
        Gilgamesh = "gilgamesh",
        Gitarja = "gitarja",
        Gorgo = "gorgo",
        Hammurabi = "hammurabi",
        HaraldHardrada = "harald_hardrada",
        HojoTokimune = "hojo_tokimune",
        Jadwiga = "jadwiga",
        JayavarmanVii = "jayavarman_vii",
        JoaoIii = "joao_iii",
        JohnCurtin = "john_curtin",
        JuliusCaesar = "julius_caesar",
        Kristina = "kristina",
        KublaiKhan = "kublai_khan",
        Kupe = "kupe",
        LadySixSky = "lady_six_sky",
        Lautaro = "lautaro",
        LudwigIi = "ludwig_ii",
        MagnificentCatherine = "magnificent_catherine",
        MansaMusa = "mansa_musa",
        MatthiasCorvinus = "matthias_corvinus",
        MenelikIi = "menelik_ii",
        Montezuma = "montezuma",
        MvembaANzinga = "mvemba_a_nzinga",
        NaderShah = "nader_shah",
        NzingaMbande = "nzinga_mbande",
        Pachacuti = "pachacuti",
        PedroIi = "pedro_ii",
        Pericles = "pericles",
        Peter = "peter",
        PhilipIi = "philip_ii",
        Poundmaker = "poundmaker",
        PtolemaicCleopatra = "ptolemaic_cleopatra",
        QinShiHuang = "qin_shi_huang",
        QinUnifier = "qin_unifier",
        RamsesIi = "ramses_ii",
        RobertTheBruce = "robert_the_bruce",
        RoughRiderTeddy = "rough_rider_teddy",
        Saladin = "saladin",
        Sejong = "sejong",
        Seondeok = "seondeok",
        Shaka = "shaka",
        SimonBolivar = "simon_bolivar",
        Suleiman = "suleiman",
        SuleimanMuhtesem = "suleiman_muhtesem",
        SultanSaladin = "sultan_saladin",
        SundiataKeita = "sundiata_keita",
        Tamar = "tamar",
        TeddyRoosevelt = "teddy_roosevelt",
        Theodora = "theodora",
        Tokugawa = "tokugawa",
        Tomyris = "tomyris",
        Trajan = "trajan",
        VarangianHarald = "varangian_harald",
        Victoria = "victoria",
        VictoriaSteam = "victoria_steam",
        WilfridLaurier = "wilfrid_laurier",
        Wilhelmina = "wilhelmina",
        WuZetian = "wu_zetian",
        Yongle = "yongle",
    }
);

/// Civilization definitions indexed by stock identity.
pub type CivilizationCatalog = KindMap<CivilizationKind, CivilizationDef>;

/// Leader definitions indexed by stock identity.
pub type LeaderCatalog = KindMap<LeaderKind, LeaderDef>;

pub(crate) mod optional_leader_key {
    use super::LeaderKind;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(
        kind: &Option<LeaderKind>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.map_or("", LeaderKind::as_str))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<LeaderKind>, D::Error> {
        let key = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        if key.is_empty() {
            Ok(None)
        } else {
            key.parse().map(Some).map_err(serde::de::Error::custom)
        }
    }
}

pub(crate) mod optional_player_civilization_key {
    use super::CivilizationKind;
    use crate::{diplomacy::CityStateIdentity, model::PlayerCivilization};
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(
        identity: &Option<PlayerCivilization>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(identity.as_ref().map_or("", PlayerCivilization::key))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PlayerCivilization>, D::Error> {
        let key = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        Ok(match key.as_ref() {
            "" => None,
            "barbarian" => Some(PlayerCivilization::Barbarian),
            "city_state" => Some(PlayerCivilization::RandomCityState),
            key => Some(
                CivilizationKind::from_key(key)
                    .map(PlayerCivilization::Major)
                    .or_else(|| CityStateIdentity::from_key(key).map(PlayerCivilization::CityState))
                    .ok_or_else(|| {
                        serde::de::Error::custom(format_args!(
                            "unknown player civilization key {key:?}"
                        ))
                    })?,
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CivilizationKind, LeaderKind};
    use crate::{
        Simulator,
        civilization::{self, Ability},
        diplomacy::CityStateIdentity,
        model::{Player, PlayerCivilization, PlayerKind},
        rules::{Ruleset, stock_kinds::StockKind},
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn stock_catalog_keys_roundtrip_in_lexical_order() {
        fn check_keys<K: StockKind>(keys: impl Iterator<Item = K>) {
            assert!(keys.eq(K::ALL.iter().copied()));
            assert!(
                K::ALL
                    .windows(2)
                    .all(|pair| pair[0].as_str() < pair[1].as_str())
            );
            for &kind in K::ALL {
                assert_eq!(K::from_key(kind.as_str()), Some(kind));
            }
        }
        let rules = Ruleset::stock();
        check_keys(rules.civilizations.keys());
        check_keys(rules.leaders.keys());
        let wire = serde_json::to_string(&rules).unwrap();
        let restored: Ruleset = serde_json::from_str(&wire).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), wire);
        assert!(serde_json::from_str::<CivilizationKind>(r#""custom_civilization""#).is_err());
        assert!(serde_json::from_str::<LeaderKind>(r#""custom_leader""#).is_err());
    }

    #[test]
    fn snapshot_keeps_existing_major_and_npc_seat_keys() {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                city_states: 1,
                city_state_pool: Some(vec!["geneva".into()]),
                barbarians: true,
                ..Default::default()
            },
        )
        .unwrap();
        for (_, player) in game.players.iter() {
            let wire = serde_json::to_value(player).unwrap();
            match player.kind {
                PlayerKind::Major => {
                    assert!(player.major_civilization().is_some());
                    assert!(player.leader.is_some());
                }
                PlayerKind::CityState => {
                    assert_eq!(wire["civilization"], "geneva");
                    assert_eq!(
                        player.civilization,
                        Some(PlayerCivilization::CityState(CityStateIdentity::Geneva))
                    );
                    assert_eq!(wire["leader"], "");
                }
                PlayerKind::Barbarian => {
                    assert_eq!(wire["civilization"], "barbarian");
                    assert_eq!(wire["leader"], "");
                }
                PlayerKind::FreeCities => {
                    assert_eq!(wire["civilization"], "");
                    assert_eq!(wire["leader"], "");
                }
            }
        }
        let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        let wire = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(rules, &wire).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), wire);

        let mut wire = serde_json::to_value(Player::default()).unwrap();
        assert_eq!(wire["civilization"], "");
        assert_eq!(wire["leader"], "");
        wire["kind"] = serde_json::json!("CityState");
        for (key, identity) in [
            ("city_state", PlayerCivilization::RandomCityState),
            (
                "akkad",
                PlayerCivilization::CityState(CityStateIdentity::Akkad),
            ),
        ] {
            wire["civilization"] = serde_json::json!(key);
            let player: Player = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(player.civilization, Some(identity));
            assert_eq!(serde_json::to_value(player).unwrap(), wire);
        }
        wire["civilization"] = serde_json::json!("custom_city_state");
        assert!(serde_json::from_value::<Player>(wire).is_err());
    }

    #[test]
    fn player_identity_remains_stable_when_installed_definitions_change() {
        let mut rules = Ruleset::stock();
        let game = new_game(&rules, GameConfig::default()).unwrap();
        let player = game.players.get(game.active_player).unwrap();
        let civilization = player.major_civilization().unwrap();
        let leader = player.leader.unwrap();
        let wire = serde_json::to_string(player).unwrap();
        let mut edited = rules.civilizations.remove(civilization).unwrap();
        rules.leaders.remove(leader);
        assert_eq!(civilization::abilities(&rules, player).count(), 0);

        edited.abilities = vec![Ability::FoundingExtraTiles(2)];
        rules.civilizations.insert(civilization, edited);
        let detached: Player = serde_json::from_str(&wire).unwrap();
        assert_eq!(civilization::founding_extra_tiles(&rules, player), 2);
        assert_eq!(civilization::founding_extra_tiles(&rules, &detached), 2);
        assert_eq!(serde_json::to_string(&detached).unwrap(), wire);
    }
}
