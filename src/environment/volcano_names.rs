//! Ordered civilization reservations for the stock volcano name ordinals.

use crate::model::CivilizationKind;

pub(super) const COUNT: u8 = 118;

pub(super) fn reservations(civilization: Option<CivilizationKind>) -> &'static [u8] {
    match civilization {
        Some(CivilizationKind::America) => &[33, 43, 52, 70, 86, 92, 116],
        Some(CivilizationKind::Arabia) => &[36],
        Some(CivilizationKind::Brazil) => &[78],
        Some(CivilizationKind::Canada) => &[108],
        Some(CivilizationKind::China) => &[74],
        Some(CivilizationKind::England) => &[100],
        Some(CivilizationKind::France) => &[75, 83],
        Some(CivilizationKind::Germany) => &[46],
        Some(CivilizationKind::Greece) => &[56, 69, 107],
        Some(CivilizationKind::Inca) => &[16, 35, 37, 85, 95, 112],
        Some(CivilizationKind::India) => &[10],
        Some(CivilizationKind::Japan) => &[6, 27, 93, 111],
        Some(CivilizationKind::Kongo) => &[15],
        Some(CivilizationKind::Maori) => &[62, 64, 68, 79, 88, 89, 104, 105, 114],
        Some(CivilizationKind::Norway) => &[12, 32],
        Some(CivilizationKind::Ottoman) => &[0, 57, 58, 66],
        Some(CivilizationKind::Rome) => &[25, 47, 77, 101, 113],
        Some(CivilizationKind::Russia) => &[8, 13, 22, 44, 98],
        Some(CivilizationKind::Spain) => &[106],
        Some(CivilizationKind::Sweden) => &[2, 26, 29, 49, 87],
        _ => &[],
    }
}
