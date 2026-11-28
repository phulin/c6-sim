use super::{Class, class_key::SavedClass};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use std::{collections::BTreeMap, ops::Index};

/// A player's Great Person point balances by class.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GreatPersonPoints {
    classes: [Option<i32>; Class::ALL.len()],
    remainders: [u8; Class::ALL.len()],
}

impl GreatPersonPoints {
    // Both a hundredth of a point and a native Q8 step fit exactly.
    pub(super) const UNITS_PER_HUNDREDTH: i64 = 64;
    pub(super) const UNITS_PER_POINT: i64 = 6400;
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

    pub fn clear(&mut self) {
        self.classes.fill(None);
        self.remainders.fill(0);
    }

    pub fn values(&self) -> impl Iterator<Item = &i32> {
        self.classes.iter().flatten()
    }
}

impl Index<Class> for GreatPersonPoints {
    type Output = i32;

    fn index(&self, class: Class) -> &Self::Output {
        self.get_class(class).expect("no entry found for class")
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
        let mut named = serializer.serialize_map(Some(self.values().count()))?;
        for (class, amount) in Class::KEY_ORDER
            .into_iter()
            .filter_map(|class| self.get_class(class).map(|amount| (class, amount)))
        {
            let remainder = self.remainders[class as usize];
            let balance = if remainder == 0 {
                SavedBalance::Hundredths(*amount)
            } else {
                SavedBalance::Fractional {
                    hundredths: *amount,
                    remainder,
                }
            };
            named.serialize_entry(class.key(), &balance)?;
        }
        named.end()
    }
}

impl<'de> Deserialize<'de> for GreatPersonPoints {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut points = Self::default();
        for (SavedClass(class), balance) in
            BTreeMap::<SavedClass, SavedBalance>::deserialize(deserializer)?
        {
            match balance {
                SavedBalance::Hundredths(amount) => {
                    points.insert_class(class, amount);
                }
                SavedBalance::Fractional {
                    hundredths,
                    remainder,
                } => {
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
            assert_eq!(points.get_class(class), Some(&(index as i32)));
        }
        let wire = r#"{"admiral":1,"artist":7,"engineer":2,"general":0,"merchant":3,"musician":8,"prophet":4,"scientist":5,"writer":6}"#;
        assert_eq!(serde_json::to_string(&points).unwrap(), wire);
        let mut restored: GreatPersonPoints = serde_json::from_str(wire).unwrap();
        assert_eq!(restored, points);

        restored.clear();
        assert_eq!(restored.get_class(Class::General), None);
        assert_eq!(serde_json::to_string(&restored).unwrap(), "{}");

        let signed_wire = r#"{"general":-2,"scientist":8}"#;
        let signed: GreatPersonPoints = serde_json::from_str(signed_wire).unwrap();
        assert_eq!(signed.get_class(Class::General), Some(&-2));
        assert_eq!(signed[Class::Scientist], 8);
        assert_eq!(serde_json::to_string(&signed).unwrap(), signed_wire);

        assert!(serde_json::from_str::<GreatPersonPoints>(r#"{"custom_points":1}"#).is_err());
    }
}
