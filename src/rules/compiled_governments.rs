//! Stock government identities.
use super::stock_kinds::stock_kind;

stock_kind!(
    /// A stock government.
    GovernmentKind, "government" {
        Autocracy = "autocracy",
        Chiefdom = "chiefdom",
        ClassicalRepublic = "classical_republic",
        Communism = "communism",
        CorporateLibertarianism = "corporate_libertarianism",
        Democracy = "democracy",
        DigitalDemocracy = "digital_democracy",
        Fascism = "fascism",
        MerchantRepublic = "merchant_republic",
        Monarchy = "monarchy",
        Oligarchy = "oligarchy",
        SyntheticTechnocracy = "synthetic_technocracy",
        Theocracy = "theocracy",
    }
);

/// Preserve the empty key written by older snapshots for factions without a government.
pub(crate) mod optional_government_key {
    use super::GovernmentKind;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(
        kind: &Option<GovernmentKind>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.map_or("", GovernmentKind::as_str))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<GovernmentKind>, D::Error> {
        let key = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
        if key.is_empty() {
            Ok(None)
        } else {
            key.parse().map(Some).map_err(serde::de::Error::custom)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::GovernmentKind::{self, Autocracy, Chiefdom, Oligarchy};
    use crate::{
        Command, Simulator,
        rules::{GovernmentDef, Ruleset},
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    #[test]
    fn stock_government_keys_roundtrip_in_lexical_order() {
        let rules = Ruleset::stock();
        assert!(
            rules
                .governments
                .keys()
                .eq(GovernmentKind::ALL.iter().copied())
        );
        let keys = GovernmentKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>();
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));

        let encoded = serde_json::to_string(&rules).unwrap();
        let restored: Ruleset = serde_json::from_str(&encoded).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), encoded);
        assert!(serde_json::from_str::<GovernmentKind>(r#""unknown_government""#).is_err());

        let json = r#"{"SetGovernment":{"government":"autocracy"}}"#;
        let command: Command = serde_json::from_str(json).unwrap();
        assert!(matches!(
            command,
            Command::SetGovernment {
                government: Autocracy
            }
        ));
        assert_eq!(serde_json::to_string(&command).unwrap(), json);
    }

    #[test]
    fn adoption_keeps_stock_identity_across_edited_rules_and_legacy_snapshots() {
        let mut rules = Ruleset::stock();
        rules.governments.insert(
            Oligarchy,
            GovernmentDef {
                tier: 1,
                ..Default::default()
            },
        );
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let player = game.players.get_mut(actor).unwrap();
        assert_eq!(player.government, Some(Chiefdom));
        player.free_configuration = true;

        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        sim.decision_session()
            .execute(
                actor,
                Command::SetGovernment {
                    government: Oligarchy,
                },
            )
            .unwrap();

        let player = sim.game.players.get(actor).unwrap();
        let player_json = serde_json::to_value(player).unwrap();
        assert_eq!(player_json["government"], "oligarchy");
        assert_eq!(
            player_json["government_history"],
            serde_json::json!({"chiefdom": 1, "oligarchy": 1})
        );
        assert_eq!(
            player_json["last_adopted_government_by_tier"],
            serde_json::json!({"1": "oligarchy"})
        );

        let snapshot = sim.snapshot_json().unwrap();
        let mut restored =
            Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);

        Arc::make_mut(&mut restored.rules)
            .governments
            .remove(Autocracy);
        drop(restored.decision_session());
        let player = restored.game.players.get(actor).unwrap();
        assert_eq!(player.government, Some(Oligarchy));
        assert_eq!(player.last_adopted_government_by_tier[&1], Oligarchy);
        assert_eq!(player.government_history[Oligarchy], 1);
        assert!(
            restored
                .validate(
                    actor,
                    &Command::SetGovernment {
                        government: Autocracy
                    }
                )
                .is_err()
        );
    }

    #[test]
    fn governmentless_player_uses_legacy_empty_key() {
        let player = crate::model::Player::default();
        let encoded = serde_json::to_value(player).unwrap();
        assert_eq!(encoded["government"], "");
        let restored: crate::model::Player = serde_json::from_value(encoded).unwrap();
        assert_eq!(restored.government, None);
    }
}
