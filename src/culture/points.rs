use super::Class;
use crate::model::Key;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use std::{collections::BTreeMap, ops::Index};

/// A player's Great Person point balances. Known classes use fixed slots.
/// Authored project awards can also use custom keys without a recruitment race.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GreatPersonPoints {
    classes: [Option<i32>; Class::ALL.len()],
    remainders: [u8; Class::ALL.len()],
    custom: BTreeMap<Key, i32>,
}

impl GreatPersonPoints {
    // Both a hundredth of a point and a native Q8 step fit exactly.
    pub(super) const UNITS_PER_HUNDREDTH: i64 = 64;
    pub(super) const UNITS_PER_POINT: i64 = 6400;
    // Save maps have always been emitted in lexical key order.
    const KEY_ORDER: [Class; Class::ALL.len()] = [
        Class::Admiral,
        Class::Artist,
        Class::Engineer,
        Class::General,
        Class::Merchant,
        Class::Musician,
        Class::Prophet,
        Class::Scientist,
        Class::Writer,
    ];

    /// A missing balance differs from an explicitly stored zero on the save wire.
    pub fn get_class(&self, class: Class) -> Option<&i32> {
        self.classes[class as usize].as_ref()
    }

    pub(crate) fn balance(&self, class: Class) -> i32 {
        self.get_class(class).copied().unwrap_or(0)
    }

    pub fn insert_class(&mut self, class: Class, amount: i32) -> Option<i32> {
        self.remainders[class as usize] = 0;
        self.classes[class as usize].replace(amount)
    }

    pub(super) fn exact_balance(&self, class: Class) -> i64 {
        i64::from(self.balance(class)) * Self::UNITS_PER_HUNDREDTH
            + i64::from(self.remainders[class as usize])
    }

    pub(super) fn set_exact_balance(&mut self, class: Class, units: i64) {
        let units = units.clamp(0, i64::from(i32::MAX) * Self::UNITS_PER_HUNDREDTH);
        self.classes[class as usize] = Some((units / Self::UNITS_PER_HUNDREDTH) as i32);
        self.remainders[class as usize] = (units % Self::UNITS_PER_HUNDREDTH) as u8;
    }

    pub(super) fn credit_custom(&mut self, key: &str, amount: i32) {
        debug_assert!(Class::from_key(key).is_none());
        let balance = self.custom.entry(key.into()).or_default();
        *balance = balance.saturating_add(amount);
    }

    pub fn get(&self, key: &str) -> Option<&i32> {
        match Class::from_key(key) {
            Some(class) => self.get_class(class),
            None => self.custom.get(key),
        }
    }

    pub fn insert(&mut self, key: Key, amount: i32) -> Option<i32> {
        match Class::from_key(&key) {
            Some(class) => self.insert_class(class, amount),
            None => self.custom.insert(key, amount),
        }
    }

    pub fn clear(&mut self) {
        self.classes.fill(None);
        self.remainders.fill(0);
        self.custom.clear();
    }

    pub fn values(&self) -> impl Iterator<Item = &i32> {
        self.iter().map(|(_, amount)| amount)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &i32)> {
        let mut standard = Self::KEY_ORDER
            .into_iter()
            .filter_map(|class| self.get_class(class).map(|amount| (class.key(), amount)))
            .peekable();
        let mut custom = self
            .custom
            .iter()
            .map(|(key, amount)| (key.as_str(), amount))
            .peekable();
        std::iter::from_fn(move || match (standard.peek(), custom.peek()) {
            (Some((class, _)), Some((key, _))) if key < class => custom.next(),
            (Some(_), _) => standard.next(),
            (None, _) => custom.next(),
        })
    }
}

impl Index<&str> for GreatPersonPoints {
    type Output = i32;

    fn index(&self, key: &str) -> &Self::Output {
        self.get(key).expect("no entry found for key")
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum SavedBalance {
    Hundredths(i32),
    Fractional { hundredths: i32, remainder: u8 },
}

impl Serialize for GreatPersonPoints {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut named = serializer.serialize_map(Some(
            self.classes.iter().flatten().count() + self.custom.len(),
        ))?;
        for (key, amount) in self.iter() {
            let remainder = Class::from_key(key).map_or(0, |class| self.remainders[class as usize]);
            let balance = if remainder == 0 {
                SavedBalance::Hundredths(*amount)
            } else {
                SavedBalance::Fractional {
                    hundredths: *amount,
                    remainder,
                }
            };
            named.serialize_entry(key, &balance)?;
        }
        named.end()
    }
}

impl<'de> Deserialize<'de> for GreatPersonPoints {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut points = Self::default();
        for (key, balance) in BTreeMap::<Key, SavedBalance>::deserialize(deserializer)? {
            match balance {
                SavedBalance::Hundredths(amount) => {
                    points.insert(key, amount);
                }
                SavedBalance::Fractional {
                    hundredths,
                    remainder,
                } => {
                    let class = Class::from_key(&key).ok_or_else(|| {
                        serde::de::Error::custom(
                            "fractional Great Person points require a standard class",
                        )
                    })?;
                    if !(0..i32::MAX).contains(&hundredths)
                        || i64::from(remainder) >= Self::UNITS_PER_HUNDREDTH
                    {
                        return Err(serde::de::Error::custom(
                            "fractional Great Person point balance out of range",
                        ));
                    }
                    points.set_exact_balance(
                        class,
                        i64::from(hundredths) * Self::UNITS_PER_HUNDREDTH + i64::from(remainder),
                    );
                }
            }
        }
        Ok(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn great_person_points_save_wire_preserves_names_order_and_present_zero() {
        let mut points = GreatPersonPoints::default();
        assert_eq!(serde_json::to_string(&points).unwrap(), "{}");
        for (index, class) in Class::ALL.into_iter().enumerate() {
            assert_eq!(points.insert_class(class, index as i32), None);
            assert_eq!(points.get(class.key()), Some(&(index as i32)));
        }
        assert_eq!(points.insert("custom_points".into(), -1), None);
        assert_eq!(points.insert("great_scientist".into(), 0), None);
        let wire = r#"{"admiral":1,"artist":7,"custom_points":-1,"engineer":2,"general":0,"great_scientist":0,"merchant":3,"musician":8,"prophet":4,"scientist":5,"writer":6}"#;
        assert_eq!(serde_json::to_string(&points).unwrap(), wire);
        let mut restored: GreatPersonPoints = serde_json::from_str(wire).unwrap();
        assert_eq!(restored, points);

        restored.clear();
        assert_eq!(restored.get_class(Class::General), None);
        assert_eq!(restored.get("great_scientist"), None);
        assert_eq!(serde_json::to_string(&restored).unwrap(), "{}");

        let signed_wire = r#"{"general":-2,"great_scientist":8}"#;
        let signed: GreatPersonPoints = serde_json::from_str(signed_wire).unwrap();
        assert_eq!(signed.get_class(Class::General), Some(&-2));
        assert_eq!(signed.get_class(Class::Scientist), None);
        assert_eq!(signed["great_scientist"], 8);
        assert_eq!(serde_json::to_string(&signed).unwrap(), signed_wire);
    }
}
